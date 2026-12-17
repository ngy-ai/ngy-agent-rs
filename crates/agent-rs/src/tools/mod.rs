//! The tool registry and permission gate, from `agent/tools/registry.py` and
//! `agent/tools/permissions.py`.
//!
//! One run registers the tools allowed for its agent/mode (intersected with the
//! tools this crate implements), gates each call by permission mode and dispatches
//! it. Models see OpenAI function schemas dumped from the source registry
//! (`fixtures/tool_schemas.json`), so parameter names and descriptions are byte-for-
//! byte what the Python registry advertised.
//!
//! Permission scope: the deny-list and remembered approvals are read from the
//! policy tables in the run's `Store` (ADR-209); `auto_approve` and `deny_all`
//! behave as in the source (including the `permission_decision` event every gated
//! call emits). `ask` has no confirmation dialog in the window yet, so calls that
//! are not remembered approvals fail closed after emitting the request: the
//! decision recorded is `timeout` and the model gets the source's timeout denial
//! text. Ordinary reads inside the workspace are not gated; credential-like paths
//! are.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dao_rs::Store;
use serde_json::{Map, Value, json};

use crate::events::EventEmitter;
use crate::file_access::{FileAccess, display_absolute, is_sensitive_path};
use crate::jsonutil::dumps_ascii;

pub mod delete_file;
pub mod edit_file;
pub mod exec_command;
pub mod file_support;
pub mod glob;
pub mod grep;
pub mod read_file;
pub mod todo_write;
pub mod write_file;

/// Tools this crate can execute, in the source registry's registration order.
pub const IMPLEMENTED_TOOLS: [&str; 8] = [
    "todo_write",
    "glob",
    "grep",
    "read_file",
    "edit_file",
    "write_file",
    "delete_file",
    "exec_command",
];

const TOOL_SCHEMAS_JSON: &str = include_str!("../../fixtures/tool_schemas.json");
const ASK_TIMEOUT_SECONDS: i64 = 60;

/// What a tool returns to the loop: text for the model plus the event a dedicated
/// tool outcome wants published right after `tool_result`.
#[derive(Debug, Clone)]
pub struct ToolOutcome {
    pub model_text: String,
    pub event_category: Option<String>,
    pub event_title: String,
    pub details: Value,
}

impl ToolOutcome {
    /// A plain dict result: rendered with `json.dumps` (ASCII escapes), no event.
    pub fn from_payload(payload: &Value) -> Self {
        Self {
            model_text: dumps_ascii(payload),
            event_category: None,
            event_title: String::new(),
            details: Value::Null,
        }
    }

    pub fn with_event(model_text: String, category: &str, title: String, details: Value) -> Self {
        Self {
            model_text,
            event_category: Some(category.to_string()),
            event_title: title,
            details,
        }
    }
}

/// A tool raised; the loop turns it into `Error: {message}` and an error event.
#[derive(Debug, Clone)]
pub struct ToolError {
    pub message: String,
    pub reason: Option<String>,
}

impl ToolError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: None,
        }
    }

    pub fn with_reason(message: impl Into<String>, reason: &str) -> Self {
        Self {
            message: message.into(),
            reason: Some(reason.to_string()),
        }
    }
}

impl From<std::io::Error> for ToolError {
    fn from(error: std::io::Error) -> Self {
        Self::new(error.to_string())
    }
}

/// The window's composer permission mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    Ask,
    AutoApprove,
    DenyAll,
}

impl PermissionMode {
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "auto_approve" => Self::AutoApprove,
            "deny_all" => Self::DenyAll,
            _ => Self::Ask,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::AutoApprove => "auto_approve",
            Self::DenyAll => "deny_all",
        }
    }
}

/// A confirmed full read recorded for the write/edit/delete guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadStamp {
    pub modified_ns: u128,
    pub size: u64,
}

