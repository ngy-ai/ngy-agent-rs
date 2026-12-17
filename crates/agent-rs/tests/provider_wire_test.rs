//! Provider wire fixture tests: tool schema shapes, Anthropic/Gemini message
//! translation, request payloads, response decoding, event deltas, provider
//! construction errors and the RPM limiter, all replayed from the real Python
//! source in `fixtures/provider_wire.json`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agent_rs::events::{EventEmitter, VecSink};
use agent_rs::provider::anthropic::{
    anthropic_event_deltas, anthropic_usage, build_anthropic_payload, normalize_tool_choice,
    parse_anthropic_response, parse_anthropic_sse, to_anthropic_messages,
};
use agent_rs::provider::gemini::{build_gemini_payload, parse_gemini_response, to_gemini_contents};
use agent_rs::provider::{
    AnthropicCompatibleProvider, CompletionTurn, LlmFailure, ProviderConfig, build_provider_for,
};
use agent_rs::rate_limit::{ProviderThrottle, emit_throttle_wait, throttle_wait_payload};
use agent_rs::streaming::StreamDelta;
use agent_rs::tools::{IMPLEMENTED_TOOLS, PermissionMode, ToolEnv, ToolRegistry, schema_key_for};
use dao_rs::{Provider, bucket_key, canonical_protocol};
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

fn rate_fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/provider_rate.json"))
        .expect("provider rate fixture")
}

fn options_from(kwargs: &Value) -> agent_rs::provider::RequestOptions {
    agent_rs::provider::RequestOptions {
        tool_choice: kwargs
            .get("tool_choice")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        max_tokens: kwargs.get("max_tokens").and_then(Value::as_i64),
        thinking_mode: false,
    }
}

