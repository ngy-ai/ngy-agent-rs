//! In-process channels for the two prompts a run can put to the user:
//! confirmation of a tool call (`permission_request` / `permission_decision`)
//! and `ask_user_question` (`user_question` / `user_answer`).
//!
//! The window's task runs on a background thread, so the channel is a
//! mutex + condvar that the worker waits on and the UI resolves. The source
//! uses HTTP endpoints and the same split: the waiting thread is woken by a
//! call from another thread. Permission waits fail closed on stop or timeout;
//! a question wait has no deadline and returns an empty answer set when the
//! task stops.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::events::EventEmitter;
use crate::jsonutil::truthy;
use pycompat::str_of;

mod question;
pub use question::*;
pub mod computer;

pub const SCOPE_ONCE: &str = "once";
pub const SCOPE_SESSION: &str = "session";
pub const SCOPE_ALWAYS: &str = "always";
pub const SCOPES: [&str; 3] = [SCOPE_ONCE, SCOPE_SESSION, SCOPE_ALWAYS];

pub const TIMEOUT_ENV: &str = "PERMISSION_TIMEOUT_SECONDS";
pub const DEFAULT_TIMEOUT_SECONDS: f64 = 120.0;

const WAIT_SLICE: Duration = Duration::from_millis(100);
const MAX_PREVIEW_CHARS: usize = 8192;

/// Python `time.time()`: seconds since the Unix epoch as a float.
pub fn unix_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

/// Wait limit for a confirmation, overridable by `PERMISSION_TIMEOUT_SECONDS`.
pub fn timeout_seconds() -> f64 {
    let raw = std::env::var(TIMEOUT_ENV).unwrap_or_default();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DEFAULT_TIMEOUT_SECONDS;
    }
    match trimmed.parse::<f64>() {
        Ok(value) if value.is_finite() && value > 0.0 => value,
        _ => DEFAULT_TIMEOUT_SECONDS,
    }
}

pub(crate) fn py_text_or_empty(value: Option<&Value>) -> String {
    match value {
        Some(item) if truthy(item) => str_of(item),
        _ => String::new(),
    }
}

pub(super) fn truncate_preview(text: &str) -> String {
    let len = text.chars().count();
    if len <= MAX_PREVIEW_CHARS {
        return text.to_string();
    }
    let kept: String = text.chars().take(MAX_PREVIEW_CHARS).collect();
    format!("{kept}\n... [truncated, {len} characters total]")
}

pub(super) fn repr_text(text: &str) -> String {
    pycompat::repr(&Value::String(text.to_string()))
}

fn new_request_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

// --------------------------------------------------------------------- permission

#[derive(Debug, Clone, PartialEq)]
pub struct PermissionRequest {
    pub request_id: String,
    pub task_id: String,
    pub tool: String,
    pub kind: String,
    pub summary: String,
    pub target: String,
    pub details: Value,
    pub scopes: Vec<String>,
    pub created_at: f64,
    pub timeout_seconds: f64,
}

impl PermissionRequest {
    pub fn to_payload(&self) -> Value {
        json!({
            "request_id": self.request_id,
            "task_id": self.task_id,
            "tool": self.tool,
            "kind": self.kind,
            "summary": self.summary,
            "target": self.target,
            "details": self.details,
            "scopes": self.scopes,
            "created_at": self.created_at,
            "timeout_seconds": self.timeout_seconds,
        })
    }
}

