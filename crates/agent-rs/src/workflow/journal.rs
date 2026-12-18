//! The append-only record that makes a run resumable, from
//! `agent/workflows/journal.py`.
//!
//! One line per completed `agent()` call:
//!
//! ```text
//! {"key": "agent-0123456789", "value": <the validated result>}
//! ```
//!
//! On resume the script runs again from the top, but every `agent()` whose
//! **semantic key** is already in the journal returns the recorded value instead
//! of calling the model. The key is a stable hash of `kind|label|prompt|schema`;
//! it must never depend on completion order (`parallel` and `pipeline` finish in
//! whatever order the model answers) or on Python's salted `hash()`.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::jsonutil::{dumps, dumps_sorted_ascii};
use crate::workflow::errors::WorkflowError;
use crate::workflow::schema::split_lines;

const KEY_MODULUS: u64 = 10_000_000_000;

/// `int(hashlib.sha256(text.encode("utf-8")).hexdigest(), 16)` reduced modulo
/// `modulus`: the same answer in every process and on every platform.
pub fn stable_hash_mod(text: &str, modulus: u64) -> u64 {
    if modulus == 0 {
        return 0;
    }
    let digest = Sha256::digest(text.as_bytes());
    let mut acc: u64 = 0;
    for byte in digest {
        acc = (acc * 256 + u64::from(byte)) % modulus;
    }
    acc
}

/// The semantic key of one agent invocation, independent of concurrency order.
pub fn call_key(kind: &str, label: &str, prompt: &str, schema: Option<&Value>) -> String {
    let schema_text = match schema {
        Some(value) => dumps_sorted_ascii(value),
        None => "null".to_string(),
    };
    let basis = format!("{kind}|{label}|{prompt}|{schema_text}");
    let hash = stable_hash_mod(&basis, KEY_MODULUS);
    format!("{kind}-{hash:010}")
}

fn journal_run_id(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = match name.rsplit_once('.') {
        Some((head, _)) => head.to_string(),
        None => name,
    };
    stem.split('.').next().unwrap_or("").to_string()
}

fn os_error(error: std::io::Error) -> WorkflowError {
    WorkflowError::other("OSError", error.to_string())
}

/// `<runId>.journal.jsonl`: a cache that is also the run's recovered history.
pub struct WorkflowJournal {
    resume: bool,
    cache: HashMap<String, Value>,
    file: File,
}

impl WorkflowJournal {
    pub fn new(path: &Path, resume: bool) -> Result<Self, WorkflowError> {
        if resume {
            let cache = read_journal(path)?;
            let file = OpenOptions::new()
                .append(true)
                .create(true)
                .open(path)
                .map_err(os_error)?;
            Ok(Self {
                resume: true,
                cache,
                file,
            })
        } else {
            // A fresh run truncates any leftover file with the same id. The id
            // was just reserved exclusively, so that file cannot belong to an
            // active run.
            let file = File::create(path).map_err(os_error)?;
            Ok(Self {
                resume: false,
                cache: HashMap::new(),
                file,
            })
        }
    }

    pub fn resume(&self) -> bool {
        self.resume
    }

    pub fn key(&self, kind: &str, label: &str, prompt: &str, schema: Option<&Value>) -> String {
        call_key(kind, label, prompt, schema)
    }

    /// The recorded value, or `None` when this call has not run before. A
    /// recorded JSON `null` is `Some(Value::Null)`, distinct from a miss.
    pub fn cached(&self, key: &str) -> Option<Value> {
        self.cache.get(key).cloned()
    }

    /// Append one result and flush: a crash after this line keeps the work done.
    pub fn record(&mut self, key: &str, value: &Value) -> Result<(), WorkflowError> {
        let mut record = Map::new();
        record.insert("key".to_string(), Value::String(key.to_string()));
        record.insert("value".to_string(), value.clone());
        let line = dumps(&Value::Object(record));
        self.file
            .write_all(line.as_bytes())
            .and_then(|_| self.file.write_all(b"\n"))
            .and_then(|_| self.file.flush())
            .map_err(os_error)?;
        self.cache.insert(key.to_string(), value.clone());
        Ok(())
    }

    pub fn close(&mut self) {
        let _ = self.file.flush();
    }
}

fn read_journal(path: &Path) -> Result<HashMap<String, Value>, WorkflowError> {
    if !path.exists() {
        return Err(WorkflowError::input(format!(
            "resume journal not found for {}",
            journal_run_id(path)
        )));
    }
    let bytes = std::fs::read(path).map_err(os_error)?;
    let text = String::from_utf8(bytes)
        .map_err(|error| WorkflowError::other("UnicodeDecodeError", error.to_string()))?;
    let mut cache = HashMap::new();
    for (index, line) in split_lines(&text).iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let number = index + 1;
        let record: Value = serde_json::from_str(line).map_err(|_| {
            WorkflowError::input(format!("invalid resume journal record at line {number}"))
        })?;
        let valid = record.as_object().is_some_and(|map| {
            map.get("key").is_some_and(Value::is_string) && map.contains_key("value")
        });
        if !valid {
            return Err(WorkflowError::input(format!(
                "invalid resume journal record at line {number}"
            )));
        }
        let key = record["key"].as_str().unwrap().to_string();
        cache.insert(key, record["value"].clone());
    }
    Ok(cache)
}
