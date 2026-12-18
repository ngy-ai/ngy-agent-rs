//! One persistent teammate: its own conversation and its own WORK / IDLE
//! cycle, from `agent/agent_loop/team/teammate.py`.
//!
//! A teammate keeps its messages, tools and current task between assignments.
//! It shares the workspace, permission gate, board store and undo record with
//! the lead, but not its conversation: reports leave through the hub.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::jsonutil::content_text;
use crate::messages::{
    parse_tool_calls, strip_reasoning, tool_fallback_parse, tool_result_message, with_base_dir,
};
use crate::provider::{ChatProvider, LlmFailure, RequestOptions};
use crate::streaming::consume_stream;
use crate::team::TeamHub;
use crate::tools::task_board::{STATUS_IN_PROGRESS, index_by_id, is_ready};
use crate::tools::task_tools::{self, Failure};
use crate::tools::team_protocol::{TYPE_ERROR, TYPE_MESSAGE, TYPE_SHUTDOWN_REQUEST};
use crate::tools::{ToolEnv, ToolRegistry};

pub const DEFAULT_TEAMMATE_MAX_STEPS: usize = 20;
pub const IDLE_POLL_SECONDS: f64 = 2.0;
pub const MAX_RESUMES_PER_TASK: usize = 3;

/// The teammate's standing instructions, said once per run.
pub fn build_system_prompt(name: &str, role: &str, base_dir: Option<&str>) -> String {
    let text = format!(
        "You are '{name}', a {role} on a team of agents working in the same workspace. \
         You have your own conversation: the coordinator ('lead') sees only the text you \
         end a turn with, never your tool calls or intermediate notes. Work on the task \
         you were given and finish each turn with a short report of what changed, what \
         you verified and what is left. The task board is shared with the rest of the \
         team: 'task_list' shows it, a task you were assigned is already claimed in your \
         name, and you must call 'task_complete' on it before claiming another. Use \
         'team_send' only for coordination the lead needs before you are done. Nobody \
         answers user questions on this channel: if the brief is ambiguous, state the \
         assumption you made and proceed."
    );
    with_base_dir(&text, base_dir)
}

enum WorkOutcome {
    Idle,
    Stop,
}

pub struct TeammateRuntime {
    name: String,
    hub: TeamHub,
    registry: ToolRegistry,
    board_env: Arc<ToolEnv>,
    provider: Arc<dyn ChatProvider>,
    schemas: Vec<Value>,
    stream: bool,
    max_steps: usize,
    idle_poll: f64,
    resumes: HashMap<String, usize>,
    messages: Vec<Value>,
}

