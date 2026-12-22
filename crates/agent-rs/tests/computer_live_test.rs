//! A read-only smoke test against the installed `cua-driver`: `list_apps`
//! touches nothing on the desktop. When no driver is installed, its daemon is
//! not running, it runs in a non-interactive session, or the call times out,
//! the test skips instead of failing (ADR-310).

use agent_rs::tools::ToolOutcome;
use agent_rs::tools::computer_driver::driver_binary;
use agent_rs::tools::computer_observe;
use agent_rs::tools::{PermissionMode, ToolEnv};
use serde_json::{Map, Value, json};

/// Failure codes that mean the desktop driver is not usable in this
/// environment, so the live smoke test has nothing to exercise. `driver_failed`
/// is included only when the driver's stderr says its daemon is not running:
/// the CLI exits 1 with a plain message instead of a structured error code in
/// that state.
fn environment_unavailable(outcome: &ToolOutcome) -> bool {
    let Some(details) = outcome.details.as_object() else {
        return false;
    };
    if details.get("success") == Some(&json!(true)) {
        return false;
    }
    let code = details.get("code").and_then(Value::as_str).unwrap_or("");
    if matches!(
        code,
        "not_installed" | "not_interactive" | "session0" | "driver_unavailable" | "timeout"
    ) {
        return true;
    }
    code == "driver_failed"
        && details
            .get("error_details")
            .and_then(Value::as_object)
            .and_then(|error| error.get("stderr"))
            .and_then(Value::as_str)
            .is_some_and(|stderr| {
                stderr
                    .to_ascii_lowercase()
                    .contains("daemon is not running")
            })
}

#[test]
fn real_driver_list_apps_renders_when_installed() {
    if driver_binary().is_err() {
        eprintln!("skipping live computer_observe test: cua-driver is not installed");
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
        if environment_unavailable(&outcome) {
            let code = details.get("code").and_then(Value::as_str).unwrap_or("");
            eprintln!("skipping live computer_observe test: driver unavailable ({code})");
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

#[test]
fn environment_unavailable_classifies_skip_codes_only() {
    let failure = |code: &str, stderr: Option<&str>| -> ToolOutcome {
        let mut error_details = Map::new();
        if let Some(stderr) = stderr {
            error_details.insert("stderr".to_string(), json!(stderr));
        }
        let mut details = Map::new();
        details.insert("success".to_string(), json!(false));
        details.insert("code".to_string(), json!(code));
        if !error_details.is_empty() {
            details.insert("error_details".to_string(), Value::Object(error_details));
        }
        ToolOutcome::with_event(
            String::new(),
            "computer",
            String::new(),
            Value::Object(details),
        )
    };

    for code in [
        "not_installed",
        "not_interactive",
        "session0",
        "driver_unavailable",
        "timeout",
    ] {
        assert!(environment_unavailable(&failure(code, None)), "{code}");
    }
    assert!(environment_unavailable(&failure(
        "driver_failed",
        Some("Cua Driver daemon is not running on \\\\.\\pipe\\cua-driver.")
    )));
    assert!(!environment_unavailable(&failure(
        "driver_failed",
        Some("panic: no daemon")
    )));
    assert!(!environment_unavailable(&failure("driver_failed", None)));
    assert!(!environment_unavailable(&failure(
        "background_unavailable",
        None
    )));
    let success = ToolOutcome::with_event(
        String::new(),
        "computer",
        String::new(),
        json!({"success": true, "code": "timeout"}),
    );
    assert!(!environment_unavailable(&success));
}
