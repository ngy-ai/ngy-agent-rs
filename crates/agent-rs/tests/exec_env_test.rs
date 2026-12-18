//! One serial test binary for process-wide environment switches: secret-looking
//! variables are withheld from pipe and terminal commands unless
//! `EXEC_PASS_SECRET_ENV=1`, and job limits follow the two EXEC_* overrides.

use std::fs;

use agent_rs::tools::{PermissionMode, ToolEnv, exec_command};
use serde_json::{Value, json};
use tempfile::TempDir;

#[test]
fn secret_env_and_job_limits_follow_the_process() {
    let directory = TempDir::new().unwrap();
    let workspace = directory.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let mut env = ToolEnv::new(
        Some(&workspace.to_string_lossy()),
        PermissionMode::AutoApprove,
    );
    env.task_id = "env-test".to_string();
    env.session_id = "env-test".to_string();
    env.scratch_dir = Some(directory.path().join("output"));

    // This binary contains exactly one test, so process-wide mutation cannot
    // race with another test in this process.
    unsafe {
        std::env::set_var("NGY_DEMO_API_KEY", "secret-value");
        std::env::set_var("EXEC_PASS_SECRET_ENV", "0");
    }
    #[cfg(windows)]
    let probe = "if ($env:NGY_DEMO_API_KEY) { 'present' } else { 'absent' }";
    #[cfg(not(windows))]
    let probe = "if [ -n \"$NGY_DEMO_API_KEY\" ]; then echo present; else echo absent; fi";

    let pipe = exec_command::execute(&env, &json!({ "command": probe }));
    assert_eq!(pipe.details["success"], true, "{}", pipe.details);
    assert!(
        pipe.details["withheld_env_vars"].as_u64().unwrap() >= 1,
        "{}",
        pipe.details
    );
    assert!(
        pipe.details["stdout"]
            .as_str()
            .unwrap_or("")
            .contains("absent"),
        "{}",
        pipe.details
    );

    let tty = exec_command::execute(&env, &json!({ "command": probe, "tty": true }));
    assert_eq!(tty.details["success"], true, "{}", tty.details);
    assert!(tty.details["withheld_env_vars"].as_u64().unwrap() >= 1);
    assert!(
        tty.details["stdout"]
            .as_str()
            .unwrap_or("")
            .contains("absent"),
        "{}",
        tty.details
    );

    unsafe {
        std::env::set_var("EXEC_PASS_SECRET_ENV", "1");
    }
    let passed = exec_command::execute(&env, &json!({ "command": probe, "tty": true }));
    assert_eq!(passed.details["success"], true, "{}", passed.details);
    assert_eq!(passed.details["withheld_env_vars"], 0);
    assert!(
        passed.details["stdout"]
            .as_str()
            .unwrap_or("")
            .contains("present"),
        "{}",
        passed.details
    );

    unsafe {
        std::env::set_var("EXEC_ACTIVE_PROCESS_LIMIT", "7");
        std::env::set_var("EXEC_JOB_MEMORY_LIMIT_MB", "128");
    }
    let limited = exec_command::execute(&env, &json!({ "command": "echo x" }));
    assert_eq!(limited.details["success"], true, "{}", limited.details);
    if cfg!(windows) {
        assert_eq!(
            limited.details["containment"]["resource_limits"],
            json!({ "active_process_limit": 7, "job_memory_limit_mb": 128 })
        );
    } else {
        assert_eq!(
            limited.details["containment"]["resource_limits"],
            Value::Null
        );
    }
}
