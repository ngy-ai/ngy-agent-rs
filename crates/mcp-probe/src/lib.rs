//! One MCP preset, probed once: open the transport, run the handshake, list the
//! tools, hang up. Ports `agent/mcp/probe.py` and the transports under it
//! (`agent/mcp/stdio.py`, `agent/mcp/http_transport.py`).
//!
//! ADR-038 left the probe out of the desktop port on purpose; the MCP page is
//! now expected to offer 测试连接 like the web UI does, so this crate closes the
//! gap. The verdict is the same three-part answer the web page shows: did the
//! server answer the handshake, what did it call itself, and which tools does it
//! offer. Everything that can go wrong comes back as a sentence, never a panic —
//! a broken preset is a configuration question, not a crash.

pub(crate) mod remote;
pub(crate) mod stdio;

#[cfg(test)]
mod tests;

use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Whole-probe budget. A cold `npx` downloads the package before the server says
/// anything, and a remote server may have to wake up; the budget applies per
/// request, not to the whole probe — the same rule the source states.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

/// The protocol version the probe advertises. The server picks the one it speaks.
pub const PROTOCOL_VERSION: &str = "2024-11-05";
/// How the probe introduces itself in the handshake.
pub const CLIENT_NAME: &str = "ngy-rust-agent";
pub const CLIENT_VERSION: &str = "0.1.0";

/// One tool the server offered, as the result view lists it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct McpProbeTool {
    pub name: String,
    pub description: String,
}

/// What one probe run found out. `ok` and `error` travel together the source's
/// way: a server that fails the handshake is the answer, not an API error.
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

/// What the server called itself, read out of the initialize result.
pub(crate) struct ServerInfo {
    name: String,
    version: String,
    protocol_version: String,
}

/// The stored transport name, with the spellings people use for Streamable HTTP.
pub fn normalize_transport(value: &str) -> String {
    let transport = value.trim().to_lowercase();
    match transport.as_str() {
        "streamable" | "streamable-http" | "streamable_http" => "http".to_string(),
        other => other.to_string(),
    }
}

/// Connect to one preset and report what it is and what it offers.
///
/// `target` is the row's stored value: a command line for stdio, a URL for the
/// two network transports. An empty target fails before any transport code runs.
pub fn probe(transport: &str, target: &str) -> McpProbeResult {
    let started = Instant::now();
    let transport = normalize_transport(transport);
    let mut result = McpProbeResult {
        transport: transport.clone(),
        ..McpProbeResult::default()
    };
    let outcome = if target.trim().is_empty() {
        Err("The MCP target is empty, so there is nothing to connect to.".to_string())
    } else {
        match transport.as_str() {
            "stdio" => stdio::probe(target, PROBE_TIMEOUT),
            "sse" => remote::probe_sse(target, PROBE_TIMEOUT),
            "http" => remote::probe_http(target, PROBE_TIMEOUT),
            other => Err(format!(
                "The '{other}' transport is not supported; use stdio, sse or http."
            )),
        }
    };
    result.duration_ms = started.elapsed().as_millis() as u64;
    match outcome {
        Ok((server, tools)) => {
            result.ok = true;
            result.server_name = server.name;
            result.server_version = server.version;
            result.protocol_version = server.protocol_version;
            result.tools = tools;
        }
        Err(error) => {
            result.ok = false;
            result.error = Some(error);
        }
    }
    result
}

/// One JSON-RPC request object. `params` is omitted rather than sent as `null`.
pub(crate) fn jsonrpc_request(id: u64, method: &str, params: Option<Value>) -> Value {
    let mut message = json!({ "jsonrpc": "2.0", "id": id, "method": method });
    if let Some(params) = params {
        message["params"] = params;
    }
    message
}

/// One JSON-RPC notification: a request without an `id`, so nothing replies.
pub(crate) fn jsonrpc_notification(method: &str, params: Option<Value>) -> Value {
    let mut message = json!({ "jsonrpc": "2.0", "method": method });
    if let Some(params) = params {
        message["params"] = params;
    }
    message
}

/// The `result` of a reply, or the server's own refusal as the error text.
///
/// Callers filter by id before calling — a notification or a reply to an older
/// request is skipped upstream, never turned into an error here.
pub(crate) fn rpc_result(message: &Value, request_id: u64) -> Result<Value, String> {
    if let Some(error) = message.get("error") {
        let text = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        return Err(format!("The MCP server refused the request: {text}"));
    }
    if message.get("id").and_then(Value::as_u64) != Some(request_id) {
        return Err("The MCP server sent a reply for a different request.".to_string());
    }
    Ok(message.get("result").cloned().unwrap_or(Value::Null))
}

/// The handshake fields the result view shows.
pub(crate) fn server_info(result: &Value) -> Result<ServerInfo, String> {
    let info = result
        .get("serverInfo")
        .ok_or_else(|| "The MCP server answered the handshake without a serverInfo.".to_string())?;
    let text = |key: &str| {
        info.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Ok(ServerInfo {
        name: text("name"),
        version: text("version"),
        protocol_version: result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    })
}

/// The tools/list result, as the view lists it.
pub(crate) fn tools_from(result: &Value) -> Vec<McpProbeTool> {
    result
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .map(|tool| McpProbeTool {
                    name: tool
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    description: tool
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One initialize request's params: who the probe is, and nothing else.
pub(crate) fn initialize_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": { "name": CLIENT_NAME, "version": CLIENT_VERSION },
    })
}

/// What remains of a deadline, floored at zero so a spent budget reads as
/// "timeout now" instead of panicking on a negative duration.
pub(crate) fn remaining(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}
