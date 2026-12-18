//! The team runtime: who is on it, what they sent, and how the run ends it,
//! from `agent/agent_loop/team/hub.py`.
//!
//! The hub owns the roster, the mailboxes and the typed shutdown handshake.
//! Teammates are real threads sharing the lead's workspace, board store and
//! event timeline; every action is published as a ``team`` event.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::events::EventEmitter;
use crate::jsonutil::truthy;
use crate::loop_run::StopCheck;
use crate::provider::ChatProvider;
use crate::subagent::{clip_text, clip_value};
use crate::team::hub_state::{
    HubState, PendingRequest, allocate_request_id, brief_for, message_string, request_id_of,
};
use crate::team::mailbox::Mailbox;
use crate::team::teammate::TeammateRuntime;
use crate::tools::team_port::TeamPort;
use crate::tools::team_protocol::{
    LEAD, STATUS_IDLE, STATUS_STOPPED, STATUS_WORKING, TYPE_IDLE, TYPE_MESSAGE, TYPE_RESULT,
    TYPE_SHUTDOWN_REQUEST, TYPE_SHUTDOWN_RESPONSE, TeamError, make_message,
};
use crate::tools::{TeamBlueprint, task_tools};

pub const DEFAULT_CLOSE_SECONDS: f64 = 5.0;
pub const EVENT_TEXT_LIMIT: usize = 4000;
pub const DRAIN_POLL_SECONDS: f64 = 0.5;

/// Tools a teammate never gets (the source's `TEAMMATE_EXCLUDED_TOOLS`).
pub const TEAMMATE_EXCLUDED_TOOLS: [&str; 9] = [
    "subagent",
    "memory_save",
    "workflow",
    "team_spawn",
    "team_status",
    "team_shutdown",
    "task_create",
    "task_update",
    "ask_user_question",
];

