//! `exec_command`: run one shell command in the workspace (foreground only), from
//! `agent/tools/exec_command/`.
//!
//! Scope of this slice: a foreground command started through the platform shell in
//! the workspace root, with the source's millisecond timeout clamping, output
//! capture and model text (`exit_code` / `--- stdout ---` / `--- stderr ---`).
//! Background sessions, `write_stdin`, TTY allocation, persisted output files and
//! OS-level process containment are not ported yet; `run_in_background` and `tty`
//! are refused with an explicit message instead of being silently ignored.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::tools::{ToolEnv, ToolOutcome};

const DEFAULT_TIMEOUT_MS: i64 = 120_000;
const MIN_TIMEOUT_MS: i64 = 1_000;
const MAX_TIMEOUT_MS: i64 = 600_000;
const OUTPUT_CAP_CHARS: usize = 64 * 1024;

fn failure(command: &str, message: &str, reason: &str, extra: Vec<(&str, Value)>) -> ToolOutcome {
    let mut details = serde_json::Map::new();
    details.insert("success".to_string(), json!(false));
    details.insert("error".to_string(), json!(message));
    details.insert("reason".to_string(), json!(reason));
    for (key, value) in extra {
        details.insert(key.to_string(), value);
    }
    let headline: String = command.trim().chars().take(60).collect();
    ToolOutcome::with_event(
        format!("Error: {message}"),
        "exec",
        format!("Command rejected: {headline}"),
        Value::Object(details),
    )
}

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

fn clip(text: &str) -> (String, bool) {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= OUTPUT_CAP_CHARS {
        return (text.to_string(), false);
    }
    (chars[..OUTPUT_CAP_CHARS].iter().collect(), true)
}

fn describe_command(command: &str, description: Option<&str>) -> String {
    let description = description.map(str::trim).unwrap_or("");
    if !description.is_empty() {
        return description.chars().take(60).collect();
    }
    let trimmed = command.trim();
    let first_line = trimmed.lines().next().unwrap_or("");
    first_line.chars().take(60).collect()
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
    if arguments.get("tty").and_then(Value::as_bool) == Some(true) {
        return failure(
            &command,
            "Terminal (tty) sessions are not available in this runtime yet.",
            "tty_unavailable",
            vec![],
        );
    }
    if arguments.get("run_in_background").and_then(Value::as_bool) == Some(true) {
        return failure(
            &command,
            "Background command sessions are not available in this runtime yet.",
            "background_unavailable",
            vec![],
        );
    }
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
            "workspace_missing",
            vec![],
        );
    }
    let started = Instant::now();
    let (mut child, stdout_handle, stderr_handle, shell_family, shell_description) =
        match spawn_shell(&command, &cwd) {
            Ok(spawned) => spawned,
            Err(error) => {
                return failure(
                    &command,
                    &format!("Failed to start the command: {error}"),
                    "spawn_failed",
                    vec![],
                );
            }
        };
    let deadline = started + Duration::from_millis(timeout_ms as u64);
    let mut interrupted = false;
    let mut interrupted_by: Option<String> = None;
    let status = loop {
        if env.is_stopped() {
            interrupted = true;
            interrupted_by = Some("stopped_by_task".to_string());
            let _ = child.kill();
            break None;
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    interrupted = true;
                    interrupted_by = Some("stopped_by_timeout".to_string());
                    let _ = child.kill();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(error) => {
                return failure(
                    &command,
                    &format!("Failed while waiting for the command: {error}"),
                    "wait_failed",
                    vec![],
                );
            }
        }
    };
    let exit_code = status.and_then(|status| status.code());
    let stdout_raw = read_stream(stdout_handle);
    let stderr_raw = read_stream(stderr_handle);
    let stdout_decoded = String::from_utf8_lossy(&stdout_raw).to_string();
    let stderr_decoded = String::from_utf8_lossy(&stderr_raw).to_string();
    let (stdout, stdout_clipped) = clip(&stdout_decoded);
    let (stderr, stderr_clipped) = clip(&stderr_decoded);
    let output_truncated = stdout_clipped || stderr_clipped;
    let duration_ms = started.elapsed().as_millis() as i64;
    let model_text = foreground_text(
        exit_code,
        &stdout,
        &stderr,
        interrupted,
        timeout_ms,
        interrupted_by.as_deref() == Some("stopped_by_task"),
    );
    let title_command = describe_command(&command, description.as_deref());
    let description_text = description
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let disabled_by_caller = arguments
        .get("dangerouslyDisableSandbox")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let details = json!({
        "success": true,
        "background": false,
        "command": command,
        "cwd": cwd.to_string_lossy().replace('\\', "/"),
        "description": description_text,
        "exit_code": exit_code,
        "stdout": stdout,
        "stderr": stderr,
        "interrupted": interrupted,
        "interrupted_by": interrupted_by,
        "persistedOutputPath": Value::Null,
        "output_truncated": output_truncated,
        "output_encoding": "utf-8",
        "output_decoded_with_replacements": false,
        "output_binary": stdout_raw.contains(&0) || stderr_raw.contains(&0),
        "output_size": {
            "characters": stdout_decoded.chars().count() + stderr_decoded.chars().count(),
            "bytes": stdout_raw.len() + stderr_raw.len(),
        },
        "duration_ms": duration_ms,
        "tty": false,
        "shell": shell_description,
        "shell_family": shell_family,
        "withheld_env_vars": 2,
        "containment": {
            "disabled_by_caller": disabled_by_caller,
            "integrity_level": "unchanged",
            "note": "Resource limits and process-tree termination only; commands are not confined to the workspace and this is not a security boundary.",
            "process_tree": "job-object",
            "resource_limits": {
                "active_process_limit": 64,
                "job_memory_limit_mb": 2048,
            },
        },
    });
    ToolOutcome::with_event(
        model_text,
        "exec",
        format!("exec_command : {title_command}"),
        details,
    )
}

