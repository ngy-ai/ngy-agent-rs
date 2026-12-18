//! The ReAct execution loop, from `agent/agent_loop/loop.py`, `model_turn.py`,
//! `tool_step.py` and `agent/streaming.py`.
//!
//! One run owns its provider, tool registry, events and conversation. Each step
//! announces an `llm_request`, records the `llm_response`, and either returns the
//! direct answer or executes the requested tool calls (`tool_call` / `tool_result`
//! pairs plus the tool's rich event) and continues until the model answers, the user
//! stops the task, or the step budget runs out.
//!
//! Context compaction (`snip_compact`, `result_budget`, `micro_compact`,
//! `compact_history`) and the todo reminder run at the same seams as the source.
//! Tool screenshots are attached as a follow-up user message when the model and
//! wire format accept images (ADR-221).

use std::collections::HashSet;
use std::sync::Arc;

use dao_rs::{Agent, Memory};
use serde_json::{Map, Value, json};

use crate::agents_md::AgentsMdSettings;
use crate::context::micro_compact::mark_seen;
use crate::context::{ContextCompactor, TodoReminder, append_to_last_tool_message};
use crate::events::EventEmitter;
use crate::jsonutil::content_text;
use crate::messages::{
    parse_tool_calls, strip_reasoning, tool_fallback_parse, tool_result_message, tool_title,
};
use crate::modes::allowed_tool_names;
use crate::prompt::{PromptInputs, compose_prompt};
use crate::provider::{ChatProvider, RequestOptions};
use crate::streaming::consume_stream;
use crate::tools::ToolExecutor;

/// What the runner records when a run does not produce an answer of its own.
pub const STOPPED_MESSAGE: &str = "Task stopped by user.";
pub const MAX_STEPS_MESSAGE: &str = "Reached maximum reasoning steps without a final answer.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOutcome {
    Answer,
    Stopped,
    StepLimit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopResult {
    pub outcome: RunOutcome,
    pub text: String,
}

/// A failed loop, shaped so the runner can record `error` and `type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopError {
    pub message: String,
    pub error_type: String,
}

/// Everything one loop run reads; built by the runner (or by tests).
pub struct RunSpec {
    pub user_query: String,
    pub user_images: Vec<String>,
    pub history_messages: Option<Vec<Value>>,
    pub initial_messages: Option<Vec<Value>>,
    pub append_user_query: bool,
    pub first_step: usize,
    pub max_steps: usize,
    pub stream: bool,
    pub enable_tools: bool,
    pub thinking_mode: bool,
    pub max_output_tokens: Option<i64>,
    pub agent_id: String,
    pub base_dir: Option<String>,
    pub agent: Option<Agent>,
    pub agents_md_settings: Option<AgentsMdSettings>,
    pub session_todos: Vec<Value>,
    pub recalled_memories: Vec<Memory>,
    pub memory_max_chars: usize,
    pub mcp_status: Vec<Value>,
    /// The run's background-command ledger; finished commands reach the next
    /// request as a user notification (ADR-235).
    pub background: Option<Arc<crate::tools::background::BackgroundTasks>>,
    /// The run's team hub; team events reach the next request as a user message
    /// and every teammate is closed when the loop returns (ADR-258).
    pub team: Option<crate::team::TeamHub>,
    /// Whether this run's registry carries `todo_write`; only then may the model
    /// be nudged to update its plan.
    pub todo_reminder: bool,
    pub should_stop: Option<StopCheck>,
    pub provider: Arc<dyn ChatProvider>,
    pub tools: Arc<dyn ToolExecutor>,
    pub emitter: EventEmitter,
    /// Set by the runner when the model row lacks tool-call support for a requested
    /// mode that expects tools; appended to the prompt as a settings note.
    pub warning: Option<String>,
}

/// The loop's stop hook: `None` cannot be stopped, `Some(check)` asks the check
/// before each step and each tool call (the source's `should_stop` callable).
pub type StopCheck = Arc<dyn Fn() -> bool + Send + Sync>;

fn stop_requested(should_stop: &Option<StopCheck>) -> bool {
    should_stop.as_ref().is_some_and(|check| check())
}

fn request_options(spec: &RunSpec) -> RequestOptions {
    RequestOptions {
        tool_choice: "auto".to_string(),
        max_tokens: spec.max_output_tokens,
        thinking_mode: spec.thinking_mode && spec.provider.wire_compatible_with_openai(),
    }
}

