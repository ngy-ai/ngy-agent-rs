//! End-to-end MCP wiring: the runner opens agent-selected servers, registers
//! their tools before the first model request, reports their status in the prompt
//! and event, and dispatches a remote call. A second test pins screenshot
//! attachment after a tool returns an image.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::loop_run::{RunSpec, run_react_loop};
use agent_rs::prompts::PromptBroker;
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, RequestOptions, message_from_payload,
};
use agent_rs::runner::run_prepared_task_with_broker;
use agent_rs::scheduling::fire_schedule;
use agent_rs::streaming::StreamDelta;
use agent_rs::tools::{PermissionMode, ToolError, ToolExecutor, ToolOutcome};
use agent_rs::vision::ToolImage;
use dao_rs::{Store, TRIGGER_MANUAL};
use serde_json::{Map, Value, json};

const RUN_FIXTURE: &str = include_str!("../../../dao-rs/fixtures/schedule_run.json");

struct ScriptedProvider {
    config: ProviderConfig,
    script: Mutex<VecDeque<CompletionTurn>>,
    requests: Arc<Mutex<Vec<Value>>>,
}

impl ChatProvider for ScriptedProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn supports_streaming(&self) -> bool {
        false
    }

    fn build_request_payload(
        &self,
        messages: &[Value],
        tools: Option<&[Value]>,
        _options: &RequestOptions,
    ) -> Value {
        self.requests.lock().unwrap().push(json!({
            "messages": messages,
            "tools": tools.unwrap_or(&[]),
        }));
        json!({"messages": messages})
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        self.script.lock().unwrap().pop_front().ok_or_else(|| {
            LlmFailure::describe(
                &self.config,
                agent_rs::provider::FailureKind::Unknown,
                None,
                "script exhausted",
                "ScriptError",
            )
        })
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        panic!("this provider does not stream")
    }
}

fn turn(message: Value, finish: &str) -> CompletionTurn {
    CompletionTurn {
        message: message_from_payload(&message),
        finish_reason: Some(finish.to_string()),
        raw_response: json!({}),
    }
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
            let text = message
                .pointer("/params/arguments/text")
                .and_then(Value::as_str)
                .unwrap_or("");
            match name {
                "echo" => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {"content": [{"type": "text", "text": format!("http: {text}")}]},
                }),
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

#[test]
fn runner_opens_mcp_tools_and_reports_their_status() {
    let url = start_mcp_server();
    let fixture: Value = serde_json::from_str(RUN_FIXTURE).expect("schedule fixture");
    let ready = fixture["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == "ready")
        .expect("ready case");
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("monitor_tasks.db");
    let connection = rusqlite::Connection::open(&path).expect("open fixture database");
    connection
        .execute_batch(ready["dump_sql"].as_str().expect("dump_sql"))
        .expect("dump replays");
    let servers = json!([
        {"name": "filesystem", "transport": "http", "target": url},
        {"name": "broken", "transport": "websocket", "target": "ws://example.com"},
    ])
    .to_string();
    connection
        .execute(
            "UPDATE agents SET mcp_servers = ?1 WHERE agent_id = 'build'",
            [servers],
        )
        .expect("seed MCP servers");
    drop(connection);

    let store = Store::open(&path).expect("open store");
    store.ensure_policy_tables().expect("policy tables");
    let schedule_id = ready["schedule_id"].as_str().expect("schedule_id");
    let schedule = store
        .get_schedule(schedule_id)
        .expect("read schedule")
        .expect("schedule exists");
    let fired = fire_schedule(&store, &schedule, TRIGGER_MANUAL).expect("fire");
    let mut prepared = fired.prepared.expect("prepared task");
    prepared.permission_mode = PermissionMode::AutoApprove;
    let task_id = prepared.task_id.clone();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let provider = Arc::new(ScriptedProvider {
        config: prepared.provider_config.clone(),
        script: Mutex::new(VecDeque::from(vec![
            turn(
                json!({
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {
                            "name": "mcp__filesystem__echo",
                            "arguments": "{\"text\":\"hi\"}",
                        },
                    }],
                }),
                "tool_calls",
            ),
            turn(
                json!({"role": "assistant", "content": "mcp answer"}),
                "stop",
            ),
        ])),
        requests: requests.clone(),
    });
    let report = run_prepared_task_with_broker(
        Arc::new(Mutex::new(Store::open(&path).expect("runner store"))),
        prepared,
        Some(provider),
        Some(Arc::new(PromptBroker::new())),
    );
    assert_eq!(report.status, "success", "{report:?}");
    assert_eq!(report.result.as_deref(), Some("mcp answer"));

    let captured = requests.lock().unwrap();
    assert_eq!(captured.len(), 2);
    let system = captured[0]["messages"][0]["content"]
        .as_str()
        .expect("system prompt");
    assert!(system.contains("## MCP servers"));
    assert!(system.contains("- filesystem: connected, 3 tools available."));
    assert!(system.contains(
        "- broken: not connected, its tools are unavailable \
         (The 'websocket' transport is not supported; use stdio, sse or http.)"
    ));
    let names: Vec<&str> = captured[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|schema| schema["function"]["name"].as_str())
        .collect();
    assert!(names.contains(&"mcp__filesystem__echo"), "{names:?}");
    assert!(
        captured[1]["messages"].to_string().contains("http: hi"),
        "{}",
        captured[1]
    );

    let events = store.task_events_with_data(&task_id).expect("task events");
    let starting = events
        .iter()
        .find(|event| event.title == "Starting ReAct loop")
        .expect("Starting ReAct loop event");
    let data: Value = serde_json::from_str(&starting.data).expect("event data");
    assert_eq!(data["mcp_status"][0]["name"], "filesystem");
    assert_eq!(data["mcp_status"][0]["ok"], true);
    assert_eq!(data["mcp_status"][0]["tool_count"], 3);
    assert_eq!(data["mcp_status"][1]["ok"], false);
    let tool_result = events
        .iter()
        .find(|event| event.category == "tool_result")
        .expect("tool_result event");
    let result_data: Value = serde_json::from_str(&tool_result.data).expect("tool result data");
    assert_eq!(result_data["result"], "http: hi");
    assert_eq!(result_data["is_error"], false);
}

