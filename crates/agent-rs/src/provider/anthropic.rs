//! Anthropic's Messages API, decoded into the OpenAI-shaped vocabulary, from
//! `agent/provider/anthropic.py` and `agent/provider/anthropic_compatible.py`.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::jsonutil::{content_text, truthy};
use crate::provider::http::{body_error_detail, send_json};
use crate::provider::wire::{
    coerce_tool_call_arguments, iter_tool_call_entries, openai_style_turn, openai_tool_call,
    tool_call_to_name_and_args,
};
use crate::provider::{
    ChatProvider, CompletionTurn, FailureKind, LlmFailure, ProviderConfig, RequestOptions, throttle,
};
use crate::streaming::{StreamDelta, ToolCallFragment};

fn text_or_empty(value: Option<&Value>) -> String {
    match value {
        Some(value) if truthy(value) => pycompat::str_of(value),
        _ => String::new(),
    }
}

fn int_field(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|value| value as i64))
            .unwrap_or(0),
        Some(Value::Bool(flag)) => i64::from(*flag),
        Some(Value::String(text)) => text.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// Translate OpenAI's short `tool_choice` strings into Anthropic's typed form.
pub fn normalize_tool_choice(tool_choice: Option<&Value>) -> Option<Value> {
    let value = tool_choice?;
    match value {
        Value::Object(_) => Some(value.clone()),
        Value::String(text) => {
            let choice = text.trim().to_lowercase();
            let kind = match choice.as_str() {
                "none" => "none",
                "auto" => "auto",
                "required" | "any" => "any",
                _ => "auto",
            };
            Some(json!({"type": kind}))
        }
        _ => Some(json!({"type": "auto"})),
    }
}

/// Anthropic reports input/output tokens; the rest of the app speaks one shape.
pub fn anthropic_usage(usage: Option<&Value>) -> Option<Value> {
    let usage = usage?;
    let input_tokens = int_field(usage.get("input_tokens"));
    let output_tokens = int_field(usage.get("output_tokens"));
    if input_tokens == 0 && output_tokens == 0 {
        return None;
    }
    Some(json!({
        "prompt_tokens": input_tokens,
        "completion_tokens": output_tokens,
        "total_tokens": input_tokens + output_tokens,
    }))
}

fn usage_map(usage: Option<&Value>) -> Option<Map<String, Value>> {
    match anthropic_usage(usage) {
        Some(Value::Object(map)) if !map.is_empty() => Some(map),
        _ => None,
    }
}

fn tool_use_fragment(index: i64, id: String, name: String, arguments: String) -> ToolCallFragment {
    ToolCallFragment {
        index,
        id,
        name,
        arguments,
    }
}

/// Translate one Messages-API event into the deltas it carries.
pub fn anthropic_event_deltas(event: &Value) -> Vec<StreamDelta> {
    let event_type = event.get("type").and_then(Value::as_str).unwrap_or("");
    match event_type {
        "message_start" => match usage_map(event.get("message").and_then(|m| m.get("usage"))) {
            Some(usage) => vec![StreamDelta {
                usage: Some(usage),
                ..Default::default()
            }],
            None => Vec::new(),
        },
        "content_block_start" => {
            let block = event.get("content_block").unwrap_or(&Value::Null);
            if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                return Vec::new();
            }
            let index = int_field(event.get("index"));
            vec![StreamDelta {
                tool_calls: vec![tool_use_fragment(
                    index,
                    text_or_empty(block.get("id")),
                    text_or_empty(block.get("name")),
                    String::new(),
                )],
                ..Default::default()
            }]
        }
        "content_block_delta" => {
            let delta = event.get("delta").unwrap_or(&Value::Null);
            let delta_type = delta.get("type").and_then(Value::as_str).unwrap_or("");
            let index = int_field(event.get("index"));
            match delta_type {
                "text_delta" => vec![StreamDelta {
                    content: text_or_empty(delta.get("text")),
                    ..Default::default()
                }],
                "thinking_delta" => vec![StreamDelta {
                    reasoning: text_or_empty(delta.get("thinking")),
                    ..Default::default()
                }],
                "input_json_delta" => vec![StreamDelta {
                    tool_calls: vec![tool_use_fragment(
                        index,
                        String::new(),
                        String::new(),
                        text_or_empty(delta.get("partial_json")),
                    )],
                    ..Default::default()
                }],
                _ => Vec::new(),
            }
        }
        "message_delta" => {
            let stop_reason = event
                .get("delta")
                .and_then(|delta| delta.get("stop_reason"))
                .filter(|value| truthy(value))
                .map(pycompat::str_of);
            vec![StreamDelta {
                finish_reason: stop_reason,
                usage: usage_map(event.get("usage")),
                ..Default::default()
            }]
        }
        _ => Vec::new(),
    }
}

