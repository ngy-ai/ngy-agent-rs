//! The two URL transports: Streamable HTTP (`http`) and the older HTTP+SSE
//! (`sse`). Ports the halves of `agent/mcp/http_transport.py` the probe needs.
//!
//! Streamable HTTP is one URL for everything: each POST carries the JSON-RPC
//! message, the answer comes back in the same response — either as JSON or as an
//! SSE stream, which servers pick with the `Content-Type` they answer with. A
//! `mcp-session-id` header on the first answer has to ride along on every later
//! request.
//!
//! HTTP+SSE is the split transport the 2024-11-05 spec deprecated but servers
//! still serve: GET opens the event stream, the server announces the POST
//! endpoint with an `endpoint` event, and **all replies travel on the GET
//! stream** — the POSTs only send. That inversion is why this side needs a
//! reader thread feeding a channel while the posts go out on their own.

use crate::{
    McpProbeTool, ServerInfo,
    jsonrpc_notification, jsonrpc_request, initialize_params, remaining, rpc_result, server_info,
    tools_from,
};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::thread;
use std::time::{Duration, Instant};

use gpui_pre_reqwest::blocking::{Client, RequestBuilder, Response};

/// One client for the whole probe. Timeouts are set per request against the
/// shared deadline, so the budget is per call, not per probe — the source's rule.
fn client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| format!("Cannot build an HTTP client: {error}"))
}

fn http_error(stage: &str, error: impl std::fmt::Display) -> String {
    format!("Cannot {stage}: {error}")
}

/// Status >= 400 reads as a failure, with the body quoted: a proxy's HTML error
/// page is the whole answer to "why does this URL not work". The quote is short.
/// The response comes back on success — `text()` and `json()` both consume it.
fn check_status(response: Response) -> Result<Response, String> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response
        .text()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(200)
        .collect::<String>();
    Err(format!("The MCP server answered HTTP {status}: {body}"))
}

