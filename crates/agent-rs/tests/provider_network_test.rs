//! Live mock-server checks for the provider adapters: each protocol's real path,
//! headers, request payload and answer decoding, plus the RPM hook. The expected
//! payloads and decoded turns come from `fixtures/provider_wire.json`.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use agent_rs::provider::{CompletionTurn, ProviderConfig, RequestOptions, build_provider_for};
use agent_rs::rate_limit::provider_throttle;
use agent_rs::streaming::StreamDelta;
use dao_rs::bucket_key;
use serde_json::{Value, json};

fn wire_fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/provider_wire.json"))
        .expect("provider wire fixture")
}

fn gemini_fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/provider_gemini.json")).expect("gemini fixture")
}

fn error_fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/provider_errors.json"))
        .expect("provider error fixture")
}

fn options_from(kwargs: &Value) -> RequestOptions {
    RequestOptions {
        tool_choice: kwargs
            .get("tool_choice")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        max_tokens: kwargs.get("max_tokens").and_then(Value::as_i64),
        thinking_mode: false,
    }
}

fn delta_value(delta: &StreamDelta) -> Value {
    let tool_calls: Vec<Value> = delta
        .tool_calls
        .iter()
        .map(|call| {
            json!({
                "index": call.index,
                "id": call.id,
                "name": call.name,
                "arguments": call.arguments,
            })
        })
        .collect();
    json!({
        "content": delta.content,
        "reasoning": delta.reasoning,
        "tool_calls": tool_calls,
        "finish_reason": delta.finish_reason,
        "usage": delta.usage,
    })
}

fn turn_value(turn: &CompletionTurn) -> Value {
    json!({
        "message": turn.message,
        "finish_reason": turn.finish_reason,
        "raw_response": turn.raw_response,
    })
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.char_indices().all(|(index, character)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                character == '-'
            } else {
                character.is_ascii_hexdigit() && !character.is_ascii_uppercase()
            }
        })
}

fn mask_uuids(value: &Value) -> Value {
    match value {
        Value::String(text) if is_uuid(text) => json!("<uuid>"),
        Value::Array(items) => Value::Array(items.iter().map(mask_uuids).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), mask_uuids(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[derive(Debug, Clone)]
struct RecordedCall {
    method: String,
    path: String,
    query: String,
    headers: HashMap<String, String>,
    body: Option<Value>,
}

struct MockServer {
    base: String,
    calls: Arc<Mutex<Vec<RecordedCall>>>,
}

type Responder = dyn Fn(&RecordedCall) -> (u16, String, Vec<u8>) + Send + Sync;

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        429 => "Too Many Requests",
        502 => "Bad Gateway",
        _ => "Status",
    }
}

fn start_server(
    responder: impl Fn(&RecordedCall) -> (u16, String, Vec<u8>) + Send + Sync + 'static,
) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let thread_calls = calls.clone();
    let responder: Arc<Responder> = Arc::new(responder);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let calls = thread_calls.clone();
            let responder = responder.clone();
            thread::spawn(move || handle_connection(stream, &calls, &responder));
        }
    });
    MockServer { base, calls }
}

fn handle_connection(
    mut stream: TcpStream,
    calls: &Arc<Mutex<Vec<RecordedCall>>>,
    responder: &Arc<Responder>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 4096];
    let header_end;
    loop {
        let Ok(count) = stream.read(&mut buffer) else {
            return;
        };
        if count == 0 {
            return;
        }
        raw.extend_from_slice(&buffer[..count]);
        if let Some(index) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = index + 4;
            break;
        }
    }
    let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    while raw.len() < header_end + content_length {
        let Ok(count) = stream.read(&mut buffer) else {
            return;
        };
        if count == 0 {
            break;
        }
        raw.extend_from_slice(&buffer[..count]);
    }
    let body_bytes = &raw[header_end..raw.len().min(header_end + content_length)];
    let body = serde_json::from_slice::<Value>(body_bytes).ok();
    let (path, query) = target
        .split_once('?')
        .map(|(path, query)| (path.to_string(), query.to_string()))
        .unwrap_or((target.clone(), String::new()));
    let call = RecordedCall {
        method,
        path,
        query,
        headers,
        body,
    };
    calls.lock().unwrap().push(call.clone());
    let (status, content_type, payload) = responder(&call);
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reason_phrase(status),
        payload.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&payload);
    let _ = stream.flush();
}