impl TeammateRuntime {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        name: String,
        role: String,
        brief: String,
        hub: TeamHub,
        registry: ToolRegistry,
        board_env: Arc<ToolEnv>,
        provider: Arc<dyn ChatProvider>,
        schemas: Vec<Value>,
        stream: bool,
        max_steps: usize,
        idle_poll: f64,
    ) -> Self {
        let workspace = board_env.workspace_string();
        let base_dir = (!workspace.trim().is_empty()).then_some(workspace.as_str());
        let messages = vec![
            json!({
                "role": "system",
                "content": build_system_prompt(&name, &role, base_dir),
            }),
            json!({"role": "user", "content": brief}),
        ];
        Self {
            name,
            hub,
            registry,
            board_env,
            provider,
            schemas,
            stream,
            max_steps,
            idle_poll,
            resumes: HashMap::new(),
            messages,
        }
    }

    /// Live until a shutdown handshake or a fatal error, then leave the roster.
    pub(crate) fn run(mut self) {
        struct FinishGuard {
            hub: TeamHub,
            name: String,
        }
        impl Drop for FinishGuard {
            fn drop(&mut self) {
                self.hub.teammate_finished(&self.name);
            }
        }
        let _finish = FinishGuard {
            hub: self.hub.clone(),
            name: self.name.clone(),
        };
        loop {
            if matches!(self.work(), WorkOutcome::Stop) {
                return;
            }
            match self.idle() {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    self.report_failure(error);
                    return;
                }
            }
        }
    }

    /// One work turn: mail first, then model turns.
    fn work(&mut self) -> WorkOutcome {
        let queued = self.hub.mailbox().read(&self.name);
        if !self.apply_messages(&queued) {
            return WorkOutcome::Stop;
        }
        for step in 1..=self.max_steps {
            if self.hub.stopping() {
                return WorkOutcome::Stop;
            }
            let message = match self.model_turn() {
                Ok(message) => message,
                Err(failure) => {
                    self.hub.report(
                        &self.name,
                        TYPE_ERROR,
                        &format!("LLMCallError: {}", failure.message),
                        Map::new(),
                    );
                    return WorkOutcome::Stop;
                }
            };
            let assistant_content = message.get("content").map(content_text).unwrap_or_default();
            self.messages.push(strip_reasoning(&message));
            let mut calls = parse_tool_calls(&message);
            if calls.is_empty() {
                if let Some(fallback) = tool_fallback_parse(&assistant_content) {
                    calls.push(fallback);
                }
            }
            if calls.is_empty() {
                let report = assistant_content.trim();
                let text = if report.is_empty() {
                    "(no report)"
                } else {
                    report
                };
                self.hub.report_result_and_idle(&self.name, text);
                return WorkOutcome::Idle;
            }
            self.run_calls(&calls, step);
        }
        self.hub.report_result_and_idle(
            &self.name,
            &format!(
                "Paused after {} steps in one turn without a final answer.",
                self.max_steps
            ),
        );
        WorkOutcome::Idle
    }

    /// Wait for mail, resume owned work, or claim a ready task. False = stop.
    fn idle(&mut self) -> Result<bool, Failure> {
        while !self.hub.stopping() {
            let messages = self.hub.mailbox().wait(&self.name, Some(self.idle_poll));
            if !messages.is_empty() {
                return Ok(self.apply_messages(&messages));
            }
            if let Some((task, resuming)) = self.next_task()? {
                let label = if resuming { "Resume" } else { "Auto-claimed" };
                let content = format!(
                    "[{label} task {}] {}\n{}",
                    task.task_id,
                    task.subject,
                    task.description.trim()
                )
                .trim()
                .to_string();
                self.messages
                    .push(json!({"role": "user", "content": content}));
                self.hub.note_task(&self.name, &task.task_id);
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The task to do next: one this teammate already owns, else a ready one.
    fn next_task(&mut self) -> Result<Option<(dao_rs::BoardTask, bool)>, Failure> {
        let tasks = task_tools::list_board(&self.board_env)?;
        let index = index_by_id(&tasks);
        for task in &tasks {
            if task.status != STATUS_IN_PROGRESS
                || task.owner.as_deref() != Some(self.name.as_str())
            {
                continue;
            }
            let count = self.resumes.get(&task.task_id).copied().unwrap_or(0);
            if count >= MAX_RESUMES_PER_TASK {
                continue;
            }
            self.resumes.insert(task.task_id.clone(), count + 1);
            return Ok(Some((task.clone(), true)));
        }
        for task in &tasks {
            if !is_ready(task, &index) {
                continue;
            }
            let count = self.resumes.get(&task.task_id).copied().unwrap_or(0);
            if count >= MAX_RESUMES_PER_TASK {
                continue;
            }
            match task_tools::claim_owned(&self.board_env, &task.task_id, &self.name) {
                Ok(claimed) => return Ok(Some((claimed, false))),
                Err(Failure::Board(_)) => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(None)
    }

    /// One batch of tool calls.
    fn run_calls(&mut self, calls: &[crate::messages::ParsedToolCall], step: usize) {
        for call in calls {
            if self.hub.stopping() {
                return;
            }
            let (text, is_error) =
                match self
                    .registry
                    .execute_tool(&call.name, &call.arguments, self.hub.emitter())
                {
                    Ok(outcome) => (outcome.model_text, false),
                    Err(error) => (format!("Error: {}", error.message), true),
                };
            self.messages
                .push(tool_result_message(&call.id, &call.name, &text));
            self.hub.report_tool(
                &self.name,
                &call.name,
                &call.arguments,
                &text,
                is_error,
                step,
            );
        }
    }

    /// Turn one batch of mail into work messages. False = accepted shutdown.
    fn apply_messages(&mut self, messages: &[Value]) -> bool {
        if messages.is_empty() {
            return true;
        }
        let mut work: Vec<String> = Vec::new();
        for message in messages {
            let raw_type = message.get("type");
            if raw_type.and_then(Value::as_str) == Some(TYPE_SHUTDOWN_REQUEST) {
                if self.hub.accept_shutdown(&self.name, message) {
                    return false;
                }
                work.push(
                    "[Ignored shutdown request: it does not match a pending request]".to_string(),
                );
                continue;
            }
            let msg_type = match raw_type {
                Some(value) => match value {
                    Value::String(text) => text.clone(),
                    other => pycompat::str_of(other),
                },
                None => TYPE_MESSAGE.to_string(),
            };
            let sender = match message.get("from") {
                Some(value) => match value {
                    Value::String(text) => text.clone(),
                    other => pycompat::str_of(other),
                },
                None => "?".to_string(),
            };
            let content = match message.get("content") {
                Some(value) => match value {
                    Value::String(text) => text.clone(),
                    other => pycompat::str_of(other),
                },
                None => String::new(),
            };
            work.push(format!("[{msg_type} from {sender}] {content}"));
        }
        if !work.is_empty() {
            self.messages
                .push(json!({"role": "user", "content": work.join("\n\n")}));
        }
        true
    }

    fn model_turn(&self) -> Result<Value, LlmFailure> {
        let payload = self.provider.build_request_payload(
            &self.messages,
            Some(&self.schemas),
            &RequestOptions::default(),
        );
        if self.stream && self.provider.supports_streaming() {
            let deltas = self.provider.stream_chat_completion(&payload)?;
            Ok(consume_stream(deltas).message)
        } else {
            Ok(self.provider.chat_completion(&payload)?.message)
        }
    }

    fn report_failure(&self, error: Failure) {
        let message = match error {
            Failure::Board(error) => error.message,
            Failure::Store(error) => {
                format!("the task board could not be read or written: {error}")
            }
        };
        self.hub.report(
            &self.name,
            TYPE_ERROR,
            &format!("RuntimeError: {message}"),
            Map::new(),
        );
    }
}
