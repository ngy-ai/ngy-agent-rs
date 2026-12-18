//! What the store reports back and how git's own output becomes that, from
//! `agent/checkpoints/records.py`.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::{Map, Value, json};

pub const STATUS_ADDED: &str = "added";
pub const STATUS_MODIFIED: &str = "modified";
pub const STATUS_DELETED: &str = "deleted";

/// One file this task changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub path: String,
    pub status: String,
    pub additions: i64,
    pub deletions: i64,
    /// The disk no longer holds what the task left behind, so undoing this file
    /// would overwrite somebody else's edit.
    pub conflict: bool,
}

impl Change {
    pub fn to_value(&self) -> Value {
        json!({
            "path": self.path,
            "status": self.status,
            "additions": self.additions,
            "deletions": self.deletions,
            "conflict": self.conflict,
        })
    }
}

/// What a revert actually did, per file. A conflict on one file must not refuse
/// the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevertResult {
    pub restored: Vec<String>,
    pub conflicts: Vec<String>,
    pub skipped: Vec<String>,
}

impl RevertResult {
    pub fn clean(&self) -> bool {
        self.conflicts.is_empty() && self.skipped.is_empty()
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "restored".to_string(),
            Value::Array(self.restored.iter().cloned().map(Value::String).collect()),
        );
        map.insert(
            "conflicts".to_string(),
            Value::Array(self.conflicts.iter().cloned().map(Value::String).collect()),
        );
        map.insert(
            "skipped".to_string(),
            Value::Array(self.skipped.iter().cloned().map(Value::String).collect()),
        );
        map.insert("clean".to_string(), Value::Bool(self.clean()));
        Value::Object(map)
    }
}

pub fn status_of(code: &str) -> &'static str {
    match code {
        "A" => STATUS_ADDED,
        "D" => STATUS_DELETED,
        _ => STATUS_MODIFIED,
    }
}

/// Parse `git diff --name-status -z` into `(status, path)` pairs.
pub fn parse_name_status(raw: &[u8]) -> Vec<(String, String)> {
    let fields: Vec<&[u8]> = raw
        .split(|byte| *byte == 0)
        .filter(|f| !f.is_empty())
        .collect();
    let mut pairs = Vec::new();
    let mut index = 0;
    while index + 1 < fields.len() {
        let status = String::from_utf8_lossy(fields[index])
            .chars()
            .next()
            .unwrap_or('M')
            .to_string();
        let path = String::from_utf8_lossy(fields[index + 1]).into_owned();
        pairs.push((status, path));
        index += 2;
    }
    pairs
}

/// Parse `git diff --numstat -z` into `path -> (additions, deletions)`.
pub fn parse_numstat(raw: &[u8]) -> HashMap<String, (i64, i64)> {
    let mut counts = HashMap::new();
    for record in raw.split(|byte| *byte == 0) {
        if record.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(record);
        let parts: Vec<&str> = text.split('\t').collect();
        if parts.len() < 3 {
            continue;
        }
        let added = if parts[0] == "-" {
            0
        } else {
            parts[0].parse::<i64>().unwrap_or(0)
        };
        let removed = if parts[1] == "-" {
            0
        } else {
            parts[1].parse::<i64>().unwrap_or(0)
        };
        let path = parts[2..].join("\t");
        counts.insert(path, (added, removed));
    }
    counts
}
