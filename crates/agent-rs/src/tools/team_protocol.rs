//! The rules of a team: names, message types, how a roster reads, from
//! `agent/tools/team_protocol.py`.
//!
//! Pure by design: no threads, no storage and no provider. The runtime that
//! owns the threads and mailboxes lives in `crate::team`; both sides agree on
//! the vocabulary defined here.

use serde_json::{Map, Value, json};

use crate::jsonutil::truthy;
use crate::tools::{ToolError, ToolOutcome};

/// The coordinator's mailbox. Reserved so no teammate can shadow it.
pub const LEAD: &str = "lead";
pub const RESERVED_NAMES: [&str; 4] = [LEAD, "user", "system", "agent"];

pub const STATUS_WORKING: &str = "working";
pub const STATUS_IDLE: &str = "idle";
pub const STATUS_STOPPED: &str = "stopped";
pub const STATUSES: [&str; 3] = [STATUS_WORKING, STATUS_IDLE, STATUS_STOPPED];

pub const TYPE_MESSAGE: &str = "message";
pub const TYPE_RESULT: &str = "result";
pub const TYPE_IDLE: &str = "idle_notification";
pub const TYPE_ERROR: &str = "error";
pub const TYPE_SHUTDOWN_REQUEST: &str = "shutdown_request";
pub const TYPE_SHUTDOWN_RESPONSE: &str = "shutdown_response";

pub const MAX_ROLE_CHARS: usize = 200;
pub const MAX_PROMPT_CHARS: usize = 8000;
pub const MAX_MESSAGE_CHARS: usize = 4000;
pub const MAX_ROSTER_ITEMS: usize = 32;
pub const MAX_WAIT_SECONDS: f64 = 300.0;

pub const TEAM_TOOL_NAMES: [&str; 4] = ["team_spawn", "team_send", "team_status", "team_shutdown"];

/// CPython's unexpected-keyword refusal for one tool closure.
pub fn check_keywords(
    arguments: &Map<String, Value>,
    allowed: &[&str],
    qualname: &str,
) -> Result<(), ToolError> {
    for key in arguments.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(ToolError::new(format!(
                "{qualname} got an unexpected keyword argument {}",
                pycompat::string_repr(key)
            )));
        }
    }
    Ok(())
}

/// A team action that must be refused; the message is the whole answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamError {
    pub message: String,
    pub reason: String,
}

impl TeamError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: "invalid_argument".to_string(),
        }
    }

    pub fn with_reason(message: impl Into<String>, reason: &str) -> Self {
        Self {
            message: message.into(),
            reason: reason.to_string(),
        }
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => pycompat::str_of(other),
    }
}

/// `str(value or "").strip()`.
pub fn argument_text(value: Option<&Value>) -> String {
    match value {
        Some(item) if truthy(item) => text_of(item).trim().to_string(),
        _ => String::new(),
    }
}

