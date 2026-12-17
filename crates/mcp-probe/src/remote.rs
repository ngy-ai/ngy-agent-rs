//! MCP over HTTP in both shapes, from `agent/mcp/http_transport.py`:
//! Streamable HTTP posts every message to one URL, while the older SSE
//! transport keeps a GET stream open and posts messages to an announced URL.

use std::io::{BufRead, BufReader};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui_pre_reqwest::blocking::{Client, Response};
use gpui_pre_reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Map, Value};

use crate::jsonrpc::{describe_error, encode_message, notification_message, request_message};
use crate::polling::{self, PollingTransport};
use crate::sse::SseParser;
use crate::{McpError, McpSession};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(30);
const ERROR_BODY_CHARS: usize = 300;
const SESSION_HEADER: &str = "Mcp-Session-Id";

fn client() -> Result<Client, McpError> {
    Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(|error| McpError::session(format!("Cannot build an HTTP client: {error}")))
}

fn header_map(preset: &[(String, String)]) -> Result<HeaderMap, McpError> {
    let mut headers = HeaderMap::new();
    for (name, value) in preset {
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|error| {
            McpError::session(format!("Cannot use HTTP header '{name}': {error}"))
        })?;
        let value = HeaderValue::from_str(value).map_err(|error| {
            McpError::session(format!("Cannot use HTTP header '{name}': {error}"))
        })?;
        headers.insert(name, value);
    }
    Ok(headers)
}

fn insert(map: &mut HeaderMap, name: &'static str, value: &str) {
    if let (Ok(name), Ok(value)) = (
        HeaderName::from_bytes(name.as_bytes()),
        HeaderValue::from_str(value),
    ) {
        map.insert(name, value);
    }
}

fn transport_error(error: &gpui_pre_reqwest::Error) -> McpError {
    if error.is_timeout() {
        McpError::session(format!("The MCP server did not answer in time: {error}"))
    } else {
        McpError::session(format!("The MCP server could not be reached: {error}"))
    }
}

fn decode_messages(text: &str) -> Result<Vec<Value>, McpError> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let payload: Value = serde_json::from_str(text).map_err(|_| {
        McpError::protocol(format!(
            "The MCP server sent a body that is not JSON: {}",
            text.chars().take(200).collect::<String>()
        ))
    })?;
    match payload {
        Value::Object(_) => Ok(vec![payload]),
        Value::Array(items) => Ok(items.into_iter().filter(|item| item.is_object()).collect()),
        _ => Err(McpError::protocol(format!(
            "The MCP server sent JSON that is not a message: {}",
            text.chars().take(200).collect::<String>()
        ))),
    }
}

fn streamable_result_of(message: &Value) -> Result<Value, McpError> {
    if let Some(error @ Value::Object(_)) = message.get("error") {
        return Err(McpError::session(format!(
            "The MCP server rejected the request: {}",
            describe_error(error)
        )));
    }
    Ok(match message.get("result") {
        Some(value) if value.is_object() => value.clone(),
        _ => Value::Object(Map::new()),
    })
}

/// One URL: POST each message, read the answer from the same response.
pub struct StreamableHttpSession {
    url: String,
    preset_headers: Vec<(String, String)>,
    session_id: String,
    next_id: u64,
    client: Client,
}

impl StreamableHttpSession {
    pub fn new(url: String, preset_headers: Vec<(String, String)>) -> Result<Self, McpError> {
        Ok(Self {
            url,
            preset_headers,
            session_id: String::new(),
            next_id: 0,
            client: client()?,
        })
    }

    fn request_headers(&self) -> Result<HeaderMap, McpError> {
        let mut headers = header_map(&self.preset_headers)?;
        insert(
            &mut headers,
            "Accept",
            "application/json, text/event-stream",
        );
        insert(&mut headers, "Content-Type", "application/json");
        insert(
            &mut headers,
            "MCP-Protocol-Version",
            crate::PROTOCOL_VERSION,
        );
        if !self.session_id.is_empty() {
            insert(&mut headers, SESSION_HEADER, &self.session_id);
        }
        Ok(headers)
    }

