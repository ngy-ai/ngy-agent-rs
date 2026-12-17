//! Google Gemini's generateContent wire format, from `agent/provider/gemini.py`.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::jsonutil::{content_text, truthy};
use crate::provider::http::send_json;
use crate::provider::wire::{
    delta_from_completion, iter_tool_call_entries, openai_style_turn, to_json_string,
    tool_call_to_name_and_args,
};
use crate::provider::{
    ChatProvider, CompletionTurn, FailureKind, LlmFailure, ProviderConfig, RequestOptions, throttle,
};
use crate::streaming::StreamDelta;

/// Translate the conversation into Gemini `contents`; a leading system text becomes
/// an initial user part because the source does not rely on a dedicated system role.
pub fn to_gemini_contents(messages: &[Value]) -> Vec<Value> {
    let mut system_text = String::new();
    let mut contents: Vec<Value> = Vec::new();
    for message in messages {
        let role = message.get("role").and_then(Value::as_str).unwrap_or("");
        let content = content_text(message.get("content").unwrap_or(&Value::Null));
        match role {
            "system" => {
                if !system_text.is_empty() {
                    system_text.push('\n');
                }
                system_text.push_str(&content);
            }
            "user" => {
                if !content.is_empty() {
                    contents.push(json!({"role": "user", "parts": [{"text": content}]}));
                }
            }
            "assistant" => {
                let entries = iter_tool_call_entries(message);
                if entries.is_empty() {
                    if !content.is_empty() {
                        contents.push(json!({"role": "model", "parts": [{"text": content}]}));
                    }
                    continue;
                }
                let mut parts = Vec::new();
                if !content.is_empty() {
                    parts.push(json!({"text": content}));
                }
                for call in entries {
                    let Some((name, args, _)) = tool_call_to_name_and_args(call) else {
                        continue;
                    };
                    parts.push(json!({
                        "functionCall": {
                            "name": name,
                            "args": Value::Object(args),
                        }
                    }));
                }
                if !parts.is_empty() {
                    contents.push(json!({"role": "model", "parts": parts}));
                }
            }
            "tool" => {
                let name = message.get("name").cloned().unwrap_or(Value::Null);
                if !truthy(&name) {
                    if !content.is_empty() {
                        contents.push(json!({"role": "user", "parts": [{"text": content}]}));
                    }
                    continue;
                }
                let parsed_content = match serde_json::from_str::<Value>(&content) {
                    Ok(Value::Object(map)) => Value::Object(map),
                    Ok(other) => json!({"result": other}),
                    Err(_) => json!({"result": content}),
                };
                contents.push(json!({
                    "role": "user",
                    "parts": [{
                        "functionResponse": {
                            "name": name,
                            "response": parsed_content,
                        }
                    }],
                }));
            }
            _ => {}
        }
    }
    if !system_text.is_empty() {
        contents.insert(0, json!({"role": "user", "parts": [{"text": system_text}]}));
    }
    if contents.is_empty() {
        contents.push(json!({"role": "user", "parts": [{"text": ""}]}));
    }
    contents
}

/// Build the generateContent request body. The trailing `tool_choice` / `max_tokens`
/// keys are how the source's `request_payload.update(kwargs)` carries the loop's
/// arguments through; the source really does send them and leave `maxOutputTokens`
/// at 1024, so the port keeps that shape.
pub fn build_gemini_payload(
    messages: &[Value],
    tools: Option<&[Value]>,
    options: &RequestOptions,
) -> Value {
    let mut payload = Map::new();
    payload.insert(
        "contents".to_string(),
        Value::Array(to_gemini_contents(messages)),
    );
    payload.insert(
        "generationConfig".to_string(),
        json!({"temperature": 0.2, "maxOutputTokens": 1024}),
    );
    payload.insert(
        "toolConfig".to_string(),
        json!({"functionCallingConfig": {"mode": "AUTO"}}),
    );
    if let Some(tools) = tools.filter(|tools| !tools.is_empty()) {
        payload.insert(
            "tools".to_string(),
            json!([{"functionDeclarations": tools}]),
        );
    }
    if !options.tool_choice.is_empty() {
        payload.insert("tool_choice".to_string(), json!(options.tool_choice));
    }
    if let Some(max_tokens) = options.max_tokens {
        payload.insert("max_tokens".to_string(), json!(max_tokens));
    }
    Value::Object(payload)
}