fn is_valid_name(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    if text.chars().count() > 64 {
        return false;
    }
    chars.all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

pub fn validate_name(value: Option<&Value>) -> Result<String, TeamError> {
    let text = argument_text(value);
    if text.is_empty() {
        return Err(TeamError::new("a teammate needs a non-empty 'name'"));
    }
    if RESERVED_NAMES.contains(&text.to_lowercase().as_str()) {
        return Err(TeamError::new(format!(
            "'{text}' is reserved by the runtime; pick another name"
        )));
    }
    if !is_valid_name(&text) {
        return Err(TeamError::new(
            "a teammate name is 1-64 letters, digits, underscores or dashes, and \
             starts with a letter or digit",
        ));
    }
    Ok(text)
}

pub fn validate_role(value: Option<&Value>) -> Result<String, TeamError> {
    let text = argument_text(value);
    if text.is_empty() {
        return Err(TeamError::new(
            "a teammate needs a short 'role' (for example 'test writer')",
        ));
    }
    let length = text.chars().count();
    if length > MAX_ROLE_CHARS {
        return Err(TeamError::new(format!(
            "role is {length} characters; keep it under {MAX_ROLE_CHARS}"
        )));
    }
    Ok(text)
}

pub fn validate_prompt(value: Option<&Value>) -> Result<String, TeamError> {
    let text = argument_text(value);
    if text.is_empty() {
        return Err(TeamError::new(
            "a teammate needs a 'prompt': the brief is its whole starting context",
        ));
    }
    let length = text.chars().count();
    if length > MAX_PROMPT_CHARS {
        return Err(TeamError::new(format!(
            "prompt is {length} characters; point the teammate at a file instead of \
             pasting more than {MAX_PROMPT_CHARS}"
        )));
    }
    Ok(text)
}

pub fn validate_content(value: Option<&Value>) -> Result<String, TeamError> {
    let text = argument_text(value);
    if text.is_empty() {
        return Err(TeamError::new("a message needs non-empty 'content'"));
    }
    let length = text.chars().count();
    if length > MAX_MESSAGE_CHARS {
        return Err(TeamError::new(format!(
            "content is {length} characters; write the detail to a file and send the \
             path instead (limit {MAX_MESSAGE_CHARS})"
        )));
    }
    Ok(text)
}

fn parse_float(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<f64>().ok()
}

/// Clamp the wait into a range a request can actually block for.
pub fn validate_wait_seconds(value: Option<&Value>) -> Result<f64, TeamError> {
    let Some(value) = value else {
        return Ok(0.0);
    };
    if !truthy(value) {
        return Ok(0.0);
    }
    let seconds = match value {
        Value::Bool(true) => 1.0,
        Value::Bool(false) => 0.0,
        Value::Number(number) => number
            .as_f64()
            .ok_or_else(|| TeamError::new("wait_seconds must be a number"))?,
        Value::String(text) => {
            parse_float(text).ok_or_else(|| TeamError::new("wait_seconds must be a number"))?
        }
        _ => return Err(TeamError::new("wait_seconds must be a number")),
    };
    if seconds <= 0.0 {
        return Ok(0.0);
    }
    if seconds.is_nan() {
        return Ok(seconds);
    }
    Ok(seconds.min(MAX_WAIT_SECONDS))
}

/// The record a mailbox stores; `metadata` carries protocol ids.
pub fn make_message(
    sender: &str,
    to: &str,
    content: &str,
    msg_type: &str,
    metadata: Map<String, Value>,
) -> Value {
    let clipped: String = content.chars().take(MAX_MESSAGE_CHARS).collect();
    let mut message = Map::new();
    message.insert("from".to_string(), json!(sender));
    message.insert("to".to_string(), json!(to));
    message.insert(
        "type".to_string(),
        json!(if msg_type.is_empty() {
            TYPE_MESSAGE
        } else {
            msg_type
        }),
    );
    message.insert("content".to_string(), json!(clipped));
    message.insert("metadata".to_string(), Value::Object(metadata));
    Value::Object(message)
}

fn message_field(message: &Value, key: &str, default: &str) -> String {
    match message.get(key) {
        Some(value) => text_of(value),
        None => default.to_string(),
    }
}

/// One block for the receiving model, typed per line.
pub fn format_events(messages: &[Value]) -> String {
    if messages.is_empty() {
        return "No team events.".to_string();
    }
    let mut lines = vec!["[Team events]".to_string()];
    for message in messages {
        let request_id = message
            .get("metadata")
            .and_then(Value::as_object)
            .and_then(|metadata| metadata.get("request_id"))
            .filter(|value| truthy(value));
        let suffix = match request_id {
            Some(value) if truthy(value) => format!(" request_id={}", text_of(value)),
            _ => String::new(),
        };
        let msg_type = message_field(message, "type", TYPE_MESSAGE);
        let sender = message_field(message, "from", "?");
        let content = message_field(message, "content", "");
        lines.push(format!("[{msg_type}{suffix}] {sender}: {content}"));
    }
    lines.join("\n")
}

fn trimmed_field(item: &Value, key: &str) -> String {
    match item.get(key) {
        Some(value) if truthy(value) => text_of(value).trim().to_string(),
        _ => String::new(),
    }
}

/// The team as one tool result: who is on it, and what each is doing.
pub fn render_roster(roster: &[Value]) -> String {
    if roster.is_empty() {
        return "No active teammates.".to_string();
    }
    let mut lines = vec![format!("Team: {} active teammate(s)", roster.len())];
    for item in roster.iter().take(MAX_ROSTER_ITEMS) {
        let name = message_field(item, "name", "?");
        let status = message_field(item, "status", "?");
        let mut line = format!("- {name}: {status}");
        let role = trimmed_field(item, "role");
        if !role.is_empty() {
            line.push_str(&format!(" | role: {role}"));
        }
        let task_id = trimmed_field(item, "task_id");
        if !task_id.is_empty() {
            line.push_str(&format!(" | task: {task_id}"));
        }
        let request_id = trimmed_field(item, "shutdown_request");
        if !request_id.is_empty() {
            line.push_str(&format!(" | shutdown pending ({request_id})"));
        }
        lines.push(line);
    }
    if roster.len() > MAX_ROSTER_ITEMS {
        lines.push(format!(
            "... ({} more not shown)",
            roster.len() - MAX_ROSTER_ITEMS
        ));
    }
    lines.join("\n")
}

/// Run one action, turning a refusal into an answer the model can act on.
pub fn run_team_action(action: impl FnOnce() -> Result<ToolOutcome, TeamError>) -> ToolOutcome {
    match action() {
        Ok(outcome) => outcome,
        Err(error) => error_outcome(&error),
    }
}

pub fn error_outcome(error: &TeamError) -> ToolOutcome {
    ToolOutcome {
        model_text: format!("Error: {}", error.message),
        event_category: None,
        event_title: String::new(),
        details: json!({
            "success": false,
            "reason": error.reason,
            "error": error.message,
        }),
        images: Vec::new(),
    }
}

pub fn success_outcome(model_text: String, details: Map<String, Value>) -> ToolOutcome {
    let mut ordered = Map::new();
    ordered.insert("success".to_string(), json!(true));
    for (key, value) in details {
        ordered.insert(key, value);
    }
    ToolOutcome {
        model_text,
        event_category: None,
        event_title: String::new(),
        details: Value::Object(ordered),
        images: Vec::new(),
    }
}