/// Translate the whole conversation into one system prompt plus Anthropic messages.
pub fn to_anthropic_messages(messages: &[Value]) -> (String, Vec<Value>) {
    let mut system_prompt = String::new();
    let mut converted: Vec<Value> = Vec::new();
    for message in messages {
        let role = message.get("role").and_then(Value::as_str).unwrap_or("");
        let content = content_text(message.get("content").unwrap_or(&Value::Null));
        match role {
            "system" => {
                if !system_prompt.is_empty() {
                    system_prompt.push('\n');
                }
                system_prompt.push_str(&content);
            }
            "user" => {
                converted.push(json!({"role": "user", "content": content}));
            }
            "assistant" => {
                let mut blocks = Vec::new();
                for raw_tool_call in iter_tool_call_entries(message) {
                    let Some((name, args, tool_call_id)) =
                        tool_call_to_name_and_args(raw_tool_call)
                    else {
                        continue;
                    };
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": tool_call_id,
                        "name": name,
                        "input": Value::Object(args),
                    }));
                }
                if blocks.is_empty() {
                    converted.push(json!({"role": "assistant", "content": content}));
                } else {
                    if !content.is_empty() {
                        blocks.insert(0, json!({"type": "text", "text": content}));
                    }
                    converted.push(json!({"role": "assistant", "content": blocks}));
                }
            }
            "tool" => {
                let tool_id = message.get("tool_call_id").filter(|value| truthy(value));
                let Some(tool_id) = tool_id else {
                    let tool_name = message.get("name").unwrap_or(&Value::Null);
                    converted.push(json!({
                        "role": "user",
                        "content": format!("[tool:{}] {content}", pycompat::str_of(tool_name)),
                    }));
                    continue;
                };
                converted.push(json!({
                    "role": "user",
                    "content": [{
                        "type": "tool_result",
                        "tool_use_id": pycompat::str_of(tool_id),
                        "content": content,
                    }],
                }));
            }
            _ => {}
        }
    }
    (system_prompt, converted)
}

/// Build the Messages-API request body.
///
/// `compatible` is the one difference between the two transports: the SDK adapter
/// normalizes a missing `tool_choice` to nothing, while the compatible adapter's
/// `kwargs.pop("tool_choice", "auto")` supplies `auto` when the caller omitted it.
pub fn build_anthropic_payload(
    config: &ProviderConfig,
    messages: &[Value],
    tools: Option<&[Value]>,
    options: &RequestOptions,
    compatible: bool,
) -> Value {
    let (system_prompt, anthropic_messages) = to_anthropic_messages(messages);
    let mut payload = Map::new();
    payload.insert("model".to_string(), json!(config.model));
    payload.insert("messages".to_string(), Value::Array(anthropic_messages));
    payload.insert(
        "max_tokens".to_string(),
        json!(options.max_tokens.unwrap_or(1024)),
    );
    if !system_prompt.is_empty() {
        payload.insert("system".to_string(), json!(system_prompt));
    }
    if let Some(tools) = tools.filter(|tools| !tools.is_empty()) {
        payload.insert("tools".to_string(), Value::Array(tools.to_vec()));
    }
    let raw_choice = if options.tool_choice.is_empty() {
        compatible.then(|| json!("auto"))
    } else {
        Some(json!(options.tool_choice))
    };
    if let Some(choice) = normalize_tool_choice(raw_choice.as_ref()) {
        payload.insert("tool_choice".to_string(), choice);
    }
    Value::Object(payload)
}

