//! Message-count compaction: archive the middle of a long conversation, from
//! `agent/agent_loop/snip_compact.py`.
//!
//! An assistant tool call and the tool messages answering it are one unit; the
//! cut widens around a tool turn instead of landing inside it. On a transcript
//! write failure nothing is dropped.

use std::env;
use std::path::Path;

use serde_json::{Value, json};

use crate::events::EventEmitter;
use crate::output_store::path_text;
use crate::transcript::write_transcript;

pub const MAX_MESSAGES_ENV: &str = "TRANSCRIPT_MAX_MESSAGES";
pub const DEFAULT_MAX_MESSAGES: usize = 50;
pub const HEAD_MESSAGES: usize = 3;
pub const MIN_ARCHIVED_MESSAGES: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnipSummary {
    pub step: usize,
    pub max_messages: usize,
    pub before_count: usize,
    pub after_count: usize,
    pub archived: usize,
    pub transcript: Option<String>,
    pub reason: String,
}

impl SnipSummary {
    pub fn to_json(&self) -> Value {
        json!({
            "step": self.step,
            "max_messages": self.max_messages,
            "before_count": self.before_count,
            "after_count": self.after_count,
            "archived": self.archived,
            "transcript": self.transcript,
            "reason": self.reason,
        })
    }
}

pub fn resolve_max_messages(configured: Option<usize>) -> usize {
    if let Some(limit) = configured {
        return limit;
    }
    env::var(MAX_MESSAGES_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .map(|value| value.max(0) as usize)
        .unwrap_or(DEFAULT_MAX_MESSAGES)
}

fn role(message: &Value) -> &str {
    message.get("role").and_then(Value::as_str).unwrap_or("")
}

fn is_tool_result(message: &Value) -> bool {
    role(message) == "tool"
}

fn has_tool_use(message: &Value) -> bool {
    if role(message) != "assistant" {
        return false;
    }
    message
        .get("tool_calls")
        .and_then(Value::as_array)
        .is_some_and(|calls| !calls.is_empty())
}

fn min_archived(limit: usize) -> usize {
    MIN_ARCHIVED_MESSAGES.min(limit / 10)
}

/// Rewrite `messages` in place so it holds at most about `max_messages`.
pub fn apply_snip_compact(
    messages: &mut Vec<Value>,
    max_messages: Option<usize>,
    base_dir: Option<&str>,
    emitter: &EventEmitter,
    step: usize,
) -> SnipSummary {
    let limit = resolve_max_messages(max_messages);
    let mut summary = SnipSummary {
        step,
        max_messages: limit,
        before_count: messages.len(),
        after_count: messages.len(),
        archived: 0,
        transcript: None,
        reason: String::new(),
    };
    if limit <= HEAD_MESSAGES + 1 || messages.len() <= limit {
        return summary;
    }

    let mut head_end = HEAD_MESSAGES.min(messages.len());
    if head_end > 0 && has_tool_use(&messages[head_end - 1]) {
        while head_end < messages.len() && is_tool_result(&messages[head_end]) {
            head_end += 1;
        }
    }
    let Some(room) = limit.checked_sub(head_end + 1) else {
        summary.reason = "one tool turn fills the window".to_string();
        report_skip(&summary, emitter);
        return summary;
    };
    if room == 0 {
        summary.reason = "one tool turn fills the window".to_string();
        report_skip(&summary, emitter);
        return summary;
    }

    let mut tail_start = messages.len().saturating_sub(room);
    while tail_start > head_end && is_tool_result(&messages[tail_start]) {
        tail_start -= 1;
    }
    if tail_start <= head_end {
        summary.reason = "one tool turn fills the window".to_string();
        report_skip(&summary, emitter);
        return summary;
    }

    let archived = tail_start - head_end;
    if archived < min_archived(limit) {
        summary.reason = format!("only {archived} messages past the limit");
        report_skip(&summary, emitter);
        return summary;
    }

    let path = match write_transcript(messages, base_dir) {
        Ok(path) => path,
        Err(error) => {
            summary.reason = format!("transcript write failed: {error}");
            emitter.error(
                &format!("snip_compact failed Step {step}"),
                json!({
                    "step": step,
                    "error": error.to_string(),
                    "action": "kept every message; nothing was archived",
                }),
            );
            return summary;
        }
    };

    let head = messages[..head_end].to_vec();
    let tail = messages[tail_start..].to_vec();
    let marker = json!({
        "role": "user",
        "content": marker_text(archived, &path),
    });
    messages.clear();
    messages.extend(head);
    messages.push(marker);
    messages.extend(tail);

    summary.after_count = messages.len();
    summary.archived = archived;
    summary.transcript = Some(path_text(&path));
    emitter.debug(
        &format!("snip_compact Step {step}"),
        json!({
            "step": step,
            "max_messages": limit,
            "before_count": summary.before_count,
            "after_count": summary.after_count,
            "archived": archived,
            "transcript": summary.transcript,
        }),
    );
    report_orphans(messages, emitter, step);
    summary
}

fn marker_text(archived: usize, path: &Path) -> String {
    format!(
        "[{archived} messages archived to {}]\n\
         Read it with read_file (offset/limit): it is line-numbered and capped by the \
         output token budget.",
        path_text(path)
    )
}

fn report_skip(summary: &SnipSummary, emitter: &EventEmitter) {
    emitter.debug(
        &format!("snip_compact skipped Step {}", summary.step),
        json!({
            "step": summary.step,
            "reason": summary.reason,
            "before_count": summary.before_count,
            "max_messages": summary.max_messages,
        }),
    );
}

fn string_of(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) if crate::jsonutil::truthy(other) => pycompat::str_of(other),
        Some(_) => String::new(),
    }
}

/// Pair tool calls with their results, by role and id; a broken pair is
/// reported after compaction because a provider may reject the next request.
pub fn find_orphans(messages: &[Value]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut pending: Vec<(String, usize)> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        match role(message) {
            "assistant" => {
                for (call_id, pending_index) in pending.drain(..) {
                    problems.push(format!(
                        "tool_use '{call_id}' (message {pending_index}) has no result"
                    ));
                }
                if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
                    for entry in calls {
                        let Some(call_id) = entry
                            .get("id")
                            .filter(|value| crate::jsonutil::truthy(value))
                        else {
                            continue;
                        };
                        pending.push((pycompat::str_of(call_id), index));
                    }
                }
            }
            "tool" => {
                let call_id = string_of(message.get("tool_call_id"));
                if !call_id.is_empty()
                    && let Some(position) = pending.iter().position(|(id, _)| id == &call_id)
                {
                    pending.remove(position);
                } else {
                    problems.push(format!(
                        "tool_result '{call_id}' (message {index}) has no call"
                    ));
                }
            }
            _ => {}
        }
    }
    for (call_id, index) in pending {
        problems.push(format!(
            "tool_use '{call_id}' (message {index}) has no result"
        ));
    }
    problems
}

fn report_orphans(messages: &[Value], emitter: &EventEmitter, step: usize) {
    let problems = find_orphans(messages);
    if problems.is_empty() {
        return;
    }
    let count = problems.len();
    emitter.error(
        &format!("snip_compact left an unpaired tool call Step {step}"),
        json!({
            "step": step,
            "problems": problems.into_iter().take(10).collect::<Vec<_>>(),
            "count": count,
            "action": "compaction already applied; the next request may be rejected",
        }),
    );
}
