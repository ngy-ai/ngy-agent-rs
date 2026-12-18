//! `todo_write`: validate the plan, store it session-wide and echo it back, from
//! `agent/tools/todo_write/`.

use serde_json::{Map, Value, json};

use crate::tools::{ToolEnv, ToolOutcome};

const MAX_TODOS: usize = 20;
const STATUSES: [&str; 3] = ["pending", "in_progress", "completed"];

fn error(message: &str, reason: &str) -> ToolOutcome {
    ToolOutcome {
        model_text: format!("Error: {message}"),
        event_category: None,
        event_title: String::new(),
        details: json!({"success": false, "reason": reason, "error": message}),
        images: Vec::new(),
    }
}

/// Parse a `todos` argument that arrived as JSON text (some models send the array
/// back as a string).
fn parse_text(raw: &str) -> Result<Value, String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("todos must be an array of {content, status} objects".to_string());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(value) => Ok(value),
        Err(_) => Err("todos is neither valid JSON nor a list literal".to_string()),
    }
}

fn parse_items(raw: &Value) -> Result<Vec<Value>, String> {
    let value = match raw {
        Value::String(text) => parse_text(text)?,
        other => other.clone(),
    };
    let entries = match value.as_array() {
        Some(entries) => entries,
        None => return Err("todos must be an array of {content, status} objects".to_string()),
    };
    if entries.len() > MAX_TODOS {
        return Err(format!(
            "at most {MAX_TODOS} todos per call, got {}",
            entries.len()
        ));
    }
    let mut items = Vec::with_capacity(entries.len());
    let mut in_progress = 0_usize;
    for (index, entry) in entries.iter().enumerate() {
        let number = index + 1;
        let object = match entry.as_object() {
            Some(object) => object,
            None => {
                return Err(format!(
                    "todo #{number} must be an object with 'content' and 'status'"
                ));
            }
        };
        let content = match object.get("content").and_then(Value::as_str) {
            Some(text) if !text.trim().is_empty() => text.trim().to_string(),
            _ => return Err(format!("todo #{number} needs a non-empty 'content'")),
        };
        let status_value = object
            .get("status")
            .cloned()
            .unwrap_or_else(|| json!("pending"));
        let status = match &status_value {
            Value::String(text) if STATUSES.contains(&text.as_str()) => text.clone(),
            other => {
                let shown = match other {
                    Value::String(text) => format!("'{text}'"),
                    other => other.to_string(),
                };
                return Err(format!(
                    "todo #{number} has unknown status {shown}; use one of: {}",
                    STATUSES.join(", ")
                ));
            }
        };
        if status == "in_progress" {
            in_progress += 1;
        }
        let mut item = Map::new();
        item.insert("content".to_string(), json!(content));
        item.insert("status".to_string(), json!(status));
        items.push(Value::Object(item));
    }
    if in_progress > 1 {
        return Err(format!(
            "{in_progress} todos are 'in_progress'; keep at most one step in progress and leave \
             the rest 'pending'"
        ));
    }
    Ok(items)
}

fn counts(items: &[Value]) -> Value {
    let mut summary = Map::new();
    summary.insert("total".to_string(), json!(items.len()));
    for status in STATUSES {
        let count = items
            .iter()
            .filter(|item| item.get("status").and_then(Value::as_str) == Some(status))
            .count();
        summary.insert(status.to_string(), json!(count));
    }
    Value::Object(summary)
}

/// `render_todos`: the checklist as the model reads it back.
pub fn render_todos(items: &[Value]) -> String {
    let summary = counts(items);
    let completed = summary
        .get("completed")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total = summary.get("total").and_then(Value::as_u64).unwrap_or(0);
    let mut lines = vec![format!("Todo list ({completed}/{total} completed)")];
    if items.is_empty() {
        lines.push("(empty: the plan was cleared)".to_string());
        return lines.join("\n");
    }
    for item in items {
        let status = item
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("pending");
        let marker = match status {
            "in_progress" => "[>]",
            "completed" => "[x]",
            _ => "[ ]",
        };
        let content = item.get("content").and_then(Value::as_str).unwrap_or("");
        lines.push(format!("{marker} {content}"));
    }
    lines.join("\n")
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> Result<ToolOutcome, crate::tools::ToolError> {
    let raw = arguments.get("todos").cloned().unwrap_or(Value::Null);
    let items = match parse_items(&raw) {
        Ok(items) => items,
        Err(message) => return Ok(error(&message, "invalid_argument")),
    };
    if let Some(store) = &env.store
        && !env.todo_private
    {
        let stored = Value::Array(items.clone());
        let saved = store
            .lock()
            .map_err(|_| crate::tools::ToolError::new("todo store is unavailable"))
            .and_then(|store| {
                store
                    .set_session_todos(&env.session_id, &env.task_id, &stored)
                    .map_err(|error| crate::tools::ToolError::new(error.to_string()))
            });
        if let Err(store_error) = saved {
            return Ok(error(
                &format!("the plan could not be saved: {}", store_error.message),
                "store_error",
            ));
        }
    }
    let model_text = render_todos(&items);
    let details = json!({
        "success": true,
        "todos": items,
        "counts": counts(&items),
    });
    Ok(ToolOutcome {
        model_text,
        event_category: None,
        event_title: String::new(),
        details,
        images: Vec::new(),
    })
}