/// Decode a generateContent response body into the loop's vocabulary.
pub fn parse_gemini_response(payload: &Value) -> CompletionTurn {
    let candidate = payload
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|candidates| candidates.first());
    let Some(candidate) = candidate else {
        return openai_style_turn(String::new(), Vec::new(), String::new(), None);
    };
    let parts = candidate
        .get("content")
        .and_then(|content| content.get("parts"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut tool_calls = Vec::new();
    let mut content_chunks = Vec::new();
    let mut reasoning_chunks = Vec::new();
    for part in &parts {
        if let Some(function_call) = part.get("functionCall").filter(|value| truthy(value)) {
            let name = function_call
                .get("name")
                .map(pycompat::str_of)
                .unwrap_or_default();
            let arguments = to_json_string(function_call.get("args"));
            tool_calls.push(json!({
                "id": Uuid::new_v4().to_string(),
                "type": "function",
                "function": {"name": name, "arguments": arguments},
            }));
            continue;
        }
        let Some(text) = part.get("text").and_then(Value::as_str) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        if part.get("thought").is_some_and(truthy) {
            reasoning_chunks.push(text.to_string());
        } else {
            content_chunks.push(text.to_string());
        }
    }
    let usage = match payload.get("usageMetadata") {
        Some(Value::Object(map)) if !map.is_empty() => Some(Value::Object(map.clone())),
        _ => None,
    };
    openai_style_turn(
        content_chunks.join("\n"),
        tool_calls,
        reasoning_chunks.join("\n"),
        usage,
    )
}

/// Gemini over the REST generateContent endpoint.
pub struct GeminiProvider {
    config: ProviderConfig,
}

impl GeminiProvider {
    pub fn new(config: ProviderConfig) -> Result<Self, LlmFailure> {
        if config.api_key.is_empty() {
            return Err(LlmFailure::plain(
                &config,
                "GEMINI_API_KEY is required for gemini provider.".to_string(),
                "ProviderError",
            ));
        }
        Ok(Self { config })
    }

    fn endpoint_url(&self) -> String {
        // The source hardcodes Google's endpoint and never uses `config.base_url`
        // here; honouring a configured base URL is a documented extension that lets
        // a local gateway and the mock-server tests point at one host.
        let base = match self
            .config
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            Some(base) => {
                let base = base.trim_end_matches('/');
                if base.ends_with("/v1beta") {
                    base.to_string()
                } else {
                    format!("{base}/v1beta")
                }
            }
            None => "https://generativelanguage.googleapis.com/v1beta".to_string(),
        };
        format!(
            "{base}/models/{}:generateContent?key={}",
            self.config.model, self.config.api_key
        )
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        vec![("Content-Type", "application/json".to_string())]
    }
}

impl ChatProvider for GeminiProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn wire_compatible_with_openai(&self) -> bool {
        false
    }

    fn supports_streaming(&self) -> bool {
        false
    }

    fn build_request_payload(
        &self,
        messages: &[Value],
        tools: Option<&[Value]>,
        options: &RequestOptions,
    ) -> Value {
        build_gemini_payload(messages, tools, options)
    }

    fn chat_completion(&self, payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        throttle(&self.config)?;
        let (status, text) = send_json(
            &self.config,
            &self.endpoint_url(),
            &self.headers(),
            payload,
            30,
            "ReadTimeout",
            "ConnectionError",
        )?;
        if status >= 400 {
            return Err(LlmFailure::describe(
                &self.config,
                FailureKind::Unknown,
                None,
                &format!("Gemini request failed: {status} {text}"),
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
        Ok(parse_gemini_response(&parsed))
    }

    fn stream_chat_completion(&self, payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        let turn = self.chat_completion(payload)?;
        Ok(vec![delta_from_completion(&turn)])
    }
}