fn session_header(response: &Response) -> Option<String> {
    response
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

fn content_type(response: &Response) -> String {
    response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_lowercase()
}

fn json_body(response: Response) -> Result<Value, String> {
    response
        .json()
        .map_err(|error| format!("The MCP server sent a body that is not JSON: {error}"))
}

fn with_session(request: RequestBuilder, session: &Option<String>) -> RequestBuilder {
    match session {
        Some(id) => request.header("mcp-session-id", id),
        None => request,
    }
}

/// Streamable HTTP: initialize on the URL, then ask for the tools on it too.
pub(crate) fn probe_http(
    target: &str,
    timeout: Duration,
) -> Result<(ServerInfo, Vec<McpProbeTool>), String> {
    let client = client()?;
    let deadline = Instant::now() + timeout;

    let reply = client
        .post(target)
        .header("Accept", "application/json, text/event-stream")
        .timeout(remaining(deadline))
        .json(&jsonrpc_request(1, "initialize", Some(initialize_params())))
        .send()
        .map_err(|error| http_error("reach the MCP server", error))?;
    let session = session_header(&reply);
    let reply = check_status(reply)?;
    let result = if content_type(&reply).contains("text/event-stream") {
        let body = reply.text().map_err(|error| http_error("read the reply", error))?;
        sse_frames(&body)
            .into_iter()
            .find(|message| message.get("id").and_then(Value::as_u64) == Some(1))
            .ok_or_else(|| {
                "The MCP server answered the handshake on an event stream without a reply.".to_string()
            })?
    } else {
        json_body(reply)?
    };
    let server = server_info(&rpc_result(&result, 1)?)?;

    // The session only speaks fully after the initialized notification. Nothing
    // replies, so the status is the whole answer; a refusal is not fatal for the
    // probe but is reported rather than swallowed.
    let notification = client
        .post(target)
        .timeout(remaining(deadline))
        .json(&jsonrpc_notification("notifications/initialized", None));
    let reply = with_session(notification, &session)
        .send()
        .map_err(|error| http_error("report the handshake complete", error))?;
    check_status(reply)?;

    let request = client
        .post(target)
        .header("Accept", "application/json, text/event-stream")
        .timeout(remaining(deadline))
        .json(&jsonrpc_request(2, "tools/list", Some(serde_json::json!({}))));
    let reply = with_session(request, &session)
        .send()
        .map_err(|error| http_error("ask for the tools", error))?;
    let reply = check_status(reply)?;
    let result = if content_type(&reply).contains("text/event-stream") {
        let body = reply.text().map_err(|error| http_error("read the reply", error))?;
        sse_frames(&body)
            .into_iter()
            .find(|message| message.get("id").and_then(Value::as_u64) == Some(2))
            .ok_or_else(|| "The MCP server answered the tools request without a reply.".to_string())?
    } else {
        json_body(reply)?
    };
    Ok((server, tools_from(&rpc_result(&result, 2)?)))
}

/// What the GET stream hands over: where to POST, or one JSON-RPC message.
enum Message {
    Endpoint(String),
    Reply(Value),
}

/// HTTP+SSE: open the stream, wait for the endpoint event, then POST the three
/// messages and read every reply off the stream.
pub(crate) fn probe_sse(
    target: &str,
    timeout: Duration,
) -> Result<(ServerInfo, Vec<McpProbeTool>), String> {
    let client = client()?;
    let deadline = Instant::now() + timeout;

    let response = client
        .get(target)
        .header("Accept", "text/event-stream")
        .header("Cache-Control", "no-store")
        .timeout(remaining(deadline))
        .send()
        .map_err(|error| http_error("open the event stream", error))?;
    let response = check_status(response)?;

    // The reader owns the response body; the channel hands over what it finds.
    let (sender, inbox) = std::sync::mpsc::channel::<Message>();
    thread::spawn(move || read_events(response, sender));

    let endpoint = inbox
        .recv_timeout(remaining(deadline))
        .map_err(|_| {
            "The MCP server did not announce a message endpoint; check that this is an \
             SSE endpoint and not a Streamable HTTP one."
                .to_string()
        })?;
    let Message::Endpoint(endpoint) = endpoint else {
        return Err("The MCP server sent a message before announcing the endpoint.".to_string());
    };
    let message_url = resolve_endpoint(target, &endpoint)?;

    // Old-spec POSTs answer 202 with an empty body; the reply itself arrives on
    // the stream. A body that *is* the JSON-RPC reply (a server bending either
    // way of the transport) is accepted instead of reading the stream for it.
    let post = |message: &Value, timeout_for_this: Duration| -> Result<Option<Value>, String> {
        let reply = client
            .post(&message_url)
            .header("Content-Type", "application/json")
            .timeout(timeout_for_this)
            .json(message)
            .send()
            .map_err(|error| http_error("deliver a message", error))?;
        let reply = check_status(reply)?;
        let body = reply.text().unwrap_or_default();
        match serde_json::from_str::<Value>(&body) {
            Ok(value) if value.get("id").is_some() => Ok(Some(value)),
            _ => Ok(None),
        }
    };

    let reply = post(&jsonrpc_request(1, "initialize", Some(initialize_params())), remaining(deadline))?
        .map(Ok)
        .unwrap_or_else(|| await_reply(&inbox, 1, deadline))?;
    let server = server_info(&rpc_result(&reply, 1)?)?;

    post(&jsonrpc_notification("notifications/initialized", None), remaining(deadline))?;

    let reply = post(&jsonrpc_request(2, "tools/list", Some(serde_json::json!({}))), remaining(deadline))?
        .map(Ok)
        .unwrap_or_else(|| await_reply(&inbox, 2, deadline))?;
    Ok((server, tools_from(&rpc_result(&reply, 2)?)))
}

/// Wait for the JSON-RPC reply with this id on the GET stream. Other messages
/// (requests from the server, notifications) are skipped; the budget cuts the
/// wait short.
fn await_reply(
    inbox: &std::sync::mpsc::Receiver<Message>,
    id: u64,
    deadline: Instant,
) -> Result<Value, String> {
    loop {
        let wait = remaining(deadline);
        if wait.is_zero() {
            return Err(format!(
                "The MCP server did not answer request {id} within the budget."
            ));
        }
        let message = inbox
            .recv_timeout(wait)
            .map_err(|_| format!("The MCP server did not answer request {id} within the budget."))?;
        match message {
            Message::Reply(value) if value.get("id").and_then(Value::as_u64) == Some(id) => {
                return Ok(value);
            }
            _ => continue,
        }
    }
}

/// The endpoint event can be absolute or relative to the SSE URL; `Url::join`
/// does the RFC 3986 arithmetic either way.
fn resolve_endpoint(target: &str, endpoint: &str) -> Result<String, String> {
    let base = gpui_pre_reqwest::Url::parse(target)
        .map_err(|error| format!("The MCP target is not a URL: {error}"))?;
    base.join(endpoint.trim())
        .map(|url| url.to_string())
        .map_err(|error| format!("The endpoint event is not a URL: {error}"))
}

/// Consume one event stream, forwarding endpoint announcements and JSON-RPC
/// messages. The thread dies with the response when the probe gives up.
fn read_events(response: Response, sender: std::sync::mpsc::Sender<Message>) {
    let reader = BufReader::new(response);
    let mut event: Option<String> = None;
    let mut data = String::new();
    for line in reader.lines().map_while(Result::ok) {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            flush_event(&mut event, &mut data, &sender);
            continue;
        }
        if let Some(name) = line.strip_prefix("event:") {
            event = Some(name.trim().to_string());
        } else if let Some(chunk) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(chunk.trim_start());
        }
    }
    flush_event(&mut event, &mut data, &sender);
}

