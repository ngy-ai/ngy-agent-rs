//! Two small helpers a workflow script relies on instead of trusting the model,
//! from `agent/workflows/schema.py`.
//!
//! - [`validate`] validates the JSON a sub-agent returned against the schema the
//!   script asked for; a sub-agent's answer is prose until it has been checked.
//! - [`parse_json_document`] pulls one JSON value out of an answer that may have
//!   been wrapped in a Markdown fence or in a sentence.
//!
//! Deliberately minimal: object/array/string/boolean/number/integer plus `enum`
//! and `required`. A workflow's schema is written by the host in the same commit
//! as the script that validates against it, so a full JSON Schema implementation
//! would be a dependency buying nothing.

use serde_json::{Deserializer, Value};

use crate::jsonutil::truthy;

/// `SimpleJsonSchema.validate`: `(ok, error)` for one value against one schema.
pub fn validate(value: &Value, schema: &Value) -> (bool, String) {
    let Some(schema) = schema.as_object() else {
        return (true, String::new());
    };
    if let Some(enum_values) = schema.get("enum") {
        let matched = enum_values
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == value));
        if !matched {
            return (
                false,
                format!("expected one of {}", pycompat::repr(enum_values)),
            );
        }
    }
    let kind = schema.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "object" => validate_object(value, schema),
        "array" => validate_array(value, schema),
        "string" => (
            matches!(value, Value::String(_)),
            if matches!(value, Value::String(_)) {
                String::new()
            } else {
                "expected string".to_string()
            },
        ),
        "boolean" => (
            matches!(value, Value::Bool(_)),
            if matches!(value, Value::Bool(_)) {
                String::new()
            } else {
                "expected boolean".to_string()
            },
        ),
        "integer" => {
            let ok = matches!(
                value,
                Value::Number(number) if number.is_i64() || number.is_u64()
            );
            (
                ok,
                if ok {
                    String::new()
                } else {
                    "expected integer".to_string()
                },
            )
        }
        "number" => (
            matches!(value, Value::Number(_)),
            if matches!(value, Value::Number(_)) {
                String::new()
            } else {
                "expected number".to_string()
            },
        ),
        _ => (true, String::new()),
    }
}

fn validate_object(value: &Value, schema: &serde_json::Map<String, Value>) -> (bool, String) {
    let Some(object) = value.as_object() else {
        return (false, "expected object".to_string());
    };
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for key in required {
            if let Some(key) = key.as_str()
                && !object.contains_key(key)
            {
                return (false, format!("missing required key '{key}'"));
            }
        }
    }
    if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
        for (key, sub) in properties {
            if let Some(item) = object.get(key) {
                let (ok, error) = validate(item, sub);
                if !ok {
                    return (false, format!("{key}: {error}"));
                }
            }
        }
    }
    (true, String::new())
}

fn validate_array(value: &Value, schema: &serde_json::Map<String, Value>) -> (bool, String) {
    let Some(items) = value.as_array() else {
        return (false, "expected array".to_string());
    };
    if let Some(sub) = schema.get("items")
        && truthy(sub)
    {
        for (index, item) in items.iter().enumerate() {
            let (ok, error) = validate(item, sub);
            if !ok {
                return (false, format!("[{index}]: {error}"));
            }
        }
    }
    (true, String::new())
}

/// Python's `str.splitlines()`: line boundaries include `\r\n`, `\r`, `\n` and
/// the other separators `str.splitlines` recognizes.
pub(crate) fn split_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            '\n' | '\u{0b}' | '\u{0c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}'
            | '\u{2029}' => {
                lines.push(std::mem::take(&mut current));
            }
            other => current.push(other),
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// The JSON value in `text`, tolerating a fence or a sentence around it.
///
/// `Err` carries the source's `ValueError` message; the caller then owns the
/// decision to retry or to fail.
pub fn parse_json_document(text: &str) -> Result<Value, String> {
    let mut stripped = text.trim().to_string();
    if stripped.is_empty() {
        return Err("the answer was empty".to_string());
    }
    if stripped.starts_with("```") {
        let mut lines = split_lines(&stripped);
        if !lines.is_empty() {
            lines.remove(0);
        }
        if lines.last().is_some_and(|line| line.trim() == "```") {
            lines.pop();
        }
        stripped = lines.join("\n").trim().to_string();
    }
    if let Ok(value) = serde_json::from_str::<Value>(&stripped) {
        return Ok(value);
    }
    for (position, character) in stripped.char_indices() {
        if character != '{' && character != '[' {
            continue;
        }
        let mut stream = Deserializer::from_str(&stripped[position..]).into_iter::<Value>();
        if let Some(Ok(value)) = stream.next() {
            return Ok(value);
        }
    }
    Err("no JSON document was found in the answer".to_string())
}
