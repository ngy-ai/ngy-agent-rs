//! Confirmation dialog fixture tests: request payloads, decision events and
//! model-facing denials replayed from `fixtures/permission_prompt.json`.

use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use agent_rs::events::{EventEmitter, VecSink};
use agent_rs::prompts::PromptBroker;
use agent_rs::tools::{PermissionMode, ToolEnv, ToolOutcome, ToolRegistry};
use dao_rs::Store;
use serde_json::{Map, Value, json};

const FIXTURE: &str = include_str!("../fixtures/permission_prompt.json");
const SETTINGS_SCHEMA: &str = "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL,
                            updated_at TEXT NOT NULL);";

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("permission prompt fixture")
}

fn normalize_json(value: Value, root: &str) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                if key == "request_id" {
                    out.insert(key, json!("<id>"));
                } else if key == "created_at" {
                    out.insert(key, json!("<now>"));
                } else {
                    out.insert(key, normalize_json(item, root));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| normalize_json(item, root))
                .collect(),
        ),
        Value::String(text) if !root.is_empty() => Value::String(text.replace(root, "<ws>")),
        other => other,
    }
}

fn event_values(sink: &VecSink, root: &str) -> Vec<Value> {
    sink.snapshot()
        .into_iter()
        .map(|event| {
            let data: Value = serde_json::from_str(&event.data).expect("event data JSON");
            json!({
                "category": event.category,
                "title": event.title,
                "data": normalize_json(data, root),
            })
        })
        .collect()
}

fn is_permission_denial(outcome: &ToolOutcome) -> bool {
    outcome.event_category.as_deref() == Some("permission_decision")
}

fn normalized_outcome(outcome: &ToolOutcome, root: &str) -> Value {
    json!({
        "model_text": normalize_json(Value::String(outcome.model_text.clone()), root),
        "details": normalize_json(outcome.details.clone(), root),
    })
}

fn wait_for_pending(broker: &PromptBroker) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if broker.pending_permission().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(1));
    }
    panic!("permission request was never pending");
}

fn store() -> Arc<Mutex<Store>> {
    let store = Store::from_dump(SETTINGS_SCHEMA).expect("settings schema");
    store.ensure_policy_tables().expect("policy tables");
    Arc::new(Mutex::new(store))
}

fn rule_values(store: &Arc<Mutex<Store>>, root: &str) -> Value {
    let rules = store
        .lock()
        .expect("store")
        .list_permission_rules()
        .expect("list permission rules");
    Value::Array(
        rules
            .into_iter()
            .map(|rule| {
                normalize_json(
                    json!({
                        "tool": rule.tool,
                        "target": rule.target,
                        "kind": rule.kind,
                        "created_at": rule.created_at,
                    }),
                    root,
                )
            })
            .collect(),
    )
}

struct CaseEnv {
    registry: Arc<ToolRegistry>,
    broker: Arc<PromptBroker>,
    stop: Arc<AtomicBool>,
    store: Arc<Mutex<Store>>,
    root: String,
    _dir: tempfile::TempDir,
}

fn build_case(case: &Value) -> CaseEnv {
    let dir = tempfile::tempdir().expect("tempdir");
    // The permission fixture was generated in a workspace with `.env` and
    // `a.txt`; edit_file's preview reads `a.txt` before the dialog is shown.
    fs::write(dir.path().join(".env"), "SECRET=1").expect("write .env");
    fs::write(dir.path().join("a.txt"), "old").expect("write a.txt");
    let dir_path = dir.path().to_path_buf();
    let root = agent_rs::file_access::normalize(&dir_path)
        .to_string_lossy()
        .replace('\\', "/");
    let tool = case["tool"].as_str().expect("tool");
    let mode = PermissionMode::parse(case["mode"].as_str().expect("mode"));
    let wait = case["wait_seconds"].as_f64().expect("wait_seconds");
    let broker = Arc::new(PromptBroker::with_timeout(Duration::from_secs_f64(wait)));
    let stop = Arc::new(AtomicBool::new(false));
    let store = store();
    let mut env = ToolEnv::new(Some(dir_path.to_str().expect("utf8 workspace")), mode);
    env.store = Some(store.clone());
    env.prompts = Some(broker.clone());
    env.task_id = "task-1".to_string();
    env.should_stop = Some(stop.clone());
    let registry = Arc::new(ToolRegistry::new(Arc::new(env), vec![tool.to_string()]));
    CaseEnv {
        registry,
        broker,
        stop,
        store,
        root,
        _dir: dir,
    }
}

