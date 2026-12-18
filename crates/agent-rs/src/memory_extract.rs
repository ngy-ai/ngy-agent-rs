//! Facts a finished task learned, from `agent/runtime/memory_extract.py`.
//!
//! The model returns candidates, never writes: every one passes the same
//! `parse_record` / `should_store` checks as `memory_save`, and duplicates or
//! task-scoped notes are dropped before anything touches the library.

use std::sync::{Arc, Mutex};

use dao_rs::{Memory, MemoryUpsert, Store};
use serde_json::{Map, Value, json};

use crate::events::EventEmitter;
use crate::jsonutil::truthy;
use crate::provider::{ChatProvider, ProviderConfig, RequestOptions, build_provider_for};
use crate::tools::memory_notes::{
    MAX_MEMORIES, ParsedMemory, duplicate_reason, parse_record, render_memory_line,
};

pub const MAX_CANDIDATES: usize = 3;
pub const MAX_SOURCE_CHARS: usize = 4_000;
pub const MAX_EXISTING_CHARS: usize = 2_000;

pub const EXTRACT_PROMPT: &str = "You read one finished task (the user's request and the agent's final answer) and keep what a later session would still need. Return only a JSON array, at most 3 items, each shaped like {\"name\": \"short-slug\", \"type\": \"user|feedback|project|reference\", \"description\": \"one line\", \"body\": \"a few sentences\", \"scope\": \"persistent|current_task\"}.\nTypes: user = a lasting preference of the user (tooling, style, language); feedback = working feedback that still applies next time (how to do the work); project = a stable fact about the project (decisions, constraints, layout); reference = where something lives outside the repo (a page, a ticket, a system).\nReturn [] when nothing durable is in it: no lasting preference, no standing rule about how work should be done, no stable project fact, no reference to where something lives. Commands, temporary paths, intermediate findings, and anything that only constrained this task are scope 'current_task' and are not worth returning at all. Write the body in the language the user used. Never invent a fact: only keep what the exchange actually says.";

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn message_content(message: &Value) -> String {
    match message.get("content") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) if truthy(other) => pycompat::str_of(other),
        Some(_) => String::new(),
    }
}

fn raw_text(value: &str) -> String {
    value.trim().to_string()
}

/// The valid candidates inside a model answer; malformed entries are ignored.
pub fn parse_candidates(text: &str) -> Vec<ParsedMemory> {
    let raw = raw_text(text);
    let Some(start) = raw.find('[') else {
        return Vec::new();
    };
    let Some(end) = raw.rfind(']') else {
        return Vec::new();
    };
    if end <= start {
        return Vec::new();
    }
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&raw[start..=end]) else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        if let Ok(record) = parse_record(object, true) {
            candidates.push(record);
        }
        if candidates.len() >= MAX_CANDIDATES {
            break;
        }
    }
    candidates
}

fn build_user_message(query: &str, result: &str, existing: &[Memory]) -> String {
    let known: Vec<&Memory> = existing.iter().take(MAX_MEMORIES as usize).collect();
    let index: String = known
        .iter()
        .map(|record| render_memory_line(record))
        .collect::<Vec<_>>()
        .join("\n");
    let index = take_chars(&index, MAX_EXISTING_CHARS);
    format!(
        "Existing memories (do not repeat them; use the same name only to correct one):\n{}\n\n\
         User request:\n{}\n\nFinal answer:\n{}",
        if index.is_empty() { "(none)" } else { &index },
        take_chars(query, MAX_SOURCE_CHARS),
        take_chars(result, MAX_SOURCE_CHARS),
    )
}

/// Ask the model what in this exchange belongs in the library; `[]` on failure.
pub fn extract_memories(
    provider: &dyn ChatProvider,
    query: &str,
    result: &str,
    existing: &[Memory],
) -> Vec<ParsedMemory> {
    let user_message = build_user_message(query, result, existing);
    let messages = vec![
        json!({"role": "system", "content": EXTRACT_PROMPT}),
        json!({"role": "user", "content": user_message}),
    ];
    let options = RequestOptions {
        tool_choice: String::new(),
        max_tokens: None,
        thinking_mode: false,
    };
    let payload = provider.build_request_payload(&messages, None, &options);
    let Ok(turn) = provider.chat_completion(&payload) else {
        return Vec::new();
    };
    parse_candidates(&message_content(&turn.message))
}

