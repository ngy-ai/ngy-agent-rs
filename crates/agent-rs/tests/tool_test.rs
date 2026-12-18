//! One-shot tool tests through the public API: gated tools run without the
//! permission broker, results carry the route's fields, and unported tools are
//! reported as missing instead of silently succeeding.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use agent_rs::events::EventEmitter;
use agent_rs::tool_test::{run_tool_test, run_tool_test_with_env};
use agent_rs::tools::{PermissionMode, ToolEnv, ToolRegistry};
use serde_json::{Map, Value, json};

fn temp_workspace() -> PathBuf {
    let base = std::env::temp_dir()
        .join(format!("agent-rs-tool-test-{}", uuid::Uuid::new_v4()))
        .join("ws");
    fs::create_dir_all(&base).expect("create temp workspace");
    base
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("object arguments")
}

#[test]
fn implemented_tools_are_dispatched_and_unported_tools_are_rejected() {
    let root = temp_workspace();
    let base = root.to_string_lossy().to_string();
    let env = Arc::new(ToolEnv::new(Some(&base), PermissionMode::DenyAll));
    assert!(agent_rs::tools::is_implemented("read_file"));
    assert!(agent_rs::tools::is_implemented("memory_search"));
    assert!(agent_rs::tools::is_implemented("web_search"));
    assert!(agent_rs::tools::is_implemented("web_fetch"));
    assert!(agent_rs::tools::is_implemented("web_browser"));
    assert!(agent_rs::tools::is_implemented("computer_observe"));
    assert!(agent_rs::tools::is_implemented("computer_control"));
    assert!(!agent_rs::tools::is_implemented("not_a_real_tool"));

    let unknown = run_tool_test_with_env(&env, "not_a_real_tool", &Map::new());
    assert!(unknown.is_err());
    let unknown = run_tool_test("not_a_real_tool", &Map::new());
    assert!(unknown.is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn gated_tools_run_directly_and_return_the_route_fields() {
    let root = temp_workspace();
    let base = root.to_string_lossy().to_string();
    let env = Arc::new(ToolEnv::new(Some(&base), PermissionMode::DenyAll));

    // The registry itself refuses write_file in DenyAll, which is exactly the
    // gate the test route bypasses by design (the window confirms first).
    let registry = ToolRegistry::new(env.clone(), vec!["write_file".to_string()]);
    let write_args = args(json!({
        "file_path": "note.txt",
        "content": "hello tool test",
        "encoding": "utf-8",
    }));
    let denied = registry
        .execute_tool("write_file", &write_args, &EventEmitter::disabled())
        .expect("registry returns an outcome");
    assert!(denied.model_text.contains("Permission denied"));
    assert!(!root.join("note.txt").exists());

    let written =
        run_tool_test_with_env(&env, "write_file", &write_args).expect("write_file is implemented");
    assert!(written.ok, "error: {}", written.error);
    assert!(!written.result.is_empty());
    assert!(written.details.contains("\"success\": true"));
    assert!(written.error.is_empty());
    assert!(!written.truncated);
    assert_eq!(
        fs::read_to_string(root.join("note.txt")).expect("written file"),
        "hello tool test"
    );

    let read = run_tool_test_with_env(
        &env,
        "read_file",
        &args(json!({"file_path": "note.txt", "encoding": "utf-8"})),
    )
    .expect("read_file is implemented");
    assert!(read.ok, "error: {}", read.error);
    assert!(read.result.contains("hello tool test"));
    assert_eq!(
        read.details, "{}",
        "plain payloads carry the empty details object"
    );
    assert!(!read.truncated);

    let _ = fs::remove_dir_all(&root);
}
