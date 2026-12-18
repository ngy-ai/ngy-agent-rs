//! The `CODE_INTERPRETER_PYTHON` override, in its own test binary so it cannot
//! race the other code-interpreter tests over the process environment.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use agent_rs::tools::code_interpreter::{PYTHON_ENV, execute};
use serde_json::{Map, Value, json};

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("arguments object")
}

fn working_python() -> Option<PathBuf> {
    for name in ["python", "python3"] {
        let status = Command::new(name)
            .args(["-c", "import sys; sys.exit(0)"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_ok_and(|status| status.success()) {
            return Some(PathBuf::from(name));
        }
    }
    None
}

#[test]
fn python_env_overrides_the_interpreter_choice() {
    let bogus = "ngy-missing-python-for-test";
    unsafe {
        std::env::set_var(PYTHON_ENV, bogus);
    }
    let error =
        execute(&args(json!({"code": "result = 1"}))).expect_err("bogus interpreter must fail");
    assert!(
        error.message.contains(bogus),
        "override was not tried: {}",
        error.message
    );

    if let Some(python) = working_python() {
        unsafe {
            std::env::set_var(PYTHON_ENV, &python);
        }
        let outcome = execute(&args(json!({"code": "result = 6 * 7"}))).expect("real python");
        let payload: Value = serde_json::from_str(&outcome.model_text).expect("payload");
        assert_eq!(payload["result"], json!(42));
    } else {
        eprintln!("no python/python3 on PATH; positive override check skipped");
    }

    unsafe {
        std::env::remove_var(PYTHON_ENV);
    }
}
