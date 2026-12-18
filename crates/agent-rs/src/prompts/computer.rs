//! The `computer` permission kind: target, dialog summary and detail block,
//! from `agent/tools/permissions.py` and `computer_control/preview.py`.

use serde_json::{Map, Value};

use super::{py_text_or_empty, truncate_preview};
use crate::jsonutil::truthy;

fn is_blank(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) if text.is_empty() => true,
        _ => false,
    }
}

fn first_truthy<'a>(arguments: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .find_map(|key| arguments.get(*key).filter(|value| truthy(value)))
}

fn launch_identity(arguments: &Map<String, Value>) -> Option<String> {
    if let Some(value) = first_truthy(arguments, &["aumid", "path", "name"]) {
        return Some(pycompat::str_of(value));
    }
    let urls = arguments.get("urls").filter(|value| truthy(value));
    match urls {
        Some(Value::Array(items)) if !items.is_empty() => Some(pycompat::str_of(&items[0])),
        Some(Value::Array(_)) => None,
        Some(value) => Some(pycompat::str_of(value)),
        None => None,
    }
}

/// What a desktop action is aimed at, for session rules and the dialog.
pub fn computer_target(arguments: &Map<String, Value>) -> Option<String> {
    let action = py_text_or_empty(arguments.get("action"))
        .trim()
        .to_lowercase();
    if action.is_empty() {
        return None;
    }

    if action == "launch_app" {
        return Some(match launch_identity(arguments) {
            Some(ident) if !ident.is_empty() => format!("launch_app:{ident}"),
            _ => "launch_app".to_string(),
        });
    }

    let mut parts = vec![action];
    if !is_blank(arguments.get("pid")) {
        parts.push(format!(
            "pid={}",
            pycompat::str_of(arguments.get("pid").expect("checked above"))
        ));
    }
    if !is_blank(arguments.get("window_id")) {
        parts.push(format!(
            "window={}",
            pycompat::str_of(arguments.get("window_id").expect("checked above"))
        ));
    }
    Some(parts.join(":"))
}

/// One dialog line: what will happen, and where.
pub fn computer_summary(action: &str, arguments: &Map<String, Value>) -> String {
    if action == "launch_app" {
        return match launch_identity(arguments) {
            Some(ident) if !ident.is_empty() => format!("Launch {ident}"),
            _ => "Launch an app".to_string(),
        };
    }

    let mut where_text = String::new();
    if !is_blank(arguments.get("pid")) {
        where_text.push_str(&format!(
            " on pid {}",
            pycompat::str_of(arguments.get("pid").expect("checked above"))
        ));
    }
    if !is_blank(arguments.get("window_id")) {
        where_text.push_str(&format!(
            " window {}",
            pycompat::str_of(arguments.get("window_id").expect("checked above"))
        ));
    }
    format!("{action}{where_text}")
}

/// The dialog's detail block: the action's arguments, trimmed.
pub fn computer_details(arguments: &Map<String, Value>) -> Map<String, Value> {
    let mut details = Map::new();
    let action = py_text_or_empty(arguments.get("action"))
        .trim()
        .to_lowercase();
    if !action.is_empty() {
        details.insert("action".to_string(), Value::String(action));
    }

    for key in [
        "pid",
        "window_id",
        "element_token",
        "x",
        "y",
        "delivery_mode",
    ] {
        let Some(value) = arguments.get(key) else {
            continue;
        };
        if value.is_null() || value == &Value::String(String::new()) {
            continue;
        }
        details.insert(key.to_string(), value.clone());
    }

    if let Some(Value::String(text)) = arguments.get("text") {
        if !text.is_empty() {
            details.insert("text".to_string(), Value::String(truncate_preview(text)));
        }
    }

    for key in ["key", "keys", "path", "name", "aumid", "urls"] {
        let Some(value) = arguments.get(key) else {
            continue;
        };
        let empty = value.is_null()
            || value == &Value::String(String::new())
            || matches!(value, Value::Array(items) if items.is_empty());
        if !empty {
            details.insert(key.to_string(), value.clone());
        }
    }
    details
}
