//! Live transport and bridge checks: stdio against the fixture server binary,
//! Streamable HTTP and legacy SSE against a throwaway localhost server.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use mcp_probe::bridge::McpBridge;
use mcp_probe::session;
use mcp_probe::transport::{open_session, open_session_with};
use mcp_probe::{McpErrorKind, VaultLookup, call_server_tool, probe, probe_preset};
use serde_json::{Map, Value, json};

#[derive(Clone)]
struct Record {
    path: String,
    headers: HashMap<String, String>,
    body: Value,
}

#[derive(Default)]
struct ServerState {
    records: Vec<Record>,
    sse_outbox: VecDeque<Value>,
}

struct Shared {
    state: Mutex<ServerState>,
    wake: Condvar,
}

fn answer(message: &Value) -> Value {
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "http-fake", "version": "2.0.0"},
            },
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [{
                    "name": "echo",
                    "description": "Echo the text back",
                    "inputSchema": {
                        "type": "object",
                        "properties": {"text": {"type": "string"}},
                    },
                }],
            },
        }),
        "tools/call" => {
            let text = message
                .pointer("/params/arguments/text")
                .and_then(Value::as_str)
                .unwrap_or("");
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{"type": "text", "text": format!("http: {text}")}],
                },
            })
        }
        _ => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
    }
}

fn start_server() -> (String, Arc<Shared>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock mcp server");
    let address = listener.local_addr().expect("mock server address");
    let shared = Arc::new(Shared {
        state: Mutex::new(ServerState::default()),
        wake: Condvar::new(),
    });
    let thread_shared = Arc::clone(&shared);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let shared = Arc::clone(&thread_shared);
            thread::spawn(move || handle_connection(stream, shared));
        }
    });
    (format!("http://{address}"), shared)
}

type ParsedRequest = (String, String, HashMap<String, String>, Vec<u8>);

