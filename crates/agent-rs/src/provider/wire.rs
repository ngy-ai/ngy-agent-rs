//! Shared pieces of the OpenAI-shaped vocabulary every adapter answers in, from
//! `agent/provider/wire.py`.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::jsonutil::{dumps, truthy};
use crate::provider::{CompletionTurn, message_from_payload};
use crate::streaming::{StreamDelta, ToolCallFragment};

/// The tool-call entries a message carries (`iter_tool_call_entries`).
pub(crate) fn iter_tool_call_entries(message: &Value) -> &[Value] {
    match message.get("tool_calls") {
        Some(Value::Array(items)) if !items.is_empty() => items.as_slice(),
        _ => &[],
    }
}

/// `coerce_tool_call_arguments`: a dict, a JSON-object string, or empty.
pub(crate) fn coerce_tool_call_arguments(arguments: Option<&Value>) -> Map<String, Value> {
    match arguments {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        },
        _ => Map::new(),
    }
}

/// `tool_call_to_name_and_args`: `(name, args, call_id)` or `None` when the call
/// has no usable function name. A missing id is replaced with a fresh UUID, the
/// same way the source keeps a tool result addressable.
pub(crate) fn tool_call_to_name_and_args(
    call: &Value,
) -> Option<(String, Map<String, Value>, String)> {
    let object = call.as_object()?;
    let call_id = match object.get("id") {
        Some(value) if truthy(value) => pycompat::str_of(value),
        _ => Uuid::new_v4().to_string(),
    };
    let function = object.get("function")?.as_object()?;
    let name = match function.get("name") {
        Some(value) if truthy(value) => pycompat::str_of(value),
        _ => return None,
    };
    let arguments = coerce_tool_call_arguments(function.get("arguments"));
    Some((name, arguments, call_id))
}

/// `to_json_string`: strings stay as-is; any other truthy value is dumped as JSON;
/// a falsy value becomes `{}`.
pub(crate) fn to_json_string(payload: Option<&Value>) -> String {
    match payload {
        Some(Value::String(text)) => text.clone(),
        Some(value) if truthy(value) => dumps(value),
        _ => "{}".to_string(),
    }
}

/// One OpenAI-style tool-call object: id, type and function name/arguments text.
pub(crate) fn openai_tool_call(id: String, name: &str, arguments: &Map<String, Value>) -> Value {
    let args_value = Value::Object(arguments.clone());
    json!({
        "id": id,
        "type": "function",
        "function": {
            "name": name,
            "arguments": to_json_string(Some(&args_value)),
        },
    })
}

/// A one-shot adapter answer in the loop's vocabulary.
///
/// Adapters that answer another wire format rebuild the OpenAI-shaped response
/// object (`_raw_payload`): the same message the loop saw, no finish reason, and
/// the adapter's usage dict only when it is truthy.
pub(crate) fn openai_style_turn(
    content: String,
    tool_calls: Vec<Value>,
    reasoning: String,
    usage: Option<Value>,
) -> CompletionTurn {
    let mut raw_message = Map::new();
    raw_message.insert("role".to_string(), json!("assistant"));
    raw_message.insert("content".to_string(), json!(content));
    if !tool_calls.is_empty() {
        raw_message.insert("tool_calls".to_string(), Value::Array(tool_calls));
    }
    if !reasoning.trim().is_empty() {
        raw_message.insert("reasoning_content".to_string(), json!(reasoning));
    }
    let message = message_from_payload(&Value::Object(raw_message));

    let mut choice = Map::new();
    choice.insert("index".to_string(), json!(0));
    choice.insert("message".to_string(), message.clone());
    choice.insert("finish_reason".to_string(), Value::Null);
    let mut raw = Map::new();
    raw.insert("object".to_string(), json!("chat.completion"));
    raw.insert(
        "choices".to_string(),
        Value::Array(vec![Value::Object(choice)]),
    );
    if let Some(usage) = usage.filter(truthy) {
        raw.insert("usage".to_string(), usage);
    }
    CompletionTurn {
        message,
        finish_reason: None,
        raw_response: Value::Object(raw),
    }
}

/// `delta_from_response` for adapters that cannot stream: one complete answer
/// folded into a single delta, so the loop parses both paths the same way.
pub(crate) fn delta_from_completion(turn: &CompletionTurn) -> StreamDelta {
    let message = &turn.message;
    let mut delta = StreamDelta {
        content: message
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        reasoning: message
            .get("reasoning_content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        finish_reason: turn.finish_reason.clone(),
        ..Default::default()
    };
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        for (index, call) in calls.iter().enumerate() {
            let function = call.get("function");
            let name = function
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let arguments = match function.and_then(|function| function.get("arguments")) {
                Some(Value::String(text)) => text.clone(),
                Some(other) => crate::jsonutil::content_text(other),
                None => String::new(),
            };
            delta.tool_calls.push(ToolCallFragment {
                index: index as i64,
                id: call
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                name: name.to_string(),
                arguments,
            });
        }
    }
    if let Some(Value::Object(usage)) = turn.raw_response.get("usage") {
        if !usage.is_empty() {
            delta.usage = Some(usage.clone());
        }
    }
    delta
}
