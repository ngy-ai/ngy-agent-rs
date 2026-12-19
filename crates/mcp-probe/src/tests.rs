//! Fixture tests for the pure MCP client pieces, replayed from the real Python
//! source (`fixtures/mcp.json`).

use std::collections::VecDeque;
use std::path::Path;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::*;
use crate::bridge::describe_and_parameters;
use crate::jsonrpc::{
    decode_message, describe_error, encode_message, error_message, notification_message,
    request_message,
};
use crate::names::{remote_of, server_of, tool_name};
use crate::session::{self, McpToolInfo};
use crate::sse::parse_events;
use crate::transport::{header_pairs, open_session, resolve_headers, resolve_headers_with};

const FIXTURE: &str = include_str!("../fixtures/mcp.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("mcp fixture")
}

pub(crate) struct NullSession;

impl McpSession for NullSession {
    fn start(&mut self) -> Result<(), McpError> {
        Err(McpError::session("not started"))
    }

    fn request(
        &mut self,
        _method: &str,
        _params: Option<Value>,
        _timeout: Duration,
    ) -> Result<Value, McpError> {
        Err(McpError::session("not started"))
    }

    fn notify(&mut self, _method: &str, _params: Option<Value>) -> Result<(), McpError> {
        Err(McpError::session("not started"))
    }

    fn close(&mut self) {}
}

struct RecordingSession {
    results: VecDeque<Value>,
    requests: Vec<Value>,
    notifications: Vec<Value>,
}

struct FakePolling {
    next_id: u64,
    incoming: VecDeque<Value>,
    delivered: Vec<Value>,
}

impl crate::polling::PollingTransport for FakePolling {
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn deliver(&mut self, message: &Value, _timeout: Option<Duration>) -> Result<(), McpError> {
        self.delivered.push(message.clone());
        Ok(())
    }

    fn next_message(
        &mut self,
        _deadline: std::time::Instant,
        _method: &str,
    ) -> Result<Value, McpError> {
        self.incoming
            .pop_front()
            .ok_or_else(|| McpError::session("inbox empty"))
    }
}

impl RecordingSession {
    fn new(results: &[Value]) -> Self {
        Self {
            results: results.iter().cloned().collect(),
            requests: Vec::new(),
            notifications: Vec::new(),
        }
    }
}

impl McpSession for RecordingSession {
    fn start(&mut self) -> Result<(), McpError> {
        Ok(())
    }

