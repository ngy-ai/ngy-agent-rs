//! The session-scoped plan, from `dao/todos.py`.
//!
//! One row per session, replaced whole on every `todo_write` call. This slice only
//! reads and writes the row; clearing happens through an empty list.

use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use crate::{Store, stamp_now};

impl Store {
    /// The session's stored plan as a JSON array; an absent or unreadable row is
    /// an empty plan, matching the source's tolerant read.
    pub fn session_todos(&self, session_id: &str) -> rusqlite::Result<Vec<Value>> {
        if session_id.is_empty() {
            return Ok(Vec::new());
        }
        let items: Option<String> = self
            .conn
            .query_row(
                "SELECT items FROM session_todos WHERE session_id = ?1",
                [session_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(text) = items else {
            return Ok(Vec::new());
        };
        let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Array(Vec::new()));
        Ok(parsed.as_array().cloned().unwrap_or_default())
    }

    /// Replace the session's plan wholesale and record the writing task.
    pub fn set_session_todos(
        &self,
        session_id: &str,
        task_id: &str,
        todos: &Value,
    ) -> rusqlite::Result<()> {
        if session_id.is_empty() {
            return Ok(());
        }
        let text = serde_json::to_string(todos).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "INSERT OR REPLACE INTO session_todos (session_id, items, task_id, updated_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![session_id, text, task_id, stamp_now()],
        )?;
        Ok(())
    }

    /// `clear_session_todos`: drop the conversation's plan; `false` when there
    /// was none (the route's `cleared: false`).
    pub fn clear_session_todos(&self, session_id: &str) -> rusqlite::Result<bool> {
        if session_id.is_empty() {
            return Ok(false);
        }
        let removed = self.conn.execute(
            "DELETE FROM session_todos WHERE session_id = ?1",
            [session_id],
        )?;
        Ok(removed > 0)
    }
}
