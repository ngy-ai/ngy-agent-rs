//! JSON-RPC 2.0 framing shared by every MCP transport, from
//! `agent/mcp/jsonrpc.py`.

use pycompat::str_of;
use serde_json::{Map, Value};

use crate::McpError;

pub const JSONRPC_VERSION: &str = "2.0";
pub const METHOD_NOT_FOUND: i64 = -32601;

fn message(mut entries: Vec<(&str, Value)>) -> Value {
    entries.sort_by_key(|(key, _)| match *key {
        "jsonrpc" => 0,
        "id" => 1,
        "method" => 2,
        "params" => 3,
        "error" => 4,
        _ => 5,
    });
    Value::Object(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect::<Map<_, _>>(),
    )
}

/// One request object. `params` is omitted rather than sent as `null`.
pub fn request_message(id: u64, method: &str, params: Option<Value>) -> Value {
    let mut entries = vec![
        ("jsonrpc", Value::String(JSONRPC_VERSION.to_string())),
        ("id", Value::from(id)),
        ("method", Value::String(method.to_string())),
    ];
    if let Some(params) = params {
        entries.push(("params", params));
    }
    message(entries)
}

/// One notification: a request without an `id`.
pub fn notification_message(method: &str, params: Option<Value>) -> Value {
    let mut entries = vec![
        ("jsonrpc", Value::String(JSONRPC_VERSION.to_string())),
        ("method", Value::String(method.to_string())),
    ];
    if let Some(params) = params {
        entries.push(("params", params));
    }
    message(entries)
}

/// Answer a server-initiated request with an error so it is not left waiting.
pub fn error_message(id: &Value, code: i64, text: &str) -> Value {
    message(vec![
        ("jsonrpc", Value::String(JSONRPC_VERSION.to_string())),
        ("id", id.clone()),
        ("error", serde_json::json!({"code": code, "message": text})),
    ])
}

/// One wire line; the newline framing belongs to the transport.
pub fn encode_message(message: &Value) -> String {
    pycompat::json_dumps(message)
}

pub fn encode_request(id: u64, method: &str, params: Option<Value>) -> String {
    encode_message(&request_message(id, method, params))
}

pub fn encode_notification(method: &str, params: Option<Value>) -> String {
    encode_message(&notification_message(method, params))
}

pub fn encode_error(id: &Value, code: i64, text: &str) -> String {
    encode_message(&error_message(id, code, text))
}

/// The human half of a JSON-RPC error object, in one sentence.
pub fn describe_error(error: &Value) -> String {
    let Value::Object(map) = error else {
        return str_of(error);
    };
    let raw_message = map.get("message").filter(|value| truthy(value));
    let text = raw_message
        .map(str_of)
        .unwrap_or_else(|| "no message".to_string());
    let text = text.trim();
    match map.get("code").filter(|value| !value.is_null()) {
        Some(code) => format!("{text} (code {})", str_of(code)),
        None => text.to_string(),
    }
}

fn preview(text: &str) -> String {
    let count = text.chars().count();
    if count <= 200 {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(200).collect::<String>())
    }
}

/// Parse one line into a JSON-RPC 2.0 message object.
pub fn decode_message(line: &str) -> Result<Value, McpError> {
    let text = line.trim();
    if text.is_empty() {
        return Err(McpError::protocol("The MCP server sent an empty line."));
    }
    let message: Value = serde_json::from_str(text).map_err(|_| {
        McpError::protocol(format!(
            "The MCP server sent a line that is not JSON: {}",
            preview(text)
        ))
    })?;
    let Value::Object(object) = &message else {
        return Err(McpError::protocol(format!(
            "The MCP server sent JSON that is not an object: {}",
            preview(text)
        )));
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some(JSONRPC_VERSION) {
        return Err(McpError::protocol(format!(
            "The MCP server sent JSON-RPC that is not version 2.0: {}",
            preview(text)
        )));
    }
    Ok(message)
}

/// The `result` of a reply, or the server's own refusal as a session error.
pub fn result_of(message: &Value, method: &str) -> Result<Value, McpError> {
    if let Some(Value::Object(_)) = message.get("error") {
        let error = message.get("error").unwrap_or(&Value::Null);
        return Err(McpError::session(format!(
            "The MCP server rejected '{method}': {}",
            describe_error(error)
        )));
    }
    Ok(match message.get("result") {
        Some(value) if value.is_object() => value.clone(),
        _ => Value::Object(Map::new()),
    })
}

pub(crate) fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}