/// `run_react_loop`: advance until the run ends and return the recorded answer text.
pub fn run_react_loop(spec: RunSpec) -> Result<String, LoopError> {
    let emitter = spec.emitter.clone();
    let provider_config = spec.provider.config().clone();
    let composed = compose_prompt(
        &PromptInputs {
            initial_messages: spec.initial_messages.as_deref(),
            history_messages: spec.history_messages.as_deref(),
            append_user_query: spec.append_user_query,
            user_query: &spec.user_query,
            user_images: &spec.user_images,
            supports_image_input: provider_config.supports_image_input,
            agent: spec.agent.as_ref(),
            agent_id: &spec.agent_id,
            enable_tools: spec.enable_tools,
            base_dir: spec.base_dir.as_deref(),
            mcp_status: &spec.mcp_status,
            agents_md_settings: spec.agents_md_settings,
            session_todos: &spec.session_todos,
            recalled_memories: &spec.recalled_memories,
            memory_max_chars: spec.memory_max_chars,
            warning: spec.warning.as_deref(),
        },
        &emitter,
    );
    let tool_schemas = spec.tools.schemas();
    let tools_for_request: Option<Vec<Value>> = if spec.enable_tools {
        Some(tool_schemas.clone())
    } else {
        None
    };
    let mut messages = composed.messages;
    let compactor = ContextCompactor::new(
        spec.base_dir.clone(),
        emitter.clone(),
        spec.user_query.clone(),
        spec.provider.clone(),
        spec.background.clone(),
        spec.team.clone(),
    );
    let _team_guard = TeamCloseGuard(spec.team.clone());
    let mut seen: HashSet<String> = HashSet::new();
    let mut todo_reminder = spec.todo_reminder.then(TodoReminder::default);
    emitter.publish(
        "debug",
        "Starting ReAct loop",
        json!({
            "provider": provider_config.provider_protocol,
            "max_steps": spec.max_steps,
            "query": spec.user_query,
            "model": provider_config.model,
            "mode": agent_mode(&spec),
            "tools_enabled": spec.enable_tools,
            "thinking_mode": spec.thinking_mode,
            "stream": spec.stream,
            "max_output_tokens": spec.max_output_tokens,
            "base_dir": spec.base_dir,
            "agent_id": spec.agent.as_ref().map(|agent| agent.agent_id.clone()),
            "mcp_servers": spec.agent.as_ref().map(|agent| agent.mcp_servers.clone()),
            "mcp_status": spec.mcp_status,
            "history_messages": spec.history_messages.as_ref().map(Vec::len).unwrap_or(0),
            "first_step": spec.first_step,
            "initial_messages": crate::vision::redact_image_payload(&Value::Array(messages.clone())),
        }),
        true,
    );

    let mut final_result: Option<LoopResult> = None;
    for step in spec.first_step..=spec.max_steps {
        if stop_requested(&spec.should_stop) {
            final_result = Some(LoopResult {
                outcome: RunOutcome::Stopped,
                text: STOPPED_MESSAGE.to_string(),
            });
            break;
        }
        match advance(
            &spec,
            &provider_config.provider_protocol,
            &provider_config.model,
            tools_for_request.as_deref(),
            &tool_schemas.len(),
            &mut messages,
            &compactor,
            &mut seen,
            &mut todo_reminder,
            step,
        )? {
            Some(result) => {
                final_result = Some(result);
                break;
            }
            None => continue,
        }
    }
    let result = final_result.unwrap_or(LoopResult {
        outcome: RunOutcome::StepLimit,
        text: MAX_STEPS_MESSAGE.to_string(),
    });
    Ok(conclude(&spec, result))
}

struct TeamCloseGuard(Option<crate::team::TeamHub>);

impl Drop for TeamCloseGuard {
    fn drop(&mut self) {
        if let Some(team) = &self.0 {
            team.close(crate::team::DEFAULT_CLOSE_SECONDS);
        }
    }
}

fn agent_mode(spec: &RunSpec) -> String {
    if spec.agent_id.trim().is_empty() {
        crate::prompt::DEFAULT_MODE.to_string()
    } else {
        spec.agent_id.clone()
    }
}

