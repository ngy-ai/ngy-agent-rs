//! `exec_command(run_in_background=True)`: register a live session and report
//! its pid, session id and log path.

use std::path::Path;
use std::time::Instant;

use chrono::Utc;
use serde_json::{Value, json};

use super::render::{describe_command, failure};
use super::shell::shell_candidates;
use crate::output_store::{ensure_dir, new_stem, path_text};
use crate::tools::ToolEnv;
use crate::tools::ToolOutcome;
use crate::tools::background::BackgroundCommand;
use crate::tools::process_sessions::{self, BackgroundStartError, SessionMeta};

pub(super) fn execute(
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
    let description_text = description.map(str::trim).unwrap_or("").to_string();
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
        format!("exec_command : {}", describe_command(command, description)),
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
