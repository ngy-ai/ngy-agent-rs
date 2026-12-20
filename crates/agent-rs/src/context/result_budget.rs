//! Bound one step's tool results: oversized results move to files under
//! `<workspace>/.ngy-agent/.task_outputs/tool-results/`, from
//! `agent/agent_loop/result_budget.py`.

use std::env;

use serde_json::{Value, json};

use crate::events::EventEmitter;
use crate::output_store::{
    ensure_result_directory, path_text, persist_text, persisted_note, result_file_name,
    workspace_result_directory,
};

pub const BUDGET_CHARS_ENV: &str = "TOOL_RESULT_BUDGET_CHARS";
pub const DEFAULT_MAX_CHARS: usize = 200_000;
pub const LARGE_LIMIT_ENV: &str = "TOOL_RESULT_LARGE_CHAR_LIMIT";
pub const DEFAULT_LARGE_RESULT_CHAR_LIMIT: usize = 30_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultBudgetSummary {
    pub step: usize,
    pub max_chars: usize,
    pub large_result_char_limit: usize,
    pub before_chars: usize,
    pub after_chars: usize,
    pub persisted: Vec<Value>,
    pub failed: Vec<Value>,
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

fn env_int(name: &str, default: usize) -> usize {
    env::var(name)
        .ok()
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .map(|value| value.max(0) as usize)
        .unwrap_or(default)
}

pub fn resolve_max_chars(configured: Option<usize>) -> usize {
    configured.unwrap_or_else(|| env_int(BUDGET_CHARS_ENV, DEFAULT_MAX_CHARS))
}

pub fn resolve_large_limit(configured: Option<usize>) -> usize {
    configured.unwrap_or_else(|| env_int(LARGE_LIMIT_ENV, DEFAULT_LARGE_RESULT_CHAR_LIMIT))
}

fn role(message: &Value) -> &str {
    message.get("role").and_then(Value::as_str).unwrap_or("")
}

fn content_field(message: &Value) -> String {
    match message.get("content") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => pycompat::str_of(other),
    }
}

fn field(message: &Value, key: &str) -> Value {
    message.get(key).cloned().unwrap_or(Value::Null)
}

/// Rewrite the tool results in `messages[batch_start..]`; returns the report
/// that is also the event payload. A failed write keeps the full result.
pub fn apply_result_budget(
    messages: &mut [Value],
    batch_start: usize,
    base_dir: Option<&str>,
    emitter: &EventEmitter,
    step: usize,
    max_chars: Option<usize>,
    large_limit: Option<usize>,
) -> ResultBudgetSummary {
    let budget = resolve_max_chars(max_chars);
    let floor = resolve_large_limit(large_limit);
    let mut summary = ResultBudgetSummary {
        step,
        max_chars: budget,
        large_result_char_limit: floor,
        before_chars: 0,
        after_chars: 0,
        persisted: Vec::new(),
        failed: Vec::new(),
    };

    let start = batch_start.min(messages.len());
    let mut blocks: Vec<usize> = Vec::new();
    for (index, message) in messages.iter_mut().enumerate().skip(start) {
        if role(message) != "tool" {
            continue;
        }
        let normalized = content_field(message);
        if let Some(object) = message.as_object_mut() {
            object.insert("content".to_string(), Value::String(normalized));
        }
        blocks.push(index);
    }
    summary.before_chars = blocks
        .iter()
        .map(|index| chars(&content_field(&messages[*index])))
        .sum();
    summary.after_chars = summary.before_chars;
    if budget == 0 || summary.before_chars <= budget {
        return summary;
    }

    let directory = workspace_result_directory(base_dir);
    let mut ranked = blocks.clone();
    ranked.sort_by(|left, right| {
        chars(&content_field(&messages[*right])).cmp(&chars(&content_field(&messages[*left])))
    });
    let passes: Vec<usize> = if floor == 0 { vec![0] } else { vec![floor, 0] };
    let mut handled = vec![false; messages.len()];

    for minimum in passes {
        for index in &ranked {
            if summary.after_chars <= budget {
                break;
            }
            if handled[*index] {
                continue;
            }
            let content = content_field(&messages[*index]);
            let content_len = chars(&content);
            if content_len <= minimum {
                continue;
            }
            handled[*index] = true;
            let stored = content.replace('\0', "\u{fffd}");
            let raw_id = messages[*index]
                .get("tool_call_id")
                .filter(|value| crate::jsonutil::truthy(value))
                .map(pycompat::str_of)
                .unwrap_or_default();
            let name = result_file_name(&raw_id);
            let path = directory.join(&name);
            let placeholder = persisted_note(&path, &stored, 2000);
            if chars(&placeholder) >= content_len {
                continue;
            }
            if let Err(error) = ensure_result_directory(&directory)
                .and_then(|_| persist_text(&directory, &name, &stored))
            {
                let tool_call_id = field(&messages[*index], "tool_call_id");
                let tool_name = field(&messages[*index], "name");
                summary.failed.push(json!({
                    "tool_call_id": tool_call_id,
                    "name": tool_name,
                    "error": error.to_string(),
                }));
                let label = match tool_name.as_str() {
                    Some(text) if !text.is_empty() => text.to_string(),
                    _ => "unknown".to_string(),
                };
                emitter.error(
                    &format!("Tool result budget failed: {label}"),
                    json!({
                        "step": step,
                        "tool_call_id": tool_call_id,
                        "name": tool_name,
                        "error": error.to_string(),
                        "action": "kept the full result in the context",
                    }),
                );
                continue;
            }
            let replacement_len = chars(&placeholder);
            summary.after_chars = summary
                .after_chars
                .saturating_sub(content_len)
                .saturating_add(replacement_len);
            summary.persisted.push(json!({
                "tool_call_id": field(&messages[*index], "tool_call_id"),
                "name": field(&messages[*index], "name"),
                "chars": chars(&stored),
                "path": path_text(&path),
            }));
            if let Some(object) = messages[*index].as_object_mut() {
                object.insert("content".to_string(), Value::String(placeholder));
            }
        }
    }

    if !summary.persisted.is_empty() {
        emitter.debug(
            &format!("Tool result budget Step {step}"),
            json!({
                "step": step,
                "max_chars": summary.max_chars,
                "before_chars": summary.before_chars,
                "after_chars": summary.after_chars,
                "persisted": summary.persisted,
            }),
        );
    }
    summary
}
