//! Short task names and session titles, from `agent/runtime/naming.py`.
//!
//! Task names are produced when a task starts. Session titles are refreshed by the
//! model after every task settles (ADR-329), using the current title and the
//! session's recent tasks instead of only the first query.

use std::sync::{Arc, Mutex};

use chrono::Local;
use dao_rs::Store;
use serde_json::{Value, json};

use crate::jsonutil::truthy;
use crate::provider::{ChatProvider, ProviderConfig, RequestOptions, build_provider_for};

pub const SESSION_TITLE_MAX_LENGTH: usize = 60;
pub const TASK_NAME_MAX_LENGTH: usize = 20;
pub const SESSION_CONTEXT_MAX_CHARS: usize = 4_000;
pub const SESSION_CONTEXT_MAX_TASKS: usize = 8;
pub const SESSION_TASK_QUERY_CHARS: usize = 400;
pub const SESSION_TASK_RESULT_CHARS: usize = 400;

pub const SESSION_TITLE_PROMPT: &str = "You update the short title of a conversation session. Read the current title and the tasks in the session, then reply with a concise title in the same language as the conversation that captures what the session is about. Reply with the title only: a single line of plain text, without quotes, markdown, or code blocks, and keep it under 20 characters when possible.";
pub const TASK_NAME_PROMPT: &str = "You name tasks for a task list. Summarize the user's task as a very short name in the same language as the request. Reply with the name only, without quotes, and keep it within 20 characters.";

/// One task's slice for the session-title prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionTaskSummary {
    pub name: String,
    pub query: String,
    pub result: String,
}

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

fn looks_like_code(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    const PREFIXES: &[&str] = &[
        "def ",
        "class ",
        "function ",
        "import ",
        "from ",
        "print(",
        "fn ",
        "let ",
        "const ",
        "var ",
        "return ",
        "#",
        "//",
    ];
    if PREFIXES.iter().any(|prefix| lower.starts_with(prefix)) {
        return true;
    }
    const INNER: &[&str] = &[
        "\ndef ",
        "\nclass ",
        "\nfunction ",
        "\nimport ",
        "\nfrom ",
        "\nprint(",
        "\nfn ",
        "\nlet ",
        "\nconst ",
        "\nvar ",
        "\nreturn ",
        "\n#",
        "\n//",
    ];
    INNER.iter().any(|marker| lower.contains(marker))
}

/// Turn a model reply into a one-line label; code-like multi-line replies are rejected.
fn clean_label(content: &str) -> String {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let body = if let Some(rest) = trimmed.strip_prefix("```") {
        let rest = rest
            .find('\n')
            .map(|index| &rest[index + 1..])
            .unwrap_or("");
        let rest = rest.trim_end();
        rest.strip_suffix("```").unwrap_or(rest).trim()
    } else {
        trimmed
    };
    let non_empty_lines = body.lines().filter(|line| !line.trim().is_empty()).count();
    if non_empty_lines > 1 && looks_like_code(body) {
        return String::new();
    }
    let collapsed = body.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .trim_matches('"')
        .trim_matches('\'')
        .trim_matches('`')
        .trim()
        .to_string()
}

fn summarize_messages(
    provider: Option<&dyn ChatProvider>,
    messages: &[Value],
    max_length: usize,
    fallback: impl FnOnce() -> String,
) -> String {
    let Some(provider) = provider else {
        return fallback();
    };
    let options = RequestOptions {
        tool_choice: String::new(),
        max_tokens: None,
        thinking_mode: false,
    };
    let payload = provider.build_request_payload(messages, None, &options);
    let Ok(turn) = provider.chat_completion(&payload) else {
        return fallback();
    };
    let label = clean_label(&content_string(&turn.message));
    if label.is_empty() {
        fallback()
    } else {
        take_chars(&label, max_length)
    }
}