/// Shared state a run's tools read and write.
pub struct ToolEnv {
    pub access: FileAccess,
    pub ledger: Mutex<HashMap<String, ReadStamp>>,
    pub store: Option<Arc<Mutex<Store>>>,
    pub session_id: String,
    pub task_id: String,
    pub should_stop: Option<Arc<AtomicBool>>,
    pub permission_mode: PermissionMode,
}

impl ToolEnv {
    pub fn new(base_dir: Option<&str>, permission_mode: PermissionMode) -> Self {
        Self {
            access: FileAccess::new(base_dir),
            ledger: Mutex::new(HashMap::new()),
            store: None,
            session_id: String::new(),
            task_id: String::new(),
            should_stop: None,
            permission_mode,
        }
    }

    pub fn record_read(&self, key: &str, stamp: ReadStamp) {
        if let Ok(mut ledger) = self.ledger.lock() {
            ledger.insert(key.to_string(), stamp);
        }
    }

    pub fn has_full_read(&self, key: &str, stamp: ReadStamp) -> bool {
        self.ledger
            .lock()
            .map(|ledger| ledger.get(key).is_some_and(|recorded| *recorded == stamp))
            .unwrap_or(false)
    }

    pub fn is_stopped(&self) -> bool {
        self.should_stop
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::SeqCst))
    }

    /// `max_tokens` for read_file's budget: the setting's read limit or the default.
    pub fn read_max_tokens(&self) -> i64 {
        25_000
    }
}

/// What the loop dispatches through: the real registry in production, a scripted
/// stand-in in loop tests.
pub trait ToolExecutor: Send + Sync {
    fn schemas(&self) -> Vec<Value>;
    fn execute_tool(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        emitter: &EventEmitter,
    ) -> Result<ToolOutcome, ToolError>;
}

impl ToolExecutor for ToolRegistry {
    fn schemas(&self) -> Vec<Value> {
        ToolRegistry::schemas(self)
    }

    fn execute_tool(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        emitter: &EventEmitter,
    ) -> Result<ToolOutcome, ToolError> {
        ToolRegistry::execute_tool(self, name, arguments, emitter)
    }
}

/// The registry one run carries: enabled tool names, shared env and cached schemas.
pub struct ToolRegistry {
    pub env: Arc<ToolEnv>,
    pub enabled: Vec<String>,
    schemas: HashMap<String, Value>,
}

impl ToolRegistry {
    pub fn new(env: Arc<ToolEnv>, enabled: Vec<String>) -> Self {
        let all: Map<String, Value> = serde_json::from_str(TOOL_SCHEMAS_JSON).unwrap_or_default();
        let mut schemas = HashMap::new();
        for name in &enabled {
            if let Some(schema) = all.get(name) {
                schemas.insert(name.clone(), schema.clone());
            }
        }
        Self {
            env,
            enabled,
            schemas,
        }
    }

    /// OpenAI `tools` array in the configured order.
    pub fn schemas(&self) -> Vec<Value> {
        self.enabled
            .iter()
            .filter_map(|name| self.schemas.get(name).cloned())
            .collect()
    }

