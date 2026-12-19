//! MCP client plumbing shared by the marketplace probe and the task runtime:
//! JSON-RPC framing, stdio / Streamable HTTP / legacy SSE transports, the
//! handshake and tool calls, and the per-run tool bridge.
//!
//! Everything a server can get wrong is returned as an `McpError` sentence rather
//! than a panic: a broken preset is a configuration problem, not a crash. The
//! public `probe` entry point keeps the shape the MCP page already renders.

pub mod bridge;
pub mod images;
pub mod jsonrpc;
pub mod names;
pub mod prompt;
pub mod session;
pub mod sse;
pub mod tool_call;
pub mod transport;

pub(crate) mod polling;
pub(crate) mod remote;
pub(crate) mod stdio;

#[cfg(test)]
mod tests;

use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

pub use bridge::{
    DEFAULT_CALL_TIMEOUT_SECONDS, DEFAULT_START_TIMEOUT_SECONDS, McpBridge, McpServerStatus,
    McpToolRegistration,
};
pub use images::{MAX_IMAGE_BYTES, McpImage};
pub use names::{MAX_TOOL_NAME, MCP_TOOL_PREFIX, remote_of, server_of, tool_name};
pub use prompt::append_server_status;
pub use session::{McpCallOutcome, McpServerInfo, McpToolInfo};
pub use tool_call::{McpToolCallResult, call_server_tool};
pub use transport::{SUPPORTED_TRANSPORTS, VaultLookup, normalize_transport};

/// What this client offers to speak. A server that only knows an older revision
/// answers with the revision it picked.
pub const PROTOCOL_VERSION: &str = "2025-06-18";
/// The source's client identity in the handshake.
pub const CLIENT_INFO_NAME: &str = "ngy-py-agent";
pub const CLIENT_INFO_VERSION: &str = "0.1.0";

/// Whole-probe budget, applied per request as in `agent/mcp/probe.py`.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpErrorKind {
    Session,
    Protocol,
    Tool,
}

/// One failure with the source's displayed wording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpError {
    pub kind: McpErrorKind,
    pub message: String,
}

impl McpError {
    pub fn session(message: impl Into<String>) -> Self {
        Self {
            kind: McpErrorKind::Session,
            message: message.into(),
        }
    }

    pub fn protocol(message: impl Into<String>) -> Self {
        Self {
            kind: McpErrorKind::Protocol,
            message: message.into(),
        }
    }

    pub fn tool(message: impl Into<String>) -> Self {
        Self {
            kind: McpErrorKind::Tool,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for McpError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for McpError {}

/// One conversation with a server, whichever transport carries it.
pub trait McpSession: Send {
    fn start(&mut self) -> Result<(), McpError>;
    fn request(
        &mut self,
        method: &str,
        params: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, McpError>;
    fn notify(&mut self, method: &str, params: Option<Value>) -> Result<(), McpError>;
    fn close(&mut self);
}

/// One tool the probe's result view lists.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct McpProbeTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// What one probe run found out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct McpProbeResult {
    pub ok: bool,
    pub transport: String,
    pub error: Option<String>,
    pub server_name: String,
    pub server_version: String,
    pub protocol_version: String,
    pub tools: Vec<McpProbeTool>,
    pub duration_ms: u64,
}

/// `initialize` params: who the client is, with no capabilities claimed.
pub fn initialize_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": {
            "name": CLIENT_INFO_NAME,
            "version": CLIENT_INFO_VERSION,
        },
    })
}

/// What remains of a deadline, floored at zero.
pub(crate) fn remaining(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

/// Connect to one preset and report what it is and what it offers.
pub fn probe(transport: &str, target: &str) -> McpProbeResult {
    let transport = normalize_transport(transport);
    let mut preset = Map::new();
    preset.insert("transport".to_string(), json!(transport));
    preset.insert("target".to_string(), json!(target));
    probe_preset(&preset, None)
}

/// Connect to one preset map (transport, target and optional headers) and
/// report what it is and what it offers. `vault` resolves `vault:<key>` header
/// values, matching `agent.mcp.probe.probe_server`.
pub fn probe_preset(preset: &Map<String, Value>, vault: Option<&VaultLookup>) -> McpProbeResult {
    let started = Instant::now();
    let transport = transport::preset_transport(preset.get("transport"));
    let mut result = McpProbeResult {
        transport: transport.clone(),
        ..McpProbeResult::default()
    };

    let mut session = match transport::open_session_with(preset, vault) {
        Ok(session) => session,
        Err(error) => {
            result.error = Some(error.message);
            result.duration_ms = started.elapsed().as_millis() as u64;
            return result;
        }
    };
    let outcome = (|| -> Result<(McpServerInfo, Vec<McpToolInfo>), McpError> {
        session.start()?;
        let info = session::initialize(session.as_mut(), PROBE_TIMEOUT)?;
        let tools = session::list_tools(session.as_mut(), PROBE_TIMEOUT)?;
        Ok((info, tools))
    })();
    session.close();
    result.duration_ms = started.elapsed().as_millis() as u64;
    match outcome {
        Ok((info, tools)) => {
            result.ok = true;
            result.server_name = info.name;
            result.server_version = info.version;
            result.protocol_version = info.protocol_version;
            result.tools = tools
                .into_iter()
                .map(|tool| McpProbeTool {
                    name: tool.name,
                    description: tool.description,
                    input_schema: tool.input_schema,
                })
                .collect();
        }
        Err(error) => result.error = Some(error.message),
    }
    result
}
