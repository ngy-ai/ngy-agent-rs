//! Shared request/answer loop for transports without per-request channels:
//! stdio and the older two-endpoint SSE transport. From `agent/mcp/polling.py`.

use std::time::{Duration, Instant};

use pycompat::str_of;
use serde_json::Value;

use crate::McpError;
use crate::jsonrpc::{
    METHOD_NOT_FOUND, error_message, notification_message, request_message, result_of,
};

pub trait PollingTransport: Send {
    fn next_id(&mut self) -> u64;
    fn deliver(&mut self, message: &Value, timeout: Option<Duration>) -> Result<(), McpError>;
    fn next_message(&mut self, deadline: Instant, method: &str) -> Result<Value, McpError>;
}

fn answer_unsolicited<T: PollingTransport + ?Sized>(transport: &mut T, message: &Value) {
    let Some(method) = message.get("method").filter(|value| !value.is_null()) else {
        return;
    };
    let Some(request_id) = message.get("id").filter(|value| !value.is_null()) else {
        return;
    };
    let text = format!("'{}' is not supported by this client.", str_of(method));
    let reply = error_message(request_id, METHOD_NOT_FOUND, &text);
    let _ = transport.deliver(&reply, None);
}

/// Send one request and wait for the reply carrying its id.
pub fn request<T: PollingTransport + ?Sized>(
    transport: &mut T,
    method: &str,
    params: Option<Value>,
    timeout: Duration,
) -> Result<Value, McpError> {
    let request_id = transport.next_id();
    let message = request_message(request_id, method, params);
    transport.deliver(&message, Some(timeout))?;
    let deadline = Instant::now() + timeout;
    loop {
        let incoming = transport.next_message(deadline, method)?;
        if incoming.get("id").and_then(Value::as_u64) != Some(request_id) {
            answer_unsolicited(transport, &incoming);
            continue;
        }
        return result_of(&incoming, method);
    }
}

/// Send a notification (no answer expected).
pub fn notify<T: PollingTransport + ?Sized>(
    transport: &mut T,
    method: &str,
    params: Option<Value>,
) -> Result<(), McpError> {
    let message = notification_message(method, params);
    transport.deliver(&message, None)
}