fn to_payload(record: &ParsedMemory) -> Map<String, Value> {
    let mut object = Map::new();
    object.insert("name".to_string(), json!(record.name));
    object.insert("type".to_string(), json!(record.kind));
    object.insert("description".to_string(), json!(record.description));
    object.insert("body".to_string(), json!(record.body));
    object
}

/// Write candidates that still add something; returns the stored records.
pub fn save_candidates(store: &Store, candidates: &[ParsedMemory], task_id: &str) -> Vec<Memory> {
    let mut saved = Vec::new();
    for record in candidates {
        let existing = store.list_memories().unwrap_or_default();
        if duplicate_reason(record, &existing).is_some() {
            continue;
        }
        let known = existing.iter().any(|item| item.name == record.name);
        if existing.len() >= MAX_MEMORIES as usize && !known {
            break;
        }
        match store.upsert_memory(MemoryUpsert {
            name: record.name.clone(),
            kind: record.kind.clone(),
            description: record.description.clone(),
            body: record.body.clone(),
            source_task_id: task_id.to_string(),
        }) {
            Ok(memory) => saved.push(memory),
            Err(_) => continue,
        }
    }
    saved
}

/// Read one finished task and keep what it learned, if memory auto-extraction is on.
pub fn learned_after_task(
    store: &Store,
    task_id: &str,
    query: &str,
    result: &str,
    provider: &dyn ChatProvider,
) -> Option<(usize, Vec<String>)> {
    let config = store.memory_config().unwrap_or_default();
    if !(config.enabled && config.auto_extract) {
        return None;
    }
    if result.trim().is_empty() {
        return None;
    }
    let existing = store.list_memories().unwrap_or_default();
    let candidates = extract_memories(provider, query, result, &existing);
    if candidates.is_empty() {
        return None;
    }
    let saved = save_candidates(store, &candidates, task_id);
    if saved.is_empty() {
        return None;
    }
    let names: Vec<String> = saved.iter().map(|record| record.name.clone()).collect();
    Some((saved.len(), names))
}

fn emit_updated(emitter: &EventEmitter, task_id: &str, saved: usize, names: Vec<String>) {
    emitter.debug(
        "Memories updated",
        json!({
            "task_id": task_id,
            "saved": saved,
            "names": names,
        }),
    );
    // The memory library changed off the window's thread; the page re-reads on
    // this invalidation instead of waiting for a manual refresh.
    crate::live::publish_topics(&[crate::live::TOPIC_MEMORIES]);
}

/// Runnable convenience with the emitter called after the store read/write.
pub fn extract_after_task(
    store: &Store,
    emitter: &EventEmitter,
    task_id: &str,
    query: &str,
    result: &str,
    provider: &dyn ChatProvider,
) {
    if let Some((saved, names)) = learned_after_task(store, task_id, query, result, provider) {
        emit_updated(emitter, task_id, saved, names);
    }
}

/// Background entry point used by the runner after a successful task.
pub fn spawn_after_task(
    store: Arc<Mutex<Store>>,
    emitter: EventEmitter,
    task_id: String,
    query: String,
    result: String,
    provider_protocol: String,
    provider_config: ProviderConfig,
) {
    {
        let Ok(store) = store.lock() else {
            return;
        };
        let Ok(config) = store.memory_config() else {
            return;
        };
        if !(config.enabled && config.auto_extract) || result.trim().is_empty() {
            return;
        }
    }
    std::thread::spawn(move || {
        let Ok(provider) = build_provider_for(&provider_protocol, provider_config) else {
            return;
        };
        let learned = {
            let Ok(store) = store.lock() else {
                return;
            };
            learned_after_task(&store, &task_id, &query, &result, provider.as_ref())
        };
        if let Some((saved, names)) = learned {
            emit_updated(&emitter, &task_id, saved, names);
        }
    });
}

/// Kept for callers that build a candidate map directly in tests.
pub fn candidate_map(record: &ParsedMemory) -> Map<String, Value> {
    to_payload(record)
}
