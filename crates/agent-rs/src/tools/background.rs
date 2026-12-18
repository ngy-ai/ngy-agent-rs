//! Background commands this run started, and the notification when one ends,
//! from `agent/tools/background.py` and `agent/agent_loop/background_context.py`.
//!
//! A background result never reuses the original tool call id: that call was
//! already answered with a placeholder, and a tool call gets exactly one result.
//! The notification arrives as its own `user` message at the start of the next
//! turn (ADR 0034).

use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::events::EventEmitter;
use crate::tools::process_sessions;

/// How much of the log travels with the notification.
pub const TAIL_CHARS: usize = 600;
/// Long commands would push the exit code off the notification's first line.
pub const LABEL_CHARS: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundCommand {
    pub session_id: String,
    pub pid: u32,
    pub command: String,
    pub description: String,
    pub log_path: String,
    pub tty: bool,
}

/// One command that has ended, in the shape the model reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundResult {
    pub record: BackgroundCommand,
    pub exit_code: Option<i32>,
    pub tail: String,
}

pub fn command_label(command: &str, description: &str) -> String {
    let description = description.trim();
    let text = if !description.is_empty() {
        description
    } else {
        command.trim()
    };
    let first = text.lines().next().unwrap_or("").trim();
    if first.is_empty() {
        "(no command)".to_string()
    } else if first.chars().count() > LABEL_CHARS {
        format!("{}...", first.chars().take(LABEL_CHARS).collect::<String>())
    } else {
        first.to_string()
    }
}

pub fn tail_text(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let Ok(mut file) = std::fs::File::open(Path::new(path)) else {
        return String::new();
    };
    let mut raw = Vec::new();
    if file.read_to_end(&mut raw).is_err() || raw.is_empty() {
        return String::new();
    }
    let start = raw.len().saturating_sub(TAIL_CHARS);
    let text = String::from_utf8_lossy(&raw[start..]).into_owned();
    text.replace("\r\n", "\n").trim().to_string()
}

impl BackgroundResult {
    /// The message body; the loop wraps a batch of these into one user turn.
    pub fn as_notification(&self) -> String {
        let label = command_label(&self.record.command, &self.record.description);
        let exit_text = match self.exit_code {
            Some(code) => format!("exit code {code}"),
            None => "exit code unknown (the session was already closed)".to_string(),
        };
        let output = if self.record.log_path.is_empty() {
            "(not recorded)"
        } else {
            self.record.log_path.as_str()
        };
        let mut lines = vec![
            "<task_notification>".to_string(),
            format!("Background command finished: {label} ({exit_text})"),
            format!(
                "session {} (pid {}); output: {output}",
                self.record.session_id, self.record.pid
            ),
        ];
        if self.tail.is_empty() {
            lines.push("It printed nothing.".to_string());
        } else {
            lines.push(String::new());
            lines.push("Last output:".to_string());
            lines.push(self.tail.clone());
        }
        lines.push("</task_notification>".to_string());
        lines.join("\n")
    }
}

/// The run's ledger: what it started, and what has ended since the last check.
pub struct BackgroundTasks {
    pub task_id: String,
    tracked: Mutex<Vec<BackgroundCommand>>,
}

impl BackgroundTasks {
    pub fn new(task_id: impl Into<String>) -> Self {
        Self {
            task_id: task_id.into(),
            tracked: Mutex::new(Vec::new()),
        }
    }

    /// Start watching one background session (idempotent per session id).
    pub fn track(&self, record: BackgroundCommand) {
        let Ok(mut tracked) = self.tracked.lock() else {
            return;
        };
        if tracked
            .iter()
            .any(|existing| existing.session_id == record.session_id)
        {
            return;
        }
        tracked.push(record);
    }

    /// Finished commands, each reported once; the ledger forgets them.
    pub fn collect(&self) -> Vec<BackgroundResult> {
        let tracked = self
            .tracked
            .lock()
            .map(|tracked| tracked.clone())
            .unwrap_or_default();
        let mut results = Vec::new();
        for record in tracked {
            let task_filter = if self.task_id.is_empty() {
                None
            } else {
                Some(self.task_id.as_str())
            };
            let session = process_sessions::get(&record.session_id, task_filter, None);
            if session.as_ref().is_some_and(|session| session.running()) {
                continue;
            }
            let exit_code = if let Some(session) = session.as_ref() {
                let code = session.exit_code();
                process_sessions::retire(session);
                code
            } else {
                None
            };
            if let Ok(mut tracked) = self.tracked.lock() {
                tracked.retain(|item| item.session_id != record.session_id);
            }
            results.push(BackgroundResult {
                tail: tail_text(&record.log_path),
                record,
                exit_code,
            });
        }
        results
    }

    pub fn pending(&self) -> usize {
        self.tracked
            .lock()
            .map(|tracked| tracked.len())
            .unwrap_or(0)
    }
}

/// Append one user message with every finished command; returns how many.
/// Called before the request is built, so the report is part of the context the
/// model answers from rather than something it discovers a turn later.
pub fn inject_background_results(
    messages: &mut Vec<Value>,
    background: Option<&BackgroundTasks>,
    emitter: &EventEmitter,
    step: usize,
) -> usize {
    let Some(background) = background else {
        return 0;
    };
    let results = background.collect();
    if results.is_empty() {
        return 0;
    }
    let content = results
        .iter()
        .map(BackgroundResult::as_notification)
        .collect::<Vec<_>>()
        .join("\n\n");
    messages.push(json!({"role": "user", "content": content}));
    emitter.debug(
        "Background command finished",
        json!({
            "step": step,
            "count": results.len(),
            "commands": results
                .iter()
                .map(|result| json!({
                    "session_id": result.record.session_id,
                    "pid": result.record.pid,
                    "command": result.record.command,
                    "description": result.record.description,
                    "exit_code": result.exit_code,
                    "log_path": result.record.log_path,
                }))
                .collect::<Vec<_>>(),
        }),
    );
    results.len()
}