fn summarize(
    provider: Option<&dyn ChatProvider>,
    prompt: &str,
    max_length: usize,
    query: &str,
    fallback: fn(&str) -> String,
) -> String {
    let messages = vec![
        json!({"role": "system", "content": prompt}),
        json!({"role": "user", "content": query}),
    ];
    summarize_messages(provider, &messages, max_length, || fallback(query))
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

fn task_name_for(provider: Option<&dyn ChatProvider>, query: &str) -> Option<String> {
    let text = collapsed(query);
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= TASK_NAME_MAX_LENGTH {
        return Some(text);
    }
    Some(summarize(
        provider,
        TASK_NAME_PROMPT,
        TASK_NAME_MAX_LENGTH,
        query,
        fallback_task_name,
    ))
}

pub fn update_task_name(
    store: &Store,
    task_id: &str,
    provider: Option<&dyn ChatProvider>,
    query: &str,
) {
    let Some(name) = task_name_for(provider, query) else {
        return;
    };
    if matches!(store.update_task_name(task_id, &name), Ok(true)) {
        crate::live::publish_topics(&[crate::live::TOPIC_TASKS]);
    }
}

fn truncate_collapsed(text: &str, limit: usize) -> String {
    take_chars(&collapsed(text), limit)
}

/// Build the user message that gives the model the current title and recent tasks.
pub fn session_title_user_message(current_title: &str, tasks: &[SessionTaskSummary]) -> String {
    let header = format!(
        "Current session title: {}\n\nTasks in this session (oldest to newest):",
        if current_title.trim().is_empty() {
            "(none)"
        } else {
            current_title.trim()
        }
    );
    let mut budget = SESSION_CONTEXT_MAX_CHARS.saturating_sub(header.chars().count());
    let start = tasks.len().saturating_sub(SESSION_CONTEXT_MAX_TASKS);
    let mut items: Vec<String> = Vec::new();
    for task in tasks[start..].iter().rev() {
        let query = truncate_collapsed(&task.query, SESSION_TASK_QUERY_CHARS);
        let result = truncate_collapsed(&task.result, SESSION_TASK_RESULT_CHARS);
        let mut item = format!(
            "\n- Request: {}",
            if query.is_empty() { "(empty)" } else { &query }
        );
        if !task.name.trim().is_empty() {
            item.push_str(&format!("\n  Task name: {}", collapsed(&task.name)));
        }
        item.push_str(&format!(
            "\n  Result: {}",
            if result.is_empty() {
                "(no result)"
            } else {
                &result
            }
        ));
        let cost = item.chars().count();
        if cost > budget && !items.is_empty() {
            break;
        }
        budget = budget.saturating_sub(cost);
        items.push(item);
    }
    items.reverse();
    let body = if items.is_empty() {
        "\n(none)".to_string()
    } else {
        items.join("")
    };
    format!("{header}{body}")
}

pub fn session_title_messages(current_title: &str, tasks: &[SessionTaskSummary]) -> Vec<Value> {
    vec![
        json!({"role": "system", "content": SESSION_TITLE_PROMPT}),
        json!({"role": "user", "content": session_title_user_message(current_title, tasks)}),
    ]
}

fn is_placeholder_session_title(title: &str) -> bool {
    let trimmed = title.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("Default Session")
        || trimmed.eq_ignore_ascii_case("New Session")
    {
        return true;
    }
    chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S").is_ok()
}

/// Compute the next session title after a task settles.
///
/// Returns `None` when the model failed and the existing title is already useful:
/// keeping a good title is better than replacing it with the latest query.
pub fn summarize_session_title(
    provider: Option<&dyn ChatProvider>,
    current_title: &str,
    tasks: &[SessionTaskSummary],
    fallback_query: &str,
) -> Option<String> {
    let messages = session_title_messages(current_title, tasks);
    let label = summarize_messages(provider, &messages, SESSION_TITLE_MAX_LENGTH, || {
        String::new()
    });
    if !label.is_empty() {
        return Some(label);
    }
    if is_placeholder_session_title(current_title) {
        Some(fallback_session_title(fallback_query))
    } else {
        None
    }
}

/// Rename a session from the current title and its tasks; `true` when written.
pub fn update_session_title(
    store: &Store,
    session_id: Option<&str>,
    provider: Option<&dyn ChatProvider>,
    current_title: &str,
    tasks: &[SessionTaskSummary],
    fallback_query: &str,
) -> bool {
    let Some(session_id) = session_id.filter(|text| !text.is_empty()) else {
        return false;
    };
    let Some(title) = summarize_session_title(provider, current_title, tasks, fallback_query)
    else {
        return false;
    };
    if title == current_title || title.trim().is_empty() {
        return false;
    }
    if matches!(store.update_session_name(session_id, &title), Ok(true)) {
        crate::live::publish_topics(&[crate::live::TOPIC_SESSIONS]);
        true
    } else {
        false
    }
}

/// Background entry point used by the runner after a fresh task starts.
pub fn spawn_task_naming(
    store: Arc<Mutex<Store>>,
    task_id: String,
    provider_protocol: String,
    provider_config: ProviderConfig,
    query: String,
) {
    std::thread::spawn(move || {
        let provider = build_provider_for(&provider_protocol, provider_config).ok();
        let Some(name) = task_name_for(provider.as_deref(), &query) else {
            return;
        };
        let Ok(store) = store.lock() else {
            return;
        };
        if matches!(store.update_task_name(&task_id, &name), Ok(true)) {
            crate::live::publish_topics(&[crate::live::TOPIC_TASKS]);
        }
    });
}

/// Background entry point used by the runner after a task settles.
pub fn spawn_session_renaming(
    store: Arc<Mutex<Store>>,
    session_id: Option<String>,
    fallback_query: String,
    provider_protocol: String,
    provider_config: ProviderConfig,
) {
    let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
        return;
    };
    std::thread::spawn(move || {
        let (current_title, tasks) = {
            let Ok(store) = store.lock() else {
                return;
            };
            let current_title = store
                .get_session(&session_id)
                .ok()
                .flatten()
                .map(|session| session.name)
                .unwrap_or_default();
            let mut tasks = store
                .list_tasks(Some(&session_id))
                .unwrap_or_default()
                .into_iter()
                .map(|task| SessionTaskSummary {
                    name: task.name,
                    query: task.query,
                    result: task.result,
                })
                .collect::<Vec<_>>();
            if tasks.is_empty() && !fallback_query.trim().is_empty() {
                tasks.push(SessionTaskSummary {
                    name: String::new(),
                    query: fallback_query.clone(),
                    result: String::new(),
                });
            }
            (current_title, tasks)
        };
        let provider = build_provider_for(&provider_protocol, provider_config).ok();
        let Some(title) =
            summarize_session_title(provider.as_deref(), &current_title, &tasks, &fallback_query)
        else {
            return;
        };
        if title == current_title || title.trim().is_empty() {
            return;
        }
        let Ok(store) = store.lock() else {
            return;
        };
        if matches!(store.update_session_name(&session_id, &title), Ok(true)) {
            crate::live::publish_topics(&[crate::live::TOPIC_SESSIONS]);
        }
    });
}