fn flush_event(
    event: &mut Option<String>,
    data: &mut String,
    sender: &std::sync::mpsc::Sender<Message>,
) {
    if !data.is_empty() {
        match event.as_deref() {
            Some("endpoint") => {
                let _ = sender.send(Message::Endpoint(data.trim().to_string()));
            }
            _ => {
                if let Ok(value) = serde_json::from_str::<Value>(data) {
                    let _ = sender.send(Message::Reply(value));
                }
            }
        }
    }
    event.take();
    data.clear();
}

/// Every JSON-RPC message in one SSE text body, in order. A reply wrapped in
/// `data:` lines comes out whole; frames that are not JSON are skipped — this
/// parser only feeds the find-an-id lookups of the Streamable HTTP path, and
/// the endpoint event is not a message there.
pub(crate) fn sse_frames(body: &str) -> Vec<Value> {
    let mut frames = Vec::new();
    let mut data = String::new();
    for line in body.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            push_frame(&data, &mut frames);
            data.clear();
            continue;
        }
        if let Some(chunk) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(chunk.trim_start());
        }
    }
    push_frame(&data, &mut frames);
    frames
}

fn push_frame(data: &str, frames: &mut Vec<Value>) {
    if !data.is_empty()
        && let Ok(value) = serde_json::from_str::<Value>(data)
    {
        frames.push(value);
    }
}

#[cfg(test)]
mod remote_tests {
    use super::*;

    #[test]
    fn sse_frames_extract_json_messages_in_order() {
        let body = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n\n\
                    data: not json\n\ndata: {\"jsonrpc\":\"2.0\",\"id\":2}\n\n";
        let frames = sse_frames(body);
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0]["id"], 1);
        assert_eq!(frames[1]["id"], 2);
    }

    #[test]
    fn multi_line_data_rejoins_into_one_message() {
        let body = "data: {\"jsonrpc\":\"2.0\",\ndata: \"id\":3}\n\n";
        let frames = sse_frames(body);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0]["id"], 3);
    }

    #[test]
    fn endpoint_event_resolves_relative_urls() {
        let url = resolve_endpoint("https://mcp.example.com/sse", "/message?session=abc").unwrap();
        assert_eq!(url, "https://mcp.example.com/message?session=abc");
    }

    #[test]
    fn endpoint_event_accepts_absolute_urls() {
        let url = resolve_endpoint("https://mcp.example.com/sse", "https://other.example.com/m").unwrap();
        assert_eq!(url, "https://other.example.com/m");
    }
}
