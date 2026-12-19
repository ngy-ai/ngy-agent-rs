//! End-to-end `vault:<key>` MCP header resolution: the runner binds the vault
//! store to `mcp-probe`, which resolves the header before connecting. A missing
//! key becomes a failed server status without contacting the server.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use agent_rs::prompts::PromptBroker;
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, RequestOptions, message_from_payload,
};
use agent_rs::runner::run_prepared_task_with_broker;
use agent_rs::scheduling::fire_schedule;
use agent_rs::streaming::StreamDelta;
use agent_rs::tools::PermissionMode;
use dao_rs::{Store, TRIGGER_MANUAL};
use serde_json::{Value, json};

const RUN_FIXTURE: &str = include_str!("../../../dao-rs/fixtures/schedule_run.json");
const EXPECTED_AUTH: &str = "Bearer vault-secret";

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
                "serverInfo": {"name": "vault-server", "version": "1.0.0"},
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
        _ => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
    }
}

fn serve(stream: TcpStream, seen: Arc<Mutex<Vec<Option<String>>>>) {
    let mut writer = stream.try_clone().expect("clone stream");
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut length = 0usize;
    let mut authorization = None;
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
            let name = name.trim();
            let value = value.trim();
            if name.eq_ignore_ascii_case("authorization") {
                authorization = Some(value.to_string());
            }
            if name.eq_ignore_ascii_case("content-length") {
                length = value.parse().unwrap_or(0);
            }
        }
    }
    seen.lock().unwrap().push(authorization.clone());
    let mut body = vec![0u8; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    if authorization.as_deref() != Some(EXPECTED_AUTH) {
        let text = b"unauthorized";
        let head = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            text.len()
        );
        let _ = writer.write_all(head.as_bytes());
        let _ = writer.write_all(text);
        let _ = writer.flush();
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

fn start_server() -> (String, Arc<Mutex<Vec<Option<String>>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let address = listener.local_addr().expect("server address");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let thread_seen = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let seen = Arc::clone(&thread_seen);
            thread::spawn(move || serve(stream, seen));
        }
    });
    (format!("http://{address}/mcp"), seen)
}

struct EnvGuard {
    previous: Option<String>,
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        // SAFETY: this test binary contains exactly one test.
        unsafe {
            match &self.previous {
                Some(value) => std::env::set_var("VAULT_SECRETS_PATH", value),
                None => std::env::remove_var("VAULT_SECRETS_PATH"),
            }
        }
    }
}

#[test]
fn runner_resolves_mcp_vault_headers_from_the_store_path() {
    let (url, seen) = start_server();
    let fixture: Value = serde_json::from_str(RUN_FIXTURE).expect("schedule fixture");
    let ready = fixture["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == "ready")
        .expect("ready case");
    let directory = tempfile::tempdir().expect("temp dir");
    let vault = directory.path().join("vault.json");
    std::fs::write(&vault, r#"{"secrets":{"mcp-token":"Bearer vault-secret"}}"#)
        .expect("write vault");
    let _env_guard = {
        let previous = std::env::var("VAULT_SECRETS_PATH").ok();
        // SAFETY: this test binary contains exactly one test.
        unsafe {
            std::env::set_var("VAULT_SECRETS_PATH", &vault);
        }
        EnvGuard { previous }
    };

    let path = directory.path().join("monitor_tasks.db");
    let connection = rusqlite::Connection::open(&path).expect("open fixture database");
    connection
        .execute_batch(ready["dump_sql"].as_str().expect("dump_sql"))
        .expect("dump replays");
    let servers = json!([
        {
            "name": "filesystem",
            "transport": "http",
            "target": url,
            "headers": [{"name": "Authorization", "value": "vault:mcp-token"}],
        },
        {
            "name": "missing",
            "transport": "http",
            "target": url,
            "headers": {"Authorization": "vault:nope"},
        },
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
        script: Mutex::new(VecDeque::from(vec![CompletionTurn {
            message: message_from_payload(&json!({
                "role": "assistant",
                "content": "vault answer",
            })),
            finish_reason: Some("stop".to_string()),
            raw_response: json!({}),
        }])),
        requests: requests.clone(),
    });
    let report = run_prepared_task_with_broker(
        Arc::new(Mutex::new(Store::open(&path).expect("runner store"))),
        prepared,
        Some(provider),
        Some(Arc::new(PromptBroker::new())),
    );
    assert_eq!(report.status, "success", "{report:?}");
    assert_eq!(report.result.as_deref(), Some("vault answer"));

    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty(), "the connected server saw no requests");
    assert!(
        seen.iter()
            .all(|value| value.as_deref() == Some(EXPECTED_AUTH)),
        "{seen:?}"
    );

    let captured = requests.lock().unwrap();
    let system = captured[0]["messages"][0]["content"]
        .as_str()
        .expect("system prompt");
    assert!(system.contains("## MCP servers"));
    assert!(
        system.contains("- filesystem: connected, 1 tool available."),
        "{system}"
    );
    assert!(
        system.contains(
            "- missing: not connected, its tools are unavailable \
             (Header 'Authorization' could not be filled from the vault: \
             The vault has no key named 'nope'. Keys that do exist: mcp-token.)"
        ),
        "{system}"
    );

    let events = store.task_events_with_data(&task_id).expect("task events");
    let starting = events
        .iter()
        .find(|event| event.title == "Starting ReAct loop")
        .expect("Starting ReAct loop event");
    let data: Value = serde_json::from_str(&starting.data).expect("event data");
    assert_eq!(data["mcp_status"][0]["name"], "filesystem");
    assert_eq!(data["mcp_status"][0]["ok"], true);
    assert_eq!(data["mcp_status"][0]["tool_count"], 1);
    assert_eq!(data["mcp_status"][1]["name"], "missing");
    assert_eq!(data["mcp_status"][1]["ok"], false);
    assert_eq!(
        data["mcp_status"][1]["error"],
        "Header 'Authorization' could not be filled from the vault: \
         The vault has no key named 'nope'. Keys that do exist: mcp-token."
    );
}
