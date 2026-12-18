//! Conditional context shrinking: replace already-read tool results with a path
//! and fit unread results with a preview, from `agent/agent_loop/micro_compact.py`.

use std::collections::HashSet;
use std::env;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::events::EventEmitter;
use crate::output_store::{
    ensure_result_directory, path_text, persist_text, persisted_note, result_file_name,
    workspace_result_directory,
};

pub const CONTEXT_LIMIT_ENV: &str = "CONTEXT_CHAR_LIMIT";
pub const DEFAULT_CONTEXT_CHAR_LIMIT: i64 = 200_000;
pub const CHARS_PER_TOKEN: i64 = 4;
pub const TARGET_RATIO: f64 = 0.8;
pub const KEEP_RECENT_RESULTS: usize = 3;
pub const MIN_SHRINK_CHARS: usize = 120;
pub const FIT_PREVIEW_CHARS: usize = 1_000;
pub const IMAGE_CHAR_COST: usize = 1_600;
pub const PERSISTED_PREFIX: &str = "<persisted-output>";
pub const MESSAGE_OVERHEAD: usize = 20;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepSummary {
    pub target_chars: usize,
    pub before_chars: usize,
    pub after_chars: usize,
    pub replaced: Vec<Value>,
    pub failed: Vec<Value>,
}

impl StepSummary {
    fn new(target_chars: usize) -> Self {
        Self {
            target_chars,
            ..Self::default()
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "target_chars": self.target_chars,
            "before_chars": self.before_chars,
            "after_chars": self.after_chars,
            "replaced": self.replaced,
            "failed": self.failed,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextSummary {
    pub step: usize,
    pub context_limit: i64,
    pub before_chars: usize,
    pub after_chars: usize,
    pub micro: StepSummary,
    pub fit: StepSummary,
    pub still_over: bool,
    pub reason: String,
}

fn char_len(text: &str) -> usize {
    text.chars().count()
}

fn truthy_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) if crate::jsonutil::truthy(other) => pycompat::str_of(other),
        Some(_) => String::new(),
    }
}

fn field_display(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => pycompat::str_of(other),
    }
}

pub fn resolve_context_limit(configured: Option<i64>, model_max_input_tokens: i64) -> i64 {
    if let Some(limit) = configured {
        return limit.max(0);
    }
    if let Ok(raw) = env::var(CONTEXT_LIMIT_ENV) {
        let trimmed = raw.trim();
        if !trimmed.is_empty()
            && let Ok(value) = trimmed.parse::<i64>()
        {
            return value.max(0);
        }
    }
    if model_max_input_tokens > 0 {
        return model_max_input_tokens.saturating_mul(CHARS_PER_TOKEN);
    }
    DEFAULT_CONTEXT_CHAR_LIMIT
}

pub fn estimate_chars(messages: &[Value]) -> usize {
    messages.iter().map(message_chars).sum()
}

fn message_chars(message: &Value) -> usize {
    let Some(object) = message.as_object() else {
        return char_len(&pycompat::str_of(message));
    };
    let mut total = MESSAGE_OVERHEAD;
    total += content_chars(object.get("content"));
    if let Some(Value::Array(calls)) = object.get("tool_calls") {
        for entry in calls {
            total += arguments_chars(entry);
        }
    }
    total
}

fn content_chars(content: Option<&Value>) -> usize {
    match content {
        Some(Value::String(text)) => char_len(text),
        Some(Value::Array(parts)) => parts
            .iter()
            .map(|part| match part {
                Value::Object(map) => {
                    if map.get("type").and_then(Value::as_str) == Some("image_url") {
                        IMAGE_CHAR_COST
                    } else {
                        char_len(&truthy_text(map.get("text")))
                    }
                }
                other => char_len(&pycompat::str_of(other)),
            })
            .sum(),
        other => char_len(&truthy_text(other)),
    }
}

fn arguments_chars(entry: &Value) -> usize {
    let Some(object) = entry.as_object() else {
        return char_len(&pycompat::str_of(entry));
    };
    if let Some(arguments) = object
        .get("function")
        .and_then(Value::as_object)
        .and_then(|function| function.get("arguments"))
        && let Value::String(text) = arguments
    {
        return char_len(text);
    }
    char_len(&crate::jsonutil::dumps(entry))
}

