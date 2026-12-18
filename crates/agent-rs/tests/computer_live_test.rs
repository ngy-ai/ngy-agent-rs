//! A read-only smoke test against the installed `cua-driver`: `list_apps`
//! touches nothing on the desktop. When no driver is installed (or it runs in
//! a non-interactive session) the test skips instead of failing.

use agent_rs::tools::computer_driver::driver_binary;
use agent_rs::tools::computer_observe;
use agent_rs::tools::{PermissionMode, ToolEnv};
use serde_json::{Map, Value, json};

#[test]
fn real_driver_list_apps_renders_when_installed() {
    if driver_binary().is_err() {
        return;
    }
    let mut env = ToolEnv::new(None, PermissionMode::DenyAll);
    // The driver keys element-token caches on the session label and rejects a
    // label whose session has ended, so every run uses a fresh one.
    env.task_id = format!("task-live-{}", uuid::Uuid::new_v4().simple());
    let arguments: Map<String, Value> =
        json!({"action": "list_apps"}).as_object().cloned().unwrap();
    let outcome = computer_observe::execute(&env, &arguments);
    let details = outcome.details.as_object().expect("details object");
    if details.get("success") != Some(&json!(true)) {
        let code = details.get("code").and_then(Value::as_str).unwrap_or("");
        if matches!(
            code,
            "not_installed" | "not_interactive" | "session0" | "driver_unavailable"
        ) {
            return;
        }
        panic!("real driver failed: {}", outcome.model_text);
    }
    assert_eq!(outcome.event_category.as_deref(), Some("computer"));
    assert!(
        outcome.model_text.contains("item(s):"),
        "{}",
        outcome.model_text
    );
    assert!(details["listing_items"].as_u64().unwrap_or(0) >= 1);
}
