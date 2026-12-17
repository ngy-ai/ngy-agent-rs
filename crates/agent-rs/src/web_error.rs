//! The shared `{"error", "reason", ...}` failure shape of the two web tools.
//!
//! `web_search` and `web_fetch` return failures as ordinary tool results, not as
//! exceptions: the model reads the same `reason` field whether a URL was invalid
//! before any request or a provider answered 429. Both source classes build the
//! dictionary with `error`, `reason` and their extra fields in call order, so the
//! order is kept here: JSON key order is visible in the transcript.

use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq)]
pub struct WebError {
    pub message: String,
    pub reason: String,
    pub details: Map<String, Value>,
}

impl WebError {
    pub fn new(message: impl Into<String>, reason: &str) -> Self {
        Self {
            message: message.into(),
            reason: reason.to_string(),
            details: Map::new(),
        }
    }

    pub fn with(mut self, key: &str, value: Value) -> Self {
        self.details.insert(key.to_string(), value);
        self
    }

    pub fn to_dict(&self) -> Value {
        let mut map = Map::new();
        map.insert("error".to_string(), json!(self.message));
        map.insert("reason".to_string(), json!(self.reason));
        for (key, value) in &self.details {
            map.insert(key.clone(), value.clone());
        }
        Value::Object(map)
    }
}
