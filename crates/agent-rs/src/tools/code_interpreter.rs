//! `code_interpreter`: run Python code and report what it produced, from
//! `agent/tools/code_interpreter/`.
//!
//! The Python source `exec()`s the snippet inside the agent's own interpreter.
//! The Rust port has no embedded Python, so every call starts a real Python
//! interpreter as a child process (one per call, like the source's fresh
//! namespace) and relays the JSON text it writes back. The source always
//! returns a dict; the registry renders it with `json.dumps`, so the child
//! builds that model-facing text itself and Rust passes it through unchanged.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

use serde_json::{Map, Value, json};

use crate::tools::process_group::ProcessTree;
use crate::tools::{ToolError, ToolOutcome};

pub const CODE_INTERPRETER_TOOL_NAME: &str = "code_interpreter";
pub const PYTHON_ENV: &str = "CODE_INTERPRETER_PYTHON";

const HARNESS: &str = include_str!("code_interpreter/harness.py");

/// The interpreters to try, first hit wins. On Windows the `py -3` launcher is
/// the fallback for an install that is not on `PATH`; on POSIX `python3` comes
/// first because `python` may still be a Python 2 binary.
fn interpreter_candidates() -> Vec<(String, Vec<String>)> {
    if let Ok(configured) = std::env::var(PYTHON_ENV) {
        let trimmed = configured.trim();
        if !trimmed.is_empty() {
            return vec![(trimmed.to_string(), Vec::new())];
        }
    }
    #[cfg(windows)]
    {
        vec![
            ("python".to_string(), Vec::new()),
            ("py".to_string(), vec!["-3".to_string()]),
            ("python3".to_string(), Vec::new()),
        ]
    }
    #[cfg(not(windows))]
    {
        vec![
            ("python3".to_string(), Vec::new()),
            ("python".to_string(), Vec::new()),
        ]
    }
}

/// Python's call-time keyword check for `def code_interpreter(code: str)`:
/// unexpected keywords win over a missing required argument (CPython order).
fn call_type_error(arguments: &Map<String, Value>) -> Option<String> {
    for key in arguments.keys() {
        if key != "code" {
            return Some(format!(
                "code_interpreter() got an unexpected keyword argument {}",
                pycompat::string_repr(key)
            ));
        }
    }
    if !arguments.contains_key("code") {
        return Some(
            "code_interpreter() missing 1 required positional argument: 'code'".to_string(),
        );
    }
    None
}

fn no_interpreter_error(missing: &[String]) -> ToolError {
    let tried = if missing.is_empty() {
        "the configured interpreter".to_string()
    } else {
        missing.join(", ")
    };
    ToolError::new(format!(
        "No Python interpreter is available for code_interpreter (tried {tried}). \
         Install Python 3 or set {PYTHON_ENV} to the interpreter to use."
    ))
}

pub fn execute(arguments: &Map<String, Value>) -> Result<ToolOutcome, ToolError> {
    if let Some(message) = call_type_error(arguments) {
        return Err(ToolError::new(message));
    }
    let code = arguments.get("code").unwrap_or(&Value::Null);
    let payload = serde_json::to_vec(&json!({"code": code}))
        .map_err(|error| ToolError::new(error.to_string()))?;

    let result_path = std::env::temp_dir().join(format!(
        "ngy-code-interpreter-{}.json",
        uuid::Uuid::new_v4().simple()
    ));
    let result_text = result_path.to_string_lossy().into_owned();

    let mut missing = Vec::new();
    let mut spawned = None;
    for (program, prefix) in interpreter_candidates() {
        let mut command = Command::new(&program);
        command
            .args(&prefix)
            .args(["-c", HARNESS, &result_text])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        match command.spawn() {
            Ok(child) => {
                spawned = Some((program, child));
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(program);
            }
            Err(error) => {
                return Err(ToolError::new(format!(
                    "Could not start the Python interpreter '{program}': {error}"
                )));
            }
        }
    }
    let Some((_program, mut child)) = spawned else {
        return Err(no_interpreter_error(&missing));
    };

    // The same job caps as exec_command: an interpreter stuck in user code must
    // not outlive the app (KILL_ON_JOB_CLOSE) or fan out without bound.
    let _tree = ProcessTree::attach(child.id());
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&payload);
    }
    let stderr_reader = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    });

    let status = match child.wait() {
        Ok(status) => status,
        Err(error) => {
            let _ = std::fs::remove_file(&result_path);
            return Err(ToolError::new(format!(
                "Failed to wait for the Python interpreter: {error}"
            )));
        }
    };
    let stderr_bytes = stderr_reader
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let raw = std::fs::read_to_string(&result_path);
    let _ = std::fs::remove_file(&result_path);

    let raw = match raw {
        Ok(text) => text,
        Err(_) => {
            let code_text = status
                .code()
                .map(|code| code.to_string())
                .unwrap_or_else(|| "unknown".to_string());
            let detail = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
            let mut message =
                format!("The Python interpreter did not return a result (exit code {code_text}).");
            if !detail.is_empty() {
                message.push(' ');
                message.push_str(&detail);
            }
            return Err(ToolError::new(message));
        }
    };

    let envelope: Value = serde_json::from_str(&raw)
        .map_err(|error| ToolError::new(format!("Invalid code interpreter result: {error}")))?;
    if envelope.get("ok").and_then(Value::as_bool) == Some(true) {
        let text = envelope
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ToolError::new("The Python interpreter returned a result without text.")
            })?;
        return Ok(ToolOutcome {
            model_text: text.to_string(),
            event_category: None,
            event_title: String::new(),
            details: Value::Null,
            images: Vec::new(),
        });
    }
    let message = envelope
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("The Python interpreter could not serialize the result.");
    Err(ToolError::new(message))
}
