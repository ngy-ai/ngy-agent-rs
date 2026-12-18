//! `code_interpreter` replayed from the real Python tool: responses, stdout /
//! stderr capture, the `result` fallback order, syntax and runtime errors and
//! argument / serialization failures come from `fixtures/code_interpreter.json`.

use std::fs;
use std::sync::Arc;

use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::tools::code_interpreter::execute;
use agent_rs::tools::{IMPLEMENTED_TOOLS, PermissionMode, ToolEnv, ToolRegistry};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/code_interpreter.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("code_interpreter.json")
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("arguments object")
}

/// Keep only user-code frames (`<string>`) and the exception lines: the source
/// wrapper frame names this machine's `tool.py` path and has no portable
/// counterpart in the child harness (ADR-243).
fn normalize_traceback(text: &str) -> String {
    let mut out = String::new();
    let mut keep = false;
    for line in text.split_inclusive('\n') {
        if line.starts_with("  File \"") {
            keep = line.starts_with("  File \"<string>\"");
            if keep {
                out.push_str(line);
            }
            continue;
        }
        let non_space = line.chars().next().is_some_and(|c| !c.is_whitespace());
        if keep || (non_space && !line.starts_with("Traceback ")) {
            out.push_str(line);
        }
    }
    out
}

#[test]
fn code_interpreter_cases_match_the_source() {
    let data = fixture();
    for case in data["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().expect("name");
        let arguments = args(case["arguments"].clone());
        let outcome = execute(&arguments)
            .unwrap_or_else(|error| panic!("{name}: unexpected error: {}", error.message));
        let expected = &case["response"];
        assert!(outcome.details.is_null(), "{name}: details");
        assert!(outcome.event_category.is_none(), "{name}: event");
        if expected.get("traceback").is_some() {
            let mut actual: Value =
                serde_json::from_str(&outcome.model_text).unwrap_or_else(|_| {
                    panic!("{name}: model_text is not JSON: {}", outcome.model_text)
                });
            let raw = actual["traceback"]
                .as_str()
                .expect("traceback string")
                .to_string();
            assert!(
                !raw.contains("harness.py") && !raw.contains("tool.py"),
                "{name}: wrapper frame leaked into the traceback"
            );
            actual["traceback"] = json!(normalize_traceback(&raw));
            assert_eq!(&actual, expected, "{name}: response");
        } else {
            assert_eq!(
                outcome.model_text,
                case["model_text"].as_str().expect("model_text"),
                "{name}: model_text"
            );
        }
    }
}

#[test]
fn argument_and_serialization_errors_match_the_source() {
    let data = fixture();
    for section in ["argument_errors", "serialize_errors"] {
        for case in data[section].as_array().expect(section) {
            let name = case["name"].as_str().expect("name");
            let arguments = args(case["arguments"].clone());
            let error = match execute(&arguments) {
                Ok(outcome) => panic!("{name}: expected an error, got {}", outcome.model_text),
                Err(error) => error,
            };
            assert_eq!(
                error.message,
                case["error"].as_str().expect("error"),
                "{name}: message"
            );
        }
    }
}

#[test]
fn non_blank_code_is_gated_on_the_snippet_and_blank_code_is_not() {
    let env = ToolEnv::new(None, PermissionMode::DenyAll);
    let registry = ToolRegistry::new(Arc::new(env), vec!["code_interpreter".to_string()]);
    let emitter = EventEmitter::disabled();

    let denied = registry
        .execute_tool(
            "code_interpreter",
            &args(json!({"code": "result = 2 + 2"})),
            &emitter,
        )
        .expect("tool call");
    assert_eq!(denied.details["reason"], json!("deny_all"));
    assert_eq!(denied.details["kind"], json!("exec"));
    assert_eq!(denied.details["target"], json!("result = 2 + 2"));
    assert!(
        denied
            .model_text
            .contains("Permission denied for code_interpreter")
    );

    // The source's `_target` returns None for blank code, so the gate is skipped
    // even in deny_all and the tool itself answers.
    let mut env = ToolEnv::new(None, PermissionMode::DenyAll);
    env.task_id = "task-1".to_string();
    let registry = ToolRegistry::new(Arc::new(env), vec!["code_interpreter".to_string()]);
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(
        Some("task-1".to_string()),
        Some(sink.clone() as Arc<dyn EventSink>),
    );
    let outcome = registry
        .execute_tool("code_interpreter", &args(json!({"code": "   "})), &emitter)
        .expect("tool call");
    let payload: Value = serde_json::from_str(&outcome.model_text).expect("payload JSON");
    assert_eq!(payload["success"], json!(true));
    assert_eq!(payload["result"], Value::Null);
    assert!(
        sink.snapshot()
            .iter()
            .all(|event| event.category != "permission_decision"),
        "blank code must not enter the permission gate"
    );
}

#[test]
fn code_runs_in_a_real_child_and_starts_fresh_each_call() {
    let directory = TempDir::new().unwrap();
    let target = directory.path().join("written.txt");
    let quoted = format!("{:?}", target.to_string_lossy());
    let code = format!("open({quoted}, 'w', encoding='utf-8').write('ok')\nresult = 'done'");
    let outcome = execute(&args(json!({"code": code}))).expect("write call");
    let payload: Value = serde_json::from_str(&outcome.model_text).expect("payload JSON");
    assert_eq!(payload["result"], json!("done"));
    assert_eq!(fs::read_to_string(&target).unwrap(), "ok");

    let first = execute(&args(json!({"code": "x = 5"}))).expect("first call");
    let first: Value = serde_json::from_str(&first.model_text).expect("first payload");
    assert_eq!(first["success"], json!(true));
    let second = execute(&args(json!({"code": "result = x"}))).expect("second call");
    let second: Value = serde_json::from_str(&second.model_text).expect("second payload");
    assert_eq!(second["success"], json!(false));
    assert_eq!(second["error_type"], json!("NameError"));
}

#[test]
fn schema_and_implemented_list_include_code_interpreter() {
    assert!(IMPLEMENTED_TOOLS.contains(&"code_interpreter"));
    let schemas: Value =
        serde_json::from_str(include_str!("../fixtures/tool_schemas.json")).expect("schemas");
    let entry = &schemas["code_interpreter"];
    assert_eq!(entry["function"]["parameters"]["required"], json!(["code"]));
    assert_eq!(
        entry["function"]["parameters"]["properties"]["code"]["type"],
        json!("string")
    );
}