fn read_request(stream: &TcpStream) -> Option<ParsedRequest> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers = HashMap::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let trimmed = header.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.insert(name.trim().to_lowercase(), value.trim().to_string());
        }
    }
    let length = headers
        .get("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if length > 0 {
        std::io::Read::read_exact(&mut reader, &mut body).ok()?;
    }
    Some((method, path, headers, body))
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: Option<&str>,
    extra: &[(&str, &str)],
    body: &[u8],
) {
    let mut head = format!("HTTP/1.1 {status} {reason}\r\n");
    if let Some(content_type) = content_type {
        head.push_str(&format!("Content-Type: {content_type}\r\n"));
    }
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn handle_connection(mut stream: TcpStream, shared: Arc<Shared>) {
    let Some((method, path, headers, raw_body)) = read_request(&stream) else {
        return;
    };
    if method == "GET" {
        if path != "/sse" {
            write_response(
                &mut stream,
                404,
                "Not Found",
                Some("text/plain"),
                &[],
                b"not found",
            );
            return;
        }
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(b"event: endpoint\ndata: /sse/messages\n\n");
        let _ = stream.flush();
        loop {
            let message = {
                let mut state = shared.state.lock().unwrap();
                while state.sse_outbox.is_empty() {
                    state = shared.wake.wait(state).unwrap();
                }
                state.sse_outbox.pop_front().unwrap()
            };
            let frame = format!(
                "event: message\ndata: {}\n\n",
                serde_json::to_string(&message).unwrap()
            );
            if stream.write_all(frame.as_bytes()).is_err() {
                break;
            }
            let _ = stream.flush();
        }
        return;
    }

    let body: Value = serde_json::from_slice(&raw_body).unwrap_or(Value::Null);
    shared.state.lock().unwrap().records.push(Record {
        path: path.clone(),
        headers: headers.clone(),
        body: body.clone(),
    });
    if path == "/boom" {
        write_response(
            &mut stream,
            500,
            "Internal Server Error",
            Some("text/plain"),
            &[],
            b"exploded",
        );
        return;
    }
    if path == "/hang" {
        thread::sleep(Duration::from_millis(600));
        let reply = serde_json::to_vec(&answer(&body)).unwrap();
        write_response(
            &mut stream,
            200,
            "OK",
            Some("application/json"),
            &[],
            &reply,
        );
        return;
    }
    if path == "/sse/messages" {
        let reply = answer(&body);
        {
            let mut state = shared.state.lock().unwrap();
            state.sse_outbox.push_back(reply);
            shared.wake.notify_all();
        }
        write_response(&mut stream, 202, "Accepted", None, &[], b"");
        return;
    }
    if body.get("id").is_none() {
        write_response(&mut stream, 202, "Accepted", None, &[], b"");
        return;
    }
    let reply = answer(&body);
    if path == "/session" {
        if body.get("method").and_then(Value::as_str) != Some("initialize")
            && headers.get("mcp-session-id").map(String::as_str) != Some("sess-1")
        {
            write_response(
                &mut stream,
                400,
                "Bad Request",
                Some("text/plain"),
                &[],
                b"missing session",
            );
            return;
        }
        let bytes = serde_json::to_vec(&reply).unwrap();
        write_response(
            &mut stream,
            200,
            "OK",
            Some("application/json"),
            &[("Mcp-Session-Id", "sess-1")],
            &bytes,
        );
        return;
    }
    if path == "/stream" {
        let frame = format!(
            "event: message\ndata: {}\n\n",
            serde_json::to_string(&reply).unwrap()
        );
        write_response(
            &mut stream,
            200,
            "OK",
            Some("text/event-stream"),
            &[],
            frame.as_bytes(),
        );
        return;
    }
    let bytes = serde_json::to_vec(&reply).unwrap();
    write_response(
        &mut stream,
        200,
        "OK",
        Some("application/json"),
        &[],
        &bytes,
    );
}

fn preset(transport: &str, target: &str) -> Map<String, Value> {
    let mut preset = Map::new();
    preset.insert("name".to_string(), json!("fake"));
    preset.insert("transport".to_string(), json!(transport));
    preset.insert("target".to_string(), json!(target));
    preset
}

#[test]
fn streamable_http_round_trip_keeps_session_and_protocol_headers() {
    let (base, shared) = start_server();
    let mut preset = preset("http", &format!("{base}/session"));
    preset.insert(
        "headers".to_string(),
        json!([{"name": "Authorization", "value": "Bearer test-token"}]),
    );
    let mut session = open_session(&preset).expect("open http session");
    session.start().expect("start");
    let info = session::initialize(session.as_mut(), Duration::from_secs(5)).expect("init");
    assert_eq!(info.name, "http-fake");
    assert_eq!(info.protocol_version, "2025-06-18");
    let tools = session::list_tools(session.as_mut(), Duration::from_secs(5)).expect("list");
    assert_eq!(tools[0].name, "echo");
    let outcome = session::call_tool(
        session.as_mut(),
        "echo",
        &json!({"text": "hi"}).as_object().unwrap().clone(),
        Duration::from_secs(5),
    )
    .expect("call");
    assert_eq!(outcome.model_text, "http: hi");
    session.close();

    let state = shared.state.lock().unwrap();
    let records = &state.records;
    assert_eq!(records[0].body["params"]["protocolVersion"], "2025-06-18");
    assert_eq!(
        records[0].body["params"]["clientInfo"]["name"],
        "ngy-py-agent"
    );
    for record in records {
        assert_eq!(
            record.headers.get("authorization").map(String::as_str),
            Some("Bearer test-token")
        );
        assert_eq!(
            record
                .headers
                .get("mcp-protocol-version")
                .map(String::as_str),
            Some("2025-06-18")
        );
    }
    let listed = records
        .iter()
        .find(|record| record.body["method"] == "tools/list")
        .expect("tools/list request");
    assert_eq!(
        listed.headers.get("mcp-session-id").map(String::as_str),
        Some("sess-1")
    );
}

#[test]
fn vault_headers_are_resolved_before_http_requests() {
    let (base, shared) = start_server();
    let lookup: VaultLookup = Arc::new(|key: &str| match key {
        "mcp-token" => Ok("Bearer vault-token".to_string()),
        "missing" => {
            Err("The vault has no key named 'missing'. Keys that do exist: mcp-token.".to_string())
        }
        other => Err(format!("unexpected key {other}")),
    });
    let mut preset = preset("http", &format!("{base}/mcp"));
    preset.insert(
        "headers".to_string(),
        json!([{"name": "Authorization", "value": "vault:mcp-token"}]),
    );
    let mut session = open_session_with(&preset, Some(&lookup)).expect("open with vault");
    session.start().expect("start");
    session::initialize(session.as_mut(), Duration::from_secs(5)).expect("init");
    session.close();
    {
        let state = shared.state.lock().unwrap();
        assert!(!state.records.is_empty());
        assert!(state.records.iter().all(|record| {
            record.headers.get("authorization").map(String::as_str) == Some("Bearer vault-token")
        }));
    }

    let probe_result = probe_preset(&preset, Some(&lookup));
    assert!(probe_result.ok, "{:?}", probe_result.error);

    let bridge = McpBridge::open_with_vault(
        &[Value::Object(preset.clone())],
        Duration::from_secs(5),
        Duration::from_secs(5),
        Some(Arc::clone(&lookup)),
    );
    let statuses = bridge.statuses_json();
    assert_eq!(statuses[0]["ok"], true, "{statuses:?}");
    assert_eq!(statuses[0]["tool_count"], 1);
    bridge.close();

    let mut missing = preset;
    missing.insert(
        "headers".to_string(),
        json!([{"name": "Authorization", "value": "vault:missing"}]),
    );
    let failed = McpBridge::open_with_vault(
        &[Value::Object(missing)],
        Duration::from_secs(5),
        Duration::from_secs(5),
        Some(lookup),
    );
    let status = &failed.statuses_json()[0];
    assert_eq!(status["ok"], false);
    assert_eq!(
        status["error"].as_str().unwrap(),
        "Header 'Authorization' could not be filled from the vault: \
         The vault has no key named 'missing'. Keys that do exist: mcp-token."
    );
}

#[test]
fn streamable_http_accepts_event_stream_answers_and_reports_http_errors() {
    let (base, _shared) = start_server();
    let mut sse_reply = preset("http", &format!("{base}/stream"));
    let mut session = open_session(&sse_reply).expect("open stream");
    session.start().expect("start");
    let info = session::initialize(session.as_mut(), Duration::from_secs(5)).expect("init");
    assert_eq!(info.name, "http-fake");
    session.close();

    sse_reply.insert("target".to_string(), json!(format!("{base}/boom")));
    let mut broken = open_session(&sse_reply).expect("open boom");
    broken.start().expect("start");
    let error =
        session::initialize(broken.as_mut(), Duration::from_secs(5)).expect_err("boom must fail");
    assert!(error.message.contains("HTTP 500: exploded"), "{error}");

    sse_reply.insert("target".to_string(), json!(format!("{base}/hang")));
    let mut slow = open_session(&sse_reply).expect("open hang");
    slow.start().expect("start");
    let error = session::initialize(slow.as_mut(), Duration::from_millis(120))
        .expect_err("hang must time out");
    assert!(error.message.contains("did not answer in time"), "{error}");
}

#[test]
fn legacy_sse_transport_uses_the_announced_message_endpoint() {
    let (base, shared) = start_server();
    let mut session = open_session(&preset("sse", &format!("{base}/sse"))).expect("open sse");
    session.start().expect("start");
    let info = session::initialize(session.as_mut(), Duration::from_secs(5)).expect("init");
    assert_eq!(info.name, "http-fake");
    let tools = session::list_tools(session.as_mut(), Duration::from_secs(5)).expect("list");
    assert_eq!(tools[0].name, "echo");
    let outcome = session::call_tool(
        session.as_mut(),
        "echo",
        &json!({"text": "through-sse"}).as_object().unwrap().clone(),
        Duration::from_secs(5),
    )
    .expect("call");
    assert_eq!(outcome.model_text, "http: through-sse");
    session.close();
    let state = shared.state.lock().unwrap();
    assert!(
        state
            .records
            .iter()
            .all(|record| record.path == "/sse/messages")
    );
}

fn fixture_command() -> String {
    let path = env!("CARGO_BIN_EXE_mcp_fixture_server");
    format!("\"{}\"", path.replace('"', "\\\""))
}

fn bridge_presets() -> Vec<Value> {
    vec![
        json!({"name": "filesystem", "transport": "stdio", "target": fixture_command()}),
        json!({"name": "broken", "transport": "stdio", "target": "ngy-no-such-command-xyz"}),
        json!({"name": "bad-transport", "transport": "websocket", "target": "ws://example.com"}),
    ]
}

#[test]
fn stdio_bridge_registers_calls_and_closes_remote_tools() {
    let bridge = McpBridge::open(
        &bridge_presets(),
        Duration::from_secs(5),
        Duration::from_secs(5),
    );
    let statuses = bridge.statuses_json();
    assert_eq!(statuses[0]["ok"], true, "{statuses:?}");
    assert_eq!(statuses[0]["tool_count"], 6);
    assert_eq!(statuses[1]["ok"], false);
    let broken_error = statuses[1]["error"].as_str().unwrap();
    assert!(
        broken_error.contains("ngy-no-such-command-xyz")
            || broken_error.contains("could not be started"),
        "{statuses:?}"
    );
    assert!(
        statuses[2]["error"]
            .as_str()
            .unwrap()
            .contains("not supported")
    );

    let registered = bridge.register(&["read_file".to_string()]);
    let names: Vec<&str> = registered.iter().map(|tool| tool.name.as_str()).collect();
    assert!(names.contains(&"mcp__filesystem__echo"));
    let echo = registered
        .iter()
        .find(|tool| tool.name == "mcp__filesystem__echo")
        .unwrap();
    assert!(echo.description.contains("Echo the text back"));
    assert!(
        echo.description
            .contains("Provided by MCP server filesystem (fake-tools).")
    );
    let no_schema = registered
        .iter()
        .find(|tool| tool.name == "mcp__filesystem__no-schema")
        .unwrap();
    assert_eq!(
        no_schema.parameters,
        json!({"type": "object", "properties": {}})
    );

    let outcome = bridge
        .call(
            "mcp__filesystem__echo",
            &json!({"text": "hi"}).as_object().unwrap().clone(),
        )
        .expect("echo call");
    assert_eq!(outcome.model_text, "echo: hi");
    assert!(outcome.images.is_empty());

    let error = bridge
        .call("mcp__filesystem__fail", &Map::new())
        .expect_err("remote failure");
    assert_eq!(error.kind, McpErrorKind::Tool);
    assert_eq!(error.message, "it broke");

    let shot = bridge
        .call("mcp__filesystem__shot", &Map::new())
        .expect("image call");
    assert!(shot.model_text.contains("here is the window"));
    assert!(shot.model_text.contains("[image image/png]"));
    assert_eq!(shot.images.len(), 1);
    assert_eq!(shot.images[0].mime_type, "image/png");
    assert!(
        std::fs::read(&shot.images[0].path)
            .expect("image file")
            .starts_with(b"\x89PNG")
    );

    let bad = bridge
        .call("mcp__filesystem__bad-image", &Map::new())
        .expect("bad image keeps marker");
    assert!(bad.images.is_empty());
    assert!(bad.model_text.contains("[image image/png]"));

    bridge.close();
    let error = bridge
        .call("mcp__filesystem__echo", &Map::new())
        .expect_err("closed bridge");
    assert!(error.message.contains("not running") || error.message.contains("not open"));
    bridge.close();
}

#[test]
fn stdio_probe_and_broken_start_report_the_source_errors() {
    let result = probe("stdio", &fixture_command());
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(result.server_name, "fake-tools");
    assert_eq!(result.protocol_version, "2025-06-18");
    assert_eq!(result.tools.len(), 6);
    let echo = result
        .tools
        .iter()
        .find(|tool| tool.name == "echo")
        .expect("echo tool");
    assert_eq!(
        echo.input_schema["properties"]["text"]["type"],
        json!("string")
    );

    let broken_command = format!("{} --broken", fixture_command());
    let bridge = McpBridge::open(
        &[json!({"name": "broken", "transport": "stdio", "target": broken_command})],
        Duration::from_secs(5),
        Duration::from_secs(5),
    );
    let status = &bridge.statuses_json()[0];
    assert_eq!(status["ok"], false);
    assert!(
        status["error"]
            .as_str()
            .unwrap()
            .contains("fixture server diagnostic"),
        "{status}"
    );
}

#[test]
fn tool_call_fixture_matches_the_source() {
    let data: Value =
        serde_json::from_str(include_str!("../fixtures/mcp.json")).expect("mcp fixture");
    for case in data["tool_call"].as_array().expect("tool_call cases") {
        let label = case["label"].as_str().expect("label");
        let mut preset = case["preset"].as_object().expect("preset object").clone();
        if preset.get("target").and_then(Value::as_str) == Some("<fixture-server>") {
            preset.insert("target".to_string(), json!(fixture_command()));
        }
        let arguments = case["arguments"].as_object().cloned();
        let result = call_server_tool(
            &preset,
            case["tool"].as_str().expect("tool"),
            arguments.as_ref(),
            Duration::from_secs(5),
            None,
        );
        let expected = &case["expected"];
        assert_eq!(result.ok, expected["ok"].as_bool().unwrap(), "{label}");
        assert_eq!(result.tool, expected["tool"].as_str().unwrap(), "{label}");
        assert_eq!(
            result.result,
            expected["result"].as_str().unwrap(),
            "{label}"
        );
        assert_eq!(result.error, expected["error"].as_str().unwrap(), "{label}");
        assert_eq!(result.to_value()["duration_ms"], json!(result.duration_ms));
    }
}

#[test]
fn duplicate_server_names_get_unique_tool_names() {
    let working = json!({
        "name": "filesystem",
        "transport": "stdio",
        "target": fixture_command(),
    });
    let bridge = McpBridge::open(
        &[working.clone(), working],
        Duration::from_secs(5),
        Duration::from_secs(5),
    );
    assert_eq!(bridge.statuses_json().len(), 2);
    assert!(
        bridge
            .statuses_json()
            .iter()
            .all(|status| status["ok"] == true)
    );
    let registered = bridge.register(&[]);
    let names: Vec<&str> = registered.iter().map(|tool| tool.name.as_str()).collect();
    assert!(names.contains(&"mcp__filesystem__echo"));
    assert!(names.contains(&"mcp__filesystem__echo_2"));
    assert_eq!(
        names
            .iter()
            .filter(|name| {
                **name == "mcp__filesystem__echo" || **name == "mcp__filesystem__echo_2"
            })
            .count(),
        2
    );
    bridge.close();
}
