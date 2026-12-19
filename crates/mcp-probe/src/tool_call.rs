//! One hand-run tool call on a preset, from `agent/mcp/tool_call.py`.
//!
//! This is the same conversation a task run has (`initialize`, then one
//! `tools/call`) minus the run: no task, no event stream and no permission
//! broker. A tool that answers `isError` is a successful call with a failed
//! result, so the failure comes back as `ok=false` with the server's own words.

use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::transport::{VaultLookup, open_session_with};
use crate::{McpError, session};

/// Outcome of one hand-run tool call from the marketplace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpToolCallResult {
    pub ok: bool,
    pub tool: String,
    pub result: String,
    pub error: String,
    pub duration_ms: u64,
}

impl McpToolCallResult {
    /// The source dataclass's `as_dict()` key order.
    pub fn to_value(&self) -> Value {
        json!({
            "ok": self.ok,
            "tool": self.tool,
            "result": self.result,
            "error": self.error,
            "duration_ms": self.duration_ms,
        })
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

fn failure(tool: String, error: impl Into<String>, started: Option<Instant>) -> McpToolCallResult {
    McpToolCallResult {
        ok: false,
        tool,
        result: String::new(),
        error: error.into(),
        duration_ms: started.map(elapsed_ms).unwrap_or(0),
    }
}

/// Call one tool on one preset and report what it returned.
pub fn call_server_tool(
    preset: &Map<String, Value>,
    tool_name: &str,
    arguments: Option<&Map<String, Value>>,
    timeout: Duration,
    vault: Option<&VaultLookup>,
) -> McpToolCallResult {
    let tool = tool_name.trim().to_string();
    if tool.is_empty() {
        return failure(
            String::new(),
            "The tool name is empty, so there is nothing to call.",
            None,
        );
    }

    let started = Instant::now();
    let mut session = match open_session_with(preset, vault) {
        Ok(session) => session,
        Err(error) => return failure(tool, error.message, Some(started)),
    };
    let outcome = (|| -> Result<session::McpCallOutcome, McpError> {
        session.start()?;
        session::initialize(session.as_mut(), timeout)?;
        let empty = Map::new();
        session::call_tool(
            session.as_mut(),
            &tool,
            arguments.unwrap_or(&empty),
            timeout,
        )
    })();
    session.close();
    let duration_ms = elapsed_ms(started);
    match outcome {
        Ok(outcome) => McpToolCallResult {
            ok: true,
            tool,
            result: outcome.model_text,
            error: String::new(),
            duration_ms,
        },
        Err(error) => McpToolCallResult {
            ok: false,
            tool,
            result: String::new(),
            error: error.message,
            duration_ms,
        },
    }
}
