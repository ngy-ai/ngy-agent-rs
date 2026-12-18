//! The chat messages a task's event log stands for, from `agent/replay.py`.
//!
//! Shared by session history and (later) crash recovery: which fields survive a
//! recorded turn, how a tool call keeps the id its result refers to, and where a
//! replay must stop because a call has no recorded result.

use std::collections::HashMap;

use dao_rs::StoredEvent;
use serde_json::{Map, Value, json};

pub const CATEGORY_LLM_REQUEST: &str = "llm_request";
pub const CATEGORY_LLM_RESPONSE: &str = "llm_response";
pub const CATEGORY_TOOL_RESULT: &str = "tool_result";
pub const CATEGORY_DEBUG: &str = "debug";
pub const CATEGORY_ERROR: &str = "error";

pub fn category(event: &StoredEvent) -> String {
    event.category.trim().to_lowercase()
}

/// The text a `llm_response` event recorded as its answer.
pub fn content_of(event: &StoredEvent) -> String {
    let data = event_data(event);
    match data.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(other) if crate::jsonutil::truthy(other) => pycompat::str_of(other),
        _ => String::new(),
    }
}

/// The event's parsed `data` object; non-object or unreadable payloads are `{}`.
pub fn event_data(event: &StoredEvent) -> Map<String, Value> {
    match serde_json::from_str::<Value>(&event.data) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

pub fn event_step(event: &StoredEvent) -> i64 {
    match event_data(event).get("step") {
        Some(Value::Number(number)) => number.as_i64().unwrap_or(0),
        Some(Value::String(text)) => text.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

/// The chat-style assistant turn recorded with a response event.
pub fn assistant_message(event: &StoredEvent) -> Option<Value> {
    let data = event_data(event);
    let raw = data.get("raw_response")?.as_object()?;
    let first = raw.get("choices")?.as_array()?.first()?.as_object()?;
    let message = first.get("message")?.as_object()?;
    let mut cleaned: Map<String, Value> = message
        .iter()
        .filter(|(key, _)| key.as_str() != "reasoning_content")
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let role = cleaned
        .get("role")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .unwrap_or("assistant")
        .to_string();
    cleaned.insert("role".to_string(), json!(role));
    if cleaned.get("content").is_none_or(Value::is_null) {
        cleaned.insert("content".to_string(), json!(""));
    }
    Some(Value::Object(cleaned))
}

/// `(call_id, name)` per call, assigning ids to calls a provider left without one.
pub fn calls_of(assistant: &mut Value, step: i64) -> Vec<(String, String)> {
    let Some(calls) = assistant
        .get_mut("tool_calls")
        .and_then(Value::as_array_mut)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (index, call) in calls.iter_mut().enumerate() {
        let Some(object) = call.as_object_mut() else {
            continue;
        };
        let name = object
            .get("function")
            .and_then(|function| function.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if name.is_empty() {
            continue;
        }
        let mut call_id = match object.get("id") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            _ => String::new(),
        };
        if call_id.is_empty() {
            call_id = format!("recovered-{step}-{index}");
            object.insert("id".to_string(), json!(call_id));
            let kind = object
                .get("type")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .unwrap_or("function")
                .to_string();
            object.insert("type".to_string(), json!(kind));
        }
        out.push((call_id, name));
    }
    out
}

pub fn tool_message(call_id: &str, name: &str, content: &str) -> Value {
    json!({
        "role": "tool",
        "tool_call_id": call_id,
        "name": name,
        "content": content,
    })
}

/// Recorded tool results by call id.
pub fn tool_results(events: &[StoredEvent]) -> HashMap<String, Map<String, Value>> {
    let mut results = HashMap::new();
    for event in events {
        if category(event) != CATEGORY_TOOL_RESULT {
            continue;
        }
        let data = event_data(event);
        let call_id = match data.get("tool_call_id") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            _ => String::new(),
        };
        if !call_id.is_empty() {
            results.insert(call_id, data);
        }
    }
    results
}

/// Every assistant turn and answered tool call the log recorded, in order.
pub fn exchanged_messages(events: &[StoredEvent]) -> Vec<Value> {
    let results = tool_results(events);
    let mut messages: Vec<Value> = Vec::new();
    for event in events {
        if category(event) != CATEGORY_LLM_RESPONSE {
            continue;
        }
        let Some(mut assistant) = assistant_message(event) else {
            continue;
        };
        let step = match event_step(event) {
            0 => messages.len() as i64 + 1,
            step => step,
        };
        let calls = calls_of(&mut assistant, step);
        if !calls.is_empty()
            && !calls
                .iter()
                .all(|(call_id, _)| results.contains_key(call_id))
        {
            break;
        }
        messages.push(assistant);
        for (call_id, name) in calls {
            let result = results
                .get(&call_id)
                .and_then(|data| data.get("result"))
                .map(|value| match value {
                    Value::String(text) => text.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            messages.push(tool_message(&call_id, &name, &result));
        }
    }
    messages
}
