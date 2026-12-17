//! The tool registry's choke point: deny-list check, permission gate and
//! dispatch. Split out of `tools/mod.rs` so the registry types and the gate
//! each stay below the file-size rule.

use serde_json::{Map, Value, json};

use crate::events::EventEmitter;
use crate::file_access::{display_absolute, is_sensitive_path};
use crate::tools::{PermissionMode, ToolError, ToolOutcome, ToolRegistry};

impl ToolRegistry {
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
                        "timeout_seconds": 60,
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
                    "Nobody answered within the time limit (60s).",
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
        if let Some(executed) = super::run_implemented(&self.env, name, arguments) {
            return executed;
        }
        Ok(ToolOutcome::from_payload(
            &json!({"error": format!("Tool '{name}' not found")}),
        ))
    }
}
