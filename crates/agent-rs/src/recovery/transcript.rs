//! Turn a task's event log back into a conversation a restarted process can
//! continue, from `task_recovery/transcript.py`.
//!
//! A recorded tool result is reused verbatim and never re-executed; a call
//! without a recorded result is answered with `INTERRUPTED_TOOL_NOTE` so the
//! model inspects state before acting instead of blindly repeating a side effect.

use std::collections::HashMap;

use dao_rs::StoredEvent;
use serde_json::{Map, Value, json};

use crate::replay::{
    CATEGORY_DEBUG, CATEGORY_ERROR, CATEGORY_LLM_REQUEST, CATEGORY_LLM_RESPONSE, assistant_message,
    calls_of, category, content_of, event_data, event_step, tool_message, tool_results,
};

pub const MAX_STEPS_RESULT: &str = "Reached maximum reasoning steps without a final answer.";
pub const INTERRUPTED_TOOL_NOTE: &str = "[recovery] The process restarted before this tool call recorded a result, so whether it took effect is unknown. Do not repeat it blindly: inspect the current state first, and run it again only if the inspection shows it did not happen.";

const TITLE_STARTING: &str = "Starting ReAct loop";
const TITLE_START_TASK: &str = "Start task execution";
const TITLE_RESUMED: &str = "Task resumed after restart";
const TERMINAL_SUCCESS_TITLES: [&str; 3] =
    ["Task finished", "ReAct finished", "ReAct run completed"];
const TERMINAL_FAILED_TITLES: [&str; 1] = ["Task failed"];
const TERMINAL_STOPPED_TITLES: [&str; 2] = ["Task stopped", "ReAct stopped"];
const TERMINAL_LIMIT_TITLES: [&str; 1] = ["Reached maximum step limit"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeMode {
    Restart,
    Continue,
    Settle,
}

impl ResumeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Restart => "restart",
            Self::Continue => "continue",
            Self::Settle => "settle",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResumePlan {
    pub mode: ResumeMode,
    pub messages: Vec<Value>,
    pub next_step: usize,
    pub max_steps: usize,
    pub reused_results: usize,
    pub unresolved_calls: usize,
    /// `None` or one of `success` / `failed` / `stopped`.
    pub status: Option<String>,
    pub result: String,
    pub reason: String,
}

impl ResumePlan {
    /// The plan as the event log records it (never the whole conversation).
    pub fn to_payload(&self) -> Value {
        json!({
            "mode": self.mode.as_str(),
            "next_step": self.next_step,
            "max_steps": self.max_steps,
            "reused_tool_results": self.reused_results,
            "unresolved_tool_calls": self.unresolved_calls,
            "reason": self.reason,
        })
    }
}

fn title(event: &StoredEvent) -> &str {
    event.title.as_str()
}

fn data_text(data: &Map<String, Value>, key: &str) -> String {
    match data.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(other) if crate::jsonutil::truthy(other) => pycompat::str_of(other),
        _ => String::new(),
    }
}

fn terminal_plan(events: &[StoredEvent]) -> Option<ResumePlan> {
    for event in events.iter().rev() {
        let data = event_data(event);
        let event_title = title(event);
        let settle = |status: &str, result: String, reason: String| {
            Some(ResumePlan {
                mode: ResumeMode::Settle,
                messages: Vec::new(),
                next_step: 1,
                max_steps: dao_rs::DEFAULT_MAX_STEPS as usize,
                reused_results: 0,
                unresolved_calls: 0,
                status: Some(status.to_string()),
                result,
                reason,
            })
        };
        if TERMINAL_SUCCESS_TITLES.contains(&event_title) {
            return settle(
                "success",
                data_text(&data, "result"),
                format!("already concluded by '{event_title}'"),
            );
        }
        if TERMINAL_FAILED_TITLES.contains(&event_title) {
            return settle(
                "failed",
                data_text(&data, "result"),
                format!("already concluded by '{event_title}'"),
            );
        }
        if TERMINAL_STOPPED_TITLES.contains(&event_title) {
            return settle(
                "stopped",
                data_text(&data, "result"),
                format!("already concluded by '{event_title}'"),
            );
        }
        if TERMINAL_LIMIT_TITLES.contains(&event_title) {
            return settle(
                "success",
                MAX_STEPS_RESULT.to_string(),
                "the task had already spent its step budget".to_string(),
            );
        }
        if category(event) == CATEGORY_ERROR && event_title == "Task recovery gave up" {
            return settle(
                "failed",
                data_text(&data, "result"),
                "recovery was already abandoned".to_string(),
            );
        }
    }
    None
}

fn max_steps(events: &[StoredEvent], default: usize) -> usize {
    let mut budget = default;
    for event in events {
        if title(event) != TITLE_STARTING && title(event) != TITLE_START_TASK {
            continue;
        }
        if let Some(value) = event_data(event).get("max_steps").and_then(Value::as_i64)
            && value > 0
        {
            budget = value as usize;
        }
    }
    budget
}

fn is_chat_transcript_provider(provider: Option<&str>) -> bool {
    let name = provider.unwrap_or("").trim().to_lowercase();
    !(name.starts_with("anthropic") || name.starts_with("gemini"))
}

