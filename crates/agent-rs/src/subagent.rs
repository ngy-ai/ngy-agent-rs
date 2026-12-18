//! Running one delegated sub-task: a nested ReAct loop with its own messages,
//! from `agent/agent_loop/subagent.py`.
//!
//! Isolation is messages, not process or workspace: the subagent shares the
//! working directory, the permission gate, the deny-list and the parent's undo
//! record. Its tool calls never enter the parent's `messages`; only the final
//! report does. Delegation is one level deep - the child registry never
//! contains `subagent` itself.
//!
//! The timeline sees one `subagent` event per phase (`started` / `tool` /
//! `done` or `failed`) carrying the brief, each child tool call and the final
//! report. The child loop's own `llm_request`/`llm_response` events are not
//! emitted: they would double the log for a conversation the parent never
//! reads.

use std::sync::Arc;
use std::time::Instant;

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::events::EventEmitter;
use crate::jsonutil::{content_text, truthy};
use crate::loop_run::StopCheck;
use crate::messages::{
    parse_tool_calls, strip_reasoning, tool_fallback_parse, tool_result_message, with_base_dir,
};
use crate::provider::{ChatProvider, LlmFailure, RequestOptions};
use crate::streaming::consume_stream;
use crate::tools::ToolRegistry;

pub const SUBAGENT_TOOL_NAME: &str = "subagent";
/// One delegated task should not be able to spend the parent's whole budget:
/// this is a turn budget of its own, not a continuation of the parent's step
/// counter.
pub const DEFAULT_SUBAGENT_MAX_STEPS: usize = 12;
/// Event payloads are persisted with the task, so a brief that quotes a whole
/// file is clipped here.
pub const EVENT_TEXT_LIMIT: usize = 4000;
pub const TITLE_LIMIT: usize = 60;

pub const SUBAGENT_SYSTEM_PROMPT: &str = "You are a subagent. You were delegated one self-contained task and you start with a fresh conversation: the brief from the delegating agent is everything you know about the work. You have the same tools, workspace and permission checks as that agent. Work until the task is done, then answer with a short report: the delegating agent sees only that report, never your tool calls or intermediate notes. You cannot delegate further (the subagent tool is not available to you). If the brief is ambiguous, state the assumption you made and proceed instead of asking the user.";

/// Tools a subagent never gets (the source's `CHILD_EXCLUDED_TOOLS`):
/// delegation is one level deep, the project board and the saved-workflow
/// runtime belong to the conversation that keeps the plan, `memory_save`
/// belongs to the report's reader, and a teammate would outlive its only
/// coordinator.
pub const CHILD_EXCLUDED_TOOLS: [&str; 13] = [
    "subagent",
    "memory_save",
    "workflow",
    "task_create",
    "task_update",
    "task_list",
    "task_get",
    "task_claim",
    "task_complete",
    "team_spawn",
    "team_send",
    "team_status",
    "team_shutdown",
];

pub fn is_excluded_from_child(name: &str) -> bool {
    CHILD_EXCLUDED_TOOLS.contains(&name)
}

/// `_clip_text`: a value's text, clipped at `limit` code points.
pub fn clip_text(value: &Value, limit: usize) -> String {
    let text = if matches!(value, Value::Null) {
        String::new()
    } else {
        pycompat::str_of(value)
    };
    clip_str(&text, limit)
}

fn clip_str(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let head: String = text.chars().take(limit).collect();
    format!("{head}… [truncated]")
}

/// `_clip`: clip every string inside a JSON-shaped payload.
pub fn clip_value(value: &Value, limit: usize) -> Value {
    match value {
        Value::String(text) => Value::String(clip_str(text, limit)),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), clip_value(item, limit)))
                .collect(),
        ),
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| clip_value(item, limit)).collect())
        }
        other => other.clone(),
    }
}

