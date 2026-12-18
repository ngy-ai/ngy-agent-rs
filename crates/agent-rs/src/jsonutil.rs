//! JSON text the way Python's `json.dumps(..., ensure_ascii=False)` writes it.
//!
//! Event payloads are stored as text and replayed by other readers, and the source
//! built those strings with Python's default separators (`, ` and `: `). The
//! difference is whitespace only, but a fixture that compares an event's payload
//! byte for byte would see it, and keeping one writer here is cheaper than keeping
//! two formatting rules in two places.

use serde_json::Value;

fn write_string(out: &mut String, text: &str, ascii: bool) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if ascii && (c as u32) <= 0x7f => out.push(c),
            c if ascii && (c as u32) <= 0xffff => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if ascii => {
                let mut buffer = [0u16; 2];
                for unit in c.encode_utf16(&mut buffer) {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_value(out: &mut String, value: &Value, ascii: bool) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::String(text) => write_string(out, text, ascii),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_value(out, item, ascii);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_string(out, key, ascii);
                out.push_str(": ");
                write_value(out, item, ascii);
            }
            out.push('}');
        }
    }
}

/// One JSON value as Python's `json.dumps(value, ensure_ascii=False)` would text it.
pub fn dumps(value: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, value, false);
    out
}

/// `json.dumps(value)` with Python's default `ensure_ascii=True`, which is how the
/// registry renders a tool's dict result into the model-facing string.
pub fn dumps_ascii(value: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, value, true);
    out
}

fn write_value_sorted(out: &mut String, value: &Value, ascii: bool) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_string(out, key, ascii);
                out.push_str(": ");
                write_value_sorted(out, &map[*key], ascii);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_value_sorted(out, item, ascii);
            }
            out.push(']');
        }
        other => write_value(out, other, ascii),
    }
}

/// `json.dumps(value, sort_keys=True)` (Python's default `ensure_ascii=True` and
/// its default separators). The workflow journal keys its records on this text.
pub fn dumps_sorted_ascii(value: &Value) -> String {
    dumps_sorted_with(value, true)
}

/// `json.dumps(value, sort_keys=True, ensure_ascii=False)`.
pub fn dumps_sorted_unicode(value: &Value) -> String {
    dumps_sorted_with(value, false)
}

fn dumps_sorted_with(value: &Value, ascii: bool) -> String {
    let mut out = String::new();
    write_value_sorted(&mut out, value, ascii);
    out
}

fn write_value_pretty(out: &mut String, value: &Value, ascii: bool, level: usize) {
    match value {
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            let pad = "  ".repeat(level + 1);
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad);
                write_string(out, key, ascii);
                out.push_str(": ");
                write_value_pretty(out, item, ascii, level + 1);
            }
            out.push('\n');
            out.push_str(&"  ".repeat(level));
            out.push('}');
        }
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            let pad = "  ".repeat(level + 1);
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad);
                write_value_pretty(out, item, ascii, level + 1);
            }
            out.push('\n');
            out.push_str(&"  ".repeat(level));
            out.push(']');
        }
        other => write_value(out, other, ascii),
    }
}

/// `json.dumps(value, indent=2, ensure_ascii=False)`: the run snapshots and
/// output files are written in this shape.
pub fn dumps_pretty(value: &Value) -> String {
    let mut out = String::new();
    write_value_pretty(&mut out, value, false, 0);
    out
}

/// `agent.provider.wire.to_content_text`.
pub fn content_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => dumps(other),
    }
}

/// Python truthiness for a JSON value (`if value:`).
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}
