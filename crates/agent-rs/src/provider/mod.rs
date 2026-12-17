//! Provider config, protocol surface and adapter dispatch, from
//! `agent/provider/{config,base,factory}.py` + `agent/llm_errors.py`.
//!
//! The loop talks to one trait ([`ChatProvider`]) and never to a wire format:
//! each adapter translates the conversation, sends one bounded request and
//! decodes its answer back into the OpenAI-shaped vocabulary.

use dao_rs::{Model, Provider};
use serde_json::{Map, Value, json};

use crate::streaming::StreamDelta;

mod openai;

pub use openai::{OpenAiProvider, chunk_delta, message_from_payload, parse_sse_body};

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