fn config_from(value: &Value) -> ProviderConfig {
    ProviderConfig {
        provider_protocol: value["provider_protocol"].as_str().unwrap().to_string(),
        model: value["model"].as_str().unwrap().to_string(),
        api_key: value["api_key"].as_str().unwrap().to_string(),
        base_url: value["base_url"].as_str().map(str::to_string),
        max_input_tokens: 0,
        supports_image_input: false,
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

fn expect_provider_error(
    result: Result<Arc<dyn agent_rs::provider::ChatProvider>, LlmFailure>,
) -> LlmFailure {
    match result {
        Ok(_) => panic!("expected a provider construction error"),
        Err(error) => error,
    }
}

#[test]
fn tool_schema_shapes_match_the_source() {
    let fixture = wire_fixture();
    for key in ["anthropic", "anthropic_compatible", "gemini", "bedrock"] {
        let env = Arc::new(ToolEnv::new(None, PermissionMode::AutoApprove));
        let registry = ToolRegistry::with_schema_protocol(
            env,
            IMPLEMENTED_TOOLS
                .iter()
                .map(|name| name.to_string())
                .collect(),
            key,
        );
        let got = serde_json::to_value(registry.schemas()).expect("schemas");
        assert_eq!(&got, &fixture["schemas"][key], "schema shape for {key}");
    }
    assert_eq!(schema_key_for("anthropic_compatible"), Some("anthropic"));
    assert_eq!(schema_key_for("claude"), Some("anthropic"));
    assert_eq!(schema_key_for("azure"), None);
}

#[test]
fn anthropic_messages_match_the_source() {
    let fixture = wire_fixture();
    for case in fixture["anthropic_messages"].as_array().unwrap() {
        let messages = case["messages"].as_array().unwrap();
        let (system, converted) = to_anthropic_messages(messages);
        assert_eq!(
            system,
            case["expected"]["system"].as_str().unwrap(),
            "{}",
            case["label"]
        );
        assert_eq!(
            mask_uuids(&serde_json::to_value(&converted).unwrap()),
            mask_uuids(&case["expected"]["messages"]),
            "{}",
            case["label"]
        );
    }
}

#[test]
fn anthropic_payloads_match_the_source() {
    let fixture = wire_fixture();
    for case in fixture["anthropic_payloads"].as_array().unwrap() {
        let compatible = case["provider"].as_str().unwrap() == "anthropic_compatible";
        let config = ProviderConfig {
            provider_protocol: case["provider"].as_str().unwrap().to_string(),
            model: "model-x".to_string(),
            api_key: "key".to_string(),
            base_url: None,
            max_input_tokens: 0,
            supports_image_input: false,
        };
        let messages = case["messages"].as_array().unwrap();
        let tools = case["tools"].as_array().map(Vec::as_slice);
        let payload = build_anthropic_payload(
            &config,
            messages,
            tools,
            &options_from(&case["kwargs"]),
            compatible,
        );
        assert_eq!(
            mask_uuids(&payload),
            mask_uuids(&case["expected"]),
            "{}",
            case["label"]
        );
    }
}

#[test]
fn anthropic_event_deltas_match_the_source() {
    let fixture = wire_fixture();
    for case in fixture["anthropic_events"].as_array().unwrap() {
        let deltas: Vec<Value> = anthropic_event_deltas(&case["event"])
            .iter()
            .map(delta_value)
            .collect();
        assert_eq!(
            Value::Array(deltas),
            case["deltas"],
            "event {}",
            case["event"]
        );
    }
}

#[test]
fn tool_choice_and_usage_match_the_source() {
    let fixture = wire_fixture();
    for case in fixture["tool_choice_cases"].as_array().unwrap() {
        let input = (!case["input"].is_null()).then_some(&case["input"]);
        let got = normalize_tool_choice(input);
        if case["expected"].is_null() {
            assert!(got.is_none(), "input {}", case["input"]);
        } else {
            assert_eq!(
                got.as_ref(),
                Some(&case["expected"]),
                "input {}",
                case["input"]
            );
        }
    }
    for case in fixture["usage_cases"].as_array().unwrap() {
        let input = (!case["input"].is_null()).then_some(&case["input"]);
        let got = anthropic_usage(input);
        if case["expected"].is_null() {
            assert!(got.is_none(), "usage {}", case["input"]);
        } else {
            assert_eq!(
                got.as_ref(),
                Some(&case["expected"]),
                "usage {}",
                case["input"]
            );
        }
    }
}

#[test]
fn anthropic_responses_match_the_source() {
    let fixture = wire_fixture();
    for case in fixture["anthropic_responses"].as_array().unwrap() {
        let config = config_from(&case["config"]);
        let messages = case["messages"].as_array().unwrap();
        let tools = case["tools"].as_array().map(Vec::as_slice);
        let request = build_anthropic_payload(
            &config,
            messages,
            tools,
            &options_from(&case["kwargs"]),
            false,
        );
        assert_eq!(&request, &case["request"], "request {}", case["label"]);
        let turn = parse_anthropic_response(&case["response_payload"], true);
        assert_eq!(
            mask_uuids(&turn_value(&turn)),
            case["expected"],
            "{}",
            case["label"]
        );
    }
    for case in fixture["anthropic_compatible_responses"]
        .as_array()
        .unwrap()
    {
        let config = config_from(&case["config"]);
        let messages = case["messages"].as_array().unwrap();
        let tools = case["tools"].as_array().map(Vec::as_slice);
        let request = build_anthropic_payload(
            &config,
            messages,
            tools,
            &options_from(&case["kwargs"]),
            true,
        );
        assert_eq!(
            &request, &case["request"]["json"],
            "request {}",
            case["label"]
        );
        let turn = parse_anthropic_response(&case["response_payload"], false);
        assert_eq!(
            mask_uuids(&turn_value(&turn)),
            case["expected"],
            "{}",
            case["label"]
        );
    }
}

#[test]
fn anthropic_streams_match_the_source() {
    let fixture = wire_fixture();
    for case in fixture["anthropic_streams"].as_array().unwrap() {
        let label = case["label"].as_str().unwrap();
        if label == "compatible_stream" {
            let config = ProviderConfig {
                provider_protocol: "anthropic_compatible".to_string(),
                model: "m".to_string(),
                api_key: "key".to_string(),
                base_url: Some("http://localhost:11434".to_string()),
                max_input_tokens: 0,
                supports_image_input: false,
            };
            let provider = build_provider_for("anthropic_compatible", config).unwrap();
            assert_eq!(
                provider.config().base_url.as_deref(),
                Some("http://localhost:11434/v1")
            );
            let mut payload = provider.build_request_payload(
                case["messages"].as_array().unwrap(),
                case["tools"].as_array().map(Vec::as_slice),
                &options_from(&case["kwargs"]),
            );
            payload
                .as_object_mut()
                .unwrap()
                .insert("stream".to_string(), json!(true));
            assert_eq!(&payload, &case["request"]["json"], "{label}");
            assert_eq!(
                case["request"]["url"].as_str().unwrap(),
                format!(
                    "{}/messages",
                    provider.config().base_url.as_deref().unwrap()
                )
            );
        } else {
            let config = ProviderConfig {
                provider_protocol: "anthropic".to_string(),
                model: "claude-x".to_string(),
                api_key: "k".to_string(),
                base_url: Some("https://api.anthropic.com".to_string()),
                max_input_tokens: 0,
                supports_image_input: false,
            };
            let provider = build_provider_for("anthropic", config).unwrap();
            let mut payload = provider.build_request_payload(
                case["messages"].as_array().unwrap(),
                case["tools"].as_array().map(Vec::as_slice),
                &options_from(&case["kwargs"]),
            );
            payload
                .as_object_mut()
                .unwrap()
                .insert("stream".to_string(), json!(true));
            assert_eq!(&payload, &case["request"], "{label}");
        }
        let sse: Vec<String> = case["sse"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap().to_string())
            .collect();
        let deltas: Vec<Value> = parse_anthropic_sse(&sse.join("\n"))
            .iter()
            .map(delta_value)
            .collect();
        assert_eq!(Value::Array(deltas), case["expected"], "{label}");
    }
}

#[test]
fn gemini_wire_cases_match_the_source() {
    let fixture = gemini_fixture();
    for case in fixture["gemini_messages"].as_array().unwrap() {
        let contents = to_gemini_contents(case["messages"].as_array().unwrap());
        assert_eq!(
            serde_json::to_value(&contents).unwrap(),
            case["expected"],
            "{}",
            case["label"]
        );
    }
    for case in fixture["gemini_payloads"].as_array().unwrap() {
        let payload = build_gemini_payload(
            case["messages"].as_array().unwrap(),
            case["tools"].as_array().map(Vec::as_slice),
            &options_from(&case["kwargs"]),
        );
        assert_eq!(&payload, &case["expected"], "{}", case["label"]);
    }
    for case in fixture["gemini_responses"].as_array().unwrap() {
        let payload = build_gemini_payload(
            case["messages"].as_array().unwrap(),
            case["tools"].as_array().map(Vec::as_slice),
            &options_from(&case["kwargs"]),
        );
        assert_eq!(
            &payload, &case["request"]["json"],
            "request {}",
            case["label"]
        );
        let turn = parse_gemini_response(&case["response_payload"]);
        assert_eq!(
            mask_uuids(&turn_value(&turn)),
            case["expected"],
            "{}",
            case["label"]
        );
    }
}

#[test]
fn provider_construction_and_bedrock_errors_match_the_source() {
    let fixture = error_fixture();
    for case in fixture["errors"].as_array().unwrap() {
        let label = case["label"].as_str().unwrap();
        if label.contains("_http_error") || label.contains("_stream_error") {
            continue;
        }
        let config = config_from(&case["config"]);
        let failure = match label {
            "anthropic_missing_key" => {
                expect_provider_error(build_provider_for("anthropic", config))
            }
            "anthropic_compatible_missing_base_url" => {
                AnthropicCompatibleProvider::new(config).err().unwrap()
            }
            "gemini_missing_key" => expect_provider_error(build_provider_for("gemini", config)),
            "unsupported_protocol" => expect_provider_error(build_provider_for("azure", config)),
            "bedrock_placeholder" => {
                let provider = build_provider_for("bedrock", config).unwrap();
                provider.chat_completion(&json!({})).unwrap_err()
            }
            other => panic!("unhandled error case {other}"),
        };
        assert_eq!(
            failure.message,
            case["expected"]["message"].as_str().unwrap(),
            "{label}"
        );
        assert_eq!(
            failure.error_type,
            case["expected"]["type"].as_str().unwrap(),
            "{label}"
        );
    }
}

#[derive(Default)]
struct FakeClock {
    now: f64,
    sleeps: Vec<f64>,
}

fn parse_limits(value: &Value) -> HashMap<String, i64> {
    value
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, limit)| (key.clone(), limit.as_i64().unwrap()))
        .collect()
}