pub fn mark_seen(seen: &mut HashSet<String>, messages: &[Value]) {
    for message in messages {
        if message.get("role").and_then(Value::as_str) != Some("tool") {
            continue;
        }
        let Some(call_id) = message
            .get("tool_call_id")
            .filter(|value| crate::jsonutil::truthy(value))
        else {
            continue;
        };
        seen.insert(pycompat::str_of(call_id));
    }
}

pub fn prepare_context(
    messages: &mut [Value],
    seen: &HashSet<String>,
    base_dir: Option<&str>,
    emitter: &EventEmitter,
    step: usize,
    context_limit: Option<i64>,
    model_max_input_tokens: i64,
) -> ContextSummary {
    let limit = resolve_context_limit(context_limit, model_max_input_tokens);
    let mut summary = ContextSummary {
        step,
        context_limit: limit,
        before_chars: 0,
        after_chars: 0,
        micro: StepSummary::default(),
        fit: StepSummary::default(),
        still_over: false,
        reason: String::new(),
    };
    if limit <= 0 {
        summary.reason = "context limit disabled".to_string();
        return summary;
    }
    let before = estimate_chars(messages);
    summary.before_chars = before;
    summary.after_chars = before;
    if before <= limit as usize {
        summary.reason = "under the limit".to_string();
        return summary;
    }
    let target = (limit as f64 * TARGET_RATIO) as usize;
    summary.micro = apply_micro_compact(messages, seen, target, base_dir, emitter, step);
    if estimate_chars(messages) > limit as usize {
        summary.fit = fit_tool_results(messages, seen, target, base_dir, emitter, step);
    }
    summary.after_chars = estimate_chars(messages);
    summary.still_over = summary.after_chars > limit as usize;
    summary.reason = if summary.still_over {
        "still over the limit".to_string()
    } else {
        "compacted".to_string()
    };
    emitter.debug(
        &format!("micro_compact Step {step}"),
        json!({
            "step": step,
            "context_limit": limit,
            "target_chars": target,
            "before_chars": summary.before_chars,
            "after_chars": summary.after_chars,
            "micro_replaced": summary.micro.replaced.len(),
            "fit_replaced": summary.fit.replaced.len(),
            "failed": summary.micro.failed.len() + summary.fit.failed.len(),
            "still_over": summary.still_over,
        }),
    );
    summary
}

fn is_tool_result(message: &Value) -> bool {
    message.get("role").and_then(Value::as_str) == Some("tool")
}

fn call_id_string(message: &Value) -> Option<String> {
    message
        .get("tool_call_id")
        .filter(|value| crate::jsonutil::truthy(value))
        .map(pycompat::str_of)
}

fn is_seen(message: &Value, seen: &HashSet<String>) -> bool {
    call_id_string(message).is_some_and(|call_id| seen.contains(&call_id))
}

fn content_string(message: &Value) -> String {
    truthy_text(message.get("content"))
}

fn persist_result(
    base_dir: Option<&str>,
    message: &Value,
    content: &str,
) -> std::io::Result<PathBuf> {
    let directory = workspace_result_directory(base_dir);
    let name = result_file_name(&call_id_string(message).unwrap_or_default());
    let path = directory.join(&name);
    if path.exists() {
        return Ok(path);
    }
    ensure_result_directory(&directory)?;
    persist_text(&directory, &name, &content.replace('\0', "\u{fffd}"))
}

fn record_failure(summary: &mut StepSummary, message: &Value, error: &std::io::Error) {
    summary.failed.push(json!({
        "tool_call_id": message.get("tool_call_id").cloned().unwrap_or(Value::Null),
        "name": message.get("name").cloned().unwrap_or(Value::Null),
        "error": error.to_string(),
    }));
}

fn report_failures(summary: &StepSummary, emitter: &EventEmitter, step: usize, title: &str) {
    if summary.failed.is_empty() {
        return;
    }
    let problems: Vec<String> = summary
        .failed
        .iter()
        .map(|item| {
            format!(
                "{}: {}",
                field_display(item.get("tool_call_id")),
                item.get("error").and_then(Value::as_str).unwrap_or("")
            )
        })
        .collect();
    emitter.error(
        &format!(
            "{title} could not persist {} result(s) Step {step}",
            problems.len()
        ),
        json!({
            "step": step,
            "count": problems.len(),
            "problems": problems.into_iter().take(10).collect::<Vec<_>>(),
            "action": "kept the full content in the context",
        }),
    );
}

