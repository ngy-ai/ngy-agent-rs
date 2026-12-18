//! Foreground command execution, output persistence and the event payload.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;

use super::render::{cap_chars, describe_command, failure, foreground_text};
use super::shell::{read_stream, spawn_shell};
use crate::output_store::{ensure_dir, new_stem, path_text, persist_text, preview};
use crate::token_budget::check_text;
use crate::tools::{ToolEnv, ToolOutcome};

const DETAILS_OUTPUT_CAP_CHARS: usize = 64 * 1024;
const DEFAULT_PREVIEW_CHARS: usize = 2000;

pub(super) fn execute(
    env: &ToolEnv,
    command: &str,
    description: Option<&str>,
    disabled_by_caller: bool,
    timeout_ms: i64,
    cwd: &Path,
) -> ToolOutcome {
    let started = Instant::now();
    let (mut child, stdout_handle, stderr_handle, shell_family, shell_description) =
        match spawn_shell(command, &PathBuf::from(cwd)) {
            Ok(spawned) => spawned,
            Err(error) => {
                return failure(
                    command,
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
                    command,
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
            && let Ok(path) =
                persist_text(directory, &format!("{}.txt", new_stem("")), &stored_text)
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
                && let Ok(path) =
                    persist_text(directory, &format!("{}.txt", new_stem("")), &stored_text)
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
    let title_command = describe_command(command, description);
    let description_text = description.map(str::trim).unwrap_or("").to_string();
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