fn openai_sse() -> Vec<u8> {
    concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"hi stream\"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":3,\"total_tokens\":5}}\n\n",
        "data: [DONE]\n\n"
    )
    .as_bytes()
    .to_vec()
}

#[test]
fn openai_adapter_normalizes_base_url_and_round_trips() {
    let server = start_server(|call| {
        let streaming = call
            .body
            .as_ref()
            .and_then(|body| body.get("stream"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if streaming {
            (200, "text/event-stream".to_string(), openai_sse())
        } else {
            (
                200,
                "application/json".to_string(),
                json!({"choices": [{"message": {"role": "assistant", "content": "one"}, "finish_reason": "stop"}]})
                    .to_string()
                    .into_bytes(),
            )
        }
    });
    let config = ProviderConfig {
        provider_protocol: "openai".to_string(),
        model: "m".to_string(),
        api_key: "k".to_string(),
        base_url: Some(server.base.clone()),
        max_input_tokens: 0,
        supports_image_input: false,
    };
    let provider = build_provider_for("openai", config).unwrap();
    assert_eq!(
        provider.config().base_url.as_deref(),
        Some(format!("{}/v1", server.base).as_str())
    );
    let messages = vec![json!({"role": "user", "content": "hi"})];
    let options = RequestOptions {
        tool_choice: "auto".to_string(),
        max_tokens: Some(64),
        thinking_mode: false,
    };
    let payload = provider.build_request_payload(&messages, None, &options);
    let turn = provider.chat_completion(&payload).unwrap();
    assert_eq!(turn.message["content"], "one");
    assert_eq!(turn.finish_reason.as_deref(), Some("stop"));
    let deltas = provider.stream_chat_completion(&payload).unwrap();
    let content: String = deltas.iter().map(|delta| delta.content.clone()).collect();
    assert_eq!(content, "hi stream");
    assert!(
        deltas
            .iter()
            .any(|delta| delta.finish_reason.as_deref() == Some("stop"))
    );

    let calls = server.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 2);
    for call in &calls {
        assert_eq!(call.path, "/v1/chat/completions");
        assert_eq!(
            call.headers.get("authorization").map(String::as_str),
            Some("Bearer k")
        );
    }
    assert_eq!(calls[0].body.as_ref().unwrap()["max_tokens"], 64);
    assert_eq!(calls[1].body.as_ref().unwrap()["stream"], true);
    assert_eq!(
        calls[1].body.as_ref().unwrap()["stream_options"]["include_usage"],
        true
    );
}

#[test]
fn anthropic_adapter_uses_messages_endpoint_headers_and_stream() {
    let fixture = wire_fixture();
    let stream_case = fixture["anthropic_streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["label"] == "compatible_stream")
        .unwrap();
    let sse_body = stream_case["sse"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap().to_string())
        .collect::<Vec<_>>()
        .join("\n")
        .into_bytes();
    let server = start_server(move |call| {
        let streaming = call
            .body
            .as_ref()
            .and_then(|body| body.get("stream"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if streaming {
            (200, "text/event-stream".to_string(), sse_body.clone())
        } else {
            (
                200,
                "application/json".to_string(),
                json!({
                    "content": [
                        {"type": "text", "text": "hello"},
                        {"type": "tool_use", "id": "call_1", "name": "read_file", "input": {"file_path": "a.txt"}},
                        {"type": "thinking", "thinking": "hmm"},
                    ],
                    "usage": {"input_tokens": 11, "output_tokens": 7},
                })
                .to_string()
                .into_bytes(),
            )
        }
    });
    let config = ProviderConfig {
        provider_protocol: "anthropic".to_string(),
        model: "model-x".to_string(),
        api_key: "key".to_string(),
        base_url: Some(server.base.clone()),
        max_input_tokens: 0,
        supports_image_input: false,
    };
    let provider = build_provider_for("anthropic", config).unwrap();
    let message_case = fixture["anthropic_messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["label"] == "full_conversation")
        .unwrap();
    let payload_case = fixture["anthropic_payloads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["label"] == "full_anthropic")
        .unwrap();
    let messages = message_case["messages"].as_array().unwrap();
    let tools = payload_case["tools"].as_array().unwrap().clone();
    let options = options_from(&payload_case["kwargs"]);
    let payload = provider.build_request_payload(messages, Some(&tools), &options);
    assert_eq!(payload, payload_case["expected"]);

    let turn = provider.chat_completion(&payload).unwrap();
    assert_eq!(turn.message["content"], "hello");
    assert_eq!(
        turn.message["tool_calls"][0]["function"]["name"],
        "read_file"
    );
    assert_eq!(turn.message["reasoning_content"], "hmm");
    assert_eq!(turn.raw_response["usage"]["prompt_tokens"], 11);
    assert_eq!(turn.raw_response["usage"]["completion_tokens"], 7);
    assert!(turn.finish_reason.is_none());

    let deltas: Vec<Value> = provider
        .stream_chat_completion(&payload)
        .unwrap()
        .iter()
        .map(delta_value)
        .collect();
    assert_eq!(Value::Array(deltas), stream_case["expected"]);

    let calls = server.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 2);
    for call in &calls {
        assert_eq!(call.path, "/v1/messages");
        assert_eq!(
            call.headers.get("x-api-key").map(String::as_str),
            Some("key")
        );
        assert_eq!(
            call.headers.get("anthropic-version").map(String::as_str),
            Some("2023-06-01")
        );
    }
    assert_eq!(calls[0].body.as_ref().unwrap(), &payload);
    assert_eq!(calls[1].body.as_ref().unwrap()["stream"], true);
}

#[test]
fn anthropic_compatible_adapter_matches_fixture_wire() {
    let fixture = wire_fixture();
    let errors = error_fixture();
    let case = &fixture["anthropic_compatible_responses"][0];
    let response_payload = case["response_payload"].clone();
    let stream_case = fixture["anthropic_streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["label"] == "compatible_stream")
        .unwrap()
        .clone();
    let sse_body = stream_case["sse"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap().to_string())
        .collect::<Vec<_>>()
        .join("\n")
        .into_bytes();
    let error_message = errors["errors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["label"] == "anthropic_compatible_http_error")
        .unwrap()["expected"]["message"]
        .as_str()
        .unwrap()
        .to_string();
    let server = start_server(move |call| {
        let body = call.body.as_ref().unwrap();
        let first = body["messages"][0]["content"].as_str().unwrap_or("");
        if first == "boom" {
            return (400, "text/plain".to_string(), b"bad things".to_vec());
        }
        if body.get("stream").and_then(Value::as_bool) == Some(true) {
            return (200, "text/event-stream".to_string(), sse_body.clone());
        }
        (
            200,
            "application/json".to_string(),
            response_payload.to_string().into_bytes(),
        )
    });
    let config = ProviderConfig {
        provider_protocol: "anthropic_compatible".to_string(),
        model: "m".to_string(),
        api_key: "key".to_string(),
        base_url: Some(server.base.clone()),
        max_input_tokens: 0,
        supports_image_input: false,
    };
    let provider = build_provider_for("anthropic_compatible", config).unwrap();
    assert_eq!(
        provider.config().base_url.as_deref(),
        Some(format!("{}/v1", server.base).as_str())
    );
    let messages = case["messages"].as_array().unwrap();
    let tools = case["tools"].as_array().map(Vec::as_slice);
    let options = options_from(&case["kwargs"]);
    let payload = provider.build_request_payload(messages, tools, &options);
    assert_eq!(payload, case["request"]["json"]);

    let turn = provider.chat_completion(&payload).unwrap();
    assert_eq!(mask_uuids(&turn_value(&turn)), case["expected"]);

    let deltas: Vec<Value> = provider
        .stream_chat_completion(&payload)
        .unwrap()
        .iter()
        .map(delta_value)
        .collect();
    assert_eq!(Value::Array(deltas), stream_case["expected"]);

    let boom = provider.build_request_payload(
        &[json!({"role": "user", "content": "boom"})],
        None,
        &options,
    );
    let failure = provider.chat_completion(&boom).unwrap_err();
    assert_eq!(failure.message, error_message);
    assert_eq!(failure.error_type, "ProviderError");

    let calls = server.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 3);
    for call in &calls {
        assert_eq!(call.path, "/v1/messages");
        assert_eq!(
            call.headers.get("authorization").map(String::as_str),
            Some("Bearer key")
        );
    }
    assert_eq!(calls[1].body.as_ref().unwrap()["stream"], true);
}

#[test]
fn gemini_adapter_wire_matches_fixture() {
    let fixture = gemini_fixture();
    let errors = error_fixture();
    let case = &fixture["gemini_responses"][0];
    let response_payload = case["response_payload"].clone();
    let error_message = errors["errors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["label"] == "gemini_http_error")
        .unwrap()["expected"]["message"]
        .as_str()
        .unwrap()
        .to_string();
    let server = start_server(move |call| {
        let body = call.body.as_ref().unwrap();
        let first = body["contents"][0]["parts"][0]["text"]
            .as_str()
            .unwrap_or("");
        if first == "boom" {
            return (429, "text/plain".to_string(), b"slow down".to_vec());
        }
        (
            200,
            "application/json".to_string(),
            response_payload.to_string().into_bytes(),
        )
    });
    let config = ProviderConfig {
        provider_protocol: "gemini".to_string(),
        model: "gemini-x".to_string(),
        api_key: "k".to_string(),
        base_url: Some(server.base.clone()),
        max_input_tokens: 0,
        supports_image_input: false,
    };
    let provider = build_provider_for("gemini", config).unwrap();
    assert!(!provider.supports_streaming());
    let messages = case["messages"].as_array().unwrap();
    let tools = case["tools"].as_array().map(Vec::as_slice);
    let options = options_from(&case["kwargs"]);
    let payload = provider.build_request_payload(messages, tools, &options);
    assert_eq!(payload, case["request"]["json"]);

    let turn = provider.chat_completion(&payload).unwrap();
    assert_eq!(mask_uuids(&turn_value(&turn)), case["expected"]);
    let fallback = provider.stream_chat_completion(&payload).unwrap();
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].content, "hello");

    let boom = provider.build_request_payload(
        &[json!({"role": "user", "content": "boom"})],
        None,
        &options,
    );
    let failure = provider.chat_completion(&boom).unwrap_err();
    assert_eq!(failure.message, error_message);
    assert_eq!(failure.error_type, "ProviderError");

    let calls = server.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 3);
    for call in &calls {
        assert_eq!(call.method, "POST");
        assert_eq!(call.path, "/v1beta/models/gemini-x:generateContent");
        assert_eq!(call.query, "key=k");
    }
}

#[test]
fn adapter_spends_the_rpm_budget_before_sending() {
    let server = start_server(|_call| {
        (
            200,
            "application/json".to_string(),
            json!({"choices": [{"message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}]})
                .to_string()
                .into_bytes(),
        )
    });
    let config = ProviderConfig {
        provider_protocol: "openai".to_string(),
        model: "m".to_string(),
        api_key: "k".to_string(),
        base_url: Some(server.base.clone()),
        max_input_tokens: 0,
        supports_image_input: false,
    };
    let provider = build_provider_for("openai", config).unwrap();
    let limiter = provider_throttle();
    let key = bucket_key("openai", &server.base);
    limiter.configure(HashMap::from([(key, 1)]));
    let payload = provider.build_request_payload(
        &[json!({"role": "user", "content": "hi"})],
        None,
        &RequestOptions::default(),
    );
    let turn = provider.chat_completion(&payload).unwrap();
    assert_eq!(turn.message["content"], "ok");
    assert_eq!(limiter.available_requests("openai", &server.base), Some(0));
    limiter.take_last_wait();
    limiter.configure(HashMap::new());
    assert_eq!(server.calls.lock().unwrap().len(), 1);
}
