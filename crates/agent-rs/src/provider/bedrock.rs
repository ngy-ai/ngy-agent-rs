//! AWS Bedrock placeholder, from `agent/provider/bedrock.py`.
//!
//! The source builds the adapter but wires no runtime call yet; every request is
//! refused with the same sentence instead of pretending to speak the API.

use serde_json::Value;

use crate::provider::{
    ChatProvider, CompletionTurn, FailureKind, LlmFailure, ProviderConfig, RequestOptions,
};
use crate::streaming::StreamDelta;

const NOT_IMPLEMENTED: &str = "Bedrock runtime call is not implemented in this loop yet.";

pub struct BedrockProvider {
    config: ProviderConfig,
}

impl BedrockProvider {
    pub fn new(config: ProviderConfig) -> Self {
        Self { config }
    }

    fn failure(&self) -> LlmFailure {
        LlmFailure::describe(
            &self.config,
            FailureKind::Unknown,
            None,
            NOT_IMPLEMENTED,
            "ProviderError",
        )
    }
}

impl ChatProvider for BedrockProvider {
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
        let mut payload = serde_json::Map::new();
        payload.insert("model".to_string(), serde_json::json!(self.config.model));
        payload.insert("messages".to_string(), Value::Array(messages.to_vec()));
        if let Some(tools) = tools {
            payload.insert("tools".to_string(), Value::Array(tools.to_vec()));
        }
        if !options.tool_choice.is_empty() {
            payload.insert(
                "tool_choice".to_string(),
                serde_json::json!(options.tool_choice),
            );
        }
        if let Some(max_tokens) = options.max_tokens {
            payload.insert("max_tokens".to_string(), serde_json::json!(max_tokens));
        }
        Value::Object(payload)
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        Err(self.failure())
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        Err(self.failure())
    }
}
