//! Foreground command execution, output persistence and the event payload.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::render::{cap_chars, describe_command, failure, foreground_text};
use super::shell::{full_argv, read_stream, shell_candidates, spawn_shell};
use crate::output_store::{ensure_dir, new_stem, path_text, persist_text, preview};
use crate::text_encoding::{decode_capture, looks_binary};
use crate::token_budget::check_text_for;
use crate::tools::process_group::ProcessTree;
use crate::tools::pty::{PtyError, PtyProcess, PtySink, normalize_line_endings};
use crate::tools::{ToolEnv, ToolOutcome};

const DETAILS_OUTPUT_CAP_CHARS: usize = 64 * 1024;
const DEFAULT_PREVIEW_CHARS: usize = 2000;
const STOP_GRACE: Duration = Duration::from_secs(3);
const STOP_POLL: Duration = Duration::from_millis(250);
const WAIT_SLICE: Duration = Duration::from_millis(25);

struct RunOutput {
    exit_code: Option<i32>,
    stdout_raw: Vec<u8>,
    stderr_raw: Vec<u8>,
    interrupted: bool,
    interrupted_by: Option<String>,
    shell_family: &'static str,
    shell_description: String,
    containment: Value,
    tty: bool,
}

pub(super) fn execute(
    env: &ToolEnv,
    command: &str,
    description: Option<&str>,
    disabled_by_caller: bool,
    timeout_ms: i64,
    cwd: &Path,
    tty: bool,
    child_env: &HashMap<String, String>,
    withheld_env_vars: usize,
) -> ToolOutcome {
    let started = Instant::now();
    let run = if tty {
        match run_tty(command, cwd, child_env, timeout_ms, disabled_by_caller, env) {
            Ok(output) => output,
            Err(error) => return failure(command, &error.message, error.reason, vec![]),
        }
    } else {
        match run_pipe(command, cwd, child_env, timeout_ms, disabled_by_caller, env) {
            Ok(output) => output,
            Err((message, reason)) => return failure(command, &message, reason, vec![]),
        }
    };

    let (stdout_decoded, stdout_encoding, stdout_replaced) = decode_capture(&run.stdout_raw);
    let (stderr_decoded, stderr_encoding, stderr_replaced) = decode_capture(&run.stderr_raw);
    let display_stdout = if run.tty {
        normalize_line_endings(&stdout_decoded)
    } else {
        stdout_decoded.clone()
    };
    let display_stderr = if run.tty {
        normalize_line_endings(&stderr_decoded)
    } else {
        stderr_decoded.clone()
    };
    let binary = looks_binary(&run.stdout_raw) || looks_binary(&run.stderr_raw);
    let duration_ms = started.elapsed().as_millis() as i64;
    let stopped_by_task = run.interrupted_by.as_deref() == Some("task_stop");
    let display_text = foreground_text(
        run.exit_code,
        &display_stdout,
        &display_stderr,
        run.interrupted,
        timeout_ms,
        stopped_by_task,
    );
    let stored_text = if run.tty {
        foreground_text(
            run.exit_code,
            &stdout_decoded,
            &stderr_decoded,
            run.interrupted,
            timeout_ms,
            stopped_by_task,
        )
    } else {
        display_text.clone()
    };
    let combined = if !display_stdout.is_empty() && !display_stderr.is_empty() {
        format!("{display_stdout}\n{display_stderr}")
    } else if !display_stdout.is_empty() {
        display_stdout.clone()
    } else {
        display_stderr.clone()
    };
    let directory = ensure_dir(&env.output_directory()).ok();
    let mut persisted_path: Option<String> = None;
    let mut stdout_for_details = stdout_decoded.clone();
    let mut stderr_for_details = stderr_decoded.clone();
    let mut output_truncated = false;
    let exit_text = run
        .exit_code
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
            run.stdout_raw.len()
        );
        if run.interrupted {
            text = format!("The command was stopped after {timeout_ms} ms.\n{text}");
        }
        stdout_for_details.clear();
        stderr_for_details.clear();
        output_truncated = true;
        text
    } else {
        let report = check_text_for(&combined, env.max_tokens, &env.provider, &env.model);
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
            stdout_for_details = preview(&display_stdout, DEFAULT_PREVIEW_CHARS);
            stderr_for_details = preview(&display_stderr, DEFAULT_PREVIEW_CHARS);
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
        "exit_code": run.exit_code,
        "stdout": stdout,
        "stderr": stderr,
        "interrupted": run.interrupted,
        "interrupted_by": run.interrupted_by,
        "persistedOutputPath": persisted_path,
        "output_truncated": output_truncated,
        "output_encoding": if stdout_encoding != "utf-8" { stdout_encoding } else { stderr_encoding },
        "output_decoded_with_replacements": stdout_replaced || stderr_replaced,
        "output_binary": binary,
        "output_size": {
            "characters": combined.chars().count(),
            "bytes": combined.len(),
        },
        "duration_ms": duration_ms,
        "tty": run.tty,
        "shell": run.shell_description,
        "shell_family": run.shell_family,
        "withheld_env_vars": withheld_env_vars,
        "containment": run.containment,
    });
    ToolOutcome::with_event(
        model_text,
        "exec",
        format!("exec_command : {title_command}"),
        details,
    )
}

