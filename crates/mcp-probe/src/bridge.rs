//! Turn the MCP servers an agent selected into tools one run can call, from
//! `agent/mcp/bridge.py`.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use pycompat::str_of;
use serde_json::{Map, Value, json};

use crate::jsonrpc::truthy;
use crate::names::tool_name;
use crate::session::{self, McpCallOutcome, McpToolInfo};
use crate::transport::{VaultLookup, open_session_with};
use crate::{McpError, McpSession};

pub const DEFAULT_START_TIMEOUT_SECONDS: f64 = 60.0;
pub const DEFAULT_CALL_TIMEOUT_SECONDS: f64 = 120.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerStatus {
    pub name: String,
    pub ok: bool,
    pub tool_count: usize,
    pub error: String,
}

impl McpServerStatus {
    pub fn to_value(&self) -> Value {
        json!({
            "name": self.name,
            "ok": self.ok,
            "tool_count": self.tool_count,
            "error": self.error,
        })
    }
}

/// One dynamically registered remote tool, ready for schema shaping.
#[derive(Debug, Clone, PartialEq)]
pub struct McpToolRegistration {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

struct ConnectedServer {
    label: String,
    server_name: String,
    session: Mutex<Box<dyn McpSession>>,
    tools: Vec<McpToolInfo>,
}

/// The servers of one run, opened together and closed together.
pub struct McpBridge {
    statuses: Vec<McpServerStatus>,
    servers: Mutex<Vec<ConnectedServer>>,
    calls: Mutex<HashMap<String, (usize, String)>>,
    call_timeout: Duration,
}

impl McpBridge {
    /// Connect to every preset in turn, keeping whatever answered. A broken
    /// preset becomes a failed status line and never fails the run.
    pub fn open(presets: &[Value], start_timeout: Duration, call_timeout: Duration) -> Self {
        Self::open_with_vault(presets, start_timeout, call_timeout, None)
    }

    /// Like [`McpBridge::open`], with a vault lookup for `vault:<key>` preset
    /// headers. The task runtime binds this to its vault store; a reference
    /// without a lookup is reported as a failed server status.
    pub fn open_with_vault(
        presets: &[Value],
        start_timeout: Duration,
        call_timeout: Duration,
        vault: Option<VaultLookup>,
    ) -> Self {
        let mut statuses = Vec::new();
        let mut servers = Vec::new();
        for preset in presets {
            let Some(preset) = preset.as_object() else {
                continue;
            };
            let label = preset_label(preset);
            let mut session = match open_session_with(preset, vault.as_ref()) {
                Ok(session) => session,
                Err(error) => {
                    statuses.push(failed_status(label, error.message));
                    continue;
                }
            };
            let opened = (|| -> Result<(crate::McpServerInfo, Vec<McpToolInfo>), McpError> {
                session.start()?;
                let info = session::initialize(session.as_mut(), start_timeout)?;
                let tools = session::list_tools(session.as_mut(), start_timeout)?;
                Ok((info, tools))
            })();
            match opened {
                Ok((info, tools)) => {
                    let count = tools.len();
                    servers.push(ConnectedServer {
                        label: label.clone(),
                        server_name: info.name,
                        session: Mutex::new(session),
                        tools,
                    });
                    statuses.push(McpServerStatus {
                        name: label,
                        ok: true,
                        tool_count: count,
                        error: String::new(),
                    });
                }
                Err(error) => {
                    session.close();
                    statuses.push(failed_status(label, error.message));
                }
            }
        }
        Self {
            statuses,
            servers: Mutex::new(servers),
            calls: Mutex::new(HashMap::new()),
            call_timeout,
        }
    }

    pub fn statuses(&self) -> &[McpServerStatus] {
        &self.statuses
    }

    pub fn statuses_json(&self) -> Vec<Value> {
        self.statuses
            .iter()
            .map(McpServerStatus::to_value)
            .collect()
    }

    /// Register every connected tool; `taken` are the built-in names that must
    /// not be shadowed. Returns the schema metadata in server/tool order.
    pub fn register(&self, taken: &[String]) -> Vec<McpToolRegistration> {
        let mut names: HashSet<String> = taken.iter().cloned().collect();
        let servers = self
            .servers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut calls = self
            .calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut registrations = Vec::new();
        for (server_index, server) in servers.iter().enumerate() {
            for tool in &server.tools {
                let name = tool_name(&server.label, &tool.name, &names);
                names.insert(name.clone());
                calls.insert(name.clone(), (server_index, tool.name.clone()));
                registrations.push(McpToolRegistration {
                    name,
                    description: tool_description(server, tool),
                    parameters: tool_parameters(tool),
                });
            }
        }
        registrations
    }

    /// Forward one call unchanged to the remote tool. The arguments are the
    /// remote tool's own schema; rewriting them would be a second contract.
    pub fn call(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
    ) -> Result<McpCallOutcome, McpError> {
        let target = self
            .calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(name)
            .cloned()
            .ok_or_else(|| McpError::session(format!("Tool '{name}' not found")))?;
        let servers = self
            .servers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(server) = servers.get(target.0) else {
            return Err(McpError::session("The MCP server is not running."));
        };
        let mut session = server
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        session::call_tool(session.as_mut(), &target.1, arguments, self.call_timeout)
    }

    /// Stop every server this bridge opened. Safe to call twice.
    pub fn close(&self) {
        let servers = {
            let mut guard = self
                .servers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *guard)
        };
        for server in servers {
            let mut session = server
                .session
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            session.close();
        }
    }
}

impl Drop for McpBridge {
    fn drop(&mut self) {
        self.close();
    }
}

fn failed_status(name: String, error: String) -> McpServerStatus {
    McpServerStatus {
        name,
        ok: false,
        tool_count: 0,
        error,
    }
}

fn preset_label(preset: &Map<String, Value>) -> String {
    let chosen = preset
        .get("name")
        .filter(|value| truthy(value))
        .or_else(|| preset.get("target").filter(|value| truthy(value)))
        .map(str_of)
        .unwrap_or_else(|| "mcp".to_string());
    let trimmed = chosen.trim();
    if trimmed.is_empty() {
        "mcp".to_string()
    } else {
        trimmed.to_string()
    }
}

fn tool_description(server: &ConnectedServer, tool: &McpToolInfo) -> String {
    let origin = if !server.server_name.is_empty() && server.server_name != server.label {
        format!("MCP server {} ({})", server.label, server.server_name)
    } else {
        format!("MCP server {}", server.label)
    };
    let body = if tool.description.trim().is_empty() {
        format!("Run {} on the {origin}.", tool.name)
    } else {
        tool.description.trim().to_string()
    };
    format!("{body}\n\nProvided by {origin}.")
}

fn tool_parameters(tool: &McpToolInfo) -> Value {
    let mut schema = match &tool.input_schema {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    if !schema.contains_key("type") {
        schema.insert("type".to_string(), json!("object"));
    }
    let properties = match schema.get("properties") {
        Some(Value::Object(map)) => Value::Object(map.clone()),
        _ => Value::Object(Map::new()),
    };
    schema.insert("properties".to_string(), properties);
    Value::Object(schema)
}

#[cfg(test)]
pub(crate) fn describe_and_parameters(
    label: &str,
    server_name: &str,
    tool: &McpToolInfo,
) -> (String, Value) {
    let server = ConnectedServer {
        label: label.to_string(),
        server_name: server_name.to_string(),
        session: Mutex::new(Box::new(crate::tests::NullSession)),
        tools: vec![tool.clone()],
    };
    (tool_description(&server, tool), tool_parameters(tool))
}
