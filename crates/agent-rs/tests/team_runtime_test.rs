//! The team runtime replayed from the real Python engine: mailboxes, the
//! WORK/IDLE teammate cycle, shared board claims, the typed shutdown handshake
//! and lead event delivery, driven by `fixtures/team.json` scenarios.

use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::jsonutil::dumps_ascii;
use agent_rs::provider::{ChatProvider, CompletionTurn, FailureKind, LlmFailure, ProviderConfig};
use agent_rs::team::{TeamHub, inject_team_events};
use agent_rs::tools::task_board::task_value;
use agent_rs::tools::task_tools;
use agent_rs::tools::team_protocol::{
    LEAD, TYPE_IDLE, TYPE_RESULT, TYPE_SHUTDOWN_REQUEST, make_message,
};
use agent_rs::tools::{IMPLEMENTED_TOOLS, PermissionMode, ToolEnv, ToolRegistry};
use regex::Regex;
use serde_json::{Map, Value, json};
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/team.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("team.json")
}

fn normalize_string(text: &str, root: &Path, canonical: &Path) -> String {
    let mut normalized = text.to_string();
    for path in [root, canonical] {
        let raw = path.to_string_lossy().to_string();
        let forward = raw.replace('\\', "/");
        normalized = normalized.replace(&raw, "<root>");
        normalized = normalized.replace(&forward, "<root>");
    }
    let req = Regex::new(r"req_\d{6}").unwrap();
    let task = Regex::new(r"task_[0-9a-f]{8}").unwrap();
    let normalized = req.replace_all(&normalized, "<req>").into_owned();
    task.replace_all(&normalized, "<task>").into_owned()
}