pub fn is_excluded_from_teammate(name: &str) -> bool {
    TEAMMATE_EXCLUDED_TOOLS.contains(&name)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

struct TeamHubInner {
    blueprint: TeamBlueprint,
    provider: Arc<dyn ChatProvider>,
    emitter: EventEmitter,
    should_stop: Option<StopCheck>,
    stream: bool,
    max_steps: usize,
    idle_poll: f64,
    mailbox: Mailbox,
    state: Mutex<HubState>,
    active_changed: Condvar,
    handles: Mutex<HashMap<String, JoinHandle<()>>>,
}

/// A cheap handle to one run's team; clones share the same hub state.
#[derive(Clone)]
pub struct TeamHub {
    inner: Arc<TeamHubInner>,
}

impl TeamHub {
    pub(crate) fn new(
        blueprint: TeamBlueprint,
        provider: Arc<dyn ChatProvider>,
        emitter: EventEmitter,
        should_stop: Option<StopCheck>,
        stream: bool,
        max_steps: usize,
        idle_poll: f64,
    ) -> Self {
        Self {
            inner: Arc::new(TeamHubInner {
                blueprint,
                provider,
                emitter,
                should_stop,
                stream,
                max_steps,
                idle_poll,
                mailbox: Mailbox::new(),
                state: Mutex::new(HubState::new()),
                active_changed: Condvar::new(),
                handles: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn mailbox(&self) -> &Mailbox {
        &self.inner.mailbox
    }

    pub fn emitter(&self) -> &EventEmitter {
        &self.inner.emitter
    }

    pub fn stopping(&self) -> bool {
        let closing = lock(&self.inner.state).closing;
        if closing {
            return true;
        }
        self.inner.should_stop.as_ref().is_some_and(|check| check())
    }

    fn publish(&self, title: &str, data: Value) {
        self.inner.emitter.publish("team", title, data, true);
    }

    fn deliver(&self, message: Value) {
        self.publish_message_event(&message);
        // Publish before waking the recipient: a fast teammate can answer
        // before the sender's next instruction, and the log should still read
        // request -> response (the source relies on the GIL for this order).
        self.inner.mailbox.send(message);
    }

    fn publish_message_event(&self, message: &Value) {
        let sender = message_string(&message, "from", "");
        let recipient = message_string(&message, "to", "");
        let msg_type = message_string(&message, "type", TYPE_MESSAGE);
        let content = message_string(&message, "content", "");
        let mut data = Map::new();
        data.insert("from".to_string(), json!(sender));
        data.insert("to".to_string(), json!(recipient));
        data.insert("type".to_string(), json!(msg_type));
        data.insert(
            "content".to_string(),
            json!(clip_text(&Value::String(content), EVENT_TEXT_LIMIT)),
        );
        if let Some(request_id) = message
            .get("metadata")
            .and_then(Value::as_object)
            .and_then(|metadata| metadata.get("request_id"))
            .filter(|value| truthy(value))
        {
            data.insert("request_id".to_string(), request_id.clone());
        }
        self.publish(
            &format!("Team message: {sender} -> {recipient}"),
            Value::Object(data),
        );
    }

    fn remove_spawn_state(&self, name: &str) {
        let mut state = lock(&self.inner.state);
        state.states.remove(name);
        state.roles.remove(name);
    }

    /// Start one teammate, claiming its first task before the thread exists.
    pub fn spawn(
        &self,
        name: &str,
        role: &str,
        prompt: &str,
        task_id: &str,
    ) -> Result<String, TeamError> {
        {
            let mut state = lock(&self.inner.state);
            if state.closing {
                return Err(TeamError::with_reason(
                    "the team is shutting down; no new teammate can start",
                    "conflict",
                ));
            }
            if state.teammates.contains(name) {
                return Err(TeamError::with_reason(
                    format!("teammate '{name}' already exists"),
                    "conflict",
                ));
            }
            state
                .states
                .insert(name.to_string(), STATUS_WORKING.to_string());
            state.roles.insert(name.to_string(), role.to_string());
        }

        let board_env = self.inner.blueprint.teammate_env(name);
        let mut task = None;
        if !task_id.is_empty() {
            match task_tools::claim_owned(&board_env, task_id, name) {
                Ok(claimed) => task = Some(claimed),
                Err(task_tools::Failure::Board(error)) => {
                    self.remove_spawn_state(name);
                    return Err(TeamError::with_reason(
                        format!("cannot spawn '{name}': {}", error.message),
                        &error.reason,
                    ));
                }
                Err(task_tools::Failure::Store(error)) => {
                    self.remove_spawn_state(name);
                    return Err(TeamError::with_reason(
                        format!("the team runtime could not run this call: {error}"),
                        "store_error",
                    ));
                }
            }
        }

        let child = self
            .inner
            .blueprint
            .teammate_registry(self.clone(), name, board_env.clone());
        let schemas = child.schemas();
        let brief = brief_for(prompt, task.as_ref());

        {
            let mut state = lock(&self.inner.state);
            state.teammates.insert(name.to_string());
            if let Some(task) = &task {
                state.tasks.insert(name.to_string(), task.task_id.clone());
            }
        }
        let task_text = task
            .as_ref()
            .map(|task| task.task_id.clone())
            .unwrap_or_default();
        self.publish(
            &format!("Teammate started: {name}"),
            json!({
                "teammate": name,
                "phase": "spawned",
                "role": role,
                "task_id": task_text,
                "brief": clip_text(&json!(prompt), EVENT_TEXT_LIMIT),
            }),
        );

        let runtime = TeammateRuntime::new(
            name.to_string(),
            role.to_string(),
            brief,
            self.clone(),
            child,
            board_env,
            self.inner.provider.clone(),
            schemas,
            self.inner.stream,
            self.inner.max_steps,
            self.inner.idle_poll,
        );
        match thread::Builder::new()
            .name(format!("teammate-{name}"))
            .spawn(move || runtime.run())
        {
            Ok(handle) => {
                lock(&self.inner.handles).insert(name.to_string(), handle);
            }
            Err(error) => {
                {
                    let mut state = lock(&self.inner.state);
                    state.teammates.remove(name);
                    state
                        .states
                        .insert(name.to_string(), STATUS_STOPPED.to_string());
                }
                return Err(TeamError::with_reason(
                    format!("the team runtime could not run this call: {error}"),
                    "store_error",
                ));
            }
        }

        let assigned = task
            .as_ref()
            .map(|task| format!(" for task {}", task.task_id))
            .unwrap_or_default();
        Ok(format!(
            "Teammate '{name}' started as {role}{assigned}. It runs in the background; \
             call team_status with wait_seconds to collect what it reports."
        ))
    }

    /// Deliver one addressed message; the lead may always be written to.
    pub fn send(&self, sender: &str, to: &str, content: &str) -> Result<String, TeamError> {
        {
            let state = lock(&self.inner.state);
            if to != LEAD && !state.teammates.contains(to) {
                return Err(TeamError::with_reason(
                    format!("'{to}' is not an active teammate"),
                    "not_found",
                ));
            }
            if sender != LEAD && !state.teammates.contains(sender) {
                return Err(TeamError::with_reason(
                    format!("'{sender}' is not an active teammate"),
                    "not_found",
                ));
            }
        }
        self.deliver(make_message(sender, to, content, TYPE_MESSAGE, Map::new()));
        Ok(format!("Sent to {to}"))
    }

    /// One entry per live teammate, with any shutdown still pending for it.
    pub fn roster(&self) -> Vec<Value> {
        let state = lock(&self.inner.state);
        let mut names: Vec<&String> = state.teammates.iter().collect();
        names.sort();
        names
            .into_iter()
            .map(|name| {
                json!({
                    "name": name,
                    "role": state.roles.get(name).cloned().unwrap_or_default(),
                    "status": state.states.get(name).cloned().unwrap_or_else(|| STATUS_IDLE.to_string()),
                    "task_id": state.tasks.get(name).cloned().unwrap_or_default(),
                    "shutdown_request": state.pending_shutdown(name),
                })
            })
            .collect()
    }

    /// Take the lead's mail, waiting up to `timeout` seconds for the first event.
    pub fn drain(&self, timeout: f64) -> Vec<Value> {
        if timeout <= 0.0 {
            return self.inner.mailbox.read(LEAD);
        }
        let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
        loop {
            let now = Instant::now();
            if now >= deadline {
                return self.inner.mailbox.read(LEAD);
            }
            let remaining = deadline - now;
            let slice = remaining.min(Duration::from_secs_f64(DRAIN_POLL_SECONDS));
            let events = self.inner.mailbox.wait(LEAD, Some(slice.as_secs_f64()));
            if !events.is_empty() {
                return events;
            }
            if self.stopping() {
                return self.inner.mailbox.read(LEAD);
            }
        }
    }

    /// Send one typed shutdown request; the teammate answers at a step boundary.
    pub fn shutdown(&self, name: &str) -> Result<String, TeamError> {
        let request_id = {
            let mut state = lock(&self.inner.state);
            if !state.teammates.contains(name) {
                return Err(TeamError::with_reason(
                    format!("'{name}' is not an active teammate"),
                    "not_found",
                ));
            }
            if !state.pending_shutdown(name).is_empty() {
                return Err(TeamError::with_reason(
                    format!("a shutdown is already pending for '{name}'"),
                    "conflict",
                ));
            }
            let Some(request_id) = allocate_request_id(&state) else {
                return Err(TeamError::with_reason(
                    "could not allocate a team request id",
                    "store_error",
                ));
            };
            state.requests.push(PendingRequest {
                request_id: request_id.clone(),
                request_type: "shutdown".to_string(),
                sender: LEAD.to_string(),
                target: name.to_string(),
                status: "pending".to_string(),
            });
            request_id
        };
        let mut metadata = Map::new();
        metadata.insert("request_id".to_string(), json!(request_id));
        self.deliver(make_message(
            LEAD,
            name,
            "Finish the current step and shut down.",
            TYPE_SHUTDOWN_REQUEST,
            metadata,
        ));
        Ok(format!("Shutdown requested from {name} ({request_id})"))
    }

    /// A teammate's own event: a result, an error, an idle switch.
    pub fn report(&self, name: &str, msg_type: &str, content: &str, metadata: Map<String, Value>) {
        self.deliver(make_message(name, LEAD, content, msg_type, metadata));
    }

    /// Record the status change and tell the lead, as two separate facts.
    pub fn mark_idle(&self, name: &str) {
        {
            let mut state = lock(&self.inner.state);
            if state.states.get(name).map(String::as_str) != Some(STATUS_STOPPED) {
                state
                    .states
                    .insert(name.to_string(), STATUS_IDLE.to_string());
            }
        }
        self.report(name, TYPE_IDLE, "Waiting for more work.", Map::new());
    }

    /// A work turn that ended without tool calls (or hit its turn cap): set
    /// the status and enqueue the result + idle notice as one batch, so a
    /// waiting `team_status` never observes only half the transition.
    pub(crate) fn report_result_and_idle(&self, name: &str, content: &str) {
        {
            let mut state = lock(&self.inner.state);
            if state.states.get(name).map(String::as_str) != Some(STATUS_STOPPED) {
                state
                    .states
                    .insert(name.to_string(), STATUS_IDLE.to_string());
            }
        }
        let result = make_message(name, LEAD, content, TYPE_RESULT, Map::new());
        let idle = make_message(name, LEAD, "Waiting for more work.", TYPE_IDLE, Map::new());
        self.publish_message_event(&result);
        self.publish_message_event(&idle);
        self.inner.mailbox.send_many(vec![result, idle]);
    }

    /// Remember which board task this teammate currently holds.
    pub fn note_task(&self, name: &str, task_id: &str) {
        let mut state = lock(&self.inner.state);
        state.tasks.insert(name.to_string(), task_id.to_string());
    }

    /// Apply a shutdown request the teammate just read; True when valid.
    pub fn accept_shutdown(&self, name: &str, message: &Value) -> bool {
        let request_id = request_id_of(message);
        {
            let mut state = lock(&self.inner.state);
            let position = state
                .requests
                .iter()
                .position(|request| request.request_id == request_id);
            let valid = message.get("from").and_then(Value::as_str) == Some(LEAD)
                && message.get("to").and_then(Value::as_str) == Some(name)
                && position.is_some_and(|index| {
                    let request = &state.requests[index];
                    request.request_type == "shutdown"
                        && request.sender == LEAD
                        && request.target == name
                        && request.status == "pending"
                });
            if !valid {
                return false;
            }
            let index = position.expect("validated request");
            state.requests[index].status = "approved".to_string();
            state
                .states
                .insert(name.to_string(), STATUS_STOPPED.to_string());
        }
        let mut metadata = Map::new();
        metadata.insert("request_id".to_string(), json!(request_id));
        self.deliver(make_message(
            name,
            LEAD,
            "Shutdown acknowledged.",
            TYPE_SHUTDOWN_RESPONSE,
            metadata,
        ));
        true
    }

    /// One teammate tool call, recorded on the lead's timeline.
    pub fn report_tool(
        &self,
        name: &str,
        tool_name: &str,
        arguments: &Map<String, Value>,
        result: &str,
        is_error: bool,
        step: usize,
    ) {
        let clipped_arguments = clip_value(&Value::Object(arguments.clone()), EVENT_TEXT_LIMIT);
        self.publish(
            &format!("Teammate tool: {name}"),
            json!({
                "teammate": name,
                "phase": "tool",
                "step": step,
                "name": tool_name,
                "arguments": clipped_arguments,
                "result": clip_text(&Value::String(result.to_string()), EVENT_TEXT_LIMIT),
                "is_error": is_error,
            }),
        );
    }

    /// Drop a teammate whose thread is leaving, and say so on the timeline.
    pub fn teammate_finished(&self, name: &str) {
        let task_id = {
            let mut state = lock(&self.inner.state);
            state.teammates.remove(name);
            state
                .states
                .insert(name.to_string(), STATUS_STOPPED.to_string());
            state.tasks.get(name).cloned().unwrap_or_default()
        };
        self.inner.active_changed.notify_all();
        self.publish(
            &format!("Teammate finished: {name}"),
            json!({
                "teammate": name,
                "phase": "stopped",
                "task_id": task_id,
            }),
        );
    }

    /// Stop everyone before the run returns, bounded by `timeout`.
    pub fn close(&self, timeout: f64) {
        let names = {
            let mut state = lock(&self.inner.state);
            if state.closing {
                return;
            }
            state.closing = true;
            let mut names: Vec<String> = state.teammates.iter().cloned().collect();
            names.sort();
            names
        };
        if names.is_empty() {
            return;
        }
        for name in &names {
            let _ = self.shutdown(name);
        }
        let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
        let still_running = {
            let mut state = lock(&self.inner.state);
            loop {
                if !names.iter().any(|name| state.teammates.contains(name)) {
                    break;
                }
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let (guard, _) = self
                    .inner
                    .active_changed
                    .wait_timeout(state, deadline - now)
                    .unwrap_or_else(|error| error.into_inner());
                state = guard;
            }
            names
                .iter()
                .filter(|name| state.teammates.contains(*name))
                .cloned()
                .collect::<Vec<_>>()
        };
        if let Ok(mut handles) = self.inner.handles.lock() {
            for name in &names {
                if !still_running.contains(name) {
                    if let Some(handle) = handles.remove(name) {
                        let _ = handle.join();
                    }
                }
            }
        }
        self.publish(
            "Team closed",
            json!({
                "phase": "closed",
                "teammates": names,
                "still_running": still_running,
            }),
        );
    }
}

impl TeamPort for TeamHub {
    fn spawn(
        &self,
        name: &str,
        role: &str,
        prompt: &str,
        task_id: &str,
    ) -> Result<String, TeamError> {
        TeamHub::spawn(self, name, role, prompt, task_id)
    }

    fn send(&self, sender: &str, to: &str, content: &str) -> Result<String, TeamError> {
        TeamHub::send(self, sender, to, content)
    }

    fn roster(&self) -> Vec<Value> {
        TeamHub::roster(self)
    }

    fn drain(&self, timeout: f64) -> Vec<Value> {
        TeamHub::drain(self, timeout)
    }

    fn shutdown(&self, name: &str) -> Result<String, TeamError> {
        TeamHub::shutdown(self, name)
    }
}