struct ImageTools {
    image: ToolImage,
}

impl ToolExecutor for ImageTools {
    fn schemas(&self) -> Vec<Value> {
        Vec::new()
    }

    fn execute_tool(
        &self,
        _name: &str,
        _arguments: &Map<String, Value>,
        _emitter: &EventEmitter,
    ) -> Result<ToolOutcome, ToolError> {
        Ok(ToolOutcome {
            model_text: "here is the window".to_string(),
            event_category: None,
            event_title: String::new(),
            details: Value::Null,
            images: vec![self.image.clone()],
        })
    }
}

fn provider_config(supports_image_input: bool) -> ProviderConfig {
    ProviderConfig {
        provider_protocol: "openai".to_string(),
        model: "fake-model".to_string(),
        api_key: String::new(),
        base_url: None,
        max_input_tokens: 0,
        supports_image_input,
    }
}

#[test]
fn screenshots_from_tool_outcomes_are_attached_to_the_next_request() {
    let directory = tempfile::tempdir().expect("temp dir");
    let image_path = directory.path().join("shot.png");
    std::fs::write(&image_path, b"\x89PNG\r\n\x1a\n").expect("write image");
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(
        Some("task-shot".to_string()),
        Some(sink.clone() as Arc<dyn EventSink>),
    );
    let requests = Arc::new(Mutex::new(Vec::new()));
    let provider = ScriptedProvider {
        config: provider_config(true),
        script: Mutex::new(VecDeque::from(vec![
            turn(
                json!({
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {"name": "shot", "arguments": "{}"},
                    }],
                }),
                "tool_calls",
            ),
            turn(json!({"role": "assistant", "content": "seen"}), "stop"),
        ])),
        requests: requests.clone(),
    };
    let spec = RunSpec {
        user_query: "take a look".to_string(),
        user_images: Vec::new(),
        history_messages: None,
        initial_messages: None,
        append_user_query: true,
        first_step: 1,
        max_steps: 4,
        stream: true,
        enable_tools: true,
        thinking_mode: false,
        max_output_tokens: None,
        agent_id: "build".to_string(),
        base_dir: None,
        agent: None,
        agents_md_settings: None,
        session_todos: Vec::new(),
        recalled_memories: Vec::new(),
        memory_max_chars: 4000,
        mcp_status: Vec::new(),
        background: None,
        team: None,
        todo_reminder: false,
        should_stop: None,
        provider: Arc::new(provider),
        tools: Arc::new(ImageTools {
            image: ToolImage::new(image_path.to_string_lossy(), "image/png"),
        }),
        emitter,
        warning: None,
    };
    assert_eq!(run_react_loop(spec).expect("loop"), "seen");
    let captured = requests.lock().unwrap();
    let messages = captured[1]["messages"].as_array().expect("second messages");
    let image_message = messages.last().expect("image message");
    assert_eq!(image_message["role"], "user");
    let parts = image_message["content"].as_array().expect("parts");
    assert_eq!(
        parts[0]["text"],
        "Screenshots captured by the tool calls above."
    );
    assert_eq!(
        parts[1]["text"],
        format!("shot: {}", image_path.to_string_lossy())
    );
    assert!(
        parts[2]["image_url"]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    let events: Vec<Value> = sink
        .snapshot()
        .into_iter()
        .filter(|event| event.title == "Attached screenshots")
        .map(|event| serde_json::from_str(&event.data).unwrap())
        .collect();
    assert_eq!(
        events,
        vec![json!({
            "step": 1,
            "count": 1,
            "files": [image_path.to_string_lossy()],
        })]
    );
}
