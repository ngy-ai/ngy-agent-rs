//! Model-facing text and structured rejection payloads for `exec_command`.

use serde_json::{Value, json};

use crate::tools::ToolOutcome;

pub(super) fn failure(
    command: &str,
    message: &str,
    reason: &str,
    extra: Vec<(&str, Value)>,
) -> ToolOutcome {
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

pub(super) fn cap_chars(text: &str, limit: usize) -> (String, bool) {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= limit {
        return (text.to_string(), false);
    }
    (chars[..limit].iter().collect(), true)
}

pub(super) fn describe_command(command: &str, description: Option<&str>) -> String {
    let description = description.map(str::trim).unwrap_or("");
    if !description.is_empty() {
        return description.chars().take(60).collect();
    }
    let trimmed = command.trim();
    let first_line = trimmed.lines().next().unwrap_or("");
    first_line.chars().take(60).collect()
}

/// `foreground_text`: exit code line, stdout and stderr blocks, timeout note.
pub(super) fn foreground_text(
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
