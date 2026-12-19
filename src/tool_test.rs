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
    input_kind_for(param.ty, !param.options.is_empty())
}

/// The same branch for a dynamic schema (MCP tools have no static catalog row).
pub(crate) fn input_kind_for(ty: &str, has_options: bool) -> ToolInputKind {
    if has_options || ty == "boolean" {
        ToolInputKind::Select
    } else if ty == "object" || ty == "array" {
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

/// JavaScript `String(value)` for the values a JSON schema can carry. Used for
/// enum options and default placeholders, where `toolMeta.js` maps through
/// `String` rather than Python's `str` (booleans stay lowercase).
pub(crate) fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// One `normalizeParameters` row for an MCP tool's `inputSchema`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct McpParam {
    pub(crate) name: String,
    /// The schema's `type`; a list is joined with `" | "`, a missing one is
    /// `"any"` — `normalizeParameters`' own fallbacks.
    pub(crate) ty: String,
    pub(crate) description: String,
    pub(crate) required: bool,
    /// `Some(Null)` is an explicit `default: null`; `None` means the schema
    /// never wrote `default` (the two differ for the input placeholder).
    pub(crate) default_value: Option<Value>,
    /// `enum` values mapped through JavaScript's `String`.
    pub(crate) options: Vec<String>,
}

/// `normalizeParameters` from `AgentDetail.jsx`, over a dynamic JSON schema.
pub(crate) fn normalize_parameters(parameters: &Value) -> Vec<McpParam> {
    let Some(object) = parameters.as_object() else {
        return Vec::new();
    };
    let Some(properties) = object.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    let required: Vec<&str> = object
        .get("required")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    properties
        .iter()
        .map(|(name, schema)| {
            let schema = schema.as_object();
            let ty = match schema.and_then(|schema| schema.get("type")) {
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|item| match item {
                        Value::Null => String::new(),
                        other => js_string(other),
                    })
                    .collect::<Vec<_>>()
                    .join(" | "),
                Some(value) if js_truthy(value) => js_string(value),
                _ => "any".to_string(),
            };
            let description = schema
                .and_then(|schema| schema.get("description"))
                .filter(|value| js_truthy(value))
                .map(js_string)
                .unwrap_or_default();
            let default_value = schema.and_then(|schema| schema.get("default")).cloned();
            let options = schema
                .and_then(|schema| schema.get("enum"))
                .and_then(Value::as_array)
                .map(|items| items.iter().map(js_string).collect())
                .unwrap_or_default();
            McpParam {
                name: name.clone(),
                ty,
                description,
                required: required.contains(&name.as_str()),
                default_value,
                options,
            }
        })
        .collect()
}

pub(crate) fn mcp_input_kind(param: &McpParam) -> ToolInputKind {
    input_kind_for(&param.ty, !param.options.is_empty())
}

pub(crate) fn mcp_input_options(param: &McpParam) -> Vec<String> {
    if !param.options.is_empty() {
        param.options.clone()
    } else if param.ty == "boolean" {
        vec!["true".to_string(), "false".to_string()]
    } else {
        Vec::new()
    }
}

pub(crate) fn mcp_input_placeholder(param: &McpParam) -> String {
    if param.ty == "object" {
        return "{\"key\": \"value\"}".to_string();
    }
    if param.ty == "array" {
        return "[\"value\"]".to_string();
    }
    match &param.default_value {
        Some(default) => js_string(default),
        None => param.name.clone(),
    }
}

/// `initialValues` for one dynamic parameter.
pub(crate) fn mcp_initial_value(param: &McpParam) -> String {
    match &param.default_value {
        None | Some(Value::Null) => String::new(),
        Some(value) if value.is_object() || value.is_array() => {
            serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
        }
        Some(value) => js_string(value),
    }
}

/// `initialValues(params)` in parameter order.
pub(crate) fn mcp_initial_values(params: &[McpParam]) -> Map<String, Value> {
    let mut values = Map::new();
    for param in params {
        values.insert(param.name.clone(), Value::String(mcp_initial_value(param)));
    }
    values
}

/// One trimmed form string converted by the declared type. `Ok(None)` is an
/// empty optional argument: omitted rather than sent as `""`.
pub(crate) fn build_typed_argument(
    name: &str,
    ty: &str,
    required: bool,
    raw: &str,
) -> Result<Option<Value>, ToolArgumentError> {
    let raw = js_trim(raw);
    if raw.is_empty() {
        if required {
            return Err(ToolArgumentError {
                kind: ToolArgumentErrorKind::Missing,
                name: name.to_string(),
            });
        }
        return Ok(None);
    }
    let value = match ty {
        "boolean" => Value::Bool(raw == "true"),
        "integer" | "number" => {
            let Some(parsed) = js_number(raw) else {
                return Err(ToolArgumentError {
                    kind: ToolArgumentErrorKind::Number,
                    name: name.to_string(),
                });
            };
            js_number_value(parsed)
        }
        "object" | "array" => {
            serde_json::from_str::<Value>(raw).map_err(|_| ToolArgumentError {
                kind: ToolArgumentErrorKind::Json,
                name: name.to_string(),
            })?
        }
        _ => Value::String(raw.to_string()),
    };
    Ok(Some(value))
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
        let raw = values.get(index).map(String::as_str).unwrap_or("");
        if let Some(value) = build_typed_argument(param.name, param.ty, param.required, raw)? {
            arguments.insert(param.name.to_string(), value);
        }
    }
    Ok(arguments)
}

/// `buildArguments` over dynamic MCP parameters.
pub(crate) fn build_mcp_arguments(
    params: &[McpParam],
    values: &[String],
) -> Result<Map<String, Value>, ToolArgumentError> {
    let mut arguments = Map::new();
    for (index, param) in params.iter().enumerate() {
        let raw = values.get(index).map(String::as_str).unwrap_or("");
        if let Some(value) = build_typed_argument(&param.name, &param.ty, param.required, raw)? {
            arguments.insert(param.name.clone(), value);
        }
    }
    Ok(arguments)
}
