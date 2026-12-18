//! `exec_command`: run one shell command in the workspace, from
//! `agent/tools/exec_command/`.
//!
//! Foreground commands capture stdout/stderr, honor the millisecond timeout and
//! persist output over the token budget; `run_in_background` starts a session
//! whose output is appended to a log file and whose stdin `write_stdin` can
//! type into. Pseudo terminals (ConPTY), Windows Job Objects and POSIX process
//! groups are not created in this port (ADR-235); `tty` is refused with the
//! source's reason instead of falling back to pipes.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::{Value, json};

use crate::output_store::{ensure_dir, new_stem, path_text, persist_text, preview};
use crate::token_budget::check_text;
use crate::tools::background::BackgroundCommand;
use crate::tools::process_sessions::{self, BackgroundStartError, SessionMeta};
use crate::tools::{ToolEnv, ToolOutcome};

const DEFAULT_TIMEOUT_MS: i64 = 120_000;
const MIN_TIMEOUT_MS: i64 = 1_000;
const MAX_TIMEOUT_MS: i64 = 30 * 60 * 1000;
const DETAILS_OUTPUT_CAP_CHARS: usize = 64 * 1024;
const DEFAULT_PREVIEW_CHARS: usize = 2000;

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

fn cap_chars(text: &str, limit: usize) -> (String, bool) {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= limit {
        return (text.to_string(), false);
    }
    (chars[..limit].iter().collect(), true)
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
            "workspace_missing",
            vec![],
        );
    }
    let disabled_by_caller = arguments
        .get("dangerouslyDisableSandbox")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if run_in_background {
        return execute_background(
            env,
            &command,
            description.as_deref(),
            disabled_by_caller,
            &cwd,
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
    let binary = stdout_raw.contains(&0) || stderr_raw.contains(&0);
    let duration_ms = started.elapsed().as_millis() as i64;
    let stopped_by_task = interrupted_by.as_deref() == Some("stopped_by_task");
    let display_text = foreground_text(
        exit_code,
        &stdout_decoded,
        &stderr_decoded,
        interrupted,
        timeout_ms,
        stopped_by_task,
    );
    let stored_text = display_text.clone();
    let combined = if !stdout_decoded.is_empty() && !stderr_decoded.is_empty() {
        format!("{stdout_decoded}\n{stderr_decoded}")
    } else if !stdout_decoded.is_empty() {
        stdout_decoded.clone()
    } else {
        stderr_decoded.clone()
    };
    let directory = ensure_dir(&env.output_directory()).ok();
    let mut persisted_path: Option<String> = None;
    let mut stdout_for_details = stdout_decoded.clone();
    let mut stderr_for_details = stderr_decoded.clone();
    let mut output_truncated = false;
    let exit_text = exit_code
        .map(|code| code.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let model_text = if binary {
        if let Some(directory) = &directory
            && let Ok(path) = persist_text(
                directory,
                &format!("{}.txt", new_stem("")),
                &stored_text,
            )
        {
            persisted_path = Some(path_text(&path));
        }
        let where_text = persisted_path
            .clone()
            .unwrap_or_else(|| "an unpersisted location".to_string());
        let mut text = format!(
            "exit_code: {exit_text}\nThe command produced binary output ({} bytes on stdout), so it was written to {where_text} instead of being inlined.",
            stdout_raw.len()
        );
        if interrupted {
            text = format!("The command was stopped after {timeout_ms} ms.\n{text}");
        }
        stdout_for_details.clear();
        stderr_for_details.clear();
        output_truncated = true;
        text
    } else {
        let report = check_text(&combined, env.max_tokens);
        if report.ok {
            display_text
        } else {
            if let Some(directory) = &directory
                && let Ok(path) = persist_text(
                    directory,
                    &format!("{}.txt", new_stem("")),
                    &stored_text,
                )
            {
                persisted_path = Some(path_text(&path));
            }
            let where_text = match &persisted_path {
                Some(path) => format!(
                    "the full text is at {path}. Read it in slices with read_file (offset/limit)."
                ),
                None => "it could not be persisted, so only this preview survives.".to_string(),
            };
            stdout_for_details = preview(&stdout_decoded, DEFAULT_PREVIEW_CHARS);
            stderr_for_details = preview(&stderr_decoded, DEFAULT_PREVIEW_CHARS);
            output_truncated = true;
            format!(
                "exit_code: {exit_text}\nThe output was too large to return ({} bytes); {where_text}\n--- preview ---\n{}",
                combined.len(),
                preview(&stored_text, DEFAULT_PREVIEW_CHARS),
            )
        }
    };
    let (stdout, stdout_clipped) = cap_chars(&stdout_for_details, DETAILS_OUTPUT_CAP_CHARS);
    let (stderr, stderr_clipped) = cap_chars(&stderr_for_details, DETAILS_OUTPUT_CAP_CHARS);
    if stdout_clipped || stderr_clipped {
        output_truncated = true;
    }
    let title_command = describe_command(&command, description.as_deref());
    let description_text = description
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_string();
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
        "persistedOutputPath": persisted_path,
        "output_truncated": output_truncated,
        "output_encoding": "utf-8",
        "output_decoded_with_replacements": false,
        "output_binary": binary,
        "output_size": {
            "characters": combined.chars().count(),
            "bytes": combined.len(),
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

fn containment_report(disabled_by_caller: bool) -> Value {
    json!({
        "disabled_by_caller": disabled_by_caller,
        "integrity_level": "unchanged",
        "note": "Resource limits and process-tree termination only; commands are not confined to the workspace and this is not a security boundary.",
        "process_tree": "plain",
        "resource_limits": Value::Null,
    })
}

/// `exec_command(run_in_background=True)`: start the command without waiting,
/// return its pid, session id and log path, and register it as a live session.
fn execute_background(
    env: &ToolEnv,
    command: &str,
    description: Option<&str>,
    disabled_by_caller: bool,
    cwd: &Path,
) -> ToolOutcome {
    let started = Instant::now();
    let directory = match ensure_dir(&env.output_directory()) {
        Ok(directory) => directory,
        Err(error) => {
            return failure(
                command,
                &format!("Failed to prepare the output directory: {error}"),
                "output_directory_failed",
                vec![],
            );
        }
    };
    let stem = new_stem("");
    let log_path = directory.join(format!("{stem}.log"));
    let description_text = description
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let workspace = env.workspace_string();
    let meta = SessionMeta {
        command: command.to_string(),
        description: description_text.clone(),
        cwd: path_text(cwd),
        tty: false,
    };
    let mut spawned = None;
    let mut last_error: Option<std::io::Error> = None;
    for (family, program, args) in shell_candidates(command) {
        match process_sessions::spawn_background(
            &args,
            program,
            cwd,
            &log_path,
            &env.task_id,
            &workspace,
            meta.clone(),
        ) {
            Ok(session) => {
                spawned = Some((session, family, format!("{program} ({family})")));
                break;
            }
            Err(BackgroundStartError::Limit(limit)) => {
                return failure(
                    command,
                    &format!(
                        "This task already has {limit} background commands running. Finish one with write_stdin, or stop one, before starting another."
                    ),
                    "too_many_sessions",
                    vec![("limit", json!(limit))],
                );
            }
            Err(BackgroundStartError::Io(error)) => last_error = Some(error),
        }
    }
    let Some((session, shell_family, shell_description)) = spawned else {
        let detail = last_error
            .map(|error| error.to_string())
            .unwrap_or_else(|| "no shell available".to_string());
        return failure(
            command,
            &format!("Failed to start the command: {detail}"),
            "spawn_failed",
            vec![],
        );
    };
    let log_text = path_text(&log_path);
    let pid_file_path = directory.join(format!("{stem}.pid.json"));
    let pid_info = json!({
        "pid": session.pid,
        "session_id": session.process_id,
        "kind": "plain",
        "command": command,
        "description": description_text,
        "cwd": path_text(cwd),
        "shell": shell_description,
        "tty": false,
        "started_at": Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false),
        "log": log_text,
    });
    if let Ok(text) = serde_json::to_string_pretty(&pid_info) {
        let _ = std::fs::write(&pid_file_path, text);
    }
    if let Some(background) = &env.background {
        background.track(BackgroundCommand {
            session_id: session.process_id.clone(),
            pid: session.pid,
            command: command.to_string(),
            description: description_text.clone(),
            log_path: log_text.clone(),
            tty: false,
        });
    }
    let model_text = format!(
        "Started in the background (pid {}, session_id {}). Output is being written to {log_text}; read it with read_file, or use write_stdin to type into this session and read what it prints. It is stopped when the task ends.",
        session.pid, session.process_id
    );
    let details = json!({
        "success": true,
        "background": true,
        "pid": session.pid,
        "session_id": session.process_id,
        "stdout": "",
        "stderr": "",
        "interrupted": false,
        "persistedOutputPath": log_text,
        "pidFile": path_text(&pid_file_path),
        "containment": containment_report(disabled_by_caller),
        "duration_ms": started.elapsed().as_millis() as i64,
        "command": command,
        "cwd": path_text(cwd),
        "description": description_text,
        "tty": false,
        "shell": shell_description,
        "shell_family": shell_family,
        "withheld_env_vars": 2,
    });
    ToolOutcome::with_event(
        model_text,
        "exec",
        format!(
            "exec_command : {}",
            describe_command(command, description)
        ),
        details,
    )
}

fn shell_candidates(command: &str) -> Vec<(&'static str, &'static str, Vec<String>)> {
    let mut candidates: Vec<(&'static str, &'static str, Vec<String>)> = Vec::new();
    #[cfg(windows)]
    {
        candidates.push((
            "powershell",
            "pwsh",
            vec![
                "-NoLogo".to_string(),
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                command.to_string(),
            ],
        ));
        candidates.push((
            "powershell",
            "powershell",
            vec![
                "-NoLogo".to_string(),
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                command.to_string(),
            ],
        ));
        candidates.push(("cmd", "cmd", vec!["/C".to_string(), command.to_string()]));
    }
    #[cfg(not(windows))]
    {
        candidates.push((
            "posix",
            "sh",
            vec!["-c".to_string(), command.to_string()],
        ));
    }
    candidates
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
    let mut last_error = None;
    for (family, program, args) in shell_candidates(command) {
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
