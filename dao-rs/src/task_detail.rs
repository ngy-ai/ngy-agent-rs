//! The task detail tab's two derived readings, from `agent/usage.py` and
//! `agent/runtime/events.py`.
//!
//! * `task_usage` is `task_usage_summary`: input/output tokens summed over every
//!   `llm_response` event of the turn, plus the wall-clock time between the row's
//!   `created_at` and `updated_at`.
//! * `task_result` is `extract_task_result`: the newest `debug` event carrying a
//!   non-null `result`. A string is returned as-is; any other JSON value is
//!   serialised the way Python's `json.dumps(..., ensure_ascii=False)` writes it.
//!
//! Neither adds a column: both read records the executor already wrote.

use rusqlite::OptionalExtension;
use serde::Serialize;
use serde_json::Value;

use crate::Store;
use crate::console::usage_from_event_data;

/// Every number the result header prints for one task, from `task_usage_summary`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TaskUsage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
    pub duration_ms: i64,
}

impl Store {
    /// `task_usage_summary(trace)` for one stored turn; `None` when the task row
    /// is gone. An event without a `usage` block (a compaction summary)
    /// contributes nothing.
    pub fn task_usage(&self, task_id: &str) -> rusqlite::Result<Option<TaskUsage>> {
        let stamps: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT created_at, updated_at FROM tasks WHERE task_id = ?1",
                [task_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((created_at, updated_at)) = stamps else {
            return Ok(None);
        };

        let mut input_tokens = 0i64;
        let mut output_tokens = 0i64;
        let mut stmt = self.conn.prepare(
            "SELECT data FROM events
             WHERE task_id = ?1 AND LOWER(TRIM(category)) = 'llm_response'
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([task_id], |row| row.get::<_, String>(0))?;
        for data in rows {
            let data = data?;
            if let Some((input, output)) = usage_from_event_data(&data) {
                input_tokens += input;
                output_tokens += output;
            }
        }
        Ok(Some(TaskUsage {
            input_tokens,
            output_tokens,
            total_tokens: input_tokens + output_tokens,
            duration_ms: elapsed_ms(&created_at, &updated_at),
        }))
    }

    /// `extract_task_result(events)`: scan the task's `debug` events newest
    /// first; the first with a non-null `result` wins.
    pub fn task_result(&self, task_id: &str) -> rusqlite::Result<Option<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT data FROM events
             WHERE task_id = ?1 AND LOWER(TRIM(category)) = 'debug'
             ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([task_id], |row| row.get::<_, String>(0))?;
        for data in rows {
            let data = data?;
            let Ok(value) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            let Some(object) = value.as_object() else {
                continue;
            };
            let Some(result) = object.get("result") else {
                continue;
            };
            if result.is_null() {
                continue;
            }
            return Ok(Some(match result {
                Value::String(text) => text.clone(),
                other => python_json_dumps(other),
            }));
        }
        Ok(None)
    }
}

/// `elapsed_ms(started_at, finished_at)`: milliseconds between two stored
/// timestamps, never negative. Both sides are read as UTC when they carry no
/// offset, matching `_as_datetime`.
pub fn elapsed_ms(started_at: &str, finished_at: &str) -> i64 {
    let Some(start) = parse_stamp(started_at) else {
        return 0;
    };
    let Some(end) = parse_stamp(finished_at) else {
        return 0;
    };
    (end - start).num_milliseconds().max(0)
}

/// The live half of the same calculation: a running turn's clock counts from
/// `created_at` (the source's `Date.now() - new Date(task.created_at)`).
pub fn elapsed_since_now(started_at: &str) -> i64 {
    let Some(start) = parse_stamp(started_at) else {
        return 0;
    };
    (chrono::Utc::now() - start).num_milliseconds().max(0)
}

fn parse_stamp(value: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(moment) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(moment.with_timezone(&chrono::Utc));
    }
    // Python's `datetime.fromisoformat` also accepts a space separator and a
    // naive value; rows written before normalisation can look like that.
    chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S%.f")
        .ok()
        .map(|naive| naive.and_utc())
}

/// Python's `json.dumps(value, ensure_ascii=False)` default separators
/// (`", "` and `": "`), for a non-string result. Strings are escaped by
/// `serde_json`, which does not escape non-ASCII characters by default either.
fn python_json_dumps(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => serde_json::to_string(text).unwrap_or_else(|_| "null".to_string()),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(python_json_dumps).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(object) => {
            let parts: Vec<String> = object
                .iter()
                .map(|(key, item)| {
                    let key = serde_json::to_string(key).unwrap_or_else(|_| "null".to_string());
                    format!("{key}: {}", python_json_dumps(item))
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}
