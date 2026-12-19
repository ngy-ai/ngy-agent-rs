//! Task stop: the process-wide cooperative flag registry, the `stop_task`
//! semantics replayed from the Python fixture, the truncation that signals
//! later running turns, and a real runner stopped mid-request.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use agent_rs::launch::{LaunchRequest, prepare_launch};
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, message_from_payload,
};
use agent_rs::streaming::StreamDelta;
use agent_rs::task_stop::{
    clear_task_stop, is_task_active, register_task_stop, signal_task_stop, stop_task,
    unregister_task_stop,
};
use dao_rs::{Store, TaskCreate, TaskFinish};
use serde_json::{Value, json};
use tempfile::TempDir;

const SCHEMA: &str = "
    CREATE TABLE workspaces (
        workspace_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        root_path TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE sessions (
        session_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        workspace_id TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE tasks (
        task_id TEXT PRIMARY KEY,
        query TEXT NOT NULL,
        name TEXT NOT NULL DEFAULT '',
        provider TEXT NOT NULL,
        status TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        session_id TEXT,
        model_id TEXT,
        agent_id TEXT NOT NULL DEFAULT 'build',
        result TEXT
    );
    CREATE TABLE events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL,
        timestamp TEXT NOT NULL,
        category TEXT NOT NULL,
        title TEXT NOT NULL,
        source TEXT NOT NULL,
        data TEXT NOT NULL,
        collapsed INTEGER NOT NULL DEFAULT 1
    );
    CREATE TABLE models (
        model_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        provider_id TEXT NOT NULL,
        supports_tool_calls INTEGER NOT NULL DEFAULT 1,
        supports_image_input INTEGER NOT NULL DEFAULT 0,
        thinking_mode INTEGER NOT NULL DEFAULT 0,
        max_input_tokens INTEGER NOT NULL DEFAULT 0,
        max_output_tokens INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

fn create_task(store: &Store, session_id: &str, status: &str) -> String {
    let created = store
        .create_task(&TaskCreate {
            query: "do something".to_string(),
            provider: "openai".to_string(),
            session_id: Some(session_id.to_string()),
            model_id: None,
            agent_id: "build".to_string(),
        })
        .expect("task");
    if status != "running" {
        store
            .update_task_status(&created.task_id, status)
            .expect("status");
    }
    created.task_id
}

#[test]
fn stop_route_semantics_match_the_source() {
    let fixture: Value = serde_json::from_str(include_str!("../fixtures/task_stop.json"))
        .expect("task_stop fixture");
    let store = Store::from_dump(SCHEMA).expect("schema");
    let session = store
        .create_session(Some("conversation"), None)
        .expect("session");
    for case in fixture["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().expect("name");
        let task_id = case["initial"]
            .as_str()
            .map(|status| create_task(&store, &session.session_id, status));
        let flag = if case["register"].as_bool().expect("register") {
            let flag = Arc::new(AtomicBool::new(false));
            register_task_stop(task_id.as_deref().expect("task"), flag.clone());
            Some(flag)
        } else {
            None
        };
        let mut responses = Vec::new();
        for step in case["steps"].as_array().expect("steps") {
            match step["op"].as_str().expect("op") {
                "stop" => {
                    let target = if step["target"].as_str() == Some("missing") {
                        "missing"
                    } else {
                        task_id.as_deref().expect("task")
                    };
                    let response = match stop_task(&store, target) {
                        Ok(stopped) => json!({"status_code": 200, "stopped": stopped}),
                        Err(detail) => json!({"status_code": 404, "detail": detail}),
                    };
                    responses.push(response);
                }
                "finish" => {
                    store
                        .finish_task(
                            task_id.as_deref().expect("task"),
                            &TaskFinish {
                                success: step["success"].as_bool().expect("success"),
                                result: step["result"].as_str().map(str::to_string),
                                status: step["status"].as_str().map(str::to_string),
                            },
                        )
                        .expect("finish");
                }
                "set_status" => {
                    store
                        .update_task_status(
                            task_id.as_deref().expect("task"),
                            step["status"].as_str().expect("status"),
                        )
                        .expect("set status");
                }
                other => panic!("{name}: unknown step {other}"),
            }
        }
        assert_eq!(
            Value::Array(responses),
            case["responses"],
            "{name}: responses"
        );
        if let Some(flag) = &flag {
            assert_eq!(
                flag.load(Ordering::SeqCst),
                case["flag_set"].as_bool().expect("flag_set"),
                "{name}: stop flag"
            );
            clear_task_stop(task_id.as_deref().expect("task"));
        }
        if let Some(expected) = case["final"].as_object() {
            let row = store
                .read_task(task_id.as_deref().expect("task"))
                .expect("read task")
                .expect("task row");
            assert_eq!(
                row.status,
                expected["status"].as_str().expect("status"),
                "{name}: final status"
            );
            assert_eq!(
                row.result,
                expected["result"].as_str().expect("result"),
                "{name}: final result"
            );
        }
    }
}

#[test]
fn registry_signals_only_the_registered_flag() {
    let flag = Arc::new(AtomicBool::new(false));
    register_task_stop("t-registry", flag.clone());
    assert!(is_task_active("t-registry"));
    assert!(signal_task_stop("t-registry"));
    assert!(flag.load(Ordering::SeqCst));

    // A different flag under the same id does not remove the live one.
    let other = Arc::new(AtomicBool::new(false));
    unregister_task_stop("t-registry", &other);
    assert!(is_task_active("t-registry"));

    unregister_task_stop("t-registry", &flag);
    assert!(!is_task_active("t-registry"));
    assert!(!signal_task_stop("t-registry"));
}

#[test]
fn truncation_signals_later_running_turns() {
    let store = Store::from_dump(SCHEMA).expect("schema");
    let session = store
        .create_session(Some("conversation"), None)
        .expect("session");
    let first = create_task(&store, &session.session_id, "success");
    let later = create_task(&store, &session.session_id, "running");
    let flag = Arc::new(AtomicBool::new(false));
    register_task_stop(&later, flag.clone());

    let outcome = agent_rs::checkpoints::truncate_session_from_task(
        &store,
        &first,
        Some(&session.session_id),
    )
    .expect("truncate");
    assert!(outcome.deleted);
    assert!(outcome.removed.contains(&later));
    assert!(
        flag.load(Ordering::SeqCst),
        "the later running turn's stop flag must be set before its row is deleted"
    );
    assert!(
        store.read_task(&later).expect("read").is_none(),
        "the later turn is deleted"
    );
    clear_task_stop(&later);
}

struct BlockingProvider {
    config: ProviderConfig,
    gate: Arc<(Mutex<u8>, Condvar)>,
}

impl ChatProvider for BlockingProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn supports_streaming(&self) -> bool {
        false
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let (lock, condvar) = &*self.gate;
        let mut state = lock.lock().unwrap();
        *state = 1;
        condvar.notify_all();
        while *state < 2 {
            state = condvar.wait(state).unwrap();
        }
        let raw = json!({"role": "assistant", "content": "late answer"});
        Ok(CompletionTurn {
            message: message_from_payload(&raw),
            finish_reason: Some("stop".to_string()),
            raw_response: json!({"choices": [{"message": raw}]}),
        })
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        unreachable!("streaming is disabled")
    }
}

fn wait_for_state(gate: &Arc<(Mutex<u8>, Condvar)>, wanted: u8, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let (lock, condvar) = &**gate;
    let mut state = lock.lock().unwrap();
    while *state < wanted {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "{what} did not happen in time");
        let (guard, _) = condvar.wait_timeout(state, remaining).unwrap();
        state = guard;
    }
}

