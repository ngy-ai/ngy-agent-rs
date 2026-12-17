//! MCP tool bridge tests: provider-shaped schemas, the permission payload and
//! gate, remote dispatch (including failures and images), and the prompt section.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;

use agent_rs::agents_md::AgentsMdSettings;
use agent_rs::events::EventEmitter;
use agent_rs::prompt::{PromptInputs, compose_prompt};
use agent_rs::prompts::{SCOPES, permission_request_details};
use agent_rs::tools::{PermissionMode, ToolEnv, ToolRegistry};
use mcp_probe::{McpBridge, server_of};
use serde_json::{Map, Value, json};

const FIXTURE: &str = include_str!("../../mcp-probe/fixtures/mcp.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("mcp fixture")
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
                "serverInfo": {"name": "filesystem", "version": "1.0.0"},
            },
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "echo",
                        "description": "Echo the text back",
                        "inputSchema": {
                            "type": "object",
                            "properties": {"text": {"type": "string"}},
                        },
                    },
                    {
                        "name": "fail",
                        "description": "Always fails",
                        "inputSchema": {"type": "object", "properties": {}},
                    },
                    {
                        "name": "shot",
                        "description": "Returns a tiny PNG",
                        "inputSchema": {"type": "object", "properties": {}},
                    },
                ],
            },
        }),
        "tools/call" => {
            let name = message
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            match name {
                "echo" => {
                    let text = message
                        .pointer("/params/arguments/text")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {"content": [{"type": "text", "text": format!("http: {text}")}]},
                    })
                }
                "fail" => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{"type": "text", "text": "it broke"}],
                        "isError": true,
                    },
                }),
                "shot" => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [
                            {"type": "text", "text": "here is the window"},
                            {
                                "type": "image",
                                "data": "iVBORw0KGgo=",
                                "mimeType": "image/png",
                            },
                        ],
                    },
                }),
                _ => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {"code": -32602, "message": "Unknown tool"},
                }),
            }
        }
        _ => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
    }
}

fn start_mcp_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let address = listener.local_addr().expect("server address");
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || serve(stream));
        }
    });
    format!("http://{address}/mcp")
}

fn serve(stream: TcpStream) {
    let mut writer = stream.try_clone().expect("clone stream");
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() {
            return;
        }
        let trimmed = header.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0u8; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let message: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let reply = serde_json::to_vec(&answer(&message)).unwrap_or_default();
    let status = if message.get("id").is_none() {
        "202 Accepted"
    } else {
        "200 OK"
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.len()
    );
    let _ = writer.write_all(head.as_bytes());
    let _ = writer.write_all(&reply);
    let _ = writer.flush();
}

fn bridge(url: &str) -> Arc<McpBridge> {
    Arc::new(McpBridge::open(
        &[json!({
            "name": "filesystem",
            "transport": "http",
            "target": url,
        })],
        std::time::Duration::from_secs(5),
        std::time::Duration::from_secs(5),
    ))
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().expect("object").clone()
}

#[test]
fn dynamic_mcp_schemas_match_python_for_every_protocol() {
    let data = fixture();
    let url = start_mcp_server();
    let bridge = bridge(&url);
    for protocol in [
        "openai",
        "anthropic",
        "anthropic_compatible",
        "gemini",
        "bedrock",
        "mcp",
    ] {
        let env = Arc::new(ToolEnv::new(None, PermissionMode::DenyAll));
        let mut registry = ToolRegistry::with_schema_protocol(env, Vec::new(), protocol);
        registry.register_mcp(bridge.clone());
        assert_eq!(registry.mcp_statuses()[0]["tool_count"], 3);
        let schemas = registry.schemas();
        assert_eq!(schemas.len(), 3);
        assert_eq!(
            schemas[0], data["schemas"][protocol][0],
            "schema for {protocol}"
        );
    }
    bridge.close();
}

#[test]
fn mcp_permission_request_details_match_python() {
    let data = fixture();
    for case in data["permissions"].as_array().unwrap() {
        let tool = case["tool"].as_str().unwrap();
        let arguments = args(case["arguments"].clone());
        let target = server_of(tool).unwrap_or_default();
        let (summary, details) = permission_request_details(tool, "mcp", &target, &arguments);
        let expected = &case["expected"];
        assert_eq!(json!(summary), expected["summary"], "{tool}");
        assert_eq!(details, expected["details"], "{tool}");
        assert_eq!(
            expected["scopes"],
            json!(
                SCOPES
                    .iter()
                    .map(|scope| scope.to_string())
                    .collect::<Vec<_>>()
            )
        );
    }
}

