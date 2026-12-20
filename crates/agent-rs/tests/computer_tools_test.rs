//! `computer_observe` / `computer_control` replayed from the real Python
//! source: `fixtures/computer.json` pins argument coercion, request building,
//! state/listing rendering, output persistence, driver errors, confirmation
//! previews and the permission gate's `computer` kind.

#![allow(clippy::result_large_err)]

use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use agent_rs::events::{EventEmitter, VecSink};
use agent_rs::prompts::PromptBroker;
use agent_rs::tools::computer_control;
use agent_rs::tools::computer_driver::{
    ComputerDriverError, describe_error, error_from_payload, parse_stdout,
};
use agent_rs::tools::computer_observe;
use agent_rs::tools::computer_state;
use agent_rs::tools::{PermissionMode, ToolEnv, ToolOutcome, ToolRegistry};
use regex::Regex;
use serde_json::{Map, Value, json};

const FIXTURE: &str = include_str!("../fixtures/computer.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("computer fixture")
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("arguments object")
}

fn stem_regex() -> Regex {
    Regex::new(r"(computer-(?:shot|desktop|state)-)\d{8}-\d{6}-[0-9a-f]{6}").expect("stem regex")
}

fn normalize_string(text: &str, root: Option<&Path>) -> String {
    let mut out = text.to_string();
    if let Some(root) = root {
        let raw = root.to_string_lossy().to_string();
        let forward = raw.replace('\\', "/");
        out = out.replace(&raw, "<out>");
        out = out.replace(&forward, "<out>");
    }
    stem_regex().replace_all(&out, "${1}<stem>").into_owned()
}

fn normalize_value(value: Value, root: Option<&Path>) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, item)| (key, normalize_value(item, root)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| normalize_value(item, root))
                .collect(),
        ),
        Value::String(text) => Value::String(normalize_string(&text, root)),
        other => other,
    }
}

fn outcome_value(outcome: &ToolOutcome, root: Option<&Path>) -> Value {
    let images: Vec<Value> = outcome
        .images
        .iter()
        .map(|image| {
            json!({
                "path": normalize_string(&image.path, root),
                "mime_type": image.mime_type,
                "detail": image.detail,
            })
        })
        .collect();
    json!({
        "model_text": normalize_string(&outcome.model_text, root),
        "event_category": outcome.event_category,
        "event_title": outcome.event_title,
        "details": normalize_value(outcome.details.clone(), root),
        "images": images,
    })
}

fn error_from_case(case: &Value) -> Option<ComputerDriverError> {
    let error = case.get("error")?;
    if !error.is_object() {
        return None;
    }
    let details = error
        .get("details")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    Some(ComputerDriverError::new(
        error["code"].as_str().unwrap_or(""),
        error["message"].as_str().unwrap_or(""),
        error["hint"].as_str().unwrap_or(""),
        details,
    ))
}

#[test]
fn observe_cases_match_the_source() {
    let data = fixture();
    for case in data["observe_cases"].as_array().expect("observe_cases") {
        let name = case["name"].as_str().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let mut env = ToolEnv::new(
            Some(root.to_string_lossy().as_ref()),
            PermissionMode::DenyAll,
        );
        env.task_id = "task-1".to_string();
        env.max_tokens = case["max_tokens"].as_i64().unwrap_or(0);
        env.scratch_dir = Some(root.to_path_buf());

        let calls = Mutex::new(Vec::<Value>::new());
        let response = case["response"].clone();
        let error = error_from_case(case);
        let write_shot = case["write_screenshot"].as_bool().unwrap_or(false);
        let driver = |tool: &str,
                      payload: &Map<String, Value>,
                      session: &str,
                      timeout: f64|
         -> Result<Value, ComputerDriverError> {
            calls.lock().unwrap().push(json!({
                "tool": tool,
                "payload": Value::Object(payload.clone()),
                "session": session,
                "timeout": timeout,
            }));
            if write_shot
                && let Some(path) = payload.get("screenshot_out_file").and_then(Value::as_str)
            {
                fs::write(path, b"\x89PNG\r\n\x1a\nfake").unwrap();
            }
            if let Some(error) = &error {
                return Err(error.clone());
            }
            Ok(response.clone())
        };

        let outcome =
            computer_observe::execute_with(&env, &args(case["arguments"].clone()), &driver);
        assert_eq!(
            outcome_value(&outcome, Some(root)),
            normalize_value(case["result"].clone(), Some(root)),
            "{name}: result"
        );
        let recorded = Value::Array(calls.into_inner().unwrap());
        assert_eq!(
            normalize_value(recorded, Some(root)),
            normalize_value(case["calls"].clone(), Some(root)),
            "{name}: calls"
        );
    }
}