#[test]
fn a_spawned_task_is_stopped_by_id_and_the_late_answer_cannot_undo_it() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../../dao-rs/fixtures/schedule_run.json"))
            .expect("schedule fixture");
    let ready = fixture["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == "ready")
        .expect("ready case");
    let directory = TempDir::new().expect("temp dir");
    let path = directory.path().join("monitor_tasks.db");
    let conn = rusqlite::Connection::open(&path).expect("sqlite");
    conn.execute_batch(ready["dump_sql"].as_str().expect("dump_sql"))
        .expect("schema");
    let session_id: String = conn
        .query_row("SELECT session_id FROM sessions LIMIT 1", [], |row| {
            row.get(0)
        })
        .expect("session");
    drop(conn);

    let store = Store::open(&path).expect("store");
    let prepared = prepare_launch(
        &store,
        &LaunchRequest {
            query: "Please stop this task while the model request is in flight".to_string(),
            images: Vec::new(),
            session_id: Some(session_id),
            model_id: Some("model-a".to_string()),
            agent_id: Some("build".to_string()),
            permission_mode: None,
        },
    )
    .expect("prepare launch");
    let task_id = prepared.task_id.clone();
    let cancel = prepared.cancel.clone();
    assert!(
        is_task_active(&task_id),
        "a prepared task is registered under its id before the thread starts"
    );

    let gate = Arc::new((Mutex::new(0u8), Condvar::new()));
    let provider: Arc<dyn ChatProvider> = Arc::new(BlockingProvider {
        config: ProviderConfig {
            provider_protocol: "openai".to_string(),
            model: "model-a".to_string(),
            api_key: String::new(),
            base_url: None,
            max_input_tokens: 0,
            supports_image_input: false,
        },
        gate: gate.clone(),
    });
    let handle = agent_rs::runner::spawn_prepared_task(path.clone(), prepared, Some(provider));
    wait_for_state(&gate, 1, "the model request");

    assert!(
        stop_task(&store, &task_id).expect("stop"),
        "the click settles the task"
    );
    assert!(cancel.load(Ordering::SeqCst), "the run's flag is set");
    assert_eq!(
        store.read_task(&task_id).unwrap().unwrap().status,
        "stopped",
        "the row is settled on the click, before the thread unwinds"
    );

    {
        let (lock, condvar) = &*gate;
        let mut state = lock.lock().unwrap();
        *state = 2;
        condvar.notify_all();
    }
    handle.join().expect("runner thread");

    assert!(
        !is_task_active(&task_id),
        "the registry entry is removed when the run ends"
    );
    let row = store.read_task(&task_id).unwrap().unwrap();
    assert_eq!(
        row.status, "stopped",
        "the late answer cannot undo the stop"
    );
    assert_eq!(row.result, "late answer", "the late answer itself is kept");
}