    fn post(
        &mut self,
        payload: &Value,
        timeout: Duration,
        request_id: Option<u64>,
    ) -> Result<Value, McpError> {
        let body = encode_message(payload);
        let headers = self.request_headers()?;
        let response = self
            .client
            .post(&self.url)
            .headers(headers)
            .timeout(timeout)
            .body(body)
            .send()
            .map_err(|error| transport_error(&error))?;
        if let Some(session_id) = response
            .headers()
            .get(SESSION_HEADER)
            .and_then(|value| value.to_str().ok())
        {
            if !session_id.is_empty() {
                self.session_id = session_id.to_string();
            }
        }
        let status = response.status();
        if status.as_u16() >= 400 {
            let text = response.text().unwrap_or_default();
            let short = text
                .trim()
                .chars()
                .take(ERROR_BODY_CHARS)
                .collect::<String>();
            return Err(McpError::session(format!(
                "The MCP server answered HTTP {}: {short}",
                status.as_u16()
            )));
        }
        let content_type = response
            .headers()
            .get("Content-Type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_lowercase();
        let is_event_stream =
            content_type.split(';').next().unwrap_or_default().trim() == "text/event-stream";
        let Some(request_id) = request_id else {
            if !is_event_stream {
                let text = response.text().map_err(|error| transport_error(&error))?;
                let _ = decode_messages(&text)?;
            }
            return Ok(Value::Object(Map::new()));
        };
        if is_event_stream {
            return read_stream_answer(response, request_id);
        }
        let text = response.text().map_err(|error| transport_error(&error))?;
        for message in decode_messages(&text)? {
            if message.get("id").and_then(Value::as_u64) == Some(request_id) {
                return streamable_result_of(&message);
            }
        }
        Err(McpError::protocol(format!(
            "The MCP server answered without a message for request {request_id}."
        )))
    }
}

fn read_stream_answer(response: Response, request_id: u64) -> Result<Value, McpError> {
    let mut reader = BufReader::new(response);
    let mut parser = SseParser::default();
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buffer);
        if let Some(event) = parser.feed_line(&line) {
            for message in decode_messages(&event.data)? {
                if message.get("id").and_then(Value::as_u64) == Some(request_id) {
                    return streamable_result_of(&message);
                }
            }
        }
    }
    if let Some(event) = parser.finish() {
        for message in decode_messages(&event.data)? {
            if message.get("id").and_then(Value::as_u64) == Some(request_id) {
                return streamable_result_of(&message);
            }
        }
    }
    Err(McpError::session(
        "The MCP server closed the event stream without answering.",
    ))
}

impl McpSession for StreamableHttpSession {
    fn start(&mut self) -> Result<(), McpError> {
        Ok(())
    }

    fn request(
        &mut self,
        method: &str,
        params: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, McpError> {
        self.next_id += 1;
        let request_id = self.next_id;
        let payload = request_message(request_id, method, params);
        self.post(&payload, timeout, Some(request_id))
    }

    fn notify(&mut self, method: &str, params: Option<Value>) -> Result<(), McpError> {
        let payload = notification_message(method, params);
        self.post(&payload, NOTIFY_TIMEOUT, None).map(|_| ())
    }

    fn close(&mut self) {}
}

/// Two endpoints: a GET stream for answers, an announced endpoint for messages.
pub struct SseSession {
    url: String,
    preset_headers: Vec<(String, String)>,
    client: Client,
    inbox_tx: Sender<Option<Value>>,
    inbox: Receiver<Option<Value>>,
    endpoint: Arc<(Mutex<Option<String>>, Condvar)>,
    started: bool,
    next_id: u64,
}

impl SseSession {
    pub fn new(url: String, preset_headers: Vec<(String, String)>) -> Result<Self, McpError> {
        let (inbox_tx, inbox) = mpsc::channel();
        Ok(Self {
            url,
            preset_headers,
            client: client()?,
            inbox_tx,
            inbox,
            endpoint: Arc::new((Mutex::new(None), Condvar::new())),
            started: false,
            next_id: 0,
        })
    }

    fn wait_endpoint(&self, timeout: Duration) -> Result<String, McpError> {
        let deadline = Instant::now() + timeout;
        let (lock, ready) = &*self.endpoint;
        let mut guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            if let Some(url) = guard.as_ref() {
                return Ok(url.clone());
            }
            let remaining = crate::remaining(deadline);
            if remaining.is_zero() {
                return Err(McpError::session(
                    "The MCP server did not announce a message endpoint; check that this \
                     is an SSE endpoint and not a Streamable HTTP one.",
                ));
            }
            let (next, result) = ready
                .wait_timeout(guard, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard = next;
            if result.timed_out() && guard.is_none() {
                return Err(McpError::session(
                    "The MCP server did not announce a message endpoint; check that this \
                     is an SSE endpoint and not a Streamable HTTP one.",
                ));
            }
        }
    }
}

impl McpSession for SseSession {
    fn start(&mut self) -> Result<(), McpError> {
        if self.started {
            return Ok(());
        }
        let mut headers = header_map(&self.preset_headers)?;
        insert(&mut headers, "Accept", "text/event-stream");
        insert(&mut headers, "Cache-Control", "no-store");
        let response = self
            .client
            .get(&self.url)
            .headers(headers)
            .send()
            .map_err(|error| transport_error(&error))?;
        let status = response.status();
        if status.as_u16() >= 400 {
            let text = response.text().unwrap_or_default();
            let short = text
                .trim()
                .chars()
                .take(ERROR_BODY_CHARS)
                .collect::<String>();
            return Err(McpError::session(format!(
                "The MCP server answered HTTP {}: {short}",
                status.as_u16()
            )));
        }
        self.started = true;
        let sender = self.inbox_tx.clone();
        let endpoint = Arc::clone(&self.endpoint);
        let base_url = self.url.clone();
        thread::spawn(move || read_sse_stream(response, sender, endpoint, base_url));
        Ok(())
    }

