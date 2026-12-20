//! A task's event log, from `get_events` in `dao/tasks.py`.
//!
//! Only the metadata is carried: the transcript line is built from `timestamp`,
//! `category`, `title` and `source`, and that is what the timeline shows. The
//! `data` column is the payload of the event (a whole tool result, a whole model
//! response) and adds up to 154 MB in the production database — an order of
//! magnitude more than everything else this crate reads, for a string the list
//! does not render. A detail panel that opens one event can read it on demand.

use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;
use serde_json::Value;

use crate::Store;

/// One event with its payload, for readers that inspect the log itself rather
/// than rendering its metadata (reasoning traces, recovery).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPayload {
    pub event_id: String,
    pub category: String,
    pub data: String,
}

/// One row of a task's log, without the payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EventMeta {
    pub event_id: String,
    pub task_id: String,
    pub timestamp: String,
    pub category: String,
    pub title: String,
    /// Who emitted it: `agent`, `tool`, `user`.
    pub source: String,
    /// Whether the web admin shows it collapsed.
    pub collapsed: bool,
}

/// One page of a task's log, from `list_events_paginated` in `dao/tasks.py`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPage {
    pub items: Vec<EventMeta>,
    pub total: usize,
    pub next_offset: usize,
    pub has_more: bool,
}

impl Store {
    /// The log of one task, in the order it was written.
    pub fn list_events(&self, task_id: &str) -> rusqlite::Result<Vec<EventMeta>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.event_id, e.task_id, e.timestamp, e.category, e.title, e.source, e.collapsed
             FROM events e
             WHERE e.task_id = ?1
             ORDER BY e.id ASC",
        )?;
        let rows = stmt.query_map([task_id], event_meta_from_row)?;
        rows.collect()
    }

    /// One page of a task's log (`list_events_paginated`): `ORDER BY id ASC
    /// LIMIT limit OFFSET offset`, plus the total row count and whether another
    /// page follows. An offset at or past the end returns no items, keeps the
    /// requested offset as `next_offset` and reports `has_more = false`, which
    /// is what the source route computes.
    pub fn list_events_paginated(
        &self,
        task_id: &str,
        offset: usize,
        limit: usize,
    ) -> rusqlite::Result<EventPage> {
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM events WHERE task_id = ?1",
            params![task_id],
            |row| row.get(0),
        )?;
        let total = total.max(0) as usize;
        if offset >= total {
            return Ok(EventPage {
                items: Vec::new(),
                total,
                next_offset: offset,
                has_more: false,
            });
        }
        let mut stmt = self.conn.prepare(
            "SELECT e.event_id, e.task_id, e.timestamp, e.category, e.title, e.source, e.collapsed
             FROM events e
             WHERE e.task_id = ?1
             ORDER BY e.id ASC
             LIMIT ?2 OFFSET ?3",
        )?;
        let rows = stmt.query_map(
            params![task_id, limit as i64, offset as i64],
            event_meta_from_row,
        )?;
        let items: Vec<EventMeta> = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        let next_offset = offset + items.len();
        Ok(EventPage {
            has_more: next_offset < total,
            total,
            next_offset,
            items,
        })
    }

    /// How many events one task has, without reading any row.
    pub fn event_count(&self, task_id: &str) -> rusqlite::Result<usize> {
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM events WHERE task_id = ?1",
            params![task_id],
            |row| row.get(0),
        )?;
        Ok(total.max(0) as usize)
    }

    /// One event's payload, read on demand for the detail panel. `None` when the
    /// event id does not exist. The timeline carries only metadata; the `data`
    /// column is a whole tool result or model response, and the detail panel
    /// reads it for the one event the operator opened.
    pub fn get_event_data(&self, event_id: &str) -> rusqlite::Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT data FROM events WHERE event_id = ?1")?;
        stmt.query_row([event_id], |row| row.get::<_, String>(0))
            .optional()
    }

    /// Every event of a task with its payload, in log order.
    pub fn list_event_payloads(&self, task_id: &str) -> rusqlite::Result<Vec<EventPayload>> {
        let mut stmt = self.conn.prepare(
            "SELECT event_id, category, data FROM events WHERE task_id = ?1 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([task_id], |row| {
            Ok(EventPayload {
                event_id: row.get(0)?,
                category: row.get(1)?,
                data: row.get(2)?,
            })
        })?;
        rows.collect()
    }

    /// Sessions with at least one event whose metadata or payload contains
    /// `keyword`. Case-insensitive for ASCII (SQLite `LIKE`), literal for `%`,
    /// `_` and `\`, and a blank keyword matches nothing.
    ///
    /// `llm_request` payloads are deliberately skipped: each one embeds the
    /// whole conversation so far, accounts for most of the database's bytes,
    /// and repeats text already covered by task queries, responses and tool
    /// events. Its metadata (`title` / `category` / `source`) is still searched,
    /// so an operator can still find the request row itself.
    pub fn sessions_matching_events(&self, keyword: &str) -> rusqlite::Result<Vec<String>> {
        let needle = keyword.trim();
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = like_pattern(needle);
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT s.session_id
             FROM sessions s
             JOIN tasks t ON t.session_id = s.session_id
             JOIN events e ON e.task_id = t.task_id
             WHERE e.title LIKE ?1 ESCAPE '\\'
                OR e.category LIKE ?1 ESCAPE '\\'
                OR e.source LIKE ?1 ESCAPE '\\'
                OR (lower(e.category) <> 'llm_request' AND e.data LIKE ?1 ESCAPE '\\')
             ORDER BY s.session_id",
        )?;
        let rows = stmt.query_map([pattern], |row| row.get::<_, String>(0))?;
        rows.collect()
    }
}