/// Build the request payload's `summary`/`details` from the call arguments, the
/// way `PermissionBroker._build_request` does in the source.
pub fn permission_request_details(
    tool: &str,
    kind: &str,
    target: &str,
    arguments: &Map<String, Value>,
) -> (String, Value) {
    let mut details = Map::new();
    details.insert("kind".to_string(), json!(kind));
    let mut summary = format!("Run {tool}");

    if kind == "exec" && tool == "exec_command" {
        let command = py_text_or_empty(arguments.get("command"));
        let description = py_text_or_empty(arguments.get("description"));
        summary = if description.trim().is_empty() {
            format!("Run command: {command}")
        } else {
            description.trim().to_string()
        };
        details.insert("command".to_string(), json!(command));
        details.insert("description".to_string(), json!(description));
    } else if kind == "exec" && tool == "write_stdin" {
        let session = py_text_or_empty(arguments.get("session_id"));
        let chars = py_text_or_empty(arguments.get("chars"));
        summary = if chars.is_empty() {
            format!("Poll session {session}")
        } else {
            format!("Write to session {session}")
        };
        details.insert("session_id".to_string(), json!(session));
        details.insert("chars".to_string(), json!(truncate_preview(&chars)));
    } else if kind == "exec" {
        let code = py_text_or_empty(arguments.get("code"));
        summary = "Run Python code".to_string();
        details.insert("code".to_string(), json!(truncate_preview(&code)));
    } else if kind == "mcp" {
        let server = mcp_probe::server_of(tool).unwrap_or_else(|| "unknown server".to_string());
        let remote = mcp_probe::remote_of(tool).unwrap_or_else(|| tool.to_string());
        summary = format!("Run {remote} on MCP server {server}");
        details.insert("server".to_string(), json!(server));
        details.insert("tool".to_string(), json!(remote));
        let arguments_text = crate::jsonutil::dumps(&Value::Object(arguments.clone()));
        details.insert(
            "arguments".to_string(),
            json!(truncate_preview(&arguments_text)),
        );
    } else if kind == "vault" {
        // The details are built from the arguments only: the secret is not read
        // until after the permission decision, so nothing here can contain it.
        details.insert("reason".to_string(), json!("network_vault"));
        if let Some(url) = arguments.get("url").and_then(Value::as_str)
            && !url.is_empty()
        {
            details.insert("url".to_string(), json!(url));
        }
        let raw_method = py_text_or_empty(arguments.get("method"));
        let method = if raw_method.is_empty() {
            "GET".to_string()
        } else {
            raw_method.trim().to_uppercase()
        };
        details.insert("method".to_string(), json!(method));
        if let Some(key) = arguments.get("vault_auth_key").and_then(Value::as_str) {
            let key = key.trim();
            if !key.is_empty() {
                details.insert("vault_auth_key".to_string(), json!(key));
            }
        }
        let raw_scheme = py_text_or_empty(arguments.get("auth_scheme"));
        let scheme = if raw_scheme.is_empty() {
            "bearer".to_string()
        } else {
            raw_scheme.trim().to_lowercase()
        };
        details.insert("auth_scheme".to_string(), json!(scheme));
        if let Some(header) = arguments.get("auth_header_name").and_then(Value::as_str) {
            let header = header.trim();
            if !header.is_empty() {
                details.insert("auth_header_name".to_string(), json!(header));
            }
        }
        if let Some(purpose) = arguments.get("reason").and_then(Value::as_str) {
            let purpose = purpose.trim();
            if !purpose.is_empty() {
                details.insert("purpose".to_string(), json!(truncate_preview(purpose)));
            }
        }
        if let Some(body) = arguments.get("body").and_then(Value::as_str)
            && !body.is_empty()
        {
            details.insert("body".to_string(), json!(truncate_preview(body)));
            let content_type = py_text_or_empty(arguments.get("body_content_type"));
            let content_type = if content_type.is_empty() {
                "application/json".to_string()
            } else {
                content_type
            };
            details.insert("content_type".to_string(), json!(content_type));
        }
        let key = {
            let text = py_text_or_empty(arguments.get("vault_auth_key"));
            let trimmed = text.trim().to_string();
            if trimmed.is_empty() {
                "a vault key".to_string()
            } else {
                trimmed
            }
        };
        let raw_method = py_text_or_empty(arguments.get("method"));
        let method = if raw_method.is_empty() {
            "GET".to_string()
        } else {
            raw_method.trim().to_uppercase()
        };
        let where_text = crate::web_urls::https_authority_of(
            arguments.get("url").unwrap_or(&Value::Null),
        )
        .unwrap_or_else(|| "an unparsed URL".to_string());
        summary = format!("Send {method} to {where_text} with vault key {key}");
    } else if kind == "computer" {
        let raw_action = py_text_or_empty(arguments.get("action"));
        let action = raw_action.trim().to_lowercase();
        let summary_action = if action.is_empty() {
            "computer action".to_string()
        } else {
            action
        };
        summary = computer::computer_summary(&summary_action, arguments);
        for (key, value) in computer::computer_details(arguments) {
            details.insert(key, value);
        }
        for (key, value) in crate::tools::computer_control::build_preview(arguments) {
            details.insert(key, value);
        }
    } else if kind == "write" && tool == "delete_file" {
        summary = format!("Delete {target}");
        details.insert("operation".to_string(), json!("delete"));
    } else if kind == "write" && arguments.contains_key("content") {
        let content = py_text_or_empty(arguments.get("content"));
        details.insert("content".to_string(), json!(truncate_preview(&content)));
        details.insert("content_bytes".to_string(), json!(content.as_bytes().len()));
        summary = format!("Write {target}");
    } else if kind == "write" {
        let old = py_text_or_empty(arguments.get("old_string"));
        let new = py_text_or_empty(arguments.get("new_string"));
        details.insert("old_string".to_string(), json!(truncate_preview(&old)));
        details.insert("new_string".to_string(), json!(truncate_preview(&new)));
        summary = format!("Edit {target}");
    } else if kind == "read" && tool == "web_search" {
        let query = truncate_preview(py_text_or_empty(arguments.get("query")).trim());
        details.insert("query".to_string(), json!(query));
        details.insert("reason".to_string(), json!("network_search"));
        summary = format!("Search the web: {query}");
    } else if kind == "read" && tool == "web_fetch" {
        let url = py_text_or_empty(arguments.get("url"));
        details.insert("url".to_string(), json!(url));
        details.insert("reason".to_string(), json!("network_fetch"));
        summary = format!("Fetch {target}");
    } else if kind == "read" && tool == "web_browser" {
        let url = py_text_or_empty(arguments.get("url"));
        details.insert("url".to_string(), json!(url));
        details.insert("reason".to_string(), json!("network_browse"));
        summary = format!("Browse {target}");
    } else if kind == "read" {
        details.insert("reason".to_string(), json!("sensitive_path"));
        summary = format!("Read {target}");
    }

    (summary, Value::Object(details))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionAnswer {
    pub allowed: bool,
    pub scope: String,
    pub reason: String,
    pub resolved: bool,
}

#[derive(Debug, Clone)]
struct PendingPermission {
    request: PermissionRequest,
    decision: Option<PermissionDecision>,
}

#[derive(Debug, Clone)]
struct PermissionDecision {
    allowed: bool,
    scope: String,
}

// ------------------------------------------------------------------------ broker

#[derive(Default)]
struct BrokerState {
    permission: Option<PendingPermission>,
    question: Option<PendingQuestion>,
}

#[derive(Debug, Clone)]
struct PendingQuestion {
    request: QuestionRequest,
    answers: Option<Vec<(String, Vec<String>)>>,
}

/// The task's two input channels. One instance travels with the run and is also
/// held by the window, so the UI can see a pending request and answer it.
pub struct PromptBroker {
    state: Mutex<BrokerState>,
    wake: Condvar,
    permission_timeout: f64,
}

impl PromptBroker {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(BrokerState::default()),
            wake: Condvar::new(),
            permission_timeout: timeout_seconds(),
        }
    }

    /// A broker for tests: the permission deadline is set explicitly.
    pub fn with_timeout(timeout: Duration) -> Self {
        Self {
            state: Mutex::new(BrokerState::default()),
            wake: Condvar::new(),
            permission_timeout: timeout.as_secs_f64(),
        }
    }

    pub fn permission_timeout_seconds(&self) -> f64 {
        self.permission_timeout
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, BrokerState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn pending_permission(&self) -> Option<PermissionRequest> {
        let state = self.lock_state();
        state
            .permission
            .as_ref()
            .filter(|pending| pending.decision.is_none())
            .map(|pending| pending.request.clone())
    }

    pub fn pending_question(&self) -> Option<QuestionRequest> {
        let state = self.lock_state();
        state
            .question
            .as_ref()
            .filter(|pending| pending.answers.is_none())
            .map(|pending| pending.request.clone())
    }

    /// Answer a pending confirmation. An unknown scope falls back to `once`,
    /// matching the source broker's own `resolve` (the HTTP route rejects it
    /// before this call; the window only sends offered scopes).
    pub fn resolve_permission(&self, request_id: &str, allowed: bool, scope: &str) -> bool {
        let mut state = self.lock_state();
        let Some(pending) = state.permission.as_mut() else {
            return false;
        };
        if pending.request.request_id != request_id || pending.decision.is_some() {
            return false;
        }
        let effective = if pending
            .request
            .scopes
            .iter()
            .any(|offered| offered == scope)
        {
            scope.to_string()
        } else {
            SCOPE_ONCE.to_string()
        };
        pending.decision = Some(PermissionDecision {
            allowed,
            scope: effective,
        });
        self.wake.notify_all();
        true
    }

    pub fn resolve_question(&self, request_id: &str, answers: Vec<(String, Vec<String>)>) -> bool {
        let mut state = self.lock_state();
        let Some(pending) = state.question.as_mut() else {
            return false;
        };
        if pending.request.request_id != request_id || pending.answers.is_some() {
            return false;
        }
        pending.answers = Some(answers);
        self.wake.notify_all();
        true
    }

    /// Publish `permission_request`, wait for a decision (or stop/timeout), and
    /// return the effective answer. The caller emits `permission_decision` and
    /// applies session/persistent rules, just as the source broker does after
    /// its wait.
    pub fn wait_permission(
        &self,
        request: PermissionRequest,
        emitter: &EventEmitter,
        should_stop: Option<&AtomicBool>,
    ) -> PermissionAnswer {
        {
            let mut state = self.lock_state();
            state.permission = Some(PendingPermission {
                request: request.clone(),
                decision: None,
            });
        }
        emitter.publish(
            "permission_request",
            &format!("Permission required: {}", request.tool),
            request.to_payload(),
            true,
        );

        let deadline = Instant::now() + Duration::from_secs_f64(self.permission_timeout.max(0.0));
        let mut state = self.lock_state();
        loop {
            let decision = state
                .permission
                .as_ref()
                .and_then(|pending| pending.decision.clone());
            if let Some(decision) = decision {
                state.permission = None;
                return PermissionAnswer {
                    allowed: decision.allowed,
                    scope: decision.scope,
                    reason: if decision.allowed {
                        "user_allowed".to_string()
                    } else {
                        "user_denied".to_string()
                    },
                    resolved: true,
                };
            }
            if should_stop.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
                state.permission = None;
                return PermissionAnswer {
                    allowed: false,
                    scope: SCOPE_ONCE.to_string(),
                    reason: "stopped".to_string(),
                    resolved: false,
                };
            }
            let now = Instant::now();
            if now >= deadline {
                state.permission = None;
                return PermissionAnswer {
                    allowed: false,
                    scope: SCOPE_ONCE.to_string(),
                    reason: "timeout".to_string(),
                    resolved: false,
                };
            }
            let wait_for = (deadline - now).min(WAIT_SLICE);
            let (guard, _) = self
                .wake
                .wait_timeout(state, wait_for)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = guard;
        }
    }

    /// Publish `user_question`, wait until the user answers or the task stops,
    /// publish `user_answer`, and return the result for the model.
    pub fn wait_question(
        &self,
        task_id: &str,
        questions: Vec<Question>,
        emitter: &EventEmitter,
        should_stop: Option<&AtomicBool>,
    ) -> QuestionResult {
        let request = QuestionRequest {
            request_id: new_request_id(),
            task_id: task_id.to_string(),
            questions,
            created_at: unix_now(),
        };
        {
            let mut state = self.lock_state();
            state.question = Some(PendingQuestion {
                request: request.clone(),
                answers: None,
            });
        }
        emitter.publish(
            "user_question",
            &question::question_title(&request),
            request.to_payload(),
            true,
        );

        let mut state = self.lock_state();
        let (answers, status, resolved) = loop {
            let answer = state
                .question
                .as_ref()
                .and_then(|pending| pending.answers.clone());
            if let Some(answers) = answer {
                state.question = None;
                break (answers, STATUS_ANSWERED.to_string(), true);
            }
            if should_stop.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
                state.question = None;
                break (Vec::new(), STATUS_STOPPED.to_string(), false);
            }
            let (guard, _) = self
                .wake
                .wait_timeout(state, WAIT_SLICE)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = guard;
        };
        drop(state);

        let question_count = request.questions.len();
        let title = if resolved {
            format!("Answered {} of {question_count} question(s)", answers.len())
        } else {
            format!("No answer ({status})")
        };
        let payload = json!({
            "request_id": request.request_id,
            "task_id": request.task_id,
            "status": status,
            "answers": question::answers_map(&answers),
            "answered_count": answers.len(),
            "question_count": question_count,
        });
        emitter.publish("user_answer", &title, payload, true);
        QuestionResult { answers, status }
    }
}

impl Default for PromptBroker {
    fn default() -> Self {
        Self::new()
    }
}

/// One run's channels, keyed by task id. The source's `commons.state` keeps the
/// same registry (`register_task_permission` / `get_task_permission_broker`) so
/// the API can answer a task that is not the caller's own, and the window's
/// "selected task" can find the prompt that belongs to a scheduled run.
fn task_brokers() -> &'static Mutex<std::collections::HashMap<String, Arc<PromptBroker>>> {
    static TASK_BROKERS: OnceLock<Mutex<std::collections::HashMap<String, Arc<PromptBroker>>>> =
        OnceLock::new();
    TASK_BROKERS.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

/// Publish a running task's channels under its id.
pub fn register_task_prompts(task_id: &str, broker: Arc<PromptBroker>) {
    task_brokers()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(task_id.to_string(), broker);
}

/// Forget a task's channels when its run ends.
pub fn unregister_task_prompts(task_id: &str) {
    task_brokers()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(task_id);
}

/// The channels of a task that is still running, if any.
pub fn task_prompts(task_id: &str) -> Option<Arc<PromptBroker>> {
    task_brokers()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(task_id)
        .cloned()
}