/// Decode a Messages-API response body into the loop's vocabulary.
///
/// `translate_usage` is true for the SDK adapter (which converts input/output into
/// prompt/completion) and false for the compatible adapter, which hands the raw
/// usage dict through untouched — the same asymmetry the source has.
pub fn parse_anthropic_response(payload: &Value, translate_usage: bool) -> CompletionTurn {
    if !payload.is_object() {
        return openai_style_turn(pycompat::str_of(payload), Vec::new(), String::new(), None);
    }
    let message_content = payload.get("content").cloned().unwrap_or(Value::Null);
    if let Value::String(text) = &message_content {
        return openai_style_turn(text.clone(), Vec::new(), String::new(), None);
    }
    let mut tool_calls = Vec::new();
    let mut content_chunks = Vec::new();
    let mut reasoning_chunks = Vec::new();
    let blocks = match &message_content {
        Value::Array(blocks) => blocks.as_slice(),
        _ => &[],
    };
    for block in blocks {
        let Some(block) = block.as_object() else {
            continue;
        };
        match block.get("type").and_then(Value::as_str).unwrap_or("") {
            "tool_use" => {
                let name = block.get("name").map(pycompat::str_of).unwrap_or_default();
                let args = coerce_tool_call_arguments(block.get("input"));
                let call_id = match block.get("id") {
                    Some(value) if truthy(value) => pycompat::str_of(value),
                    _ => Uuid::new_v4().to_string(),
                };
                tool_calls.push(openai_tool_call(call_id, &name, &args));
            }
            "thinking" => {
                if let Some(Value::String(text)) = block.get("thinking") {
                    if !text.is_empty() {
                        reasoning_chunks.push(text.clone());
                    }
                }
            }
            "text" => {
                if let Some(Value::String(text)) = block.get("text") {
                    if !text.is_empty() {
                        content_chunks.push(text.clone());
                    }
                }
            }
            _ => {}
        }
    }
    let usage = if translate_usage {
        anthropic_usage(payload.get("usage"))
    } else {
        payload.get("usage").cloned().filter(truthy)
    };
    openai_style_turn(
        content_chunks.join("\n"),
        tool_calls,
        reasoning_chunks.join("\n"),
        usage,
    )
}

pub fn parse_anthropic_sse(body: &str) -> Vec<StreamDelta> {
    let mut deltas = Vec::new();
    for raw_line in body.lines() {
        let line = raw_line.trim_end_matches('\r').trim();
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if !event.is_object() {
            continue;
        }
        deltas.extend(anthropic_event_deltas(&event));
    }
    deltas
}

/// Anthropic's Messages API through the SDK's default protocol.
pub struct AnthropicProvider {
    config: ProviderConfig,
}

impl AnthropicProvider {
    pub fn new(config: ProviderConfig) -> Result<Self, LlmFailure> {
        if config.api_key.is_empty() {
            return Err(LlmFailure::plain(
                &config,
                "ANTHROPIC_API_KEY is required for anthropic provider.".to_string(),
                "ProviderDependencyError",
            ));
        }
        Ok(Self { config })
    }

    fn endpoint_url(&self) -> String {
        match self
            .config
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            Some(base) => {
                let base = base.trim_end_matches('/');
                if base.ends_with("/v1") {
                    format!("{base}/messages")
                } else {
                    format!("{base}/v1/messages")
                }
            }
            None => "https://api.anthropic.com/v1/messages".to_string(),
        }
    }

    fn headers(&self, stream: bool) -> Vec<(&'static str, String)> {
        vec![
            ("Content-Type", "application/json".to_string()),
            ("x-api-key", self.config.api_key.clone()),
            ("anthropic-version", "2023-06-01".to_string()),
            (
                "accept",
                if stream {
                    "text/event-stream"
                } else {
                    "application/json"
                }
                .to_string(),
            ),
        ]
    }

    fn post(&self, body: &Value, stream: bool) -> Result<(u16, String), LlmFailure> {
        throttle(&self.config)?;
        send_json(
            &self.config,
            &self.endpoint_url(),
            &self.headers(stream),
            body,
            if stream { 300 } else { 600 },
            "APITimeoutError",
            "APIConnectionError",
        )
    }
}

