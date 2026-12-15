//! OpenAI-compatible chat-completions wire client and provider config, from
//! `agent/provider/{config,base,openai,wire}.py` + `agent/llm_errors.py`.
//!
//! Scope: the `openai` protocol (which is also what the `openai-compatible` spelling
//! canonicalizes to) over blocking HTTP with SSE streaming and a one-shot fallback.
//! Other protocols return a described failure instead of guessing a wire format.
//! Rate limiting (`provider_throttle`) is not ported: requests go out immediately.

use std::time::Duration;

use dao_rs::{Model, Provider};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::jsonutil::content_text;
use crate::streaming::{StreamDelta, ToolCallFragment};

/// What the loop needs to know about the endpoint it asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    pub provider_protocol: String,
    pub model: String,
    pub api_key: String,
    pub base_url: Option<String>,
    pub max_input_tokens: i64,
    pub supports_image_input: bool,
}

/// The protocol spelling a model/provider pair runs with.
pub fn resolve_provider_protocol(model: Option<&Model>, provider: Option<&Provider>) -> String {
    provider
        .map(|record| record.protocol.clone())
        .filter(|text| !text.is_empty())
        .or_else(|| {
            model
                .map(|record| record.protocol.clone())
                .filter(|text| !text.is_empty())
        })
        .unwrap_or_else(|| "openai-compatible".to_string())
}

/// `build_provider_config`: combine a model row with its endpoint row.
pub fn build_provider_config(
    model: &Model,
    provider: Option<&Provider>,
    api_key: &str,
) -> ProviderConfig {
    let protocol = dao_rs::canonical_protocol(&resolve_provider_protocol(Some(model), provider));
    let base_url = provider
        .map(|record| record.base_url.trim().to_string())
        .filter(|text| !text.is_empty());
    ProviderConfig {
        provider_protocol: protocol,
        model: model.name.clone(),
        api_key: api_key.to_string(),
        base_url,
        max_input_tokens: model.max_input_tokens,
        supports_image_input: model.supports_image_input,
    }
}

/// Per-request fields the loop adds on top of model/messages/tools.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestOptions {
    pub tool_choice: String,
    pub max_tokens: Option<i64>,
    pub thinking_mode: bool,
}

impl Default for RequestOptions {
    fn default() -> Self {
        Self {
            tool_choice: "auto".to_string(),
            max_tokens: None,
            thinking_mode: false,
        }
    }
}

/// What one successful non-streamed request returned.
#[derive(Debug, Clone, PartialEq)]
pub struct CompletionTurn {
    pub message: Value,
    pub finish_reason: Option<String>,
    pub raw_response: Value,
}

/// Why a request failed, before it is phrased as an operator-facing message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Status,
    Timeout,
    Connection,
    Unknown,
}

/// A described failed request, shaped like the source's `LLMCallError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmFailure {
    pub provider: String,
    pub model: String,
    pub endpoint: String,
    pub detail: String,
    pub error_type: String,
    pub message: String,
}

impl LlmFailure {
    pub fn describe(
        config: &ProviderConfig,
        kind: FailureKind,
        status: Option<u16>,
        detail: &str,
        error_type: &str,
    ) -> Self {
        let provider = config.provider_protocol.clone();
        let model = config.model.clone();
        let endpoint = config.base_url.clone().unwrap_or_default();
        let location = if endpoint.is_empty() {
            "the model service".to_string()
        } else {
            endpoint.clone()
        };
        let target = format!(
            "(provider={}, model={})",
            if provider.is_empty() {
                "unknown"
            } else {
                &provider
            },
            if model.is_empty() { "unknown" } else { &model }
        );
        let short = collapse_detail(detail);
        let message = match kind {
            FailureKind::Status => {
                let code = status
                    .map(|code| format!("HTTP {code}"))
                    .unwrap_or_else(|| "an error status".to_string());
                format!(
                    "{location} returned {code} for {target}. Check the API key, the model name \
                     and the endpoint in the model configuration. Detail: {short}"
                )
            }
            FailureKind::Timeout => format!(
                "Request to {location} timed out for {target}. The service may be overloaded or \
                 unreachable. Cause: {short}"
            ),
            FailureKind::Connection => format!(
                "Cannot reach {location} for {target}. Check that the model service is running \
                 and that the endpoint configured in Model Management or .env is correct. \
                 Cause: {short}"
            ),
            FailureKind::Unknown => format!("Model request failed for {target}: {short}"),
        };
        Self {
            provider,
            model,
            endpoint,
            detail: short,
            error_type: error_type.to_string(),
            message,
        }
    }
}