    /// `_tool_permission`: `none`, `read`, `write` or `exec`.
    fn permission_kind(name: &str) -> &'static str {
        match name {
            "todo_write" => "none",
            "glob" | "grep" | "read_file" => "read",
            "edit_file" | "write_file" | "delete_file" => "write",
            "exec_command" => "exec",
            _ => "none",
        }
    }

    fn permission_target(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        let raw = arguments
            .get("file_path")
            .or_else(|| arguments.get("path"))
            .and_then(Value::as_str);
        match name {
            "read_file" | "glob" | "grep" => {
                let candidate = raw.filter(|text| !text.trim().is_empty()).unwrap_or(".");
                self.env
                    .access
                    .resolve_read_path(candidate)
                    .ok()
                    .map(|(path, _)| display_absolute(&path))
            }
            "edit_file" | "write_file" | "delete_file" => {
                let candidate = raw.filter(|text| !text.trim().is_empty())?;
                self.env
                    .access
                    .resolve_write_path(candidate)
                    .ok()
                    .map(|(path, _)| display_absolute(&path))
            }
            "exec_command" => {
                let command = arguments.get("command").and_then(Value::as_str)?;
                if command.trim().is_empty() {
                    None
                } else {
                    Some(command.to_string())
                }
            }
            _ => None,
        }
    }

    /// `_denylist_denial`: checked before the permission gate; a deny-listed call
    /// never runs and never asks. A broken deny-list fails closed.
    fn denylist_denial(&self, name: &str, arguments: &Map<String, Value>) -> Option<ToolOutcome> {
        let store = self.env.store.as_ref()?;
        let matched = match store.lock() {
            Ok(store) => store.match_deny_rule(name, arguments),
            Err(error) => {
                return Some(Self::denylist_error(
                    name,
                    &format!("Lock poisoned: {error}"),
                ));
            }
        };
        match matched {
            Ok(Some(hit)) => {
                let reason = if hit.reason.trim().is_empty() {
                    "this tool and argument combination is blocked by policy".to_string()
                } else {
                    hit.reason
                };
                let text = format!(
                    "Tool call blocked: {name} matches deny rule '{}'.\nreason: {reason}\n\
                     This call is disabled by policy. Do not retry it and do not look for a way around it; continue without it or ask the user what to do instead.",
                    hit.rule_id
                );
                let details = json!({
                    "reason": "denylist",
                    "tool": name,
                    "rule": hit.rule_id,
                    "matched_fields": hit.fields,
                    "allowed": false,
                });
                Some(ToolOutcome::with_event(
                    text,
                    "permission_decision",
                    format!("Blocked by deny-list: {name}"),
                    details,
                ))
            }
            Ok(None) => None,
            Err(error) => Some(Self::denylist_error(name, &error.to_string())),
        }
    }

    fn denylist_error(name: &str, error: &str) -> ToolOutcome {
        let text = format!(
            "The tool deny-list could not be evaluated for {name}: {error}\n\
             The call was blocked. This is a defect in the deny-list layer; retrying the same call will not help."
        );
        let details = json!({
            "reason": "denylist_error",
            "tool": name,
            "error": error,
            "allowed": false,
        });
        ToolOutcome::with_event(
            text,
            "permission_decision",
            format!("Blocked by deny-list: {name}"),
            details,
        )
    }

    /// Gate one call; returns a denial outcome when the call must not run.
    fn check_permission(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        emitter: &EventEmitter,
    ) -> Option<ToolOutcome> {
        let kind = Self::permission_kind(name);
        if kind == "none" {
            return None;
        }
        let target = self.permission_target(name, arguments)?;
        let json_target = json!(target);
        let once_scope = "once";
        match self.env.permission_mode {
            PermissionMode::DenyAll => {
                emitter.publish(
                    "permission_decision",
                    &format!("Permission denied: {name}"),
                    json!({
                        "allowed": false,
                        "reason": "deny_all",
                        "scope": once_scope,
                        "tool": name,
                        "target": json_target,
                    }),
                    true,
                );
                Some(Self::denial(
                    name,
                    &target,
                    "deny_all",
                    "Permissions are configured to refuse every confirmable tool call.",
                ))
            }
            PermissionMode::AutoApprove => {
                emitter.publish(
                    "permission_decision",
                    &format!("Permission granted: {name}"),
                    json!({
                        "allowed": true,
                        "reason": "auto_approved",
                        "scope": once_scope,
                        "tool": name,
                        "target": json_target,
                    }),
                    true,
                );
                None
            }
            PermissionMode::Ask => {
                if kind == "read" && !is_sensitive_path(std::path::Path::new(&target)) {
                    // Ordinary reads inside the workspace are not confirmable in the
                    // source; credential-like paths are.
                    return None;
                }
                let remembered = self
                    .env
                    .store
                    .as_ref()
                    .and_then(|store| store.lock().ok())
                    .and_then(|store| store.has_permission_rule(name, &target).ok())
                    .unwrap_or(false);
                if remembered {
                    emitter.publish(
                        "permission_decision",
                        &format!("Permission granted: {name}"),
                        json!({
                            "allowed": true,
                            "reason": "persistent_rule",
                            "scope": "always",
                            "tool": name,
                            "target": json_target,
                        }),
                        true,
                    );
                    return None;
                }
                let request_id = uuid::Uuid::new_v4().to_string();
                emitter.publish(
                    "permission_request",
                    &format!("Permission required: {name}"),
                    json!({
                        "request_id": request_id,
                        "tool": name,
                        "kind": kind,
                        "summary": name,
                        "target": json_target,
                        "details": {},
                        "scopes": [once_scope],
                        "timeout_seconds": ASK_TIMEOUT_SECONDS,
                    }),
                    true,
                );
                emitter.publish(
                    "permission_decision",
                    &format!("Permission denied: {name}"),
                    json!({
                        "allowed": false,
                        "reason": "timeout",
                        "scope": once_scope,
                        "tool": name,
                        "target": json_target,
                    }),
                    true,
                );
                Some(Self::denial(
                    name,
                    &target,
                    "timeout",
                    &format!("Nobody answered within the time limit ({ASK_TIMEOUT_SECONDS}s)."),
                ))
            }
        }
    }

    fn denial(name: &str, target: &str, reason: &str, explanation: &str) -> ToolOutcome {
        let text =
            format!("Permission denied for {name} ('{target}').\nreason: {reason}\n{explanation}");
        let details = json!({
            "reason": reason,
            "tool": name,
            "kind": Self::permission_kind(name),
            "target": target,
            "allowed": false,
        });
        ToolOutcome::with_event(
            text,
            "permission_decision",
            format!("Permission denied: {name}"),
            details,
        )
    }

    /// `execute_tool`: gate, dispatch, and turn an unknown name into the source's
    /// JSON error string (a normal result, not an exception).
    pub fn execute_tool(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        emitter: &EventEmitter,
    ) -> Result<ToolOutcome, ToolError> {
        if !self.enabled.iter().any(|enabled| enabled == name) {
            return Ok(ToolOutcome::from_payload(
                &json!({"error": format!("Tool '{name}' not found")}),
            ));
        }
        if let Some(blocked) = self.denylist_denial(name, arguments) {
            return Ok(blocked);
        }
        if let Some(denied) = self.check_permission(name, arguments, emitter) {
            return Ok(denied);
        }
        if let Some(executed) = run_implemented(&self.env, name, arguments) {
            return executed;
        }
        Ok(ToolOutcome::from_payload(
            &json!({"error": format!("Tool '{name}' not found")}),
        ))
    }
}

/// Whether this crate carries an executor for `name`.
pub fn is_implemented(name: &str) -> bool {
    IMPLEMENTED_TOOLS.contains(&name)
}

/// Dispatch an implemented tool without the registry's allow-list or permission
/// gate. The tool-test route needs exactly this: it bypasses the broker by design
/// (the window confirms gated tests before calling it), and every other name
/// answers `None` so callers can keep "not ported" distinct from a tool failure.
pub fn run_implemented(
    env: &ToolEnv,
    name: &str,
    arguments: &Map<String, Value>,
) -> Option<Result<ToolOutcome, ToolError>> {
    let args = Value::Object(arguments.clone());
    match name {
        "todo_write" => Some(todo_write::execute(env, &args)),
        "glob" => Some(Ok(glob::execute(env, &args))),
        "grep" => Some(Ok(grep::execute(env, &args))),
        "read_file" => Some(Ok(read_file::execute(env, &args))),
        "edit_file" => Some(Ok(edit_file::execute(env, &args))),
        "write_file" => Some(Ok(write_file::execute(env, &args))),
        "delete_file" => Some(Ok(delete_file::execute(env, &args))),
        "exec_command" => Some(Ok(exec_command::execute(env, &args))),
        _ => None,
    }
}