    fn request(
        &mut self,
        method: &str,
        params: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, McpError> {
        polling::request(self, method, params, timeout)
    }

    fn notify(&mut self, method: &str, params: Option<Value>) -> Result<(), McpError> {
        polling::notify(self, method, params)
    }

    fn close(&mut self) {
        let _ = self.inbox_tx.send(None);
    }
}

impl PollingTransport for SseSession {
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn deliver(&mut self, message: &Value, timeout: Option<Duration>) -> Result<(), McpError> {
        let wait = timeout.unwrap_or(NOTIFY_TIMEOUT);
        let url = self.wait_endpoint(wait)?;
        let mut headers = header_map(&self.preset_headers)?;
        insert(&mut headers, "Content-Type", "application/json");
        let response = self
            .client
            .post(&url)
            .headers(headers)
            .timeout(timeout.unwrap_or(NOTIFY_TIMEOUT))
            .body(encode_message(message))
            .send()
            .map_err(|error| transport_error(&error))?;
        let status = response.status();
        if status.as_u16() >= 400 {
            let text = response.text().unwrap_or_default();
            let short = text
                .trim()
                .chars()
                .take(ERROR_BODY_CHARS)
                .collect::<String>();
            return Err(McpError::session(format!(
                "The MCP server answered HTTP {}: {short}",
                status.as_u16()
            )));
        }
        Ok(())
    }

    fn next_message(&mut self, deadline: Instant, method: &str) -> Result<Value, McpError> {
        let remaining = crate::remaining(deadline);
        if remaining.is_zero() {
            return Err(McpError::session(format!(
                "The MCP server did not answer '{method}' in time."
            )));
        }
        match self.inbox.recv_timeout(remaining) {
            Ok(Some(message)) => Ok(message),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => Err(McpError::session(format!(
                "The MCP server closed the event stream before answering '{method}'."
            ))),
            Err(RecvTimeoutError::Timeout) => Err(McpError::session(format!(
                "The MCP server did not answer '{method}' in time."
            ))),
        }
    }
}

fn read_sse_stream(
    response: Response,
    sender: Sender<Option<Value>>,
    endpoint: Arc<(Mutex<Option<String>>, Condvar)>,
    base_url: String,
) {
    let mut reader = BufReader::new(response);
    let mut parser = SseParser::default();
    let mut buffer = Vec::new();
    let mut keep_going = true;
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buffer);
        if let Some(event) = parser.feed_line(&line) {
            keep_going = handle_sse_event(&event.event, &event.data, &sender, &endpoint, &base_url);
            if !keep_going {
                break;
            }
        }
    }
    if keep_going {
        if let Some(event) = parser.finish() {
            let _ = handle_sse_event(&event.event, &event.data, &sender, &endpoint, &base_url);
        }
    }
    let _ = sender.send(None);
}

fn handle_sse_event(
    event: &str,
    data: &str,
    sender: &Sender<Option<Value>>,
    endpoint: &Arc<(Mutex<Option<String>>, Condvar)>,
    base_url: &str,
) -> bool {
    if event == "endpoint" {
        let resolved = gpui_pre_reqwest::Url::parse(base_url)
            .ok()
            .and_then(|base| base.join(data.trim()).ok())
            .map(|url| url.to_string())
            .unwrap_or_else(|| data.trim().to_string());
        let (lock, ready) = &**endpoint;
        let mut guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(resolved);
        ready.notify_all();
        return true;
    }
    let Ok(messages) = decode_messages(data) else {
        return false;
    };
    for message in messages {
        if sender.send(Some(message)).is_err() {
            return false;
        }
    }
    true
}