/// Python `str.splitlines()`: line boundaries include `\r\n`, `\r`, `\n` and
/// the other separators `str.splitlines` recognizes.
fn split_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            '\n' | '\u{0b}' | '\u{0c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}'
            | '\u{2029}' => {
                lines.push(std::mem::take(&mut current));
            }
            other => current.push(other),
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// `_first_line`: the first non-blank line, clipped for an event title.
pub fn first_line(value: &Value, limit: usize) -> String {
    let text = if truthy(value) {
        pycompat::str_of(value)
    } else {
        String::new()
    };
    let stripped = text.trim();
    let lines = split_lines(stripped);
    let line = lines
        .first()
        .map(|line| line.trim())
        .unwrap_or("")
        .to_string();
    if line.is_empty() {
        return "(empty brief)".to_string();
    }
    if line.chars().count() <= limit {
        return line;
    }
    let head: String = line.chars().take(limit).collect();
    format!("{head}…")
}

/// The channel the `subagent` tool calls: a complete brief in, the final report
/// out. The production implementation is [`SubagentLoop`]; tests can bind a
/// scripted runner.
pub trait SubagentRunner: Send + Sync {
    fn run(&self, prompt: &str) -> String;
}

/// The nested-loop runner behind `agent/agent_loop/subagent.py`.
pub struct SubagentLoop {
    /// The child registry template: the parent's tools minus the exclusions,
    /// sharing the parent's environment (workspace, gate, checkpoint, background).
    child: ToolRegistry,
    provider: Arc<dyn ChatProvider>,
    emitter: EventEmitter,
    should_stop: Option<StopCheck>,
    max_steps: usize,
    stream: bool,
}

impl SubagentLoop {
    pub fn new(
        child: ToolRegistry,
        provider: Arc<dyn ChatProvider>,
        emitter: EventEmitter,
        should_stop: Option<StopCheck>,
        max_steps: usize,
        stream: bool,
    ) -> Self {
        Self {
            child,
            provider,
            emitter,
            should_stop,
            max_steps,
            stream,
        }
    }

    fn stop_requested(&self) -> bool {
        self.should_stop.as_ref().is_some_and(|check| check())
    }

    fn report(&self, subagent_id: &str, phase: &str, title: &str, data: Map<String, Value>) {
        let mut payload = Map::new();
        payload.insert("subagent_id".to_string(), json!(subagent_id));
        payload.insert("phase".to_string(), json!(phase));
        for (key, value) in data {
            payload.insert(key, value);
        }
        self.emitter
            .publish("subagent", title, Value::Object(payload), true);
    }