    fn request(
        &mut self,
        method: &str,
        params: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, McpError> {
        self.requests.push(json!({
            "method": method,
            "params": params,
            "timeout": timeout.as_secs_f64(),
        }));
        self.results
            .pop_front()
            .ok_or_else(|| McpError::session("no scripted result"))
    }

    fn notify(&mut self, method: &str, params: Option<Value>) -> Result<(), McpError> {
        self.notifications
            .push(json!({"method": method, "params": params}));
        Ok(())
    }

    fn close(&mut self) {}
}

fn pairs_to_value(pairs: &[(String, String)]) -> Value {
    let mut map = Map::new();
    for (name, value) in pairs {
        map.insert(name.clone(), json!(value));
    }
    Value::Object(map)
}

#[test]
fn transports_and_sessions_match_the_source() {
    let data = fixture();
    for case in data["transports"].as_array().unwrap() {
        assert_eq!(
            normalize_transport(case["input"].as_str().unwrap()),
            case["expected"].as_str().unwrap()
        );
    }
    for case in data["headers"].as_array().unwrap() {
        let raw = &case["raw"];
        let outcome = resolve_headers(Some(raw));
        if let Some(error) = case["expected"].get("error").and_then(Value::as_str) {
            let actual = outcome.expect_err("fixture expects refusal");
            assert_eq!(actual.message, error);
        } else {
            assert_eq!(
                pairs_to_value(&outcome.expect("headers resolve")),
                case["expected"]
            );
        }
    }
    for case in data["open_session"].as_array().unwrap() {
        let preset: Map<String, Value> = case["preset"].as_object().expect("preset object").clone();
        let outcome = open_session(&preset);
        let expected = &case["expected"];
        if let Some(expected_error) = expected.get("error").and_then(Value::as_str) {
            match outcome {
                Ok(_) => panic!("expected refusal for {preset:?}"),
                Err(error) => assert_eq!(error.message, expected_error),
            }
        } else {
            assert!(outcome.is_ok());
        }
    }
    assert!(header_pairs(Some(&json!("oops"))).is_err());
}

#[test]
fn names_match_the_source() {
    let data = fixture();
    for case in data["names"].as_array().unwrap() {
        let taken: std::collections::HashSet<String> = case["taken"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            tool_name(
                case["server"].as_str().unwrap(),
                case["tool"].as_str().unwrap(),
                &taken
            ),
            case["expected"].as_str().unwrap(),
            "{case}"
        );
    }
    for case in data["name_parse"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        assert_eq!(server_of(name), case["server"].as_str().map(str::to_string));
        assert_eq!(remote_of(name), case["remote"].as_str().map(str::to_string));
    }
}

#[test]
fn prompt_section_matches_the_source() {
    let data = fixture();
    for case in data["prompts"].as_array().unwrap() {
        let statuses = case["statuses"].as_array().unwrap();
        assert_eq!(
            append_server_status(case["prompt"].as_str().unwrap(), statuses),
            case["expected"].as_str().unwrap()
        );
    }
}

#[test]
fn sse_framing_matches_the_source() {
    let data = fixture();
    for case in data["sse"].as_array().unwrap() {
        let lines: Vec<String> = case["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect();
        let events = parse_events(lines.iter().map(String::as_str));
        let actual: Vec<Value> = events
            .into_iter()
            .map(|event| json!({"event": event.event, "data": event.data}))
            .collect();
        assert_eq!(Value::Array(actual), case["expected"], "{case}");
    }
}

#[test]
fn jsonrpc_framing_matches_the_source() {
    let data = fixture();
    let rpc = &data["jsonrpc"];
    for case in rpc["messages"].as_array().unwrap() {
        match case["kind"].as_str().unwrap() {
            "request" => assert_eq!(request_message(7, "tools/list", None), case["expected"]),
            "request_params" => assert_eq!(
                request_message(8, "tools/call", Some(json!({"name": "x", "arguments": {}}))),
                case["expected"]
            ),
            "notification" => assert_eq!(
                notification_message("notifications/initialized", None),
                case["expected"]
            ),
            "error" => assert_eq!(
                error_message(&json!("abc"), -32601, "not supported"),
                case["expected"]
            ),
            "encoded" => assert_eq!(
                encode_message(&case["input"]),
                case["expected"].as_str().unwrap()
            ),
            other => panic!("unknown message kind {other}"),
        }
    }
    for case in rpc["describe"].as_array().unwrap() {
        assert_eq!(
            describe_error(&case["input"]),
            case["expected"].as_str().unwrap()
        );
    }
    for case in rpc["decode"].as_array().unwrap() {
        let line = case["line"].as_str().unwrap();
        match &case["expected"] {
            Value::Object(expected) if expected.contains_key("error") => {
                assert_eq!(
                    decode_message(line).expect_err("expected refusal").message,
                    expected["error"].as_str().unwrap()
                );
            }
            expected => assert_eq!(&decode_message(line).expect("valid message"), expected),
        }
    }
}

#[test]
fn session_behaviour_matches_the_source() {
    let data = fixture();
    for case in data["sessions"].as_array().unwrap() {
        let results = case["results"].as_array().expect("results array");
        let mut session = RecordingSession::new(results);
        let actual = match case["label"].as_str().unwrap() {
            "initialize" | "initialize_missing_server_info" => {
                let timeout = case["expected"]["requests"][0]["timeout"]
                    .as_f64()
                    .unwrap_or(60.0);
                let info =
                    session::initialize(&mut session, Duration::from_secs_f64(timeout)).unwrap();
                json!({
                    "info": {
                        "name": info.name,
                        "version": info.version,
                        "protocol_version": info.protocol_version,
                    },
                    "requests": session.requests,
                    "notifications": session.notifications,
                })
            }
            "list_pages" => {
                let tools = session::list_tools(&mut session, Duration::from_secs(5)).unwrap();
                json!({
                    "tools": tools.iter().map(|tool| json!({
                        "name": tool.name,
                        "description": tool.description,
                        "input_schema": tool.input_schema,
                    })).collect::<Vec<_>>(),
                    "requests": session.requests,
                })
            }
            "list_stops_after_twenty_pages" => {
                let tools = session::list_tools(&mut session, Duration::from_secs(5)).unwrap();
                json!({
                    "count": tools.len(),
                    "request_count": session.requests.len(),
                    "last_params": session.requests.last().unwrap()["params"],
                })
            }
            _ => {
                let outcome = session::call_tool(
                    &mut session,
                    "echo",
                    &json!({"text": "hi"}).as_object().unwrap().clone(),
                    Duration::from_secs(120),
                );
                match outcome {
                    Ok(outcome) => json!({
                        "ok": true,
                        "text": outcome.model_text,
                        "images": outcome.images.iter().map(|image| {
                            let bytes = std::fs::read(&image.path).unwrap_or_default();
                            json!({
                                "name": Path::new(&image.path).file_name().unwrap().to_string_lossy(),
                                "mime_type": image.mime_type,
                                "hex": bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
                            })
                        }).collect::<Vec<_>>(),
                        "requests": session.requests,
                    }),
                    Err(error) => json!({
                        "ok": false,
                        "error": error.message,
                        "error_type": "McpToolError",
                        "requests": session.requests,
                    }),
                }
            }
        };
        assert_eq!(actual, case["expected"], "{}", case["label"]);
    }
}

#[test]
fn tool_description_and_parameters_match_the_source() {
    let data = fixture();
    for case in data["tool_metadata"].as_array().unwrap() {
        let tool = McpToolInfo {
            name: case["tool"]["name"].as_str().unwrap().to_string(),
            description: case["tool"]["description"].as_str().unwrap().to_string(),
            input_schema: case["tool"]["input_schema"].clone(),
        };
        let (description, parameters) = describe_and_parameters(
            case["label"].as_str().unwrap(),
            case["server_name"].as_str().unwrap(),
            &tool,
        );
        assert_eq!(
            description,
            case["expected"]["description"].as_str().unwrap()
        );
        assert_eq!(parameters, case["expected"]["parameters"]);
    }
}

#[test]
fn probe_refuses_empty_and_unknown_transports() {
    let empty = probe("stdio", "   ");
    assert!(!empty.ok);
    assert!(empty.error.unwrap().contains("empty"));
    let unknown = probe("websocket", "anything");
    assert!(!unknown.ok);
    assert!(unknown.error.unwrap().contains("use stdio, sse or http"));
}

#[test]
fn vault_headers_resolve_through_the_injected_lookup() {
    let lookup: crate::transport::VaultLookup = std::sync::Arc::new(|key: &str| match key {
        "token" => Ok("Bearer abc".to_string()),
        "missing" => {
            Err("The vault has no key named 'missing'. Keys that do exist: token.".to_string())
        }
        other => Err(format!("unexpected key {other}")),
    });
    let raw = json!([
        {"name": "X-Tenant", "value": "acme"},
        {"name": "Authorization", "value": "vault:token"},
    ]);
    assert_eq!(
        resolve_headers_with(Some(&raw), Some(&lookup)).expect("vault header"),
        vec![
            ("X-Tenant".to_string(), "acme".to_string()),
            ("Authorization".to_string(), "Bearer abc".to_string()),
        ]
    );
    let missing = json!({"Authorization": "vault:missing"});
    let error = resolve_headers_with(Some(&missing), Some(&lookup)).expect_err("missing vault key");
    assert_eq!(
        error.message,
        "Header 'Authorization' could not be filled from the vault: \
         The vault has no key named 'missing'. Keys that do exist: token."
    );
    let no_lookup = resolve_headers(Some(&json!({"X": "vault:token"}))).expect_err("no vault");
    assert!(
        no_lookup
            .message
            .contains("The vault is not available in this runtime.")
    );
}

#[test]
fn polling_refuses_server_initiated_requests_and_keeps_waiting() {
    let mut transport = FakePolling {
        next_id: 0,
        incoming: VecDeque::from(vec![
            json!({"jsonrpc": "2.0", "id": "srv-1", "method": "sampling/createMessage"}),
            json!({"jsonrpc": "2.0", "id": 1, "result": {"tools": []}}),
        ]),
        delivered: Vec::new(),
    };
    let result = crate::polling::request(
        &mut transport,
        "tools/list",
        Some(json!({})),
        Duration::from_secs(1),
    )
    .expect("answer after unsolicited request");
    assert_eq!(result, json!({"tools": []}));
    assert_eq!(transport.delivered.len(), 2);
    assert_eq!(transport.delivered[1]["id"], "srv-1");
    assert_eq!(transport.delivered[1]["error"]["code"], -32601);
    assert_eq!(
        transport.delivered[1]["error"]["message"],
        "'sampling/createMessage' is not supported by this client."
    );
}