#[test]
fn rate_limit_cases_match_the_source() {
    let fixture = rate_fixture();
    for case in fixture["rate_limit"].as_array().unwrap() {
        let label = case["label"].as_str().unwrap();
        let clock = Arc::new(Mutex::new(FakeClock::default()));
        let clock_for_tick = clock.clone();
        let clock_for_sleep = clock.clone();
        let limiter = ProviderThrottle::new(
            Box::new(move || clock_for_tick.lock().unwrap().now),
            Box::new(move |seconds| {
                let mut state = clock_for_sleep.lock().unwrap();
                state.sleeps.push(seconds);
                state.now += seconds;
            }),
            case["wait_cap"].as_f64().unwrap(),
        );
        limiter.configure(parse_limits(&case["limits"]));
        for op in case["ops"].as_array().unwrap() {
            let provider = op["provider"].as_str().unwrap_or("");
            let base_url = op["base_url"].as_str().unwrap_or("");
            match op["op"].as_str().unwrap() {
                "acquire" => {
                    let expected = &op["result"];
                    match limiter.acquire(provider, base_url) {
                        Ok(waited) => {
                            assert_eq!(expected["ok"], true, "{label} {op}");
                            let want = expected["waited"].as_f64().unwrap();
                            assert!(
                                (waited - want).abs() < 1e-4,
                                "{label}: waited {waited} expected {want}"
                            );
                        }
                        Err(error) => {
                            assert_eq!(expected["ok"], false, "{label}: unexpected ok {op}");
                            assert_eq!(
                                error.message(),
                                expected["message"].as_str().unwrap(),
                                "{label}"
                            );
                            assert_eq!(error.provider, expected["provider"].as_str().unwrap());
                            assert_eq!(error.base_url, expected["base_url"].as_str().unwrap());
                            assert_eq!(error.limit, expected["limit"].as_i64().unwrap());
                            assert!(
                                (error.wait_seconds - expected["wait_seconds"].as_f64().unwrap())
                                    .abs()
                                    < 1e-4
                            );
                            assert!(
                                (error.cap_seconds - expected["cap_seconds"].as_f64().unwrap())
                                    .abs()
                                    < 1e-4
                            );
                        }
                    }
                }
                "advance" => {
                    clock.lock().unwrap().now += op["seconds"].as_f64().unwrap();
                }
                "available" => {
                    let got = limiter.available_requests(provider, base_url);
                    let expected = op["result"].as_i64();
                    assert_eq!(
                        got, expected,
                        "{label}: available for {provider} {base_url}"
                    );
                }
                "limit_for" => {
                    assert_eq!(
                        limiter.limit_for(provider, base_url),
                        op["result"].as_i64().unwrap(),
                        "{label}"
                    );
                }
                "take_last_wait" => {
                    let got = limiter.take_last_wait();
                    let want = op["result"].as_f64().unwrap();
                    assert!(
                        (got - want).abs() < 1e-4,
                        "{label}: last wait {got} expected {want}"
                    );
                }
                "configure" => limiter.configure(parse_limits(&op["value"])),
                "configure_endpoints" => {
                    let providers: Vec<Provider> = op["value"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|record| Provider {
                            provider_id: "p".to_string(),
                            name: "p".to_string(),
                            protocol: record["protocol"].as_str().unwrap().to_string(),
                            base_url: record["base_url"].as_str().unwrap_or("").to_string(),
                            rpm_limit: record["rpm_limit"].as_i64().unwrap(),
                            model_count: 0,
                            created_at: String::new(),
                            updated_at: String::new(),
                        })
                        .collect();
                    limiter.configure_endpoints(&providers);
                }
                other => panic!("unknown rate-limit op {other}"),
            }
        }
        let got_sleeps: Vec<f64> = clock
            .lock()
            .unwrap()
            .sleeps
            .iter()
            .map(|seconds| (seconds * 1_000_000.0).round() / 1_000_000.0)
            .collect();
        let want_sleeps: Vec<f64> = case["sleeps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|seconds| seconds.as_f64().unwrap())
            .collect();
        assert_eq!(got_sleeps, want_sleeps, "{label}: sleeps");
    }
}

#[test]
fn endpoints_and_throttle_reports_match_the_source() {
    let fixture = rate_fixture();
    for case in fixture["endpoints"].as_array().unwrap() {
        let protocol = case["protocol"].as_str().unwrap();
        let base_url = case["base_url"].as_str().unwrap();
        assert_eq!(
            canonical_protocol(protocol),
            case["canonical"].as_str().unwrap()
        );
        assert_eq!(
            bucket_key(protocol, base_url),
            case["bucket_key"].as_str().unwrap()
        );
    }
    for case in fixture["throttle_reports"].as_array().unwrap() {
        let payload = throttle_wait_payload(
            case["step"].as_u64().unwrap() as usize,
            case["provider_protocol"].as_str().unwrap(),
            case["base_url"].as_str().unwrap(),
            case["model"].as_str().unwrap(),
            case["limit"].as_i64().unwrap(),
            case["waited"].as_f64().unwrap(),
        );
        match &case["expected"]["event"] {
            Value::Null => assert!(payload.is_none(), "{}", case["label"]),
            event => {
                let (title, data) = payload.expect("expected a throttle event");
                assert_eq!(event["title"].as_str().unwrap(), title, "{}", case["label"]);
                assert_eq!(&event["data"], &data, "{}", case["label"]);
            }
        }
    }
    for case in fixture["throttle_reports"].as_array().unwrap() {
        let config = ProviderConfig {
            provider_protocol: case["provider_protocol"].as_str().unwrap().to_string(),
            model: case["model"].as_str().unwrap().to_string(),
            api_key: String::new(),
            base_url: Some(case["base_url"].as_str().unwrap().to_string()),
            max_input_tokens: 0,
            supports_image_input: false,
        };
        let sink = Arc::new(VecSink::new());
        let emitter = EventEmitter::new(Some("task-1".to_string()), Some(sink.clone()));
        let emitted = emit_throttle_wait(
            &emitter,
            &config,
            case["step"].as_u64().unwrap() as usize,
            case["waited"].as_f64().unwrap(),
            case["limit"].as_i64().unwrap(),
        );
        let events = sink.snapshot();
        match &case["expected"]["event"] {
            Value::Null => {
                assert!(!emitted, "{}", case["label"]);
                assert!(events.is_empty(), "{}", case["label"]);
            }
            expected => {
                assert!(emitted, "{}", case["label"]);
                assert_eq!(events.len(), 1, "{}", case["label"]);
                assert_eq!(events[0].category, expected["category"].as_str().unwrap());
                assert_eq!(events[0].title, expected["title"].as_str().unwrap());
                let data: Value =
                    serde_json::from_str(&events[0].data).expect("event payload JSON");
                assert_eq!(&data, &expected["data"], "{}", case["label"]);
            }
        }
    }
}
