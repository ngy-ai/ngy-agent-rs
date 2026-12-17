//! Python runtime semantics that a port must reproduce byte for byte: `str()` and
//! `repr()` of JSON-shaped values, CPython's `repr(float)`, `json.dumps(...,
//! ensure_ascii=False)`, code-point truncation with Python slice rules, and the
//! `re.sub(r"[^a-z0-9]+", "_", ...)` normalization.
//!
//! A `serde_json::Value` is the only shape a recorded case can carry, so these cover the
//! Python types that map onto JSON. Anything the original can hold but JSON cannot
//! (arbitrary objects, a real `opentelemetry` span) is outside this module by design.

#![forbid(unsafe_code)]

use serde_json::Value;

/// The Python type name for a JSON value, as `AttributeError` spells it.
pub fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// CPython's `repr(float)`: shortest round-trip digits, fixed notation while
/// `-4 < decpt <= 16`, scientific outside it, `.0` after integral fixed values.
pub fn float_repr(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    // Rust's `{:e}` is shortest round-trip: "1e21", "1.5e-7", "0e0".
    let scientific = format!("{:e}", value.abs());
    let (mantissa, exponent) = match scientific.split_once('e') {
        Some((m, e)) => (m, e.parse::<i32>().unwrap_or(0)),
        None => (scientific.as_str(), 0),
    };
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let int_len = mantissa.split('.').next().unwrap_or("").len() as i32;
    let decpt = exponent + int_len;
    if decpt <= -4 || decpt > 16 {
        let exp = decpt - 1;
        let tail = &digits[1..];
        let body = if tail.is_empty() {
            digits[..1].to_string()
        } else {
            format!("{}.{}", &digits[..1], tail)
        };
        let exp_sign = if exp < 0 { '-' } else { '+' };
        return format!("{sign}{body}e{exp_sign}{:02}", exp.abs());
    }
    let len = digits.len() as i32;
    let fixed = if decpt <= 0 {
        format!("0.{}{}", "0".repeat((-decpt) as usize), digits)
    } else if decpt >= len {
        format!("{}{}.0", digits, "0".repeat((decpt - len) as usize))
    } else {
        format!(
            "{}.{}",
            &digits[..decpt as usize],
            &digits[decpt as usize..]
        )
    };
    format!("{sign}{fixed}")
}

/// CPython's `repr(str)`: single quotes unless it holds a single quote and no double.
pub fn string_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (0x7f..=0xa0).contains(&(c as u32)) => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python's `str(value)`, including the `repr()` of nested strings and containers.
pub fn str_of(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => i.to_string(),
            (_, Some(u)) => u.to_string(),
            _ => float_repr(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            let rendered: Vec<String> = items.iter().map(repr).collect();
            format!("[{}]", rendered.join(", "))
        }
        Value::Object(entries) => {
            let rendered: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("{}: {}", string_repr(k), repr(v)))
                .collect();
            format!("{{{}}}", rendered.join(", "))
        }
    }
}

/// Python's `repr(value)`: strings get quotes, everything else falls back to `str()`.
pub fn repr(value: &Value) -> String {
    match value {
        Value::String(s) => string_repr(s),
        other => str_of(other),
    }
}

/// `re.sub(r"[^a-z0-9]+", "_", text.lower())`: one underscore per run outside ASCII
/// `[a-z0-9]`, after the case fold that makes `X-Api-Key` and `x_api_key` the same key.
pub fn normalize_key(text: &str) -> String {
    let folded = text.to_lowercase();
    let mut out = String::with_capacity(folded.len());
    let mut in_run = false;
    for c in folded.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('_');
            in_run = true;
        }
    }
    out
}

/// `text[:limit]`: Python slices by code point; a negative limit drops from the end.
pub fn truncate_slice(text: &str, limit: i64) -> String {
    let len = text.chars().count() as i64;
    if len <= limit {
        return text.to_string();
    }
    let take = if limit >= 0 {
        limit
    } else {
        (len + limit).max(0)
    };
    let kept: String = text.chars().take(take as usize).collect();
    format!("{kept}…")
}

/// `json.dumps(value, ensure_ascii=False)`: Python's `", "` / `": "` separators,
/// escapes, and `repr()` for floats.
pub fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_dumps_with(value: &Value, sort_keys: bool) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => str_of(&Value::Number(n.clone())),
        Value::String(s) => json_escape(s),
        Value::Array(items) => {
            let rendered: Vec<String> = items
                .iter()
                .map(|item| json_dumps_with(item, sort_keys))
                .collect();
            format!("[{}]", rendered.join(", "))
        }
        Value::Object(entries) => {
            let mut keys: Vec<&String> = entries.keys().collect();
            if sort_keys {
                keys.sort();
            }
            let rendered: Vec<String> = keys
                .into_iter()
                .map(|k| {
                    format!(
                        "{}: {}",
                        json_escape(k),
                        json_dumps_with(&entries[k], sort_keys)
                    )
                })
                .collect();
            format!("{{{}}}", rendered.join(", "))
        }
    }
}

/// `json.dumps(value, ensure_ascii=False)` with the value's own key order.
pub fn json_dumps(value: &Value) -> String {
    json_dumps_with(value, false)
}

/// `json.dumps(value, sort_keys=True, ensure_ascii=False)`.
pub fn json_dumps_sorted(value: &Value) -> String {
    json_dumps_with(value, true)
}