#[test]
fn control_cases_match_the_source() {
    let data = fixture();
    for case in data["control_cases"].as_array().expect("control_cases") {
        let name = case["name"].as_str().unwrap();
        let mut env = ToolEnv::new(None, PermissionMode::DenyAll);
        env.task_id = "task-1".to_string();

        let calls = Mutex::new(Vec::<Value>::new());
        let response = case["response"].clone();
        let error = error_from_case(case);
        let driver = |tool: &str,
                      payload: &Map<String, Value>,
                      session: &str,
                      timeout: f64|
         -> Result<Value, ComputerDriverError> {
            calls.lock().unwrap().push(json!({
                "tool": tool,
                "payload": Value::Object(payload.clone()),
                "session": session,
                "timeout": timeout,
            }));
            if let Some(error) = &error {
                return Err(error.clone());
            }
            Ok(response.clone())
        };

        let outcome =
            computer_control::execute_with(&env, &args(case["arguments"].clone()), &driver);
        assert_eq!(
            outcome_value(&outcome, None),
            case["result"],
            "{name}: result"
        );
        let recorded = Value::Array(calls.into_inner().unwrap());
        assert_eq!(recorded, case["calls"], "{name}: calls");
    }
}

#[test]
fn state_rendering_matches_the_source() {
    let data = fixture();
    let state = &data["state"];
    for case in state["compact"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let (text, stats) = computer_state::compact_window_state(&case["payload"]);
        assert_eq!(normalize_string(&text, None), case["text"], "{name}: text");
        assert_eq!(
            json!({"nodes": stats.nodes, "truncated": stats.truncated, "structured": stats.structured}),
            case["stats"],
            "{name}: stats"
        );
    }
    for case in state["listings"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let header = case["header"].as_str().unwrap();
        let max_tokens = case["max_tokens"].as_i64().unwrap();
        let (text, details) =
            computer_state::render_listing(&case["payload"], header, max_tokens, "", "");
        assert_eq!(normalize_string(&text, None), case["text"], "{name}: text");
        assert_eq!(Value::Object(details), case["details"], "{name}: details");
    }
    for case in state["rendered"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path();
        let (text, details) = computer_state::render_state(
            &case["payload"],
            case["header"].as_str().unwrap(),
            case["max_tokens"].as_i64().unwrap(),
            Some(output),
            "",
            "",
        );
        assert_eq!(
            normalize_string(&text, Some(output)),
            case["text"],
            "{name}: text"
        );
        assert_eq!(
            normalize_value(Value::Object(details.clone()), Some(output)),
            case["details"],
            "{name}: details"
        );
        let mut files: Vec<String> = Vec::new();
        collect_files(output, output, &mut files);
        files.sort();
        let normalized: Vec<String> = files
            .iter()
            .map(|path| normalize_string(path, None))
            .collect();
        let expected: Vec<String> = case["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect();
        assert_eq!(normalized, expected, "{name}: files");
        if let Some(path) = details.get("state_json").and_then(Value::as_str) {
            let written: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
            assert_eq!(written, case["payload"], "{name}: state_json content");
        }
    }
}

fn collect_files(root: &Path, directory: &Path, out: &mut Vec<String>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() {
            let relative = path.strip_prefix(root).unwrap();
            out.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

#[test]
fn preview_and_driver_helpers_match_the_source() {
    let data = fixture();
    for case in data["preview_cases"].as_array().unwrap() {
        let arguments = args(case["arguments"].clone());
        let preview = Value::Object(computer_control::build_preview(&arguments));
        assert_eq!(preview, case["result"], "preview {:?}", case["arguments"]);
    }

    let driver = &data["driver"];
    for case in driver["parse_stdout"].as_array().unwrap() {
        assert_eq!(
            parse_stdout(case["input"].as_str().unwrap()),
            case["result"],
            "parse {:?}",
            case["input"]
        );
    }
    for case in driver["payload_errors"].as_array().unwrap() {
        let error = error_from_payload(&case["payload"]);
        let actual = error.map(|error| error.to_dict()).unwrap_or(Value::Null);
        assert_eq!(actual, case["result"], "payload {:?}", case["payload"]);
    }
    for case in driver["describe_errors"].as_array().unwrap() {
        let details = case["details"].as_object().cloned().unwrap_or_default();
        let error = ComputerDriverError::new(
            case["code"].as_str().unwrap(),
            case["message"].as_str().unwrap(),
            case["hint"].as_str().unwrap(),
            details,
        );
        assert_eq!(
            describe_error(&error),
            case["text"],
            "describe {:?}",
            case["code"]
        );
    }
}

#[test]
fn limits_and_actions_match_the_source() {
    let data = fixture();
    let limits = &data["limits"];
    assert_eq!(
        computer_state::MAX_STATE_NODES as u64,
        limits["max_state_nodes"].as_u64().unwrap()
    );
    assert_eq!(
        computer_state::MAX_DEPTH as u64,
        limits["max_depth"].as_u64().unwrap()
    );
    assert_eq!(
        computer_state::MAX_NAME_CHARS as u64,
        limits["max_name_chars"].as_u64().unwrap()
    );
    assert_eq!(
        computer_state::MAX_VALUE_CHARS as u64,
        limits["max_value_chars"].as_u64().unwrap()
    );
    assert_eq!(
        computer_state::MAX_ITEM_CHARS as u64,
        limits["max_item_chars"].as_u64().unwrap()
    );
    assert_eq!(
        computer_observe::OBSERVE_ACTIONS.to_vec(),
        data["observe_actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        computer_control::CONTROL_ACTIONS.to_vec(),
        data["control_actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    );
}

fn wait_pending(broker: &PromptBroker) -> agent_rs::prompts::PermissionRequest {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(pending) = broker.pending_permission() {
            return pending;
        }
        thread::sleep(Duration::from_millis(1));
    }
    panic!("permission request was never pending");
}

#[test]
fn permission_gate_uses_computer_kind_and_once_or_session_scopes() {
    let broker = Arc::new(PromptBroker::with_timeout(Duration::from_secs(5)));
    let mut env = ToolEnv::new(None, PermissionMode::Ask);
    env.prompts = Some(broker.clone());
    env.task_id = "task-1".to_string();
    env.should_stop = Some(Arc::new(AtomicBool::new(false)));
    let registry = Arc::new(ToolRegistry::new(
        Arc::new(env),
        vec![
            "computer_control".to_string(),
            "computer_observe".to_string(),
        ],
    ));
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(Some("task-1".to_string()), Some(sink.clone()));

    let worker_registry = registry.clone();
    let worker_emitter = emitter.clone();
    let worker = thread::spawn(move || {
        worker_registry
            .execute_tool(
                "computer_control",
                &args(json!({"action": "click"})),
                &worker_emitter,
            )
            .expect("tool call")
    });
    let pending = wait_pending(&broker);
    assert_eq!(pending.kind, "computer");
    assert_eq!(pending.target, "click");
    assert_eq!(pending.summary, "click");
    assert_eq!(pending.scopes, vec!["once", "session"]);
    assert_eq!(pending.details["action"], "click");
    assert!(broker.resolve_permission(&pending.request_id, true, "session"));
    let outcome = worker.join().unwrap();
    assert_eq!(outcome.event_category.as_deref(), Some("computer"));
    assert!(outcome.model_text.contains("'pid' is required"));

    // The session approval covers the same target without asking again.
    let again = registry
        .execute_tool(
            "computer_control",
            &args(json!({"action": "click"})),
            &emitter,
        )
        .unwrap();
    assert_eq!(again.event_category.as_deref(), Some("computer"));
    assert!(broker.pending_permission().is_none());

    // A different window/action is a different target and asks again.
    let worker_registry = registry.clone();
    let worker_emitter = emitter.clone();
    let worker = thread::spawn(move || {
        worker_registry
            .execute_tool(
                "computer_control",
                &args(json!({"action": "click", "pid": 10, "window_id": "0x2"})),
                &worker_emitter,
            )
            .expect("tool call")
    });
    let pending = wait_pending(&broker);
    assert_eq!(pending.target, "click:pid=10:window=0x2");
    assert_eq!(pending.summary, "click on pid 10 window 0x2");
    assert!(broker.resolve_permission(&pending.request_id, false, "once"));
    let denied = worker.join().unwrap();
    assert_eq!(
        denied.event_category.as_deref(),
        Some("permission_decision")
    );

    // computer_observe is never confirmable: a malformed call fails in the tool.
    let observed = registry
        .execute_tool(
            "computer_observe",
            &args(json!({"action": "bogus"})),
            &emitter,
        )
        .unwrap();
    assert_eq!(observed.event_category.as_deref(), Some("computer"));
    assert!(broker.pending_permission().is_none());
}
