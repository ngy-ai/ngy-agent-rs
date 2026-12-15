//! The tool test form's pure rules, ported from `toolMeta.js`'s
//! `buildArguments`/`initialValues` and `ParameterInput.jsx`.
//!
//! The window owns the input entities and the result of one run; this module only
//! turns the form's strings into the arguments a test sends and classifies which
//! control each parameter gets. Keeping it free of GPUI lets the fixture compare
//! every rule directly with the web admin's JavaScript.

use serde_json::{Map, Value, json};

use crate::*;

/// Which control `ParameterInput` renders for one argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolInputKind {
    Select,
    Textarea,
    Input,
}

/// `ParameterInput`'s branch order: enum options or a boolean become a select,
/// object/array a JSON textarea, everything else a single-line input.
pub(crate) fn input_kind(param: &ToolParam) -> ToolInputKind {
    if !param.options.is_empty() || param.ty == "boolean" {
        ToolInputKind::Select
    } else if param.ty == "object" || param.ty == "array" {
        ToolInputKind::Textarea
    } else {
        ToolInputKind::Input
    }
}

/// The options a select offers. A boolean with no enum uses the source's
/// `["true", "false"]`; any other parameter gets none.
pub(crate) fn input_options(param: &ToolParam) -> Vec<&'static str> {
    if !param.options.is_empty() {
        param.options.to_vec()
    } else if param.ty == "boolean" {
        vec!["true", "false"]
    } else {
        Vec::new()
    }
}

/// The placeholder a single-line input or textarea carries. JSON shapes use the
/// source's fixed examples; every other input shows its default (when one exists)
/// or its parameter name.
pub(crate) fn input_placeholder(param: &ToolParam) -> String {
    if param.ty == "object" {
        return "{\"key\": \"value\"}".to_string();
    }
    if param.ty == "array" {
        return "[\"value\"]".to_string();
    }
    match param.default_value {
        Some(default) => default.to_string(),
        None => param.name.to_string(),
    }
}

/// Why `buildArguments` rejected the form, and which argument it named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ToolArgumentErrorKind {
    Missing,
    Number,
    Json,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolArgumentError {
    pub(crate) kind: ToolArgumentErrorKind,
    pub(crate) name: String,
}

impl ToolArgumentErrorKind {
    pub(crate) fn locale_key(&self) -> &'static str {
        match self {
            Self::Missing => "toolTestMissing",
            Self::Number => "toolTestInvalidNumber",
            Self::Json => "toolTestInvalidJson",
        }
    }
}

/// `ToolDetailDialog`'s `inputError`: the translated reason, a colon, the
/// argument name.
pub(crate) fn tool_argument_error_message(lang: Lang, error: &ToolArgumentError) -> String {
    format!("{}: {}", tr(lang, error.kind.locale_key()), error.name)
}

/// JavaScript's `Number(raw)` for the forms where the result is finite, `None`
/// where it is `NaN`/`Infinity` (the source rejects both with `isFinite`).
///
/// Decimal forms are left to Rust's `f64` parser after trimming; the three
/// radix prefixes JavaScript accepts (`0x`, `0b`, `0o`) are parsed here, and,
/// as in JavaScript, they may not carry a sign.
fn js_trim(text: &str) -> &str {
    text.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

fn js_number(raw: &str) -> Option<f64> {
    let text = js_trim(raw);
    if text.is_empty() {
        return Some(0.0);
    }
    let lower = text.to_ascii_lowercase();
    let radix = if lower.starts_with("0x") {
        Some(16)
    } else if lower.starts_with("0b") {
        Some(2)
    } else if lower.starts_with("0o") {
        Some(8)
    } else {
        None
    };
    let value = match radix {
        Some(radix) => {
            let digits = &text[2..];
            if digits.is_empty() {
                return None;
            }
            let mut total = 0_f64;
            for ch in digits.chars() {
                let digit = ch.to_digit(radix)?;
                total = total * f64::from(radix) + f64::from(digit);
            }
            total
        }
        None => text.parse::<f64>().ok()?,
    };
    value.is_finite().then_some(value)
}

/// The JSON number `JSON.stringify(Number(raw))` writes: integral values become
/// integers (`1000`, not `1000.0`), other finite values stay floats. `-0` is
/// written as `0`, matching JavaScript.
fn js_number_value(parsed: f64) -> Value {
    if parsed == 0.0 {
        return json!(0);
    }
    if parsed.fract() == 0.0 && parsed >= i64::MIN as f64 && parsed <= i64::MAX as f64 {
        return json!(parsed as i64);
    }
    serde_json::Number::from_f64(parsed)
        .map(Value::Number)
        .unwrap_or_else(|| json!(0))
}

/// `buildArguments` from `toolMeta.js`: trim each value, omit empty optional
/// arguments, convert booleans/numbers/JSON by the declared type, and report the
/// first refusal with its argument name.
pub(crate) fn build_tool_arguments(
    tool: &ToolSpec,
    values: &[String],
) -> Result<Map<String, Value>, ToolArgumentError> {
    let mut arguments = Map::new();
    for (index, param) in tool.params.iter().enumerate() {
        let raw = js_trim(values.get(index).map(String::as_str).unwrap_or(""));
        if raw.is_empty() {
            if param.required {
                return Err(ToolArgumentError {
                    kind: ToolArgumentErrorKind::Missing,
                    name: param.name.to_string(),
                });
            }
            continue;
        }
        let value = match param.ty {
            "boolean" => Value::Bool(raw == "true"),
            "integer" | "number" => {
                let Some(parsed) = js_number(raw) else {
                    return Err(ToolArgumentError {
                        kind: ToolArgumentErrorKind::Number,
                        name: param.name.to_string(),
                    });
                };
                js_number_value(parsed)
            }
            "object" | "array" => {
                let parsed = serde_json::from_str::<Value>(raw).map_err(|_| ToolArgumentError {
                    kind: ToolArgumentErrorKind::Json,
                    name: param.name.to_string(),
                })?;
                parsed
            }
            _ => Value::String(raw.to_string()),
        };
        arguments.insert(param.name.to_string(), value);
    }
    Ok(arguments)
}
