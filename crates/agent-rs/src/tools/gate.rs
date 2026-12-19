//! The tool registry's choke point: deny-list check, permission gate and
//! dispatch. Split out of `tools/mod.rs` so the registry types and the gate
//! each stay below the file-size rule.

use serde_json::{Map, Value, json};

use crate::events::EventEmitter;
use crate::file_access::{display_absolute, is_sensitive_path};
use crate::prompts::{
    PermissionAnswer, PermissionRequest, SCOPE_ALWAYS, SCOPE_ONCE, SCOPE_SESSION, SCOPES,
    permission_request_details, timeout_seconds, unix_now,
};
use crate::tools::{PermissionMode, ToolError, ToolOutcome, ToolRegistry};
use crate::web_urls::host_of;

const NETWORK_READ_TOOLS: [&str; 3] = ["web_fetch", "web_browser", "web_search"];

impl ToolRegistry {
    /// `_tool_permission`: `none`, `read`, `write`, `exec`, `computer`, `vault`
    /// or the dynamic `mcp` kind a connected server's tool carries.
    fn permission_kind(&self, name: &str) -> &'static str {
        if self.is_mcp_tool(name) {
            return "mcp";
        }
        match name {
            "todo_write"
            | "memory_search"
            | "memory_save"
            | "task_create"
            | "task_update"
            | "task_list"
            | "task_get"
            | "task_claim"
            | "task_complete"
            | "subagent"
            | "workflow"
            | "team_spawn"
            | "team_send"
            | "team_status"
            | "team_shutdown"
            | "ask_user_question" => "none",
            "glob" | "grep" | "read_file" | "web_fetch" | "web_browser" | "web_search" => "read",
            "edit_file" | "write_file" | "delete_file" | "skill_create" => "write",
            "exec_command" | "write_stdin" | "code_interpreter" => "exec",
            "computer_control" => "computer",
            "vault_http" => "vault",
            _ => "none",
        }
    }

    fn permission_target(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        if self.is_mcp_tool(name) {
            return mcp_probe::server_of(name);
        }
        let raw = arguments
            .get("file_path")
            .or_else(|| arguments.get("path"))
            .and_then(Value::as_str);
        if NETWORK_READ_TOOLS.contains(&name) {
            if let Some(host) = host_of(arguments.get("url").unwrap_or(&Value::Null)) {
                return Some(host);
            }
            if name == "web_search" {
                let query = arguments.get("query").and_then(Value::as_str)?;
                return (!query.trim().is_empty()).then(|| "web_search".to_string());
            }
            return None;
        }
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
            "write_stdin" => {
                let session = arguments.get("session_id").and_then(Value::as_str)?;
                let session = session.trim();
                (!session.is_empty()).then(|| format!("session:{session}"))
            }
            "code_interpreter" => {
                // The source keys session rules on the whole snippet: "allow this
                // code for the task" must not cover different code.
                let code = arguments.get("code").and_then(Value::as_str)?;
                (!code.trim().is_empty()).then(|| code.to_string())
            }
            "vault_http" => {
                let key = arguments.get("vault_auth_key").and_then(Value::as_str)?;
                let key = key.trim();
                if key.is_empty() {
                    return None;
                }
                let authority = crate::web_urls::https_authority_of(
                    arguments.get("url").unwrap_or(&Value::Null),
                )?;
                Some(format!("{key}@{authority}"))
            }
            "computer_control" => crate::prompts::computer::computer_target(arguments),
            _ => None,
        }
    }

    fn permission_scopes(name: &str) -> Vec<String> {
        let scopes: &[&str] = match name {
            // A standing rule for a single delete is meaningless: the target is
            // one file, and the source offers only "this task" (ADR 0008).
            "delete_file" | "write_stdin" | "computer_control" => &[SCOPE_ONCE, SCOPE_SESSION],
            _ => &SCOPES,
        };
        scopes.iter().map(|scope| scope.to_string()).collect()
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
        let kind = self.permission_kind(name);
        if kind == "none" {
            return None;
        }
        let target = self.permission_target(name, arguments)?;
        let json_target = json!(target);
        match self.env.permission_mode {
            PermissionMode::DenyAll => {
                emitter.publish(
                    "permission_decision",
                    &format!("Permission denied: {name}"),
                    json!({
                        "tool": name,
                        "target": json_target,
                        "allowed": false,
                        "reason": "deny_all",
                        "scope": SCOPE_ONCE,
                    }),
                    true,
                );
                Some(self.denial(
                    name,
                    &target,
                    "deny_all",
                    "Permissions are configured to refuse every confirmable tool call.",
                ))
            }
            // `vault_http` declares `always_confirm`: a standing "yes to
            // everything" is not a decision about sending a credential to a
            // host, so auto-approve falls through to the same rule checks and
            // dialog as ask mode.
            PermissionMode::AutoApprove if name != "vault_http" => {
                emitter.publish(
                    "permission_decision",
                    &format!("Permission granted: {name}"),
                    json!({
                        "tool": name,
                        "target": json_target,
                        "allowed": true,
                        "reason": "auto_approved",
                        "scope": SCOPE_ONCE,
                    }),
                    true,
                );
                None
            }
            PermissionMode::Ask | PermissionMode::AutoApprove => {
                if kind == "read"
                    && !NETWORK_READ_TOOLS.contains(&name)
                    && !is_sensitive_path(std::path::Path::new(&target))
                {
                    // Ordinary reads inside the workspace are not confirmable in the
                    // source; credential-like paths are.
                    return None;
                }
                if self.env.has_session_rule(name, &target) {
                    emitter.publish(
                        "permission_decision",
                        &format!("Permission granted: {name}"),
                        json!({
                            "tool": name,
                            "target": json_target,
                            "allowed": true,
                            "reason": "session_rule",
                            "scope": SCOPE_SESSION,
                        }),
                        true,
                    );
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
                            "tool": name,
                            "target": json_target,
                            "allowed": true,
                            "reason": "persistent_rule",
                            "scope": SCOPE_ALWAYS,
                        }),
                        true,
                    );
                    return None;
                }
                let (summary, mut details) =
                    permission_request_details(name, kind, &target, arguments);
                if name == "edit_file"
                    && let Value::Object(map) = &mut details
                {
                    for (key, value) in crate::tools::edit_file::build_preview(&self.env, arguments)
                    {
                        map.insert(key, value);
                    }
                }
                let request = PermissionRequest {
                    request_id: uuid::Uuid::new_v4().simple().to_string(),
                    task_id: self.env.task_id.clone(),
                    tool: name.to_string(),
                    kind: kind.to_string(),
                    summary,
                    target: target.clone(),
                    details,
                    scopes: Self::permission_scopes(name),
                    created_at: unix_now(),
                    timeout_seconds: self
                        .env
                        .prompts
                        .as_ref()
                        .map(|broker| broker.permission_timeout_seconds())
                        .unwrap_or_else(timeout_seconds),
                };
                let answer = match self.env.prompts.as_ref() {
                    Some(broker) => broker.wait_permission(
                        request.clone(),
                        emitter,
                        self.env.should_stop.as_deref(),
                    ),
                    None => {
                        // No client to ask: fail closed with the same timeout
                        // decision the source records when nobody answers.
                        emitter.publish(
                            "permission_request",
                            &format!("Permission required: {name}"),
                            request.to_payload(),
                            true,
                        );
                        PermissionAnswer {
                            allowed: false,
                            scope: SCOPE_ONCE.to_string(),
                            reason: "timeout".to_string(),
                            resolved: false,
                        }
                    }
                };
                let allowed = answer.allowed && answer.resolved;
                let mut scope = if allowed {
                    answer.scope
                } else {
                    SCOPE_ONCE.to_string()
                };
                if allowed {
                    if scope == SCOPE_SESSION {
                        self.env.add_session_rule(name, &target);
                    } else if scope == SCOPE_ALWAYS {
                        let persisted = self
                            .env
                            .store
                            .as_ref()
                            .and_then(|store| store.lock().ok())
                            .and_then(|store| {
                                store
                                    .add_permission_rule_with_kind(name, &target, kind)
                                    .ok()
                            })
                            .is_some();
                        if !persisted {
                            // Do not claim a standing approval that was not
                            // written; this call still runs once (source rule).
                            scope = SCOPE_ONCE.to_string();
                        }
                    }
                }
                let reason = answer.reason;
                emitter.publish(
                    "permission_decision",
                    &format!(
                        "Permission {}: {name}",
                        if allowed { "granted" } else { "denied" }
                    ),
                    json!({
                        "tool": name,
                        "target": json_target,
                        "allowed": allowed,
                        "reason": reason,
                        "scope": scope,
                    }),
                    true,
                );
                if allowed {
                    return None;
                }
                let explanation = match reason.as_str() {
                    "stopped" => "The task was stopped while waiting for confirmation.",
                    "user_denied" => {
                        "The user refused this call. Do not retry the same call; ask the user what to do instead, or continue with what you can do without it."
                    }
                    "timeout" => {
                        "Nobody answered within the time limit, so the call was refused. Do not retry it."
                    }
                    _ => "The call was not approved.",
                };
                Some(self.denial(name, &target, &reason, explanation))
            }
        }
    }

    fn denial(&self, name: &str, target: &str, reason: &str, explanation: &str) -> ToolOutcome {
        let target_repr = pycompat::repr(&Value::String(target.to_string()));
        let text = format!(
            "Permission denied for {name} ({target_repr}).\nreason: {reason}\n{explanation}"
        );
        let details = json!({
            "reason": reason,
            "tool": name,
            "kind": self.permission_kind(name),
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
        if !self.has_tool(name) {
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
        let recording = self
            .env
            .checkpoint
            .clone()
            .filter(|_| !self.env.task_id.trim().is_empty());
        if let Some(store) = &recording {
            store.begin(&self.env.task_id, name, arguments);
        }
        let result = self.dispatch_tool(name, arguments, emitter);
        if let Some(store) = &recording {
            store.end(&self.env.task_id, name, arguments);
        }
        result
    }

    fn dispatch_tool(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        emitter: &EventEmitter,
    ) -> Result<ToolOutcome, ToolError> {
        if self.is_mcp_tool(name) {
            return self.execute_mcp(name, arguments);
        }
        if name == "ask_user_question" {
            return Ok(super::ask_user_question::execute(
                &self.env, arguments, emitter,
            ));
        }
        if name == "subagent" {
            return super::subagent::execute(arguments, self.subagent.as_deref());
        }
        if name == "workflow" {
            return super::workflow::execute(arguments, self.workflow.as_deref());
        }
        if name == "team_spawn" {
            return super::team_spawn::execute(arguments, self.team.as_deref());
        }
        if name == "team_send" {
            return super::team_send::execute(
                arguments,
                self.team.as_deref(),
                &self.team_sender,
            );
        }
        if name == "team_status" {
            return super::team_status::execute(arguments, self.team.as_deref());
        }
        if name == "team_shutdown" {
            return super::team_shutdown::execute(arguments, self.team.as_deref());
        }
        if let Some(executed) = super::run_implemented(&self.env, name, arguments) {
            return executed;
        }
        Ok(ToolOutcome::from_payload(
            &json!({"error": format!("Tool '{name}' not found")}),
        ))
    }
}