impl ChatProvider for AnthropicProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn wire_compatible_with_openai(&self) -> bool {
        false
    }

    fn build_request_payload(
        &self,
        messages: &[Value],
        tools: Option<&[Value]>,
        options: &RequestOptions,
    ) -> Value {
        build_anthropic_payload(&self.config, messages, tools, options, false)
    }

    fn chat_completion(&self, payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let (status, text) = self.post(payload, false)?;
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
        Ok(parse_anthropic_response(&parsed, true))
    }

    fn stream_chat_completion(&self, payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        let mut body = payload.as_object().cloned().unwrap_or_default();
        body.insert("stream".to_string(), json!(true));
        let (status, text) = self.post(&Value::Object(body), true)?;
        if status >= 400 {
            return Err(LlmFailure::describe(
                &self.config,
                FailureKind::Status,
                Some(status),
                &body_error_detail(&text),
                "APIStatusError",
            ));
        }
        Ok(parse_anthropic_sse(&text))
    }
}

/// The Messages API over plain HTTP, for local servers that speak it.
pub struct AnthropicCompatibleProvider {
    config: ProviderConfig,
}

impl AnthropicCompatibleProvider {
    pub fn new(config: ProviderConfig) -> Result<Self, LlmFailure> {
        let has_base = config
            .base_url
            .as_deref()
            .is_some_and(|text| !text.trim().is_empty());
        if !has_base {
            return Err(LlmFailure::plain(
                &config,
                "base_url is required for anthropic-compatible provider.".to_string(),
                "ProviderError",
            ));
        }
        Ok(Self { config })
    }

    fn endpoint_url(&self) -> String {
        let base = self
            .config
            .base_url
            .as_deref()
            .unwrap_or("")
            .trim()
            .trim_end_matches('/');
        format!("{base}/messages")
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        vec![
            ("Content-Type", "application/json".to_string()),
            ("Authorization", format!("Bearer {}", self.config.api_key)),
        ]
    }

    fn post(&self, body: &Value, stream: bool) -> Result<(u16, String), LlmFailure> {
        throttle(&self.config)?;
        send_json(
            &self.config,
            &self.endpoint_url(),
            &self.headers(),
            body,
            if stream { 300 } else { 30 },
            "ReadTimeout",
            "ConnectionError",
        )
    }
}

impl ChatProvider for AnthropicCompatibleProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn wire_compatible_with_openai(&self) -> bool {
        false
    }

    fn build_request_payload(
        &self,
        messages: &[Value],
        tools: Option<&[Value]>,
        options: &RequestOptions,
    ) -> Value {
        build_anthropic_payload(&self.config, messages, tools, options, true)
    }

    fn chat_completion(&self, payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let (status, text) = self.post(payload, false)?;
        if status >= 400 {
            return Err(LlmFailure::describe(
                &self.config,
                FailureKind::Unknown,
                None,
                &format!("Anthropic-compatible request failed: {status}: {text}"),
                "ProviderError",
            ));
        }
        let parsed: Value = serde_json::from_str(&text).map_err(|error| {
            LlmFailure::describe(
                &self.config,
                FailureKind::Unknown,
                None,
                &error.to_string(),
                "JSONDecodeError",
            )
        })?;
        Ok(parse_anthropic_response(&parsed, false))
    }

    fn stream_chat_completion(&self, payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        let mut body = payload.as_object().cloned().unwrap_or_default();
        body.insert("stream".to_string(), json!(true));
        let (status, text) = self.post(&Value::Object(body), true)?;
        if status >= 400 {
            return Err(LlmFailure::describe(
                &self.config,
                FailureKind::Unknown,
                None,
                &format!("Anthropic-compatible stream failed: {status}: {text}"),
                "ProviderError",
            ));
        }
        Ok(parse_anthropic_sse(&text))
    }
}