    /// Run the brief to completion; the returned text is what the parent reads.
    fn run_brief(&self, prompt: &str) -> String {
        let subagent_id = format!("sa-{}", &Uuid::new_v4().simple().to_string()[..8]);
        let started = Instant::now();
        let mut started_data = Map::new();
        started_data.insert(
            "prompt".to_string(),
            json!(clip_str(prompt, EVENT_TEXT_LIMIT)),
        );
        started_data.insert("max_steps".to_string(), json!(self.max_steps));
        self.report(
            &subagent_id,
            "started",
            &format!(
                "Subagent started: {}",
                first_line(&json!(prompt), TITLE_LIMIT)
            ),
            started_data,
        );

        let schemas = self.child.schemas();
        let workspace = self.child.env.workspace_string();
        let base_dir = (!workspace.trim().is_empty()).then_some(workspace.as_str());
        let mut messages: Vec<Value> = vec![
            json!({"role": "system", "content": with_base_dir(SUBAGENT_SYSTEM_PROMPT, base_dir)}),
            json!({"role": "user", "content": prompt}),
        ];

        let mut tool_calls = 0_usize;
        for step in 1..=self.max_steps {
            if self.stop_requested() {
                return self.finish(
                    &subagent_id,
                    "failed",
                    "Subagent stopped by user.",
                    "stopped",
                    step - 1,
                    tool_calls,
                    started,
                );
            }

            let message = match self.model_turn(&messages, &schemas) {
                Ok(message) => message,
                Err(failure) => {
                    return self.finish(
                        &subagent_id,
                        "failed",
                        &format!("Error: {}", failure.message),
                        "model_error",
                        step,
                        tool_calls,
                        started,
                    );
                }
            };
            let assistant_content = message.get("content").map(content_text).unwrap_or_default();
            messages.push(strip_reasoning(&message));
            let mut calls = parse_tool_calls(&message);
            if calls.is_empty() {
                if let Some(fallback) = tool_fallback_parse(&assistant_content) {
                    calls.push(fallback);
                }
            }

            if calls.is_empty() {
                let report = if assistant_content.is_empty() {
                    "(no summary)".to_string()
                } else {
                    assistant_content
                };
                return self.finish(&subagent_id, "done", &report, "", step, tool_calls, started);
            }

            for call in &calls {
                if self.stop_requested() {
                    return self.finish(
                        &subagent_id,
                        "failed",
                        "Subagent stopped by user.",
                        "stopped",
                        step,
                        tool_calls,
                        started,
                    );
                }

                let (result, is_error) = self.run_child_call(&call.name, &call.arguments);
                tool_calls += 1;
                messages.push(tool_result_message(&call.id, &call.name, &result));
                let mut data = Map::new();
                data.insert("step".to_string(), json!(step));
                data.insert("name".to_string(), json!(call.name));
                data.insert(
                    "arguments".to_string(),
                    clip_value(&Value::Object(call.arguments.clone()), EVENT_TEXT_LIMIT),
                );
                data.insert(
                    "result".to_string(),
                    json!(clip_str(&result, EVENT_TEXT_LIMIT)),
                );
                data.insert("is_error".to_string(), json!(is_error));
                data.insert("tool_calls".to_string(), json!(tool_calls));
                self.report(
                    &subagent_id,
                    "tool",
                    &format!("Subagent tool: {}", call.name),
                    data,
                );
            }
        }

        self.finish(
            &subagent_id,
            "failed",
            &format!(
                "Subagent stopped after {} turns without a final answer.",
                self.max_steps
            ),
            "step_limit",
            self.max_steps,
            tool_calls,
            started,
        )
    }

    /// One model call for the child conversation, without the parent's event log.
    fn model_turn(&self, messages: &[Value], schemas: &[Value]) -> Result<Value, LlmFailure> {
        let options = RequestOptions::default();
        let payload = self
            .provider
            .build_request_payload(messages, Some(schemas), &options);
        if self.stream && self.provider.supports_streaming() {
            let deltas = self.provider.stream_chat_completion(&payload)?;
            Ok(consume_stream(deltas).message)
        } else {
            Ok(self.provider.chat_completion(&payload)?.message)
        }
    }

    /// One child tool call; a failure becomes text the child model can read.
    fn run_child_call(&self, name: &str, arguments: &Map<String, Value>) -> (String, bool) {
        match self.child.execute_tool(name, arguments, &self.emitter) {
            Ok(outcome) => (outcome.model_text, false),
            Err(error) => (format!("Error: {}", error.message), true),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        &self,
        subagent_id: &str,
        phase: &str,
        report: &str,
        reason: &str,
        steps_used: usize,
        tool_calls: usize,
        started: Instant,
    ) -> String {
        let mut data = Map::new();
        data.insert("steps_used".to_string(), json!(steps_used));
        data.insert("tool_calls".to_string(), json!(tool_calls));
        data.insert(
            "duration_ms".to_string(),
            json!(started.elapsed().as_millis() as i64),
        );
        data.insert(
            "result".to_string(),
            json!(clip_str(report, EVENT_TEXT_LIMIT)),
        );
        if !reason.is_empty() {
            data.insert("reason".to_string(), json!(reason));
        }
        let title = if phase == "done" {
            "Subagent finished"
        } else {
            "Subagent failed"
        };
        self.report(subagent_id, phase, title, data);
        report.to_string()
    }
}

impl SubagentRunner for SubagentLoop {
    fn run(&self, prompt: &str) -> String {
        self.run_brief(prompt)
    }
}