fn normalize_value(value: &Value, root: &Path, canonical: &Path) -> Value {
    match value {
        Value::String(text) => Value::String(normalize_string(text, root, canonical)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| normalize_value(item, root, canonical))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| {
                    if matches!(key.as_str(), "created_at" | "updated_at") && !item.is_null() {
                        (key.clone(), json!("<ts>"))
                    } else {
                        (key.clone(), normalize_value(item, root, canonical))
                    }
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

struct ScriptedProvider {
    config: ProviderConfig,
    turns: Mutex<VecDeque<Value>>,
    requests: Mutex<Vec<Value>>,
    calls: AtomicUsize,
    gate: Option<Arc<(Mutex<bool>, Condvar)>>,
    blocked: AtomicBool,
}

impl ScriptedProvider {
    fn new(turns: Vec<Value>, gate: Option<Arc<(Mutex<bool>, Condvar)>>) -> Self {
        Self {
            config: ProviderConfig {
                provider_protocol: "openai".to_string(),
                model: "fake-model".to_string(),
                api_key: String::new(),
                base_url: None,
                max_input_tokens: 0,
                supports_image_input: false,
            },
            turns: Mutex::new(turns.into()),
            requests: Mutex::new(Vec::new()),
            calls: AtomicUsize::new(0),
            gate,
            blocked: AtomicBool::new(false),
        }
    }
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
        options: &agent_rs::provider::RequestOptions,
    ) -> Value {
        let tool_names: Vec<Value> = tools
            .unwrap_or(&[])
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .map(|name| json!(name))
            .collect();
        self.requests.lock().unwrap().push(json!({
            "messages": messages,
            "tool_names": tool_names,
            "kwargs": {"tool_choice": options.tool_choice},
        }));
        json!({"messages": messages, "tools": tools.unwrap_or(&[])})
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        if let Some(gate) = &self.gate
            && !self.blocked.swap(true, Ordering::SeqCst)
        {
            let (lock, ready) = &**gate;
            let mut released = lock.lock().unwrap();
            while !*released {
                released = ready.wait(released).unwrap();
            }
        }
        self.calls.fetch_add(1, Ordering::SeqCst);
        let turn = self
            .turns
            .lock()
            .unwrap()
            .pop_front()
            .expect("the teammate asked for more turns than scripted");
        if let Some(message) = turn.get("raise").and_then(Value::as_str) {
            return Err(LlmFailure::describe(
                &self.config,
                FailureKind::Unknown,
                None,
                message,
                "RuntimeError",
            ));
        }
        let content = turn.get("content").and_then(Value::as_str).unwrap_or("");
        let mut message = Map::new();
        message.insert("role".to_string(), json!("assistant"));
        message.insert("content".to_string(), json!(content));
        let calls: Vec<Value> = turn
            .get("calls")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|call| {
                        json!({
                            "id": call[2].as_str().unwrap(),
                            "type": "function",
                            "function": {
                                "name": call[0].as_str().unwrap(),
                                "arguments": dumps_ascii(&call[1]),
                            },
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let has_calls = !calls.is_empty();
        if has_calls {
            message.insert("tool_calls".to_string(), Value::Array(calls));
        }
        Ok(CompletionTurn {
            message: Value::Object(message),
            finish_reason: Some(if has_calls { "tool_calls" } else { "stop" }.to_string()),
            raw_response: json!({}),
        })
    }

    fn stream_chat_completion(
        &self,
        _payload: &Value,
    ) -> Result<Vec<agent_rs::streaming::StreamDelta>, LlmFailure> {
        panic!("the scripted provider is not streaming")
    }
}

struct Harness {
    root: TempDir,
    canonical: std::path::PathBuf,
    env: Arc<ToolEnv>,
    sink: Arc<VecSink>,
    emitter: EventEmitter,
    provider: Arc<ScriptedProvider>,
    hub: TeamHub,
    _registry: ToolRegistry,
}

/// Raw views captured before stopping the team. The idle loop resumes an
/// in-progress task after `idle_poll`, so assertions must run on this snapshot
/// after `close()` instead of on live state.
struct RawSnapshot {
    messages: Vec<Value>,
    roster: Vec<Value>,
    requests: Vec<Value>,
}

impl Harness {
    fn new(turns: Vec<Value>, gate: Option<Arc<(Mutex<bool>, Condvar)>>) -> Self {
        Self::with_idle_poll(turns, gate, 2.0)
    }

    fn with_idle_poll(
        turns: Vec<Value>,
        gate: Option<Arc<(Mutex<bool>, Condvar)>>,
        idle_poll: f64,
    ) -> Self {
        let root = TempDir::new().unwrap();
        fs::write(root.path().join("notes.txt"), b"hello teammate\n").unwrap();
        let canonical = fs::canonicalize(root.path()).unwrap_or_else(|_| root.path().to_path_buf());
        let mut env = ToolEnv::new(
            Some(&root.path().to_string_lossy()),
            PermissionMode::AutoApprove,
        );
        env.session_id = "session-1".to_string();
        env.task_id = "task-1".to_string();
        let env = Arc::new(env);
        let sink = Arc::new(VecSink::new());
        let emitter = EventEmitter::new(
            Some("task-1".to_string()),
            Some(sink.clone() as Arc<dyn EventSink>),
        );
        let provider = Arc::new(ScriptedProvider::new(turns, gate));
        let mut registry = ToolRegistry::with_schema_protocol(
            env.clone(),
            IMPLEMENTED_TOOLS
                .iter()
                .map(|name| name.to_string())
                .collect(),
            "openai",
        );
        registry.attach_team_with_limits(
            provider.clone(),
            emitter.clone(),
            None,
            true,
            20,
            idle_poll,
        );
        let hub = registry.team_hub().expect("team hub");
        Self {
            root,
            canonical,
            env,
            sink,
            emitter,
            provider,
            hub,
            _registry: registry,
        }
    }

    fn normalize(&self, value: &Value) -> Value {
        normalize_value(value, self.root.path(), &self.canonical)
    }

    fn normalize_messages(&self, messages: &[Value]) -> Vec<Value> {
        messages
            .iter()
            .map(|message| self.normalize(message))
            .collect()
    }

    fn normalize_roster(&self, roster: &[Value]) -> Vec<Value> {
        roster.iter().map(|item| self.normalize(item)).collect()
    }

    fn normalize_requests(&self, requests: &[Value]) -> Vec<Value> {
        requests
            .iter()
            .enumerate()
            .map(|(index, request)| {
                json!({
                    "step": index + 1,
                    "messages": self.normalize(&request["messages"]),
                    "tool_names": request["tool_names"],
                    "kwargs": request["kwargs"],
                })
            })
            .collect()
    }

    fn drain(&self) -> Vec<Value> {
        self.normalize_messages(&self.hub.drain(0.0))
    }

    fn roster(&self) -> Vec<Value> {
        self.normalize_roster(&self.hub.roster())
    }

    fn requests(&self) -> Vec<Value> {
        let requests = self.provider.requests.lock().unwrap();
        self.normalize_requests(&requests)
    }

    fn snapshot(&self) -> RawSnapshot {
        RawSnapshot {
            messages: self.hub.drain(0.0),
            roster: self.hub.roster(),
            requests: self.provider.requests.lock().unwrap().clone(),
        }
    }

    fn events(&self, include_injected: bool) -> Vec<Value> {
        self.sink
            .snapshot()
            .into_iter()
            .filter(|event| {
                event.category == "team"
                    || (include_injected
                        && event.category == "debug"
                        && event.title == "Team events delivered")
            })
            .map(|event| {
                let data: Value = serde_json::from_str(&event.data).unwrap_or(Value::Null);
                json!({
                    "task_id": event.task_id,
                    "category": event.category,
                    "title": event.title,
                    "collapsed": event.collapsed,
                    "data": self.normalize(&data),
                })
            })
            .collect()
    }

    fn create_task(&self, subject: &str, description: &str) -> String {
        let mut arguments = Map::new();
        arguments.insert("subject".to_string(), json!(subject));
        arguments.insert("description".to_string(), json!(description));
        let outcome = task_tools::create(&self.env, &arguments);
        outcome.details["task"]["task_id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn raw_task_value(&self, task_id: &str) -> Value {
        let tasks = self.env.board_tasks.lock().unwrap();
        let task = tasks
            .iter()
            .find(|task| task.task_id == task_id)
            .expect("created task");
        task_value(task)
    }
}

fn wait_for(label: &str, mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {label}");
}

#[test]
fn one_work_turn_matches_the_source() {
    let data = fixture();
    let scenario = &data["scenarios"]["one_work_turn"];
    let h = Harness::new(scenario["turns"].as_array().unwrap().clone(), None);
    let started = h
        .hub
        .spawn("bob", "reader", "Read notes.txt and report.", "")
        .unwrap();
    assert_eq!(h.normalize(&json!(started)), scenario["started"]);
    wait_for("work result + idle", || h.hub.mailbox().pending(LEAD) >= 2);
    assert_eq!(json!(h.drain()), scenario["messages"]);
    assert_eq!(json!(h.roster()), scenario["roster"]);
    assert_eq!(json!(h.requests()), scenario["requests"]);
    h.hub.close(0.5);
    assert_eq!(json!(h.events(false)), scenario["events"]);
}

#[test]
fn assigned_task_matches_the_source() {
    let data = fixture();
    let scenario = &data["scenarios"]["assigned_task"];
    let h = Harness::new(scenario["turns"].as_array().unwrap().clone(), None);
    let task_id = h.create_task("Refactor auth", "Keep the public API.");
    let started = h
        .hub
        .spawn("bob", "auth", "Refactor auth.", &task_id)
        .unwrap();
    assert_eq!(h.normalize(&json!(started)), scenario["started"]);
    wait_for("assigned result + idle", || {
        h.hub.mailbox().pending(LEAD) >= 2
    });
    let snapshot = h.snapshot();
    let claimed = h.raw_task_value(&task_id);
    h.hub.close(0.5);
    assert_eq!(
        h.provider.calls.load(Ordering::SeqCst),
        snapshot.requests.len(),
        "the teammate made a model call after the snapshot"
    );
    assert_eq!(
        json!(h.normalize_messages(&snapshot.messages)),
        scenario["messages"]
    );
    assert_eq!(
        json!(h.normalize_roster(&snapshot.roster)),
        scenario["roster"]
    );
    assert_eq!(h.normalize(&claimed), scenario["claimed"]);
    assert_eq!(
        json!(h.normalize_requests(&snapshot.requests)),
        scenario["requests"]
    );
    assert_eq!(json!(h.events(false)), scenario["events"]);
}

#[test]
fn idle_auto_claim_matches_the_source() {
    let data = fixture();
    let scenario = &data["scenarios"]["idle_auto_claim"];
    let h = Harness::with_idle_poll(
        scenario["turns"].as_array().unwrap().clone(),
        None,
        scenario["idle_poll"].as_f64().unwrap(),
    );
    let task_id = h.create_task("Write the migration", "One table at a time.");
    h.hub
        .spawn("bob", "db", "Help with the board.", "")
        .unwrap();
    wait_for("auto-claimed work result + idle", || {
        h.hub.mailbox().pending(LEAD) >= 4
    });
    let snapshot = h.snapshot();
    let claimed = h.raw_task_value(&task_id);
    h.hub.close(0.5);
    assert_eq!(
        h.provider.calls.load(Ordering::SeqCst),
        snapshot.requests.len(),
        "the teammate made a model call after the snapshot"
    );
    assert_eq!(
        json!(h.normalize_messages(&snapshot.messages)),
        scenario["messages"]
    );
    assert_eq!(
        json!(h.normalize_roster(&snapshot.roster)),
        scenario["roster"]
    );
    assert_eq!(h.normalize(&claimed), scenario["claimed"]);
    assert_eq!(
        json!(h.normalize_requests(&snapshot.requests)),
        scenario["requests"]
    );
    assert_eq!(json!(h.events(false)), scenario["events"]);
}

#[test]
fn duplicate_name_and_taken_task_match_the_source() {
    let data = fixture();
    let duplicate = &data["scenarios"]["duplicate_name"];
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let h = Harness::new(
        duplicate["turns"].as_array().unwrap().clone(),
        Some(gate.clone()),
    );
    h.hub.spawn("bob", "auth", "Do it.", "").unwrap();
    let error = h.hub.spawn("bob", "auth", "Again.", "").unwrap_err();
    assert_eq!(
        h.normalize(&json!({"message": error.message, "reason": error.reason})),
        duplicate["error"]
    );
    {
        let (lock, ready) = &*gate;
        *lock.lock().unwrap() = true;
        ready.notify_all();
    }
    wait_for("blocked work finished", || {
        h.hub.mailbox().pending(LEAD) >= 2
    });
    h.hub.close(0.5);
    assert_eq!(json!(h.roster()), duplicate["roster"]);
    assert_eq!(json!(h.events(false)), duplicate["events"]);

    let taken = &data["scenarios"]["taken_task"];
    let h = Harness::new(taken["turns"].as_array().unwrap().clone(), None);
    let task_id = h.create_task("Refactor auth", "");
    h.hub.spawn("bob", "auth", "Do it.", &task_id).unwrap();
    wait_for("first holder finished", || {
        h.hub.mailbox().pending(LEAD) >= 2
    });
    let error = h.hub.spawn("eve", "auth", "Do it.", &task_id).unwrap_err();
    let roster = h.hub.roster();
    h.hub.close(0.5);
    assert_eq!(
        h.normalize(&json!({"message": error.message, "reason": error.reason})),
        taken["error"]
    );
    let names: Vec<Value> = h
        .normalize_roster(&roster)
        .into_iter()
        .map(|item| item["name"].clone())
        .collect();
    assert_eq!(json!(names), taken["roster_names"]);
    assert_eq!(json!(h.events(false)), taken["events"]);
}

#[test]
fn shutdown_handshake_and_forged_reply_match_the_source() {
    let data = fixture();
    let scenario = &data["scenarios"]["shutdown_handshake"];
    let h = Harness::new(scenario["turns"].as_array().unwrap().clone(), None);
    h.hub.spawn("bob", "auth", "Do the auth work.", "").unwrap();
    wait_for("first turn finished", || h.hub.mailbox().pending(LEAD) >= 2);
    assert_eq!(json!(h.drain()), scenario["initial"]);
    let text = h.hub.shutdown("bob").unwrap();
    assert_eq!(h.normalize(&json!(text)), scenario["shutdown_text"]);
    wait_for("shutdown response", || h.hub.mailbox().pending(LEAD) >= 1);
    assert_eq!(json!(h.drain()), scenario["response"]);
    wait_for("roster empty", || h.hub.roster().is_empty());
    assert_eq!(json!(h.roster()), scenario["roster_after"]);
    let before = h.events(false).len();
    h.hub.close(0.5);
    let events = h.events(false);
    assert_eq!(json!(events.clone()), scenario["events"]);
    assert_eq!(json!(events.len() - before), scenario["close_added_events"]);

    let forged = &data["scenarios"]["forged_shutdown"];
    let h = Harness::new(forged["turns"].as_array().unwrap().clone(), None);
    h.hub.spawn("bob", "auth", "Do the auth work.", "").unwrap();
    wait_for("first turn finished", || h.hub.mailbox().pending(LEAD) >= 2);
    h.drain();
    h.hub.shutdown("bob").unwrap();
    let mut metadata = Map::new();
    metadata.insert("request_id".to_string(), json!("req_999999"));
    let message = make_message(LEAD, "bob", "shut down", TYPE_SHUTDOWN_REQUEST, metadata);
    assert_eq!(
        json!(h.hub.accept_shutdown("bob", &message)),
        forged["accepted"]
    );
    h.hub.close(0.5);
    assert_eq!(json!(h.roster()), forged["roster"]);
}

#[test]
fn messages_wake_idle_and_failures_leave_the_roster() {
    let data = fixture();
    let scenario = &data["scenarios"]["message_wakes_idle"];
    let h = Harness::new(scenario["turns"].as_array().unwrap().clone(), None);
    h.hub.spawn("bob", "auth", "Do the auth work.", "").unwrap();
    wait_for("first idle", || h.hub.mailbox().pending(LEAD) >= 2);
    assert_eq!(json!(h.drain()), scenario["initial"]);
    let sent = h.hub.send(LEAD, "bob", "keep the API").unwrap();
    assert_eq!(json!(sent), scenario["sent"]);
    wait_for("second model call", || {
        h.provider.calls.load(Ordering::SeqCst) >= 2
    });
    wait_for("second idle", || h.hub.mailbox().pending(LEAD) >= 2);
    assert_eq!(json!(h.drain()), scenario["after"]);
    assert_eq!(json!(h.requests()), scenario["requests"]);
    h.hub.close(0.5);
    assert_eq!(json!(h.events(false)), scenario["events"]);

    let failure = &data["scenarios"]["model_failure"];
    let h = Harness::new(failure["turns"].as_array().unwrap().clone(), None);
    h.hub.spawn("bob", "auth", "Do the auth work.", "").unwrap();
    wait_for("error message", || h.hub.mailbox().pending(LEAD) >= 1);
    assert_eq!(json!(h.drain()), failure["messages"]);
    wait_for("failed teammate left", || h.hub.roster().is_empty());
    assert_eq!(json!(h.roster()), failure["roster"]);
    h.hub.close(0.5);
    assert_eq!(json!(h.events(false)), failure["events"]);
}

#[test]
fn unknown_recipient_close_and_injected_events_match_the_source() {
    let data = fixture();
    let unknown = &data["scenarios"]["unknown_recipient"];
    let h = Harness::new(Vec::new(), None);
    let error = h.hub.send(LEAD, "ghost", "hello").unwrap_err();
    assert_eq!(
        h.normalize(&json!({"message": error.message, "reason": error.reason})),
        unknown["error"]
    );
    assert_eq!(json!(h.events(false)), unknown["events"]);
    h.hub.close(0.5);

    let quiet = &data["scenarios"]["close_without_team"];
    let h = Harness::new(Vec::new(), None);
    let before = h.events(false).len();
    h.hub.close(0.5);
    assert_eq!(json!(h.events(false).len() - before), quiet["added_events"]);

    let injected = &data["scenarios"]["inject_team_events"];
    let h = Harness::new(Vec::new(), None);
    h.hub
        .report("bob", TYPE_RESULT, "Auth is refactored.", Map::new());
    h.hub
        .report("bob", TYPE_IDLE, "Waiting for more work.", Map::new());
    let mut messages = vec![json!({"role": "system", "content": "rules"})];
    let delivered = inject_team_events(&mut messages, Some(&h.hub), &h.emitter, 3);
    assert_eq!(json!(delivered), injected["delivered"]);
    assert_eq!(json!(messages), injected["messages"]);
    assert_eq!(json!(h.drain()), injected["remaining"]);
    h.hub.close(0.5);
    assert_eq!(json!(h.events(true)), injected["events"]);
}

#[test]
fn a_teammate_signs_and_claims_as_its_own_name() {
    let data = fixture();
    let expected_sender = data["registry"]["team_sender"].as_str().unwrap();
    let expected_claimant = data["registry"]["claimant"].as_str().unwrap();
    let h = Harness::new(Vec::new(), None);
    let task_id = h.create_task("Teammate-owned task", "");
    let turns = vec![
        json!({
            "calls": [
                ["team_send", {"to": "lead", "content": "from bob"}, "call-send"],
                ["task_claim", {"task_id": task_id}, "call-claim"],
            ]
        }),
        json!({"content": "done"}),
    ];
    *h.provider.turns.lock().unwrap() = turns.into();
    h.hub.spawn("bob", "auth", "Do the auth work.", "").unwrap();
    wait_for("message, result and idle", || {
        h.hub.mailbox().pending(LEAD) >= 3
    });
    let messages = h.hub.drain(0.0);
    h.hub.close(0.5);
    let messages = h.normalize_messages(&messages);
    let sent = messages
        .iter()
        .find(|message| message["type"] == "message")
        .expect("teammate message");
    assert_eq!(sent["from"], expected_sender);
    assert_eq!(sent["to"], LEAD);
    assert_eq!(sent["content"], "from bob");
    let tasks = h.env.board_tasks.lock().unwrap();
    let claimed = tasks
        .iter()
        .find(|task| task.task_id == task_id)
        .expect("claimed task");
    assert_eq!(claimed.owner.as_deref(), Some(expected_claimant));
    assert_eq!(claimed.status, "in_progress");
    drop(tasks);
    assert!(h.hub.roster().is_empty());
}

#[test]
fn a_stopped_run_does_not_wait_out_team_status() {
    let env = Arc::new(ToolEnv::new(None, PermissionMode::DenyAll));
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(
        Some("task-stopped".to_string()),
        Some(sink as Arc<dyn EventSink>),
    );
    let provider = Arc::new(ScriptedProvider::new(Vec::new(), None));
    let stop: agent_rs::loop_run::StopCheck = Arc::new(|| true);
    let mut registry = ToolRegistry::new(env, vec!["team_spawn".to_string()]);
    registry.attach_team_with_limits(provider, emitter, Some(stop), true, 20, 2.0);
    let hub = registry.team_hub().unwrap();
    let started = Instant::now();
    assert!(hub.drain(30.0).is_empty());
    assert!(started.elapsed() < Duration::from_secs(2));
    hub.close(0.5);
    let error = hub.spawn("bob", "auth", "brief", "").unwrap_err();
    assert_eq!(error.reason, "conflict");
    assert!(error.message.contains("shutting down"));
}
