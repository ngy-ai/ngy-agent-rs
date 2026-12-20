//! `write_stdin`: type into a background command session and read what it
//! prints, from `agent/tools/write_stdin/`.
//!
//! `session_id` is a capability: a session owned by another task or workspace
//! is answered exactly like an unknown one. The result says whether the command
//! is still running (it prints a session_id) or has finished (it prints an
//! exit_code); a finished session cannot be reused.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::output_store::{ensure_dir, new_stem, path_text, persist_text, preview};
use crate::token_budget::{check_text_for, resolve_max_tokens};
use crate::tools::process_sessions;
use crate::tools::{ToolEnv, ToolOutcome};

pub const DEFAULT_YIELD_MS: i64 = 250;
pub const POLL_MIN_YIELD_MS: i64 = 5_000;
pub const POLL_MAX_YIELD_MS: i64 = 300_000;
pub const WRITE_MAX_YIELD_MS: i64 = 30_000;
pub const DEFAULT_MAX_OUTPUT_TOKENS: i64 = 10_000;
/// A write of exactly this character means "interrupt", not "input".
pub const CTRL_C: &str = "\u{3}";
/// How often the wait loop checks for new output or an exited process.
pub const POLL_INTERVAL: Duration = Duration::from_millis(50);
pub const DEFAULT_PREVIEW_CHARS: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteStdinError {
    pub message: String,
    pub reason: &'static str,
    pub details: Vec<(&'static str, Value)>,
}

impl WriteStdinError {
    fn new(
        message: impl Into<String>,
        reason: &'static str,
        details: Vec<(&'static str, Value)>,
    ) -> Self {
        Self {
            message: message.into(),
            reason,
            details,
        }
    }
}

pub fn as_chars(value: Option<&Value>) -> Result<String, WriteStdinError> {
    match value {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(text)) => Ok(text.clone()),
        Some(_) => Err(WriteStdinError::new(
            "'chars' must be a string.",
            "invalid_argument",
            vec![("argument", json!("chars"))],
        )),
    }
}

/// Clamp the wait so a poll is patient and a write stays responsive.
pub fn effective_yield_ms(value: Option<&Value>, is_write: bool) -> Result<i64, WriteStdinError> {
    let raw = match value {
        None | Some(Value::Null) => DEFAULT_YIELD_MS,
        Some(Value::Bool(_)) => {
            return Err(WriteStdinError::new(
                "'yield_time_ms' must be a number of milliseconds.",
                "invalid_argument",
                vec![("argument", json!("yield_time_ms"))],
            ));
        }
        Some(Value::Number(number)) => number
            .as_f64()
            .map(|value| value.trunc() as i64)
            .unwrap_or(0),
        Some(_) => {
            return Err(WriteStdinError::new(
                "'yield_time_ms' must be a number of milliseconds.",
                "invalid_argument",
                vec![("argument", json!("yield_time_ms"))],
            ));
        }
    };
    if is_write {
        Ok(raw.clamp(0, WRITE_MAX_YIELD_MS))
    } else {
        Ok(raw.clamp(POLL_MIN_YIELD_MS, POLL_MAX_YIELD_MS))
    }
}

/// Resolve the output budget, capped by the run's own budget.
pub fn output_budget(requested: Option<&Value>, configured: i64) -> Result<i64, WriteStdinError> {
    let want = match requested {
        None | Some(Value::Null) => DEFAULT_MAX_OUTPUT_TOKENS,
        Some(Value::Bool(_)) => {
            return Err(WriteStdinError::new(
                "'max_output_tokens' must be a positive number.",
                "invalid_argument",
                vec![("argument", json!("max_output_tokens"))],
            ));
        }
        Some(Value::Number(number)) => number
            .as_f64()
            .map(|value| value.trunc() as i64)
            .unwrap_or(0),
        Some(_) => {
            return Err(WriteStdinError::new(
                "'max_output_tokens' must be a positive number.",
                "invalid_argument",
                vec![("argument", json!("max_output_tokens"))],
            ));
        }
    };
    if want < 1 {
        return Err(WriteStdinError::new(
            "'max_output_tokens' must be at least 1.",
            "invalid_argument",
            vec![("argument", json!("max_output_tokens"))],
        ));
    }
    Ok(want.min(resolve_max_tokens(configured)).max(1))
}

fn decode_output(raw: &[u8]) -> String {
    if raw.is_empty() {
        return String::new();
    }
    match crate::text_encoding::decode_file_bytes(raw, Some("utf-8")) {
        Ok(decoded) => decoded.text,
        Err(_) => String::from_utf8_lossy(raw).into_owned(),
    }
}

fn collect_output(
    session: &process_sessions::BackgroundSession,
    wait_ms: i64,
    should_stop: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> String {
    let deadline = Instant::now() + Duration::from_millis(wait_ms.max(0) as u64);
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    loop {
        let data = session.read_new();
        if !data.is_empty() {
            chunks.push(data);
            break;
        }
        if session.poll().is_some() {
            let tail = if session.is_tty() {
                // The ConPTY/pty pump writes the last chunk on its own thread;
                // give it a brief moment to land in the log before closing.
                let mut tail = Vec::new();
                for _ in 0..15 {
                    tail = session.read_new();
                    if !tail.is_empty() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                tail
            } else {
                session.read_new()
            };
            if !tail.is_empty() {
                chunks.push(tail);
            }
            break;
        }
        if Instant::now() >= deadline {
            break;
        }
        if should_stop.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    let joined: Vec<u8> = chunks.into_iter().flatten().collect();
    decode_output(&joined)
}

/// `fit_output`: over budget the whole chunk is written to disk and its path is
/// returned, so the model is not left with a truncated read and no way back.
pub fn fit_output(
    text: &str,
    budget: i64,
    directory: Option<&PathBuf>,
    provider: &str,
    model: &str,
) -> (String, i64, bool, Option<String>) {
    let report = check_text_for(text, budget, provider, model);
    if report.ok {
        return (text.to_string(), report.tokens, false, None);
    }
    let persisted = directory.and_then(|directory| {
        let directory = ensure_dir(directory).ok()?;
        let name = format!("{}-stdin.txt", new_stem(""));
        let path = persist_text(&directory, &name, text).ok()?;
        Some(path_text(&path))
    });
    let bytes = text.len();
    let where_text = match &persisted {
        Some(path) => {
            format!("the full text is at {path}. Read it in slices with read_file (offset/limit).")
        }
        None => "it could not be persisted, so only this preview survives.".to_string(),
    };
    let rendered = format!(
        "The output was too large to return and was truncated (original token count: {}, {} bytes); {where_text}\n--- preview ---\n{}",
        report.tokens,
        bytes,
        preview(text, DEFAULT_PREVIEW_CHARS),
    );
    (rendered, report.tokens, true, persisted)
}

fn error_outcome(error: WriteStdinError) -> ToolOutcome {
    let mut details = Map::new();
    details.insert("success".to_string(), json!(false));
    details.insert("error".to_string(), json!(error.message));
    details.insert("reason".to_string(), json!(error.reason));
    for (key, value) in error.details {
        details.insert(key.to_string(), value);
    }
    ToolOutcome::with_event(
        format!("Error: {}", error.message),
        "exec",
        "write_stdin rejected".to_string(),
        Value::Object(details),
    )
}

fn write_stdin_impl(env: &ToolEnv, arguments: &Value) -> Result<(String, Value), WriteStdinError> {
    let session_id = match arguments.get("session_id") {
        Some(Value::String(text)) if !text.trim().is_empty() => text.trim().to_string(),
        _ => {
            return Err(WriteStdinError::new(
                "'session_id' must be the non-empty id exec_command returned.",
                "invalid_argument",
                vec![("argument", json!("session_id"))],
            ));
        }
    };
    let typed = as_chars(arguments.get("chars"))?;
    let workspace = env.workspace_string();
    let session = process_sessions::get(
        &session_id,
        Some(&env.task_id),
        Some(workspace.as_str()),
    )
    .ok_or_else(|| {
        WriteStdinError::new(
            format!(
                "Unknown session {}: it may have already exited. Start the command again with exec_command to get a new session_id.",
                pycompat::repr(&Value::String(session_id.clone()))
            ),
            "unknown_session",
            vec![("session_id", json!(session_id))],
        )
    })?;

    let interrupt = typed == CTRL_C;
    if interrupt {
        session.interrupt();
    } else if !typed.is_empty() {
        if !session.has_stdin() {
            return Err(WriteStdinError::new(
                "This session has no writable stdin.",
                "no_stdin",
                vec![("session_id", json!(session.process_id))],
            ));
        }
        if let Err(error) = session.write_input(typed.as_bytes()) {
            return Err(WriteStdinError::new(
                format!("Could not write to the session: {error}"),
                "write_failed",
                vec![("session_id", json!(session.process_id))],
            ));
        }
    }

    let wait_ms = effective_yield_ms(
        arguments.get("yield_time_ms"),
        !typed.is_empty() && !interrupt,
    )?;
    let started = Instant::now();
    let output = collect_output(&session, wait_ms, env.should_stop.as_ref());
    let wall_seconds = started.elapsed().as_secs_f64();

    let exit_code = session.poll();
    let running = exit_code.is_none();
    let budget = output_budget(arguments.get("max_output_tokens"), env.max_tokens)?;
    let directory = env.output_directory();
    let (rendered, tokens, truncated, persisted) = fit_output(
        &output,
        budget,
        Some(&directory),
        &env.provider,
        &env.model,
    );
    if !running {
        process_sessions::retire(&session);
    }

    let (model_text, details) = render_result_with_tty(
        &session.process_id,
        running,
        exit_code,
        &rendered,
        tokens,
        truncated,
        persisted.as_deref(),
        wall_seconds,
        &typed,
        wait_ms,
        session.is_tty(),
    );
    Ok((model_text, details))
}

/// The model-facing text plus the structured record (`write_stdin.render.render`).
#[allow(clippy::too_many_arguments)]
pub fn render_result(
    session_id: &str,
    running: bool,
    exit_code: Option<i32>,
    rendered: &str,
    tokens: i64,
    truncated: bool,
    persisted: Option<&str>,
    wall_seconds: f64,
    chars_sent: &str,
    wait_ms: i64,
) -> (String, Value) {
    render_result_with_tty(
        session_id,
        running,
        exit_code,
        rendered,
        tokens,
        truncated,
        persisted,
        wall_seconds,
        chars_sent,
        wait_ms,
        false,
    )
}

/// Same rendering with the transport shape reported in `tty`.
#[allow(clippy::too_many_arguments)]
pub fn render_result_with_tty(
    session_id: &str,
    running: bool,
    exit_code: Option<i32>,
    rendered: &str,
    tokens: i64,
    truncated: bool,
    persisted: Option<&str>,
    wall_seconds: f64,
    chars_sent: &str,
    wait_ms: i64,
    tty: bool,
) -> (String, Value) {
    let chunk_id: String = Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(6)
        .collect();
    let status_text = if running {
        format!("Process running with session ID {session_id}")
    } else {
        match exit_code {
            Some(code) => format!("Process exited with code {code}"),
            None => "Process exited with code None".to_string(),
        }
    };
    let model_text = [
        format!("Chunk ID: {chunk_id}"),
        format!("Wall time: {wall_seconds:.4} seconds"),
        status_text,
        format!("Original token count: {tokens}"),
        "Output:".to_string(),
        rendered.to_string(),
    ]
    .join("\n");
    let rounded = (wall_seconds * 10_000.0).round() / 10_000.0;
    let details = json!({
        "success": true,
        "session_id": if running { json!(session_id) } else { Value::Null },
        "running": running,
        "exit_code": exit_code,
        "chars_sent": chars_sent,
        "interrupted": chars_sent == CTRL_C,
        "wall_time_seconds": rounded,
        "yield_time_ms": wait_ms,
        "original_token_count": tokens,
        "output": rendered,
        "output_truncated": truncated,
        "persistedOutputPath": persisted,
        "output_bytes": rendered.len(),
        "tty": tty,
    });
    (model_text, details)
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> ToolOutcome {
    match write_stdin_impl(env, arguments) {
        Ok((model_text, details)) => {
            let session_id = details
                .get("session_id")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .unwrap_or("exited")
                .to_string();
            ToolOutcome::with_event(model_text, "exec", format!("Session {session_id}"), details)
        }
        Err(error) => error_outcome(error),
    }
}

#[cfg(test)]
mod tests {
    use super::decode_output;

    #[test]
    fn session_output_decodes_bom_and_falls_back_lossily() {
        // A BOM is definitive: UTF-16 text is decoded rather than replaced.
        let utf16 = [0xFF, 0xFE, b'h', 0, b'i', 0];
        assert_eq!(decode_output(&utf16), "hi");
        // Invalid UTF-8 without a BOM keeps the source's replacement fallback
        // (a session is not a source file; a mis-decode must not stop the reply).
        let gbk = [0xB5, 0xDA];
        assert_eq!(decode_output(&gbk), "\u{FFFD}\u{FFFD}");
    }
}
