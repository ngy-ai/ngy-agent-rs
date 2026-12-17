//! OpenAI-compatible chat-completions wire client, from
//! `agent/provider/openai.py` and `agent/provider/wire.py`.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::jsonutil::content_text;
use crate::provider::http::{body_error_detail, send_json};
use crate::provider::{
    ChatProvider, CompletionTurn, FailureKind, LlmFailure, ProviderConfig, throttle,
};
use crate::streaming::{StreamDelta, ToolCallFragment};

/// One HTTP client bound to an OpenAI-compatible endpoint.
pub struct OpenAiProvider {
    config: ProviderConfig,
}

impl OpenAiProvider {
    /// Build the adapter for an OpenAI-compatible config.
    pub fn new(config: ProviderConfig) -> Self {
        Self { config }
    }

    fn endpoint_url(&self) -> String {
        let base = dao_rs::normalize_openai_base_url(self.config.base_url.as_deref().unwrap_or(""));
        format!("{base}/chat/completions")
    }

    fn post(&self, body: &Value) -> Result<(u16, String), LlmFailure> {
        throttle(&self.config)?;
        let api_key = if self.config.api_key.is_empty() {
            "ollama".to_string()
        } else {
            self.config.api_key.clone()
        };
        send_json(
            &self.config,
            &self.endpoint_url(),
            &[
                ("Authorization", format!("Bearer {api_key}")),
                ("Content-Type", "application/json".to_string()),
            ],
            body,
            600,
            "APITimeoutError",
            "APIConnectionError",
        )
    }

    /// Merge `extra_body` (the openai SDK's kwarg) into the JSON body the way the
    /// SDK does before it sends the request.
    fn wire_body(payload: &Value) -> Value {
        let mut body = payload.as_object().cloned().unwrap_or_default();
        if let Some(Value::Object(extra)) = body.remove("extra_body") {
            for (key, value) in extra {
                body.entry(key).or_insert(value);
            }
        }
        Value::Object(body)
    }
}

impl ChatProvider for OpenAiProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn chat_completion(&self, payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let body = Self::wire_body(payload);
        let (status, text) = self.post(&body)?;
        if status >= 400 {
            return Err(LlmFailure::describe(
                &self.config,
                FailureKind::Status,
                Some(status),
                &body_error_detail(&text),
                "APIStatusError",
            ));
        }
        let parsed: Value = serde_json::from_str(&text).map_err(|error| {
            LlmFailure::describe(
                &self.config,
                FailureKind::Unknown,
                None,
                &format!("invalid JSON response: {error}"),
                "APIResponseError",
            )
        })?;
        let choice = parsed
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
            .cloned()
            .unwrap_or(Value::Null);
        let message = message_from_payload(choice.get("message").unwrap_or(&Value::Null));
        let finish_reason = choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        Ok(CompletionTurn {
            message,
            finish_reason,
            raw_response: parsed,
        })
    }

    fn stream_chat_completion(&self, payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        let mut body = Self::wire_body(payload);
        if let Value::Object(map) = &mut body {
            map.insert("stream".to_string(), json!(true));
            map.entry("stream_options".to_string())
                .or_insert_with(|| json!({"include_usage": true}));
        }
        let (status, text) = self.post(&body)?;
        if status >= 400 {
            return Err(LlmFailure::describe(
                &self.config,
                FailureKind::Status,
                Some(status),
                &body_error_detail(&text),
                "APIStatusError",
            ));
        }
        Ok(parse_sse_body(&text))
    }
}

/// Decode a full SSE body into deltas; a plain JSON completion body (a server that
/// ignored `stream`) is folded into one delta instead of failing.
pub fn parse_sse_body(body: &str) -> Vec<StreamDelta> {
    let trimmed = body.trim_start();
    if trimmed.starts_with('{')
        && !body
            .lines()
            .any(|line| line.trim_start().starts_with("data:"))
    {
        if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
            if let Some(delta) = delta_from_response_body(&parsed) {
                return vec![delta];
            }
        }
    }
    let mut deltas = Vec::new();
    for raw_line in body.lines() {
        let line = raw_line.trim_end_matches('\r');
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() {
            continue;
        }
        if data == "[DONE]" {
            break;
        }
        let Ok(chunk) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        deltas.push(chunk_delta(&chunk));
    }
    deltas
}

