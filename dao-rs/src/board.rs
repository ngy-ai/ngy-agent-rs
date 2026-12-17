//! The task board as the detail pane reads it, from `agent/runtime/board.py`
//! and `agent/tools/task_board.py::board_state`.
//!
//! A conversation bound to a workspace sees the workspace's board; one with no
//! workspace keeps a board of its own (`workspace:<id>` / `session:<id>`). The
//! stored rows carry no derived state, so `ready`, `blocked_by_subjects` and
//! `incomplete_blockers` are computed here in one pass, and each owner session
//! id is resolved to its display name once.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, params_from_iter, types::Value as SqlValue};
use serde::Serialize;
use serde_json::Value;

use crate::{Store, stamp_now};

pub const BOARD_WORKSPACE_PREFIX: &str = "workspace:";
pub const BOARD_SESSION_PREFIX: &str = "session:";

/// One stored board task, from `BoardTaskEntity` (`dao/board_tasks.py`).
///
/// The tool layer needs the plain row rather than the panel's joined view:
/// timestamps stay the database text (ADR-014), `owner` is the session id, and
/// `blocked_by` is the parsed dependency list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardTask {
    pub board_id: String,
    pub task_id: String,
    pub subject: String,
    pub description: String,
    pub status: String,
    pub owner: Option<String>,
    pub blocked_by: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// The columns an update may change, from `BoardTaskUpdate`.