fn baseline(
    events: &[StoredEvent],
    last_request: &StoredEvent,
    provider: Option<&str>,
) -> Option<(Vec<Value>, usize)> {
    let data = event_data(last_request);
    let event_provider = data
        .get("provider")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .or(provider);
    if is_chat_transcript_provider(event_provider)
        && let Some(raw) = data.get("raw_request").and_then(Value::as_object)
        && let Some(Value::Array(messages)) = raw.get("messages")
        && !messages.is_empty()
    {
        let step = event_step(last_request).max(1) as usize;
        return Some((messages.clone(), step));
    }

    for event in events {
        if category(event) != CATEGORY_DEBUG || title(event) != TITLE_STARTING {
            continue;
        }
        if let Some(Value::Array(messages)) = event_data(event).get("initial_messages")
            && !messages.is_empty()
        {
            return Some((messages.clone(), 1));
        }
    }
    None
}

struct ReplayOutcome {
    messages: Vec<Value>,
    consumed_step: usize,
    reused: usize,
    unresolved: usize,
    answered: Option<String>,
}

fn replay_events(
    events: &[StoredEvent],
    mut messages: Vec<Value>,
    baseline_step: usize,
    recorded_results: &HashMap<String, Map<String, Value>>,
) -> Option<ReplayOutcome> {
    let mut reused = 0_usize;
    let mut unresolved = 0_usize;
    let mut consumed_step = baseline_step.saturating_sub(1);

    for event in events {
        if category(event) != CATEGORY_LLM_RESPONSE {
            continue;
        }
        let step = event_step(event);
        if step < baseline_step as i64 {
            continue;
        }
        let mut assistant = assistant_message(event)?;
        let calls = calls_of(&mut assistant, step);
        messages.push(assistant);
        consumed_step = step as usize;

        if calls.is_empty() {
            return Some(ReplayOutcome {
                messages,
                consumed_step,
                reused,
                unresolved,
                answered: Some(content_of(event)),
            });
        }
        for (call_id, name) in calls {
            if let Some(recorded) = recorded_results.get(&call_id) {
                let result = recorded
                    .get("result")
                    .filter(|value| crate::jsonutil::truthy(value))
                    .map(|value| match value {
                        Value::String(text) => text.clone(),
                        other => pycompat::str_of(other),
                    })
                    .unwrap_or_default();
                messages.push(tool_message(&call_id, &name, &result));
                reused += 1;
            } else {
                messages.push(tool_message(&call_id, &name, INTERRUPTED_TOOL_NOTE));
                unresolved += 1;
            }
        }
    }
    Some(ReplayOutcome {
        messages,
        consumed_step,
        reused,
        unresolved,
        answered: None,
    })
}

/// Decide how to continue a task from its event log.
pub fn build_resume_plan(
    events: &[StoredEvent],
    _query: &str,
    default_max_steps: usize,
    provider: Option<&str>,
) -> Option<ResumePlan> {
    if let Some(plan) = terminal_plan(events) {
        return Some(plan);
    }

    let requests: Vec<&StoredEvent> = events
        .iter()
        .filter(|event| category(event) == CATEGORY_LLM_REQUEST)
        .collect();
    let budget = max_steps(events, default_max_steps);
    if requests.is_empty() {
        return Some(ResumePlan {
            mode: ResumeMode::Restart,
            messages: Vec::new(),
            next_step: 1,
            max_steps: budget,
            reused_results: 0,
            unresolved_calls: 0,
            status: None,
            result: String::new(),
            reason: "no model request was recorded".to_string(),
        });
    }

    let last_request = requests[requests.len() - 1];
    let (messages, baseline_step) = baseline(events, last_request, provider)?;
    let recorded = tool_results(events);
    let ReplayOutcome {
        messages,
        consumed_step,
        reused,
        unresolved,
        answered,
    } = replay_events(events, messages, baseline_step, &recorded)?;

    if let Some(answered) = answered {
        return Some(ResumePlan {
            mode: ResumeMode::Settle,
            messages: Vec::new(),
            next_step: 1,
            max_steps: dao_rs::DEFAULT_MAX_STEPS as usize,
            reused_results: reused,
            unresolved_calls: 0,
            status: Some("success".to_string()),
            result: answered,
            reason: "the model answered before the restart".to_string(),
        });
    }

    let next_step = consumed_step + 1;
    if next_step > budget {
        return Some(ResumePlan {
            mode: ResumeMode::Settle,
            messages: Vec::new(),
            next_step: 1,
            max_steps: dao_rs::DEFAULT_MAX_STEPS as usize,
            reused_results: reused,
            unresolved_calls: unresolved,
            status: Some("success".to_string()),
            result: MAX_STEPS_RESULT.to_string(),
            reason: "the task had already spent its step budget".to_string(),
        });
    }

    Some(ResumePlan {
        mode: ResumeMode::Continue,
        messages,
        next_step,
        max_steps: budget,
        reused_results: reused,
        unresolved_calls: unresolved,
        status: None,
        result: String::new(),
        reason: format!("continue from the request of step {baseline_step}"),
    })
}

/// Whether the last resume advanced past its marker (used to reset the retry
/// budget). Kept here so both the launcher and tests share one reading.
pub fn made_progress(events: &[StoredEvent]) -> bool {
    let Some(marker) = events
        .iter()
        .rposition(|event| title(event) == TITLE_RESUMED)
    else {
        return false;
    };
    events[marker + 1..]
        .iter()
        .any(|event| matches!(category(event).as_str(), "llm_response" | "tool_result"))
}