fn like_pattern(needle: &str) -> String {
    let mut pattern = String::with_capacity(needle.len() + 2);
    pattern.push('%');
    for character in needle.chars() {
        if matches!(character, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push('%');
    pattern
}

/// The payload a detail panel shows, from `getRawEventPayload` + `safeStringify`
/// in `components/EventDetail.jsx`: for an LLM request the provider's raw request
/// wins over the structured one, for an LLM response the answer wins over the raw
/// response, and every other event shows its whole `data` object. All of it is
/// pretty-printed JSON; a `data` value that is not JSON is shown as it is.
///
/// The precedence matches JavaScript's `!== undefined`, which is key *presence*:
/// a key whose value is `null` still wins over a later key.
pub fn event_payload(category: &str, data: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(data) else {
        return data.to_string();
    };
    if let Value::Object(_) = value {
        let key = match category.to_ascii_lowercase().as_str() {
            "llm_request" => ["raw_request", "request_payload"]
                .into_iter()
                .find(|key| value.get(*key).is_some()),
            "llm_response" => ["response", "raw_response", "response_payload"]
                .into_iter()
                .find(|key| value.get(*key).is_some()),
            _ => None,
        };
        if let Some(inner) = key.and_then(|key| value.get(key).cloned()) {
            value = inner;
        }
    }
    // `safeStringify` parses a string value once more before formatting it:
    // a provider payload stored as an encoded JSON string becomes readable JSON,
    // while a plain string is shown as-is rather than quoted and escaped.
    if let Value::String(text) = value {
        return match serde_json::from_str::<Value>(&text) {
            Ok(parsed) => serde_json::to_string_pretty(&parsed).unwrap_or(text),
            Err(_) => text,
        };
    }
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| data.to_string())
}

fn event_meta_from_row(row: &Row<'_>) -> rusqlite::Result<EventMeta> {
    Ok(EventMeta {
        event_id: row.get(0)?,
        task_id: row.get(1)?,
        timestamp: row.get(2)?,
        category: row.get(3)?,
        title: row.get(4)?,
        source: row.get(5)?,
        collapsed: row.get::<_, i64>(6)? != 0,
    })
}