fn collapse_detail(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > 300 {
        collapsed.chars().take(300).collect()
    } else if collapsed.is_empty() {
        "unknown error".to_string()
    } else {
        collapsed
    }
}

/// The provider surface the loop talks to; tests substitute a scripted provider.
pub trait ChatProvider: Send + Sync {
    fn config(&self) -> &ProviderConfig;

    fn wire_compatible_with_openai(&self) -> bool {
        true
    }

    fn supports_streaming(&self) -> bool {
        true
    }

    /// `BaseProvider.build_request_payload`.
    fn build_request_payload(
        &self,
        messages: &[Value],
        tools: Option<&[Value]>,
        options: &RequestOptions,
    ) -> Value {
        let mut payload = Map::new();
        payload.insert("model".to_string(), json!(self.config().model));
        payload.insert("messages".to_string(), Value::Array(messages.to_vec()));
        if let Some(tools) = tools {
            payload.insert("tools".to_string(), Value::Array(tools.to_vec()));
        }
        if !options.tool_choice.is_empty() {
            payload.insert("tool_choice".to_string(), json!(options.tool_choice));
        }
        if let Some(max_tokens) = options.max_tokens {
            payload.insert("max_tokens".to_string(), json!(max_tokens));
        }
        if options.thinking_mode && self.wire_compatible_with_openai() {
            payload.insert(
                "extra_body".to_string(),
                json!({"chat_template_kwargs": {"enable_thinking": true}}),
            );
        }
        Value::Object(payload)
    }

    fn chat_completion(&self, payload: &Value) -> Result<CompletionTurn, LlmFailure>;

    fn stream_chat_completion(&self, payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure>;
}

/// One HTTP client bound to an OpenAI-compatible endpoint.
pub struct OpenAiProvider {
    config: ProviderConfig,
}

impl OpenAiProvider {
    /// Build the adapter for a config, refusing protocols this crate cannot speak.
    pub fn new(config: ProviderConfig) -> Result<Self, LlmFailure> {
        if config.provider_protocol != "openai" {
            let detail = format!(
                "Provider protocol '{}' is not supported by this runtime yet; configure an \
                 OpenAI-compatible endpoint.",
                config.provider_protocol
            );
            return Err(LlmFailure::describe(
                &config,
                FailureKind::Unknown,
                None,
                &detail,
                "ProviderError",
            ));
        }
        Ok(Self { config })
    }

    fn endpoint_url(&self) -> String {
        let base = self
            .config
            .base_url
            .clone()
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| "https://api.openai.com/v1".to_string());
        format!("{}/chat/completions", base.trim_end_matches('/'))
    }

    fn agent(&self) -> ureq::Agent {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(600)))
            .build();
        config.into()
    }

    fn post(&self, body: &Value) -> Result<(u16, String), LlmFailure> {
        let api_key = if self.config.api_key.is_empty() {
            "ollama".to_string()
        } else {
            self.config.api_key.clone()
        };
        let agent = self.agent();
        let url = self.endpoint_url();
        let response = agent
            .post(&url)
            .header("Authorization", &format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .send_json(body);
        match response {
            Ok(mut response) => {
                let status = response.status().as_u16();
                let text = response.body_mut().read_to_string().map_err(|error| {
                    LlmFailure::describe(
                        &self.config,
                        FailureKind::Connection,
                        None,
                        &error.to_string(),
                        "ConnectionError",
                    )
                })?;
                Ok((status, text))
            }
            Err(error) => Err(self.transport_failure(&error)),
        }
    }

    fn transport_failure(&self, error: &ureq::Error) -> LlmFailure {
        let text = error.to_string();
        let lowered = text.to_lowercase();
        if matches!(error, ureq::Error::Timeout(_)) || lowered.contains("timed out") {
            LlmFailure::describe(
                &self.config,
                FailureKind::Timeout,
                None,
                &text,
                "APITimeoutError",
            )
        } else {
            LlmFailure::describe(
                &self.config,
                FailureKind::Connection,
                None,
                &text,
                "APIConnectionError",
            )
        }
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

/// The detail line of an HTTP error body: the JSON `error.message` when present,
/// else the trimmed body itself.
fn body_error_detail(text: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<Value>(text) {
        if let Some(message) = parsed
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
        {
            return message.to_string();
        }
        if let Some(message) = parsed.get("message").and_then(Value::as_str) {
            return message.to_string();
        }
    }
    text.trim().to_string()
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