///
/// `owner` is three-state: the outer `None` leaves it alone, `Some(None)` clears
/// it, and `Some(Some(id))` sets it. Status and dependencies use `None` for
/// "leave it unchanged", exactly like the source fixture.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoardTaskPatch {
    pub status: Option<String>,
    pub owner: Option<Option<String>>,
    pub blocked_by: Option<Vec<String>>,
}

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
    /// `resolve_board_id`: a conversation in a workspace sees the workspace's
    /// board; one without a workspace keeps a board of its own.
    pub fn resolve_board_id(&self, session_id: &str) -> rusqlite::Result<String> {
        if session_id.is_empty() {
            return Ok(String::new());
        }
        let workspace: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT workspace_id FROM sessions WHERE session_id = ?1",
                [session_id],
                |row| row.get(0),
            )
            .optional()?;
        let workspace_id = workspace
            .flatten()
            .unwrap_or_default()
            .trim()
            .to_string();
        Ok(if workspace_id.is_empty() {
            format!("{BOARD_SESSION_PREFIX}{session_id}")
        } else {
            format!("{BOARD_WORKSPACE_PREFIX}{workspace_id}")
        })
    }

    /// `list_board_tasks`: every work item on one board, oldest first (`rowid`),
    /// and an empty list when the id is empty.
    pub fn list_board_tasks(&self, board_id: &str) -> rusqlite::Result<Vec<BoardTask>> {
        if board_id.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT board_id, task_id, subject, description, status, owner,
                    blocked_by, created_at, updated_at
             FROM board_tasks
             WHERE board_id = ?1
             ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map([board_id], board_task_from_row)?;
        rows.collect()
    }

    /// `get_board_task`: one work item, or `None` when it is not on this board.
    pub fn get_board_task(
        &self,
        board_id: &str,
        task_id: &str,
    ) -> rusqlite::Result<Option<BoardTask>> {
        if board_id.is_empty() {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT board_id, task_id, subject, description, status, owner,
                        blocked_by, created_at, updated_at
                 FROM board_tasks
                 WHERE board_id = ?1 AND task_id = ?2",
                [board_id, task_id],
                board_task_from_row,
            )
            .optional()
    }

    /// `create_board_task`: insert a pending, unowned task and return it with its
    /// generated id. The loop makes "is this id taken?" and the insert one step.
    pub fn create_board_task(
        &self,
        board_id: &str,
        subject: &str,
        description: &str,
    ) -> rusqlite::Result<BoardTask> {
        let now = stamp_now();
        for _ in 0..100 {
            let task_id = new_board_task_id();
            let taken: Option<i64> = self
                .conn
                .query_row(
                    "SELECT 1 FROM board_tasks WHERE board_id = ?1 AND task_id = ?2",
                    [board_id, &task_id],
                    |row| row.get(0),
                )
                .optional()?;
            if taken.is_some() {
                continue;
            }
            self.conn.execute(
                "INSERT INTO board_tasks (
                    board_id, task_id, subject, description, status, owner,
                    blocked_by, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, 'pending', NULL, '[]', ?5, ?5)",
                rusqlite::params![board_id, task_id, subject, description, now],
            )?;
            return Ok(BoardTask {
                board_id: board_id.to_string(),
                task_id,
                subject: subject.to_string(),
                description: description.to_string(),
                status: "pending".to_string(),
                owner: None,
                blocked_by: Vec::new(),
                created_at: now.clone(),
                updated_at: now,
            });
        }
        Err(rusqlite::Error::InvalidQuery)
    }

    /// `claim_board_task`: one conditional UPDATE so two claimants cannot both win.
    /// Readiness is checked by the tool layer before calling this.
    pub fn claim_board_task(
        &self,
        board_id: &str,
        task_id: &str,
        owner: &str,
    ) -> rusqlite::Result<Option<BoardTask>> {
        if board_id.is_empty() {
            return Ok(None);
        }
        let changed = self.conn.execute(
            "UPDATE board_tasks
             SET status = 'in_progress', owner = ?1, updated_at = ?2
             WHERE board_id = ?3 AND task_id = ?4
               AND status = 'pending' AND owner IS NULL",
            rusqlite::params![owner, stamp_now(), board_id, task_id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_board_task(board_id, task_id)
    }

    /// `update_board_task`: write the given columns; `None` when the task is not
    /// on this board.
    pub fn update_board_task(
        &self,
        board_id: &str,
        task_id: &str,
        patch: &BoardTaskPatch,
    ) -> rusqlite::Result<Option<BoardTask>> {
        let mut assignments = vec!["updated_at = ?".to_string()];
        let mut values: Vec<SqlValue> = vec![SqlValue::Text(stamp_now())];
        if let Some(status) = &patch.status {
            assignments.push("status = ?".to_string());
            values.push(SqlValue::Text(status.clone()));
        }
        if let Some(owner) = &patch.owner {
            assignments.push("owner = ?".to_string());
            values.push(match owner {
                Some(value) => SqlValue::Text(value.clone()),
                None => SqlValue::Null,
            });
        }
        if let Some(blocked_by) = &patch.blocked_by {
            assignments.push("blocked_by = ?".to_string());
            values.push(SqlValue::Text(json_string_list(blocked_by)));
        }
        values.push(SqlValue::Text(board_id.to_string()));
        values.push(SqlValue::Text(task_id.to_string()));
        let sql = format!(
            "UPDATE board_tasks SET {} WHERE board_id = ? AND task_id = ?",
            assignments.join(", ")
        );
        let changed = self
            .conn
            .execute(&sql, params_from_iter(values.iter()))?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_board_task(board_id, task_id)
    }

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
        self.list_board_task_views(&board_id)
    }

    fn list_board_task_views(&self, board_id: &str) -> rusqlite::Result<Vec<BoardTaskView>> {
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

fn board_task_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BoardTask> {
    let raw_blocked: String = row.get(6)?;
    Ok(BoardTask {
        board_id: row.get(0)?,
        task_id: row.get(1)?,
        subject: row.get(2)?,
        description: row.get(3)?,
        status: row.get(4)?,
        owner: row.get(5)?,
        blocked_by: parse_blocked_by(&raw_blocked),
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

/// `secrets.token_hex(4)` -> `task_<8 lower-case hex>`.
fn new_board_task_id() -> String {
    let uuid = uuid::Uuid::new_v4();
    let mut task_id = String::with_capacity(13);
    task_id.push_str("task_");
    for byte in &uuid.as_bytes()[..4] {
        task_id.push_str(&format!("{byte:02x}"));
    }
    task_id
}

/// `json.dumps(list(blocked_by), ensure_ascii=False)`: Python's default
/// separators keep `", "` between items, so a database row written here matches
/// one written by the Python store byte for byte.
fn json_string_list(items: &[String]) -> String {
    let rendered: Vec<String> = items
        .iter()
        .map(|item| serde_json::to_string(item).unwrap_or_else(|_| "\"\"".to_string()))
        .collect();
    format!("[{}]", rendered.join(", "))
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