fn run_pipe(
    command: &str,
    cwd: &Path,
    env: &HashMap<String, String>,
    timeout_ms: i64,
    disabled_by_caller: bool,
    tool_env: &ToolEnv,
) -> Result<RunOutput, (String, &'static str)> {
    let (mut child, stdout_handle, stderr_handle, shell_family, shell_description) =
        spawn_shell(command, &PathBuf::from(cwd), env).map_err(|error| {
            (
                format!("Failed to start the command: {error}"),
                "spawn_failed",
            )
        })?;
    let mut tree = ProcessTree::attach(child.id());
    let stdout_thread = std::thread::spawn(move || read_stream(stdout_handle));
    let stderr_thread = std::thread::spawn(move || read_stream(stderr_handle));
    let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
    let mut interrupted_by: Option<String> = None;
    let mut status: Option<ExitStatus> = None;
    loop {
        if tool_env.is_stopped() {
            interrupted_by = Some("task_stop".to_string());
            break;
        }
        match child.try_wait() {
            Ok(Some(found)) => {
                status = Some(found);
                break;
            }
            Ok(None) => {}
            Err(error) => {
                if !tree.stop() {
                    let _ = child.kill();
                }
                let _ = wait_for_exit(&mut child, STOP_GRACE);
                if !tree.kill() {
                    let _ = child.kill();
                }
                let _ = wait_for_exit(&mut child, STOP_GRACE);
                return Err((
                    format!("Failed while waiting for the command: {error}"),
                    "wait_failed",
                ));
            }
        }
        if Instant::now() >= deadline {
            interrupted_by = Some("timeout".to_string());
            break;
        }
        std::thread::sleep(WAIT_SLICE);
    }
    if interrupted_by.is_some() {
        if !tree.stop() {
            let _ = child.kill();
        }
        let mut waited = wait_for_exit(&mut child, STOP_GRACE);
        if waited.is_none() {
            if !tree.kill() {
                let _ = child.kill();
            }
            waited = wait_for_exit(&mut child, STOP_GRACE);
        }
        status = waited;
        // A descendant that kept a pipe open would stall the reader joins;
        // an interrupted command's whole tree is gone by contract.
        if !tree.kill() {
            let _ = child.kill();
        }
    }
    let stdout_raw = stdout_thread.join().unwrap_or_default();
    let stderr_raw = stderr_thread.join().unwrap_or_default();
    let containment = tree.containment_report(disabled_by_caller);
    tree.release();
    Ok(RunOutput {
        exit_code: status.and_then(exit_code_of),
        stdout_raw,
        stderr_raw,
        interrupted: interrupted_by.is_some(),
        interrupted_by,
        shell_family,
        shell_description,
        containment,
        tty: false,
    })
}

fn run_tty(
    command: &str,
    cwd: &Path,
    env: &HashMap<String, String>,
    timeout_ms: i64,
    disabled_by_caller: bool,
    tool_env: &ToolEnv,
) -> Result<RunOutput, PtyError> {
    let mut last_error = None;
    for (family, program, args) in shell_candidates(command) {
        let argv = full_argv(program, &args);
        let sink = PtySink::memory();
        match PtyProcess::spawn(&argv, cwd, env, sink) {
            Ok(pty) => {
                return Ok(finish_tty(
                    pty,
                    timeout_ms,
                    disabled_by_caller,
                    tool_env,
                    family,
                    format!("{program} ({family})"),
                ));
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or(PtyError {
        message: "no shell available".to_string(),
        reason: "tty_spawn_failed",
    }))
}

fn finish_tty(
    pty: PtyProcess,
    timeout_ms: i64,
    disabled_by_caller: bool,
    tool_env: &ToolEnv,
    shell_family: &'static str,
    shell_description: String,
) -> RunOutput {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
    let mut interrupted_by: Option<String> = None;
    loop {
        if tool_env.is_stopped() {
            interrupted_by = Some("task_stop".to_string());
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            interrupted_by = Some("timeout".to_string());
            break;
        }
        if pty.wait_timeout(remaining.min(STOP_POLL)) {
            break;
        }
    }
    if interrupted_by.is_some() {
        pty.stop();
        if !pty.wait_timeout(STOP_GRACE) {
            pty.kill();
            pty.wait_timeout(STOP_GRACE);
        }
    }
    let exit_code = pty.poll();
    let containment = pty.containment_report(disabled_by_caller);
    pty.release();
    let stdout_raw = pty.sink().bytes();
    RunOutput {
        exit_code,
        stdout_raw,
        stderr_raw: Vec::new(),
        interrupted: interrupted_by.is_some(),
        interrupted_by,
        shell_family,
        shell_description,
        containment,
        tty: true,
    }
}

fn wait_for_exit(child: &mut std::process::Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {}
            Err(_) => return None,
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(WAIT_SLICE);
    }
}

fn exit_code_of(status: ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .or_else(|| status.signal().map(|signal| -signal))
    }
    #[cfg(not(unix))]
    {
        status.code()
    }
}