#[test]
fn permission_confirmation_matches_the_source() {
    let fixture = fixture();
    for case in fixture["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().expect("label");
        let tool = case["tool"].as_str().expect("tool");
        let args = case["arguments"]
            .as_object()
            .cloned()
            .expect("arguments object");
        let action = case["action"].as_str().expect("action");
        let env = build_case(case);
        let sink = Arc::new(VecSink::new());
        let emitter = EventEmitter::new(Some("task-1".to_string()), Some(sink.clone()));
        let mut pending_payload: Option<Value> = None;
        let mut outcomes: Vec<ToolOutcome> = Vec::new();

        match action {
            "auto" | "deny_all" => {
                outcomes.push(
                    env.registry
                        .execute_tool(tool, &args, &emitter)
                        .expect("tool call"),
                );
            }
            "allow" | "deny" | "timeout" | "stop" => {
                let worker_registry = env.registry.clone();
                let worker_emitter = emitter.clone();
                let worker_args = args.clone();
                let worker_tool = tool.to_string();
                let worker = thread::spawn(move || {
                    worker_registry
                        .execute_tool(&worker_tool, &worker_args, &worker_emitter)
                        .expect("tool call")
                });
                wait_for_pending(&env.broker);
                let pending = env.broker.pending_permission().expect("pending request");
                pending_payload = Some(normalize_json(pending.to_payload(), &env.root));
                match action {
                    "allow" => {
                        let scope = case["scope"].as_str().unwrap_or("once");
                        assert!(
                            env.broker
                                .resolve_permission(&pending.request_id, true, scope)
                        );
                    }
                    "deny" => {
                        assert!(
                            env.broker
                                .resolve_permission(&pending.request_id, false, "once")
                        );
                    }
                    "stop" => env.stop.store(true, std::sync::atomic::Ordering::SeqCst),
                    _ => {}
                }
                outcomes.push(worker.join().expect("worker thread"));
            }
            "sequence" => {
                let worker_registry = env.registry.clone();
                let worker_emitter = emitter.clone();
                let worker_args = args.clone();
                let worker_tool = tool.to_string();
                let worker = thread::spawn(move || {
                    worker_registry
                        .execute_tool(&worker_tool, &worker_args, &worker_emitter)
                        .expect("first tool call")
                });
                wait_for_pending(&env.broker);
                let pending = env.broker.pending_permission().expect("pending request");
                pending_payload = Some(normalize_json(pending.to_payload(), &env.root));
                let scope = case["first_scope"].as_str().unwrap_or("once");
                assert!(
                    env.broker
                        .resolve_permission(&pending.request_id, true, scope)
                );
                outcomes.push(worker.join().expect("worker thread"));
                outcomes.push(
                    env.registry
                        .execute_tool(tool, &args, &emitter)
                        .expect("second tool call"),
                );
            }
            other => panic!("unknown fixture action {other}"),
        }

        if case["request"].is_null() {
            assert!(pending_payload.is_none(), "{label}: unexpected request");
        } else {
            assert_eq!(
                pending_payload.expect("request payload"),
                case["request"],
                "{label}: request"
            );
        }

        if action == "sequence" {
            for outcome in &outcomes {
                assert!(
                    !is_permission_denial(outcome),
                    "{label}: sequence should be allowed"
                );
            }
        } else if let Some(expected) = case["result"].as_object() {
            let outcome = outcomes.first().expect("outcome");
            assert_eq!(
                normalized_outcome(outcome, &env.root),
                Value::Object(expected.clone()),
                "{label}: result"
            );
        } else {
            assert!(
                !is_permission_denial(outcomes.first().expect("outcome")),
                "{label}: unexpectedly denied"
            );
        }

        assert_eq!(
            Value::Array(event_values(&sink, &env.root)),
            case["events"],
            "{label}: events"
        );
        assert_eq!(
            rule_values(&env.store, &env.root),
            case["rules"],
            "{label}: rules"
        );
    }
}
