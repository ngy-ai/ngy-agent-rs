//! Message shaping and tool-call parsing helpers, from `agent/agent_loop/messages.py`
//! and `agent/agent_loop/tool_titles.py`.
//!
//! The provider hands back plain JSON values; these helpers turn one assistant
//! message into the loop's `(name, arguments, id)` calls and splice history into a
//! composed conversation without moving the system preamble.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::file_access::default_workspace_root;
use crate::jsonutil::content_text;

/// One parsed tool call: the name the registry dispatches, the argument object and
/// the provider-issued id a tool result refers back to.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedToolCall {
    pub name: String,
    pub arguments: Map<String, Value>,
    pub id: String,
}

fn new_id() -> String {
    Uuid::new_v4().to_string()
}

/// `_parse_tool_calls`: read the calls of an assistant message, tolerating malformed
/// argument text (which parses as `{}` in the source rather than failing the turn).
pub fn parse_tool_calls(message: &Value) -> Vec<ParsedToolCall> {
    let Some(raw_calls) = message.get("tool_calls").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut parsed = Vec::new();
    for call in raw_calls {
        let Some(function) = call.get("function") else {
            continue;
        };
        let name = function.get("name").and_then(Value::as_str).unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let raw_args = function.get("arguments");
        let arguments = match raw_args {
            Some(Value::String(text)) => serde_json::from_str::<Value>(text)
                .ok()
                .and_then(|value| value.as_object().cloned())
                .unwrap_or_default(),
            Some(Value::Object(map)) => map.clone(),
            _ => Map::new(),
        };
        let id = match call.get("id") {
            Some(Value::String(text)) if !text.is_empty() => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            _ => new_id(),
        };
        parsed.push(ParsedToolCall {
            name: name.to_string(),
            arguments,
            id,
        });
    }
    parsed
}

/// `_tool_fallback_parse`: some providers return a tool call as JSON in plain text.
pub fn tool_fallback_parse(content: &str) -> Option<ParsedToolCall> {
    let text = content.trim();
    if !(text.starts_with('{') && text.ends_with('}')) {
        return None;
    }
    let payload: Value = serde_json::from_str(text).ok()?;
    let object = payload.as_object()?;
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if name.is_empty() {
        return None;
    }
    let arguments = match object.get("arguments") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return None,
    };
    Some(ParsedToolCall {
        name,
        arguments,
        id: new_id(),
    })
}

/// `_with_history`: insert earlier turns between the system preamble and the query.
pub fn with_history(messages: &[Value], history: &[Value]) -> Vec<Value> {
    let insert_at = if messages
        .first()
        .and_then(|message| message.get("role"))
        .and_then(Value::as_str)
        == Some("system")
    {
        1
    } else {
        0
    };
    let mut merged = Vec::with_capacity(messages.len() + history.len());
    merged.extend_from_slice(&messages[..insert_at]);
    merged.extend(history.iter().cloned());
    merged.extend_from_slice(&messages[insert_at..]);
    merged
}

/// `_with_base_dir`: append the working-directory block the model is told about.
pub fn with_base_dir(prompt: &str, base_dir: Option<&str>) -> String {
    let directory = base_dir.unwrap_or("").trim();
    if directory.is_empty() {
        return format!(
            "{prompt}\n\n## Working directory\n\
             This session has no workspace bound, so relative file paths resolve against {}. \
             Use an absolute path when you need a specific location.",
            default_workspace_root(false)
                .to_string_lossy()
                .replace('\\', "/")
        );
    }
    format!(
        "{prompt}\n\n## Working directory\n\
         All project tasks run inside the workspace root folder: {directory}\n\
         Treat this folder as the base for every relative file path and keep all reads \
         and writes inside it."
    )
}

/// `agent.agent_loop.tool_titles.tool_title`.
pub fn tool_title(name: &str, arguments: &Map<String, Value>) -> String {
    let core = core_argument(name, arguments);
    if core.is_empty() {
        name.to_string()
    } else {
        format!("{name} : {core}")
    }
}

const VALUE_LIMIT: usize = 60;

fn core_argument(name: &str, arguments: &Map<String, Value>) -> String {
    let core_keys: &[&str] = match name {
        "exec_command" => &["description", "command"],
        "task_create" => &["subject", "task_id"],
        _ => &[],
    };
    const COMMON_KEYS: [&str; 13] = [
        "description",
        "command",
        "prompt",
        "query",
        "url",
        "file_path",
        "path",
        "pattern",
        "subject",
        "name",
        "task_id",
        "session_id",
        "code",
    ];
    for key in core_keys.iter().chain(COMMON_KEYS.iter()) {
        if let Some(text) = arguments.get(*key).and_then(inline) {
            if !text.is_empty() {
                return text;
            }
        }
    }
    for value in arguments.values() {
        if let Some(text) = inline(value) {
            if !text.is_empty() {
                return text;
            }
        }
    }
    String::new()
}

fn inline(value: &Value) -> Option<String> {
    let raw = match value {
        Value::Bool(_) | Value::Null | Value::Array(_) | Value::Object(_) => return None,
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
    };
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= VALUE_LIMIT {
        return Some(text);
    }
    let clipped: String = text.chars().take(VALUE_LIMIT - 1).collect();
    Some(format!("{}…", clipped.trim_end()))
}

/// `agent.agent_loop.events`-shaped tool call payload helpers.
pub fn tool_result_message(call_id: &str, name: &str, content: &str) -> Value {
    json!({
        "role": "tool",
        "tool_call_id": call_id,
        "name": name,
        "content": content,
    })
}

/// Build the assistant message that goes back into the conversation, without the
/// reasoning trace (gateways reject or bill it when it is sent back).
pub fn strip_reasoning(message: &Value) -> Value {
    match message {
        Value::Object(map) => {
            let mut cleaned = map.clone();
            cleaned.remove("reasoning_content");
            Value::Object(cleaned)
        }
        other => other.clone(),
    }
}

/// `_to_content_text` re-exported for callers that only need the message helper.
pub fn content_text_of(value: Option<&Value>) -> String {
    value.map(content_text).unwrap_or_default()
}
