//! Hub state and pure helpers, split out of `hub.rs` to keep each module
//! below the source-file size limit.

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use uuid::Uuid;

use crate::jsonutil::truthy;

#[derive(Debug, Clone)]
pub(crate) struct PendingRequest {
    pub(crate) request_id: String,
    pub(crate) request_type: String,
    pub(crate) sender: String,
    pub(crate) target: String,
    pub(crate) status: String,
}

pub(crate) struct HubState {
    pub(crate) teammates: HashSet<String>,
    pub(crate) roles: HashMap<String, String>,
    pub(crate) states: HashMap<String, String>,
    pub(crate) tasks: HashMap<String, String>,
    pub(crate) requests: Vec<PendingRequest>,
    pub(crate) closing: bool,
}

impl HubState {
    pub(crate) fn new() -> Self {
        Self {
            teammates: HashSet::new(),
            roles: HashMap::new(),
            states: HashMap::new(),
            tasks: HashMap::new(),
            requests: Vec::new(),
            closing: false,
        }
    }

    pub(crate) fn pending_shutdown(&self, name: &str) -> String {
        self.requests
            .iter()
            .find(|request| {
                request.request_type == "shutdown"
                    && request.target == name
                    && request.status == "pending"
            })
            .map(|request| request.request_id.clone())
            .unwrap_or_default()
    }
}

pub(crate) fn message_string(message: &Value, key: &str, default: &str) -> String {
    match message.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(value) if truthy(value) => pycompat::str_of(value),
        Some(_) => String::new(),
        None => default.to_string(),
    }
}

pub(crate) fn request_id_of(message: &Value) -> String {
    match message
        .get("metadata")
        .and_then(Value::as_object)
        .and_then(|metadata| metadata.get("request_id"))
    {
        Some(value) if truthy(value) => match value {
            Value::String(text) => text.clone(),
            other => pycompat::str_of(other),
        },
        _ => String::new(),
    }
}

pub(crate) fn brief_for(prompt: &str, task: Option<&dao_rs::BoardTask>) -> String {
    let mut text = prompt.to_string();
    if let Some(task) = task {
        let description = task.description.trim();
        text.push_str(&format!(
            "\n\n[Assigned task {}] {}",
            task.task_id, task.subject
        ));
        if !description.is_empty() {
            text.push('\n');
            text.push_str(description);
        }
        text.push_str("\nThis task is already claimed in your name: finish it with task_complete.");
    }
    text
}

pub(crate) fn allocate_request_id(state: &HubState) -> Option<String> {
    for _ in 0..100 {
        let number = (Uuid::new_v4().as_u128() % 1_000_000) as u32;
        let request_id = format!("req_{number:06}");
        if !state
            .requests
            .iter()
            .any(|request| request.request_id == request_id)
        {
            return Some(request_id);
        }
    }
    None
}
