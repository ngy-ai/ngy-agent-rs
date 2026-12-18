//! The workflow tool's engine half: one focused model call per `agent()` step,
//! from `agent/agent_loop/workflow.py`.
//!
//! A workflow sub-agent is **one model call with no tools**. That is the
//! reference contract, and it is what makes a workflow safe to fan out: eight
//! branches cannot race each other through the filesystem or raise eight
//! permission dialogs from threads the parent is blocking. Everything a step
//! needs must be in the prompt the script built, so the host model reads the
//! material first and passes it in `args`.
//!
//! The parent timeline gets the workflow's own `workflow` events, not the
//! sub-agents' `llm_request`/`llm_response` pairs: those calls never enter the
//! conversation, and logging them would double the log for a dialogue nobody
//! reads.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::jsonutil::{content_text, dumps_sorted_ascii};
use crate::provider::{ChatProvider, LlmFailure, RequestOptions};
use crate::streaming::consume_stream;
use crate::workflow::errors::WorkflowError;
use crate::workflow::runtime::{AgentRunner, RunnerOutput};
use crate::workflow::schema::parse_json_document;

#[cfg(windows)]
const HOST_FACT: &str = "Host OS: Windows.";
#[cfg(not(windows))]
const HOST_FACT: &str = "Host OS: Unix-like.";

/// `WORKFLOW_AGENT_SYSTEM_PROMPT`.
pub fn workflow_agent_system_prompt() -> String {
    format!(
        "You are a focused workflow agent. You were handed one self-contained step and you start \
         with a fresh conversation: that step is everything you know. {HOST_FACT} You have no \
         tools - no shell, no file access, no way to look anything up - so work only from the \
         text you were given, and say so when it is not enough. Answer the step directly and do \
         not claim access to files or results that were not included in the prompt."
    )
}

/// Answers one workflow step through the host's own provider.
pub struct ProviderAgentRunner {
    provider: Arc<dyn ChatProvider>,
    stream: bool,
}

impl ProviderAgentRunner {
    pub fn new(provider: Arc<dyn ChatProvider>, stream: bool) -> Self {
        Self { provider, stream }
    }
}

fn llm_error(failure: LlmFailure) -> WorkflowError {
    WorkflowError::other("LLMCallError", failure.message)
}

impl AgentRunner for ProviderAgentRunner {
    fn run(
        &self,
        prompt: &str,
        schema: Option<&Value>,
        _label: Option<&str>,
    ) -> Result<RunnerOutput, WorkflowError> {
        let mut request = prompt.to_string();
        if let Some(schema) = schema {
            request.push_str("\n\nReturn only one JSON object matching this schema:\n");
            request.push_str(&dumps_sorted_ascii(schema));
        }
        let messages = vec![
            json!({"role": "system", "content": workflow_agent_system_prompt()}),
            json!({"role": "user", "content": request}),
        ];
        // The source passes `tools=[]` and `{}` request kwargs: no `tool_choice`
        // is added for any adapter, and the workflow step sees no tools.
        let options = RequestOptions {
            tool_choice: String::new(),
            max_tokens: None,
            thinking_mode: false,
        };
        let payload = self
            .provider
            .build_request_payload(&messages, Some(&[]), &options);
        let (message, raw_response) = if self.stream && self.provider.supports_streaming() {
            let deltas = self
                .provider
                .stream_chat_completion(&payload)
                .map_err(llm_error)?;
            let completion = consume_stream(deltas);
            let model = self.provider.config().model.clone();
            let raw = completion.raw_response(&model, "");
            (completion.message, raw)
        } else {
            let turn = self.provider.chat_completion(&payload).map_err(llm_error)?;
            (turn.message, turn.raw_response)
        };
        let text = content_text(message.get("content").unwrap_or(&Value::Null));
        let value = match schema {
            None => Value::String(text),
            Some(_) => match parse_json_document(&text) {
                Ok(value) => value,
                // Leave it invalid on purpose: `agent()` owns the single retry
                // and needs to see that the answer did not match the schema.
                Err(_) => Value::String(text),
            },
        };
        Ok(RunnerOutput {
            value,
            tokens: token_count(&raw_response),
        })
    }
}

/// `extract_token_usage` + sum: OpenAI `prompt_tokens`/`completion_tokens` and
/// Anthropic `input_tokens`/`output_tokens`, booleans excluded.
pub fn token_count(payload: &Value) -> i64 {
    let Some(usage) = payload.get("usage") else {
        return 0;
    };
    if usage.is_null() {
        return 0;
    }
    let first = |keys: [&str; 2]| -> Option<i64> {
        for key in keys {
            if let Some(value) = usage.get(key) {
                if let Some(number) = value.as_i64() {
                    return Some(number);
                }
                if let Some(number) = value.as_u64() {
                    return Some(number as i64);
                }
            }
        }
        None
    };
    first(["prompt_tokens", "input_tokens"]).unwrap_or(0)
        + first(["completion_tokens", "output_tokens"]).unwrap_or(0)
}
