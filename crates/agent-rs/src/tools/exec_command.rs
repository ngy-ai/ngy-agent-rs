//! `exec_command`: run one shell command in the workspace, from
//! `agent/tools/exec_command/`.
//!
//! Foreground commands capture stdout/stderr, honor the millisecond timeout and
//! persist output over the token budget; `run_in_background` starts a session
//! whose output is appended to a log file and whose stdin `write_stdin` can
//! type into. `tty` attaches either path to a pseudo terminal (ConPTY on
//! Windows, `openpty` on POSIX) and never silently falls back to pipes; every
//! command is held in a Windows Job Object or a POSIX process group so the
//! whole tree can be stopped.

mod background;
mod foreground;
mod render;
mod shell;

use std::path::Path;

use serde_json::{Value, json};

use crate::tools::{ToolEnv, ToolOutcome};

use render::failure;

const DEFAULT_TIMEOUT_MS: i64 = 120_000;
const MIN_TIMEOUT_MS: i64 = 1_000;
const MAX_TIMEOUT_MS: i64 = 30 * 60 * 1000;

fn normalize_timeout(raw: Option<&Value>) -> Result<i64, String> {
    let Some(value) = raw else {
        return Ok(DEFAULT_TIMEOUT_MS);
    };
    if value.is_null() {
        return Ok(DEFAULT_TIMEOUT_MS);
    }
    match value.as_f64() {
        Some(number) if value.is_number() => {
            Ok((number as i64).clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS))
        }
        _ => Err("'timeout' must be a number of milliseconds.".to_string()),
    }
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> ToolOutcome {
    let command = match arguments.get("command") {
        Some(Value::String(text)) if !text.trim().is_empty() => text.clone(),
        Some(Value::String(_)) => {
            return failure(
                "",
                "'command' must be a non-empty string.",
                "invalid_argument",
                vec![("argument", json!("command"))],
            );
        }
        Some(other) => {
            let headline = other.as_str().unwrap_or("");
            return failure(
                headline,
                "'command' must be a string.",
                "invalid_argument",
                vec![("argument", json!("command"))],
            );
        }
        None => {
            return failure(
                "",
                "'command' is required.",
                "invalid_argument",
                vec![("argument", json!("command"))],
            );
        }
    };
    let description = match arguments.get("description") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => {
            return failure(
                &command,
                "'description' must be a string.",
                "invalid_argument",
                vec![("argument", json!("description"))],
            );
        }
    };
    for (flag, name) in [
        ("run_in_background", "run_in_background"),
        ("tty", "tty"),
        ("dangerouslyDisableSandbox", "dangerouslyDisableSandbox"),
    ] {
        if let Some(value) = arguments.get(flag) {
            if !value.is_null() && !value.is_boolean() {
                return failure(
                    &command,
                    &format!("'{name}' must be a boolean."),
                    "invalid_argument",
                    vec![("argument", json!(name))],
                );
            }
        }
    }
    let use_tty = arguments.get("tty").and_then(Value::as_bool) == Some(true);
    if use_tty {
        if let Err(error) = crate::tools::pty::availability() {
            let platform = if cfg!(windows) { "nt" } else { "posix" };
            return failure(
                &command,
                &error.message,
                error.reason,
                vec![("platform", json!(platform))],
            );
        }
    }
    let run_in_background =
        arguments.get("run_in_background").and_then(Value::as_bool) == Some(true);
    let timeout_ms = match normalize_timeout(arguments.get("timeout")) {
        Ok(value) => value,
        Err(message) => {
            return failure(
                &command,
                &message,
                "invalid_argument",
                vec![("argument", json!("timeout"))],
            );
        }
    };
    let cwd = match &env.access.workspace {
        Some(root) => root.clone(),
        None => crate::file_access::default_workspace_root(true),
    };
    if !cwd.is_dir() {
        return failure(
            &command,
            "The workspace root does not exist, so the command has nowhere to start.",
            "missing_workspace",
            vec![],
        );
    }
    let disabled_by_caller = arguments
        .get("dangerouslyDisableSandbox")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (child_env, withheld_env_vars) = crate::tools::process_group::child_env();
    if run_in_background {
        return execute_background(
            env,
            &command,
            description.as_deref(),
            disabled_by_caller,
            &cwd,
            use_tty,
            &child_env,
            withheld_env_vars,
        );
    }
    foreground::execute(
        env,
        &command,
        description.as_deref(),
        disabled_by_caller,
        timeout_ms,
        &cwd,
        use_tty,
        &child_env,
        withheld_env_vars,
    )
}

fn execute_background(
    env: &ToolEnv,
    command: &str,
    description: Option<&str>,
    disabled_by_caller: bool,
    cwd: &Path,
    tty: bool,
    child_env: &std::collections::HashMap<String, String>,
    withheld_env_vars: usize,
) -> ToolOutcome {
    background::execute(
        env,
        command,
        description,
        disabled_by_caller,
        cwd,
        tty,
        child_env,
        withheld_env_vars,
    )
}
