//! Session transcript for a new task, from `agent/history.py`.
//!
//! A turn is rebuilt from the session's finished (`success`) tasks: the question,
//! the assistant/tool messages replayed from its event log, and the recorded answer
//! as the closing word. Budgets keep the newest turns and, for the newest one, the
//! question and answer while dropping whole intermediate steps oldest first.

use std::collections::HashMap;

use dao_rs::{Store, Task};
use serde_json::{Map, Value, json};

use crate::replay::exchanged_messages;

pub const MAX_HISTORY_MESSAGES: usize = 40;
pub const MAX_HISTORY_CHARS: usize = 24_000;
pub const MAX_MESSAGE_CHARS: usize = 8_000;
const TRUNCATION_NOTE: &str = "\n… (truncated)";

fn clip(text: &str) -> String {
    if text.chars().count() <= MAX_MESSAGE_CHARS {
        return text.to_string();
    }
    let head: String = text.chars().take(MAX_MESSAGE_CHARS).collect();
    format!("{}{}", head.trim_end(), TRUNCATION_NOTE)
}

fn message_text(message: &Map<String, Value>) -> String {
    match message.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn cost(messages: &[Value]) -> usize {
    messages
        .iter()
        .map(|message| {
            message
                .as_object()
                .map(|object| message_text(object).chars().count())
                .unwrap_or(0)
        })
        .sum()
}

fn close_with_answer(messages: &mut Vec<Value>, answer: &str) {
    if let Some(last) = messages.last_mut().and_then(Value::as_object_mut) {
        let is_assistant = last.get("role").and_then(Value::as_str) == Some("assistant");
        let has_calls = match last.get("tool_calls") {
            Some(Value::Array(calls)) => !calls.is_empty(),
            Some(Value::Null) | None => false,
            Some(_) => true,
        };
        if is_assistant && !has_calls {
            last.insert("content".to_string(), json!(answer));
            return;
        }
    }
    messages.push(json!({"role": "assistant", "content": answer}));
}

/// Split messages into steps: an assistant turn plus the tool results it produced.
fn steps(messages: &[Value]) -> Vec<Vec<Value>> {
    let mut out: Vec<Vec<Value>> = Vec::new();
    for message in messages {
        let is_tool = message.get("role").and_then(Value::as_str) == Some("tool");
        if is_tool && !out.is_empty() {
            if let Some(last) = out.last_mut() {
                last.push(message.clone());
            }
            continue;
        }
        out.push(vec![message.clone()]);
    }
    out
}

/// Keep question and answer plus as many newest whole steps as the budget allows.
fn fitted(messages: Vec<Value>, max_messages: usize, max_chars: usize) -> Vec<Value> {
    if messages.len() <= 2 {
        return messages;
    }
    let question = messages[0].clone();
    let answer = messages[messages.len() - 1].clone();
    let count_budget = max_messages.saturating_sub(2);
    let base_cost = cost(&[question.clone(), answer.clone()]);
    let mut char_budget = max_chars.saturating_sub(base_cost) as i64;
    let mut kept_steps: Vec<Vec<Value>> = Vec::new();
    let mut kept_messages = 0_usize;
    let middle = steps(&messages[1..messages.len() - 1]);
    for step in middle.into_iter().rev() {
        let step_cost = cost(&step);
        if kept_messages + step.len() > count_budget || step_cost as i64 > char_budget {
            break;
        }
        kept_messages += step.len();
        char_budget -= step_cost as i64;
        kept_steps.push(step);
    }
    let mut out = vec![question];
    for step in kept_steps.into_iter().rev() {
        out.extend(step);
    }
    out.push(answer);
    out
}

fn finished_tasks(store: &Store, session_id: &str) -> Vec<Task> {
    let tasks = store.list_tasks(Some(session_id)).unwrap_or_default();
    tasks
        .into_iter()
        .filter(|task| task.status == "success")
        .filter(|task| !task.query.trim().is_empty() && !task.result.trim().is_empty())
        .collect()
}

fn turn_messages(store: &Store, task: &Task) -> Vec<Value> {
    let events = store
        .task_events_with_data(&task.task_id)
        .unwrap_or_default();
    let mut messages = vec![json!({
        "role": "user",
        "content": task.query.trim(),
    })];
    messages.extend(exchanged_messages(&events));
    for message in &mut messages {
        if let Some(object) = message.as_object_mut() {
            if let Some(Value::String(content)) = object.get("content") {
                let clipped = clip(content);
                object.insert("content".to_string(), json!(clipped));
            }
        }
    }
    let answer = clip(task.result.trim());
    close_with_answer(&mut messages, &answer);
    messages
}

/// `build_session_history`: earlier finished turns of the session, oldest first.
pub fn build_session_history(store: &Store, session_id: Option<&str>) -> Vec<Value> {
    let Some(session_id) = session_id.filter(|text| !text.is_empty()) else {
        return Vec::new();
    };
    build_session_history_with_budget(
        store,
        session_id,
        MAX_HISTORY_MESSAGES,
        MAX_HISTORY_CHARS,
        None,
    )
    .0
}

/// Same, with explicit budgets and an optional per-task turn override (fixtures).
pub fn build_session_history_with_budget(
    store: &Store,
    session_id: &str,
    max_messages: usize,
    max_chars: usize,
    turns_override: Option<HashMap<String, Vec<Value>>>,
) -> (Vec<Value>, Vec<Vec<Value>>) {
    let tasks = finished_tasks(store, session_id);
    let mut kept: Vec<Vec<Value>> = Vec::new();
    let mut used_messages = 0_usize;
    let mut used_chars = 0_usize;
    for task in tasks.iter().rev() {
        let turn = match &turns_override {
            Some(turns) if turns.contains_key(&task.task_id) => turns[&task.task_id].clone(),
            _ => turn_messages(store, task),
        };
        let mut turn = turn;
        if kept.is_empty() {
            turn = fitted(turn, max_messages, max_chars);
        } else if used_messages + turn.len() > max_messages || used_chars + cost(&turn) > max_chars
        {
            break;
        }
        used_messages += turn.len();
        used_chars += cost(&turn);
        kept.push(turn);
    }
    let mut messages = Vec::new();
    for turn in kept.iter().rev() {
        messages.extend(turn.iter().cloned());
    }
    (messages, kept)
}