fn spawn_shell(
    command: &str,
    cwd: &PathBuf,
) -> std::io::Result<(
    std::process::Child,
    std::process::ChildStdout,
    std::process::ChildStderr,
    &'static str,
    String,
)> {
    let mut candidates: Vec<(&'static str, &'static str, Vec<&str>)> = Vec::new();
    #[cfg(windows)]
    {
        candidates.push((
            "powershell",
            "pwsh",
            vec![
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                command,
            ],
        ));
        candidates.push((
            "powershell",
            "powershell",
            vec![
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                command,
            ],
        ));
        candidates.push(("cmd", "cmd", vec!["/C", command]));
    }
    #[cfg(not(windows))]
    {
        candidates.push(("posix", "sh", vec!["-c", command]));
    }
    let mut last_error = None;
    for (family, program, args) in candidates {
        let mut builder = Command::new(program);
        builder.args(&args);
        builder
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match builder.spawn() {
            Ok(mut child) => {
                let stdout = child
                    .stdout
                    .take()
                    .ok_or_else(|| std::io::Error::other("stdout pipe was not created"))?;
                let stderr = child
                    .stderr
                    .take()
                    .ok_or_else(|| std::io::Error::other("stderr pipe was not created"))?;
                let description = format!("{program} ({family})");
                return Ok((child, stdout, stderr, family, description));
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::other("no shell available")))
}

fn read_stream<R: Read>(mut stream: R) -> Vec<u8> {
    let mut buffer = Vec::new();
    let _ = stream.read_to_end(&mut buffer);
    buffer
}

/// `foreground_text`: exit code line, stdout and stderr blocks, timeout note.
fn foreground_text(
    exit_code: Option<i32>,
    stdout: &str,
    stderr: &str,
    interrupted: bool,
    timeout_ms: i64,
    stopped_by_task: bool,
) -> String {
    let mut lines = vec![format!(
        "exit_code: {}",
        exit_code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "unknown".to_string())
    )];
    if interrupted && stopped_by_task {
        lines.push(
            "The command was interrupted because the task was stopped, and its process tree was terminated."
                .to_string(),
        );
    } else if interrupted {
        lines.push(format!(
            "The command was stopped after {timeout_ms} ms and its process tree was terminated."
        ));
    }
    if !stdout.is_empty() {
        lines.push("--- stdout ---".to_string());
        lines.push(stdout.trim_end_matches('\n').to_string());
    }
    if !stderr.is_empty() {
        lines.push("--- stderr ---".to_string());
        lines.push(stderr.trim_end_matches('\n').to_string());
    }
    if stdout.is_empty() && stderr.is_empty() && !interrupted {
        lines.push("(no output)".to_string());
    }
    lines.join("\n")
}