/// Replace the oldest consumed results with a path until back under target.
pub fn apply_micro_compact(
    messages: &mut [Value],
    seen: &HashSet<String>,
    target_chars: usize,
    base_dir: Option<&str>,
    emitter: &EventEmitter,
    step: usize,
) -> StepSummary {
    let mut summary = StepSummary::new(target_chars);
    let mut total = estimate_chars(messages);
    summary.before_chars = total;

    let mut candidates: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| is_tool_result(message) && is_seen(message, seen))
        .map(|(index, _)| index)
        .collect();
    if candidates.len() > KEEP_RECENT_RESULTS {
        candidates.truncate(candidates.len() - KEEP_RECENT_RESULTS);
    } else {
        candidates.clear();
    }

    for index in candidates {
        if total <= target_chars {
            break;
        }
        let content = content_string(&messages[index]);
        let content_len = char_len(&content);
        if content_len <= MIN_SHRINK_CHARS || content.starts_with(PERSISTED_PREFIX) {
            continue;
        }
        let path = match persist_result(base_dir, &messages[index], &content) {
            Ok(path) => path,
            Err(error) => {
                record_failure(&mut summary, &messages[index], &error);
                continue;
            }
        };
        let placeholder = format!("[Earlier tool result saved at {}]", path_text(&path));
        let placeholder_len = char_len(&placeholder);
        if placeholder_len >= content_len {
            continue;
        }
        total = total
            .saturating_sub(content_len)
            .saturating_add(placeholder_len);
        if let Some(object) = messages[index].as_object_mut() {
            object.insert("content".to_string(), Value::String(placeholder));
        }
        summary.replaced.push(json!({
            "tool_call_id": messages[index].get("tool_call_id").cloned().unwrap_or(Value::Null),
            "chars": content_len,
            "path": path_text(&path),
        }));
    }
    summary.after_chars = total;
    report_failures(&summary, emitter, step, "micro_compact");
    summary
}

/// Persist the largest unread results, leaving a preview and a path.
pub fn fit_tool_results(
    messages: &mut [Value],
    seen: &HashSet<String>,
    target_chars: usize,
    base_dir: Option<&str>,
    emitter: &EventEmitter,
    step: usize,
) -> StepSummary {
    let mut summary = StepSummary::new(target_chars);
    let mut total = estimate_chars(messages);
    summary.before_chars = total;

    let mut candidates: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| is_tool_result(message) && !is_seen(message, seen))
        .map(|(index, _)| index)
        .collect();
    candidates.sort_by(|left, right| {
        char_len(&content_string(&messages[*right]))
            .cmp(&char_len(&content_string(&messages[*left])))
    });

    for index in candidates {
        if total <= target_chars {
            break;
        }
        let content = content_string(&messages[index]);
        let content_len = char_len(&content);
        if content_len <= MIN_SHRINK_CHARS || content.starts_with(PERSISTED_PREFIX) {
            continue;
        }
        let stored = content.replace('\0', "\u{fffd}");
        let directory = workspace_result_directory(base_dir);
        let path = directory.join(result_file_name(
            &call_id_string(&messages[index]).unwrap_or_default(),
        ));
        let note = persisted_note(&path, &stored, FIT_PREVIEW_CHARS);
        let note_len = char_len(&note);
        if note_len >= content_len {
            continue;
        }
        let written = match persist_result(base_dir, &messages[index], &content) {
            Ok(path) => path,
            Err(error) => {
                record_failure(&mut summary, &messages[index], &error);
                continue;
            }
        };
        total = total.saturating_sub(content_len).saturating_add(note_len);
        if let Some(object) = messages[index].as_object_mut() {
            object.insert("content".to_string(), Value::String(note));
        }
        summary.replaced.push(json!({
            "tool_call_id": messages[index].get("tool_call_id").cloned().unwrap_or(Value::Null),
            "chars": content_len,
            "path": path_text(&written),
        }));
    }
    summary.after_chars = total;
    report_failures(&summary, emitter, step, "fit_tool_results");
    summary
}
