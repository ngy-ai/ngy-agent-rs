//! JSON-RPC over the DevTools WebSocket: request ids, responses and error mapping.

use std::time::Instant;

use serde_json::{Map, Value, json};

use super::ws::{WebSocket, WsError};

#[derive(Debug)]
pub enum CdpError {
    Timeout,
    Closed(String),
    Protocol(String),
    Remote(String),
    Io(String),
}

impl std::fmt::Display for CdpError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CdpError::Timeout => write!(formatter, "timed out"),
            CdpError::Closed(detail) => write!(formatter, "{detail}"),
            CdpError::Protocol(detail) => write!(formatter, "{detail}"),
            CdpError::Remote(detail) => write!(formatter, "{detail}"),
            CdpError::Io(detail) => write!(formatter, "{detail}"),
        }
    }
}

pub struct CdpConnection {
    ws: WebSocket,
    next_id: u64,
}

impl CdpConnection {
    pub fn new(ws: WebSocket) -> Self {
        Self { ws, next_id: 1 }
    }

    /// Write one request and return its id. Fire-and-forget callers (paused
    /// Fetch requests) simply ignore the eventual response.
    pub fn send(
        &mut self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<u64, CdpError> {
        let id = self.next_id;
        self.next_id += 1;
        let mut message = Map::new();
        message.insert("id".to_string(), json!(id));
        message.insert("method".to_string(), json!(method));
        message.insert("params".to_string(), params);
        if let Some(session) = session {
            message.insert("sessionId".to_string(), json!(session));
        }
        let text = serde_json::to_string(&Value::Object(message))
            .map_err(|error| CdpError::Protocol(error.to_string()))?;
        self.ws.send_text(&text).map_err(map_ws_error)?;
        Ok(id)
    }

    /// One JSON message, or `None` when `deadline` passes first.
    pub fn recv(&mut self, deadline: Instant) -> Result<Option<Value>, CdpError> {
        match self.ws.recv_text(deadline) {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text)
                .map(Some)
                .map_err(|error| CdpError::Protocol(format!("invalid DevTools JSON: {error}"))),
            Ok(None) => Ok(None),
            Err(error) => Err(map_ws_error(error)),
        }
    }

    /// A request whose response is awaited; events arriving in between are
    /// dropped. Setup calls use this before the page starts watching them.
    pub fn request(
        &mut self,
        method: &str,
        params: Value,
        session: Option<&str>,
        deadline: Instant,
    ) -> Result<Value, CdpError> {
        let id = self.send(method, params, session)?;
        loop {
            let Some(message) = self.recv(deadline)? else {
                return Err(CdpError::Timeout);
            };
            if message.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(error) = message.get("error") {
                    return Err(CdpError::Remote(error_text(error)));
                }
                return Ok(message.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }
}

fn map_ws_error(error: WsError) -> CdpError {
    match error {
        WsError::Io(error) => CdpError::Io(error.to_string()),
        WsError::Timeout => CdpError::Timeout,
        WsError::Closed => CdpError::Closed("the DevTools connection closed".to_string()),
        WsError::Protocol(detail) => CdpError::Protocol(detail),
    }
}

pub fn error_text(error: &Value) -> String {
    if let Some(message) = error.get("message").and_then(Value::as_str) {
        return message.to_string();
    }
    error.to_string()
}