/// One step. `Ok(None)` means the conversation continues.
#[allow(clippy::too_many_arguments)]
fn advance(
    spec: &RunSpec,
    provider_protocol: &str,
    model_name: &str,
    tools_for_request: Option<&[Value]>,
    tool_count: &usize,
    messages: &mut Vec<Value>,
    compactor: &ContextCompactor,
    seen: &mut HashSet<String>,
    todo_reminder: &mut Option<TodoReminder>,
    step: usize,
) -> Result<Option<LoopResult>, LoopError> {
    let emitter = &spec.emitter;
    compactor.before_request(messages, seen, step);
    mark_seen(seen, messages);
    let options = request_options(spec);
    let raw_request_payload =
        spec.provider
            .build_request_payload(messages, tools_for_request, &options);
    let use_stream = spec.stream && spec.provider.supports_streaming();

    let mut logged_request = crate::vision::redact_image_payload(&raw_request_payload);
    if use_stream {
        if let Value::Object(map) = &mut logged_request {
            map.insert("stream".to_string(), json!(true));
        }
    }
    let request_data = json!({
        "step": step,
        "model": model_name,
        "provider": provider_protocol,
        "tool_count": tool_count,
        "message_count": messages.len(),
        "tool_choice": "auto",
        "stream": use_stream,
        "raw_request": logged_request,
    });
    emitter.publish("llm_request", &format!("Step {step}"), request_data, true);

    let turn = match read_turn(spec, &raw_request_payload, use_stream) {
        Ok(turn) => {
            crate::rate_limit::report_last_throttle_wait(emitter, spec.provider.config(), step);
            turn
        }
        Err(failure) => {
            crate::rate_limit::report_last_throttle_wait(emitter, spec.provider.config(), step);
            emitter.error(
                &format!("LLM request failed (step {step})"),
                json!({
                    "step": step,
                    "provider": failure.provider,
                    "model": failure.model,
                    "endpoint": failure.endpoint,
                    "type": failure.error_type,
                    "error": failure.message,
                }),
            );
            return Err(LoopError {
                message: failure.message,
                error_type: "LLMCallError".to_string(),
            });
        }
    };

    messages.push(strip_reasoning(&turn.message));
    let assistant_content = content_text_of(&turn.message);
    let reasoning = turn
        .message
        .get("reasoning_content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut tool_calls = parse_tool_calls(&turn.message);
    if tool_calls.is_empty() {
        if let Some(fallback) = tool_fallback_parse(&assistant_content) {
            tool_calls.push(fallback);
        }
    }
    let response_data = json!({
        "step": step,
        "provider": provider_protocol,
        "model": model_name,
        "finish_reason": turn.finish_reason,
        "tool_call_count": tool_calls.len(),
        "content": assistant_content,
        "reasoning": if reasoning.is_empty() { Value::Null } else { json!(reasoning) },
        "stream": turn.streamed,
        "chunk_count": turn.chunk_count,
        "first_token_ms": turn.first_token_ms,
        "duration_ms": turn.duration_ms,
        "raw_response": turn.raw_response,
    });
    emitter.publish("llm_response", &format!("Step {step}"), response_data, true);

    if tool_calls.is_empty() {
        emitter.debug(
            "ReAct finished",
            json!({
                "reason": "No tool call, returning direct result.",
                "step": step,
                "result": assistant_content,
            }),
        );
        return Ok(Some(LoopResult {
            outcome: RunOutcome::Answer,
            text: assistant_content,
        }));
    }

    let mut stopped = false;
    let mut images: Vec<(String, crate::vision::ToolImage)> = Vec::new();
    let batch_start = messages.len();
    for call in &tool_calls {
        if stop_requested(&spec.should_stop) {
            stopped = true;
            break;
        }
        images.extend(execute_call(spec, call, messages, step));
    }
    if stopped {
        return Ok(Some(LoopResult {
            outcome: RunOutcome::Stopped,
            text: STOPPED_MESSAGE.to_string(),
        }));
    }
    compactor.after_tool_batch(messages, batch_start, step);
    if let Some(reminder) = todo_reminder.as_mut() {
        let names = tool_calls.iter().map(|call| call.name.as_str());
        if let Some(notice) = reminder.record(names)
            && append_to_last_tool_message(messages, batch_start, &notice)
        {
            emitter.debug(
                "Todo reminder sent",
                json!({"step": step, "rounds_without_todo": reminder.every}),
            );
        }
    }
    if !images.is_empty() {
        let supports = spec.provider.config().supports_image_input
            && spec.provider.wire_compatible_with_openai();
        let files: Vec<String> = images
            .iter()
            .map(|(_, image)| image.path.clone())
            .collect();
        match crate::vision::build_tool_image_message(&images, supports) {
            Some(message) => {
                messages.push(message);
                emitter.debug(
                    "Attached screenshots",
                    json!({"step": step, "count": images.len(), "files": files}),
                );
            }
            None => {
                let reason = if !supports {
                    "model image input is disabled or the provider wire format is not OpenAI-compatible"
                } else {
                    "screenshot files were missing or exceeded the size limit"
                };
                emitter.debug(
                    "Screenshots not attached",
                    json!({"step": step, "files": files, "reason": reason}),
                );
            }
        }
    }
    Ok(None)
}

struct TurnData {
    message: Value,
    finish_reason: Option<String>,
    raw_response: Value,
    streamed: bool,
    chunk_count: usize,
    first_token_ms: Option<i64>,
    duration_ms: Option<i64>,
}

fn read_turn(
    spec: &RunSpec,
    payload: &Value,
    use_stream: bool,
) -> Result<TurnData, crate::provider::LlmFailure> {
    if use_stream {
        let deltas = spec.provider.stream_chat_completion(payload)?;
        let completion = consume_stream(deltas);
        let raw_response = completion.raw_response(&spec.provider.config().model, "");
        Ok(TurnData {
            message: completion.message,
            finish_reason: completion.finish_reason,
            raw_response,
            streamed: true,
            chunk_count: completion.chunk_count,
            first_token_ms: completion.first_token_ms,
            duration_ms: Some(completion.duration_ms),
        })
    } else {
        let turn = spec.provider.chat_completion(payload)?;
        Ok(TurnData {
            message: turn.message,
            finish_reason: turn.finish_reason,
            raw_response: turn.raw_response,
            streamed: false,
            chunk_count: 0,
            first_token_ms: None,
            duration_ms: None,
        })
    }
}

fn execute_call(
    spec: &RunSpec,
    call: &crate::messages::ParsedToolCall,
    messages: &mut Vec<Value>,
    step: usize,
) -> Vec<(String, crate::vision::ToolImage)> {
    let emitter = &spec.emitter;
    let title = tool_title(&call.name, &call.arguments);
    let mut call_data = Map::new();
    call_data.insert("step".to_string(), json!(step));
    call_data.insert("name".to_string(), json!(call.name));
    call_data.insert(
        "arguments".to_string(),
        Value::Object(call.arguments.clone()),
    );
    call_data.insert("tool_call_id".to_string(), json!(call.id));
    emitter.publish("tool_call", &title, Value::Object(call_data), true);

    let (outcome, result, is_error) =
        match spec
            .tools
            .execute_tool(&call.name, &call.arguments, emitter)
        {
            Ok(outcome) => {
                let text = outcome.model_text.clone();
                (Some(outcome), text, false)
            }
            Err(error) => {
                let text = format!("Error: {}", error.message);
                emitter.error(
                    &format!("Tool error: {}", call.name),
                    json!({
                        "step": step,
                        "name": call.name,
                        "error": error.message,
                    }),
                );
                (None, text, true)
            }
        };
    emitter.publish(
        "tool_result",
        &title,
        json!({
            "step": step,
            "name": call.name,
            "tool_call_id": call.id,
            "result": result,
            "is_error": is_error,
        }),
        true,
    );
    let mut images = Vec::new();
    if let Some(outcome) = &outcome {
        if let Some(category) = &outcome.event_category {
            let event_title = if outcome.event_title.is_empty() {
                call.name.clone()
            } else {
                outcome.event_title.clone()
            };
            emitter.publish(category, &event_title, outcome.details.clone(), true);
        }
        for image in &outcome.images {
            images.push((call.name.clone(), image.clone()));
        }
    }
    messages.push(tool_result_message(&call.id, &call.name, &result));
    images
}

fn content_text_of(message: &Value) -> String {
    message.get("content").map(content_text).unwrap_or_default()
}

fn conclude(spec: &RunSpec, result: LoopResult) -> String {
    let emitter = &spec.emitter;
    if result.outcome == RunOutcome::Stopped {
        emitter.debug("ReAct stopped", json!({"reason": result.text}));
        return result.text;
    }
    if result.outcome == RunOutcome::StepLimit {
        emitter.error("Reached maximum step limit", json!({"reason": result.text}));
    }
    emitter.debug("ReAct run completed", json!({"result": result.text}));
    result.text
}

/// Re-exported so the runner builds the same tool allow-list the source does.
pub fn tools_for_run(
    spec_agent: Option<&Agent>,
    agent_id: &str,
    enable_tools: bool,
) -> Vec<String> {
    allowed_tool_names(spec_agent, agent_id, enable_tools)
}
