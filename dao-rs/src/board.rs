//! The task board as the detail pane reads it, from `agent/runtime/board.py`
//! and `agent/tools/task_board.py::board_state`.
//!
//! A conversation bound to a workspace sees the workspace's board; one with no
//! workspace keeps a board of its own (`workspace:<id>` / `session:<id>`). The
//! stored rows carry no derived state, so `ready`, `blocked_by_subjects` and
//! `incomplete_blockers` are computed here in one pass, and each owner session
//! id is resolved to its display name once.

use std::collections::HashMap;

use rusqlite::OptionalExtension;
use serde::Serialize;
use serde_json::Value;

use crate::Store;

const BOARD_WORKSPACE_PREFIX: &str = "workspace:";
const BOARD_SESSION_PREFIX: &str = "session:";

/// One work item on a board, with the derived fields the panel prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardTaskView {
    pub board_id: String,
    pub task_id: String,
    pub subject: String,
    pub description: String,
    pub status: String,
    pub owner: Option<String>,
    pub blocked_by: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    pub blocked_by_subjects: Vec<String>,
    pub incomplete_blockers: Vec<String>,
    pub ready: bool,
    pub owner_name: String,
}

impl Store {
    /// `board_view(session_id)`: the board the conversation sees, in row order,
    /// with its derived state and owner names resolved.
    pub fn session_board(&self, session_id: Option<&str>) -> rusqlite::Result<Vec<BoardTaskView>> {
        let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
            return Ok(Vec::new());
        };
        let workspace_id: Option<String> = self
            .conn
            .query_row(
                "SELECT workspace_id FROM sessions WHERE session_id = ?1",
                [session_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let workspace_id = workspace_id.unwrap_or_default().trim().to_string();
        let board_id = if workspace_id.is_empty() {
            format!("{BOARD_SESSION_PREFIX}{session_id}")
        } else {
            format!("{BOARD_WORKSPACE_PREFIX}{workspace_id}")
        };
        self.list_board_tasks(&board_id)
    }

    fn list_board_tasks(&self, board_id: &str) -> rusqlite::Result<Vec<BoardTaskView>> {
        struct StoredRow {
            board_id: String,
            task_id: String,
            subject: String,
            description: String,
            status: String,
            owner: Option<String>,
            blocked_by: Vec<String>,
            created_at: String,
            updated_at: String,
        }

        let mut stmt = self.conn.prepare(
            "SELECT board_id, task_id, subject, description, status, owner,
                    blocked_by, created_at, updated_at
             FROM board_tasks
             WHERE board_id = ?1
             ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map([board_id], |row| {
            let raw_blocked: String = row.get(6)?;
            let blocked_by = parse_blocked_by(&raw_blocked);
            Ok(StoredRow {
                board_id: row.get(0)?,
                task_id: row.get(1)?,
                subject: row.get(2)?,
                description: row.get(3)?,
                status: row.get(4)?,
                owner: row.get(5)?,
                blocked_by,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;
        let stored: Vec<StoredRow> = rows.collect::<rusqlite::Result<_>>()?;

        // Python's `index_by_id(tasks)` is a dict comprehension: a repeated id
        // leaves the last row in the index.
        let mut index: HashMap<String, usize> = HashMap::new();
        for (position, row) in stored.iter().enumerate() {
            index.insert(row.task_id.clone(), position);
        }

        let mut owner_names: HashMap<String, String> = HashMap::new();
        let mut view = Vec::with_capacity(stored.len());
        for row in &stored {
            let subject_of = |dependency: &str| -> String {
                index
                    .get(dependency)
                    .and_then(|&position| {
                        let subject = stored[position].subject.trim();
                        (!subject.is_empty()).then(|| stored[position].subject.clone())
                    })
                    .unwrap_or_else(|| dependency.to_string())
            };
            let blocked_by_subjects = row.blocked_by.iter().map(|dep| subject_of(dep)).collect();
            let incomplete_blockers = row
                .blocked_by
                .iter()
                .filter(|dep| {
                    index
                        .get(*dep)
                        .map(|&position| stored[position].status.as_str() != "completed")
                        .unwrap_or(true)
                })
                .cloned()
                .collect::<Vec<_>>();
            let owner_unset = row
                .owner
                .as_deref()
                .map(str::is_empty)
                .unwrap_or(true);
            let ready = row.status == "pending" && owner_unset && incomplete_blockers.is_empty();
            let owner_name = match row.owner.as_deref().filter(|owner| !owner.is_empty()) {
                None => String::new(),
                Some(owner) => {
                    if !owner_names.contains_key(owner) {
                        let name: Option<String> = self
                            .conn
                            .query_row(
                                "SELECT name FROM sessions WHERE session_id = ?1",
                                [owner],
                                |row| row.get(0),
                            )
                            .optional()?;
                        owner_names.insert(owner.to_string(), name.unwrap_or_default());
                    }
                    owner_names.get(owner).cloned().unwrap_or_default()
                }
            };
            view.push(BoardTaskView {
                board_id: row.board_id.clone(),
                task_id: row.task_id.clone(),
                subject: row.subject.clone(),
                description: row.description.clone(),
                status: row.status.clone(),
                owner: row.owner.clone(),
                blocked_by: row.blocked_by.clone(),
                created_at: row.created_at.clone(),
                updated_at: row.updated_at.clone(),
                blocked_by_subjects,
                incomplete_blockers,
                ready,
                owner_name,
            });
        }
        Ok(view)
    }
}

/// `json.loads(row["blocked_by"] or "[]")`: a malformed or non-list value reads
/// as no dependencies rather than failing the board.
fn parse_blocked_by(text: &str) -> Vec<String> {
    let trimmed = text.trim();
    let parsed = if trimmed.is_empty() {
        Value::Array(Vec::new())
    } else {
        serde_json::from_str(trimmed).unwrap_or(Value::Array(Vec::new()))
    };
    let Some(items) = parsed.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .map(|item| match item {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
        .collect()
}