/// `agent.provider.openai.chunk_delta` for a raw JSON chunk.
pub fn chunk_delta(chunk: &Value) -> StreamDelta {
    let mut delta = StreamDelta::default();
    if let Some(Value::Object(usage)) = chunk.get("usage") {
        if !usage.is_empty() {
            delta.usage = Some(usage.clone());
        }
    }
    let Some(choice) = chunk
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
    else {
        return delta;
    };
    if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
        if !reason.is_empty() {
            delta.finish_reason = Some(reason.to_string());
        }
    }
    let Some(piece) = choice.get("delta").filter(|value| value.is_object()) else {
        return delta;
    };
    if let Some(content) = piece.get("content").and_then(Value::as_str) {
        delta.content = content.to_string();
    }
    delta.reasoning = piece
        .get("reasoning_content")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .or_else(|| piece.get("reasoning").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    if let Some(calls) = piece.get("tool_calls").and_then(Value::as_array) {
        for call in calls {
            let index = call.get("index").and_then(Value::as_i64).unwrap_or(0);
            let id = call
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let function = call.get("function");
            let name = function
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let arguments = match function.and_then(|function| function.get("arguments")) {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Null) | None => String::new(),
                Some(other) => content_text(other),
            };
            delta.tool_calls.push(ToolCallFragment {
                index,
                id,
                name,
                arguments,
            });
        }
    }
    delta
}

fn delta_from_response_body(parsed: &Value) -> Option<StreamDelta> {
    let choice = parsed
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())?;
    let message = choice.get("message")?;
    Some(delta_from_message(
        message,
        choice.get("finish_reason"),
        parsed.get("usage"),
    ))
}

fn delta_from_message(
    message: &Value,
    finish_reason: Option<&Value>,
    usage: Option<&Value>,
) -> StreamDelta {
    let mut delta = StreamDelta {
        finish_reason: finish_reason
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_string),
        ..Default::default()
    };
    if let Some(content) = message.get("content") {
        delta.content = content_text(content);
    }
    delta.reasoning = message
        .get("reasoning_content")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .or_else(|| message.get("reasoning").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        for (index, call) in calls.iter().enumerate() {
            let Some(function) = call.get("function") else {
                continue;
            };
            let name = function.get("name").and_then(Value::as_str).unwrap_or("");
            let arguments = match function.get("arguments") {
                Some(Value::String(text)) => text.clone(),
                other => content_text(other.unwrap_or(&Value::Null)),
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
    if let Some(Value::Object(usage)) = usage {
        if !usage.is_empty() {
            delta.usage = Some(usage.clone());
        }
    }
    delta
}

/// `_to_dict` + `_message_reasoning` for a one-shot assistant message.
pub fn message_from_payload(raw: &Value) -> Value {
    let mut out = Map::new();
    out.insert(
        "role".to_string(),
        json!(
            raw.get("role")
                .and_then(Value::as_str)
                .unwrap_or("assistant")
        ),
    );
    out.insert(
        "content".to_string(),
        json!(raw.get("content").map(content_text).unwrap_or_default()),
    );
    let mut tool_calls = Vec::new();
    if let Some(calls) = raw.get("tool_calls").and_then(Value::as_array) {
        for call in calls {
            let Some(function) = call.get("function") else {
                continue;
            };
            let name = function.get("name").and_then(Value::as_str).unwrap_or("");
            if name.is_empty() {
                continue;
            }
            let arguments = match function.get("arguments") {
                Some(Value::String(text)) => text.clone(),
                Some(other) => content_text(other),
                None => String::new(),
            };
            let call_id = match call.get("id") {
                Some(Value::String(text)) if !text.is_empty() => text.clone(),
                Some(Value::Number(number)) => number.to_string(),
                _ => Uuid::new_v4().to_string(),
            };
            tool_calls.push(json!({
                "id": call_id,
                "type": "function",
                "function": {"name": name, "arguments": arguments},
            }));
        }
    }
    if !tool_calls.is_empty() {
        out.insert("tool_calls".to_string(), Value::Array(tool_calls));
    }
    for key in ["reasoning_content", "reasoning", "thinking"] {
        if let Some(Value::String(text)) = raw.get(key) {
            if !text.trim().is_empty() {
                out.insert("reasoning_content".to_string(), json!(text));
                break;
            }
        }
    }
    Value::Object(out)
}
