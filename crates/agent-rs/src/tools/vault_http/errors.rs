//! The one error type `vault_http` returns to the model, from
//! `agent/tools/vault_http/errors.py`.

use serde_json::{Map, Value, json};

use crate::vault_store::VaultStoreError;

/// A refused or failed call, with a reason the model can act on.
#[derive(Debug, Clone, PartialEq)]
pub struct VaultHttpError {
    pub message: String,
    pub reason: String,
    pub details: Map<String, Value>,
}

impl VaultHttpError {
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
        let mut out = Map::new();
        out.insert("error".to_string(), json!(self.message));
        out.insert("reason".to_string(), json!(self.reason));
        for (key, value) in &self.details {
            out.insert(key.clone(), value.clone());
        }
        Value::Object(out)
    }

    /// A copy with `scrub` applied to the message and every string detail.
    pub fn scrubbed(&self, scrub: &dyn Fn(&str) -> String) -> Self {
        let details = self
            .details
            .iter()
            .map(|(key, value)| {
                let value = match value {
                    Value::String(text) => Value::String(scrub(text)),
                    other => other.clone(),
                };
                (key.clone(), value)
            })
            .collect();
        Self {
            message: scrub(&self.message),
            reason: self.reason.clone(),
            details,
        }
    }
}

impl std::fmt::Display for VaultHttpError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for VaultHttpError {}

impl From<VaultStoreError> for VaultHttpError {
    fn from(error: VaultStoreError) -> Self {
        Self {
            message: error.message,
            reason: error.reason,
            details: error.details,
        }
    }
}
