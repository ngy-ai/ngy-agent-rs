//! Short task names and session titles, from `agent/runtime/naming.py`.
//!
//! Both labels come from the model when reachable and from the query when it is
//! not. Naming runs on its own thread so a slow model never delays the answer.

use std::sync::{Arc, Mutex};

use chrono::Local;
use dao_rs::Store;
use serde_json::{Value, json};

use crate::jsonutil::truthy;
use crate::provider::{ChatProvider, ProviderConfig, RequestOptions, build_provider_for};

pub const SESSION_TITLE_MAX_LENGTH: usize = 60;
pub const TASK_NAME_MAX_LENGTH: usize = 20;
pub const SESSION_TITLE_PROMPT: &str = "You generate a very short session title for a task list. Summarize the user's task into a concise title using the same language as the request. Reply with the title only, without quotes, and keep it under 20 characters when possible.";
pub const TASK_NAME_PROMPT: &str = "You name tasks for a task list. Summarize the user's task as a very short name in the same language as the request. Reply with the name only, without quotes, and keep it within 20 characters.";

pub fn default_session_name() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn collapsed(query: &str) -> String {
    query.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

pub fn fallback_session_title(query: &str) -> String {
    let text = collapsed(query);
    if text.is_empty() {
        default_session_name()
    } else {
        take_chars(&text, SESSION_TITLE_MAX_LENGTH)
    }
}

pub fn fallback_task_name(query: &str) -> String {
    take_chars(&collapsed(query), TASK_NAME_MAX_LENGTH)
}

fn content_string(message: &Value) -> String {
    match message.get("content") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) if truthy(other) => pycompat::str_of(other),
        Some(_) => String::new(),
    }
}

fn clean_label(content: &str) -> String {
    let trimmed = content.trim().trim_matches('"').trim_matches('\'').trim();
    trimmed.to_string()
}

fn summarize(
    provider: Option<&dyn ChatProvider>,
    prompt: &str,
    max_length: usize,
    query: &str,
    fallback: fn(&str) -> String,
) -> String {
    let Some(provider) = provider else {
        return fallback(query);
    };
    let messages = vec![
        json!({"role": "system", "content": prompt}),
        json!({"role": "user", "content": query}),
    ];
    let options = RequestOptions {
        tool_choice: String::new(),
        max_tokens: None,
        thinking_mode: false,
    };
    let payload = provider.build_request_payload(&messages, None, &options);
    let Ok(turn) = provider.chat_completion(&payload) else {
        return fallback(query);
    };
    let label = clean_label(&content_string(&turn.message));
    if label.is_empty() {
        fallback(query)
    } else {
        take_chars(&label, max_length)
    }
}

pub fn fallback_summarize(
    provider: Option<&dyn ChatProvider>,
    prompt: &str,
    max_length: usize,
    query: &str,
    fallback: fn(&str) -> String,
) -> String {
    summarize(provider, prompt, max_length, query, fallback)
}

pub fn is_first_task_in_session(store: &Store, session_id: Option<&str>) -> bool {
    let Some(session_id) = session_id.filter(|text| !text.is_empty()) else {
        return true;
    };
    match store.get_session(session_id) {
        Ok(Some(session)) => session.task_count <= 1,
        _ => true,
    }
}

pub fn update_task_name(
    store: &Store,
    task_id: &str,
    provider: Option<&dyn ChatProvider>,
    query: &str,
) {
    let text = collapsed(query);
    if text.is_empty() {
        return;
    }
    if text.chars().count() <= TASK_NAME_MAX_LENGTH {
        if matches!(store.update_task_name(task_id, &text), Ok(true)) {
            crate::live::publish_topics(&[crate::live::TOPIC_TASKS]);
        }
        return;
    }
    let name = summarize(
        provider,
        TASK_NAME_PROMPT,
        TASK_NAME_MAX_LENGTH,
        query,
        fallback_task_name,
    );
    if matches!(store.update_task_name(task_id, &name), Ok(true)) {
        crate::live::publish_topics(&[crate::live::TOPIC_TASKS]);
    }
}

pub fn update_session_title(
    store: &Store,
    session_id: Option<&str>,
    provider: Option<&dyn ChatProvider>,
    query: &str,
) {
    let Some(session_id) = session_id.filter(|text| !text.is_empty()) else {
        return;
    };
    let title = summarize(
        provider,
        SESSION_TITLE_PROMPT,
        SESSION_TITLE_MAX_LENGTH,
        query,
        fallback_session_title,
    );
    if !title.is_empty() {
        if matches!(store.update_session_name(session_id, &title), Ok(true)) {
            crate::live::publish_topics(&[crate::live::TOPIC_SESSIONS]);
        }
    }
}

/// Both naming steps; only the session's first task renames the conversation.
pub fn name_task_and_session(
    store: &Store,
    task_id: &str,
    session_id: Option<&str>,
    provider: Option<&dyn ChatProvider>,
    query: &str,
) {
    update_task_name(store, task_id, provider, query);
    if is_first_task_in_session(store, session_id) {
        update_session_title(store, session_id, provider, query);
    }
}

/// Background entry point used by the runner after a fresh task starts.
pub fn spawn_task_naming(
    store: Arc<Mutex<Store>>,
    task_id: String,
    session_id: Option<String>,
    provider_protocol: String,
    provider_config: ProviderConfig,
    query: String,
) {
    std::thread::spawn(move || {
        let provider = build_provider_for(&provider_protocol, provider_config).ok();
        let Ok(store) = store.lock() else {
            return;
        };
        name_task_and_session(
            &store,
            &task_id,
            session_id.as_deref(),
            provider.as_deref(),
            &query,
        );
    });
}