#[test]
fn mcp_tools_are_gated_and_dispatched() {
    let url = start_mcp_server();
    let bridge = bridge(&url);

    let ask_env = Arc::new(ToolEnv::new(None, PermissionMode::Ask));
    let mut ask = ToolRegistry::new(ask_env, Vec::new());
    ask.register_mcp(bridge.clone());
    let denied = ask
        .execute_tool(
            "mcp__filesystem__echo",
            &args(json!({"text": "hi"})),
            &EventEmitter::disabled(),
        )
        .expect("denial is a normal result");
    assert!(denied.model_text.contains("Permission denied"));
    assert_eq!(denied.details["kind"], "mcp");
    assert_eq!(denied.details["target"], "filesystem");
    assert_eq!(denied.details["reason"], "timeout");

    let allowed_env = ToolEnv::new(None, PermissionMode::Ask);
    allowed_env.add_session_rule("mcp__filesystem__echo", "filesystem");
    let allowed_env = Arc::new(allowed_env);
    let mut allowed = ToolRegistry::new(allowed_env, Vec::new());
    allowed.register_mcp(bridge.clone());
    let outcome = allowed
        .execute_tool(
            "mcp__filesystem__echo",
            &args(json!({"text": "hi"})),
            &EventEmitter::disabled(),
        )
        .expect("allowed echo");
    assert_eq!(outcome.model_text, "http: hi");

    let auto = Arc::new(ToolEnv::new(None, PermissionMode::AutoApprove));
    let mut registry = ToolRegistry::new(auto, Vec::new());
    registry.register_mcp(bridge.clone());
    let error = registry
        .execute_tool(
            "mcp__filesystem__fail",
            &Map::new(),
            &EventEmitter::disabled(),
        )
        .expect_err("remote failure is a tool error");
    assert_eq!(error.message, "it broke");

    let shot = registry
        .execute_tool(
            "mcp__filesystem__shot",
            &Map::new(),
            &EventEmitter::disabled(),
        )
        .expect("image outcome");
    assert!(shot.model_text.contains("[image image/png]"));
    assert_eq!(shot.images.len(), 1);
    assert_eq!(shot.images[0].mime_type, "image/png");
    assert!(std::path::Path::new(&shot.images[0].path).is_file());

    let deny = Arc::new(ToolEnv::new(None, PermissionMode::DenyAll));
    let mut denied_registry = ToolRegistry::new(deny, Vec::new());
    denied_registry.register_mcp(bridge.clone());
    let outcome = denied_registry
        .execute_tool(
            "mcp__filesystem__echo",
            &args(json!({"text": "hi"})),
            &EventEmitter::disabled(),
        )
        .expect("deny_all result");
    assert_eq!(outcome.details["reason"], "deny_all");
    assert_eq!(outcome.details["kind"], "mcp");
    bridge.close();
}

#[test]
fn mcp_status_is_appended_between_base_dir_and_agents_md() {
    let directory = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        directory.path().join("AGENTS.md"),
        "Follow the project rules.",
    )
    .expect("write AGENTS.md");
    let base = directory.path().to_string_lossy().to_string();
    let statuses = vec![
        json!({"name": "filesystem", "ok": true, "tool_count": 1, "error": ""}),
        json!({"name": "broken", "ok": false, "tool_count": 0, "error": "first\nsecond"}),
    ];
    let inputs = PromptInputs {
        initial_messages: None,
        history_messages: None,
        append_user_query: true,
        user_query: "hi",
        user_images: &[],
        supports_image_input: false,
        agent: None,
        agent_id: "build",
        enable_tools: true,
        base_dir: Some(&base),
        mcp_status: &statuses,
        agents_md_settings: Some(AgentsMdSettings {
            enabled: true,
            max_bytes: 32768,
        }),
        session_todos: &[],
        recalled_memories: &[],
        memory_max_chars: 4000,
        warning: None,
    };
    let composed = compose_prompt(&inputs, &EventEmitter::disabled());
    let prompt = composed.messages[0]["content"]
        .as_str()
        .expect("system prompt");
    assert!(prompt.contains("## MCP servers"));
    assert!(prompt.contains("- filesystem: connected, 1 tool available."));
    assert!(prompt.contains("- broken: not connected, its tools are unavailable (first second)"));
    let base_at = prompt.find("## Working directory").expect("base dir block");
    let mcp_at = prompt.find("## MCP servers").expect("mcp block");
    let agents_at = prompt
        .find("## Project instructions (AGENTS.md)")
        .expect("agents block");
    assert!(base_at < mcp_at && mcp_at < agents_at);
}
