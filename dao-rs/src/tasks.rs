//! Task rows and event-log writes, from `dao/tasks.py`.
//!
//! The read queries in `lib.rs` and `events.rs` cover what the window showed.
//! Executing a task also needs the write half of the same module: creating a turn,
//! appending the events its run emits, settling its final status and rebuilding the
//! transcript of earlier turns (`agent.history` reads every event's payload).
//!
//! Two details follow the source rather than a tidier design:
//!
//! * `finish_task` never overwrites a status the user already settled (`stopped` /
//!   `reverted`): the run thread may finish long after the stop click, and letting
//!   that write win would put `success` back on a row the user ended;
//! * `append_event` silently drops an event whose task row no longer exists, which
//!   is what the source checks before inserting.

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use crate::{Store, Task, stamp_now};

/// The fields a new turn needs; its id, status and timestamps belong to the writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskCreate {
    pub query: String,
    pub provider: String,
    pub session_id: Option<String>,
    pub model_id: Option<String>,
    pub agent_id: String,
}

/// One row of a task's log with its payload, in the order it was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEvent {
    pub event_id: String,
    pub task_id: String,
    pub timestamp: String,
    pub category: String,
    pub title: String,
    pub source: String,
    /// The stored JSON text of `data`.
    pub data: String,
    pub collapsed: bool,
}

/// One event to append. The caller owns the id, clock and JSON payload so the
/// executor can build events exactly as the source's `TaskEvent` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEvent {
    pub event_id: String,
    pub task_id: String,
    pub timestamp: String,
    pub category: String,
    pub title: String,
    pub source: String,
    pub data: String,
    pub collapsed: bool,
}

impl NewEvent {
    /// A fresh event with a v4 id and the source's UTC clock format.
    pub fn new(task_id: &str, category: &str, title: &str, data: String, collapsed: bool) -> Self {
        Self {
            event_id: Uuid::new_v4().to_string(),
            task_id: task_id.to_string(),
            timestamp: stamp_now(),
            category: category.to_string(),
            title: title.to_string(),
            source: "agent".to_string(),
            data,
            collapsed,
        }
    }
}

/// How a turn ends: success or failure, the answer, and an optional status override.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskFinish {
    pub success: bool,
    pub result: Option<String>,
    pub status: Option<String>,
}

/// One row the startup recovery sweep has to look at: the stored task plus its
/// retry counter (`dao/tasks.py::list_unfinished_tasks`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnfinishedTask {
    pub task: Task,
    pub resume_count: i64,
}

impl Store {
    /// The source's `ensure_default_session`: the oldest session, created on demand.
    pub fn ensure_default_session(&self) -> rusqlite::Result<String> {
        let existing: Option<String> = self
            .conn
            .query_row(
                "SELECT session_id FROM sessions ORDER BY created_at ASC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(session_id) = existing {
            return Ok(session_id);
        }
        let created = self.create_session(Some("Default Session"), None)?;
        Ok(created.session_id)
    }

    /// `create_task`: insert a running turn and touch its session.
    pub fn create_task(&self, input: &TaskCreate) -> rusqlite::Result<Task> {
        let task_id = Uuid::new_v4().to_string();
        let now = stamp_now();
        let target_session = match input.session_id.as_deref() {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => self.ensure_default_session()?,
        };
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO tasks (
                task_id, query, name, provider, status, created_at, updated_at, session_id,
                model_id, agent_id, result
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8, ?9, ?10)",
            params![
                task_id,
                input.query,
                "",
                input.provider,
                "running",
                now,
                target_session,
                input.model_id,
                input.agent_id,
                "",
            ],
        )?;
        tx.execute(
            "UPDATE sessions SET updated_at = ?1 WHERE session_id = ?2",
            params![now, target_session],
        )?;
        tx.commit()?;
        self.read_task(&task_id)?
            .ok_or_else(|| rusqlite::Error::QueryReturnedNoRows)
    }

    /// `get_task` without its event log: the row columns the list query returns.
    pub fn read_task(&self, task_id: &str) -> rusqlite::Result<Option<Task>> {
        self.conn
            .query_row(
                "SELECT t.task_id, t.query, t.name, t.status, t.provider, t.created_at,
                        t.updated_at, t.session_id, t.model_id, t.agent_id, m.name AS model_name,
                        t.result, (SELECT COUNT(*) FROM events e WHERE e.task_id = t.task_id)
                 FROM tasks t
                 LEFT JOIN models m ON m.model_id = t.model_id
                 WHERE t.task_id = ?1",
                [task_id],
                |row| {
                    Ok(Task {
                        task_id: row.get(0)?,
                        query: row.get(1)?,
                        name: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        status: row.get(3)?,
                        provider: row.get(4)?,
                        created_at: row.get(5)?,
                        updated_at: row.get(6)?,
                        session_id: row.get(7)?,
                        model_id: row.get(8)?,
                        agent_id: row.get(9)?,
                        model_name: row.get(10)?,
                        result: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
                        event_count: row.get(12)?,
                    })
                },
            )
            .optional()
    }

    /// Update `sessions.updated_at`; an empty id is a no-op in the source.
    pub fn touch_session(&self, session_id: Option<&str>) -> rusqlite::Result<()> {
        let Some(id) = session_id.filter(|id| !id.is_empty()) else {
            return Ok(());
        };
        self.conn.execute(
            "UPDATE sessions SET updated_at = ?1 WHERE session_id = ?2",
            params![stamp_now(), id],
        )?;
        Ok(())
    }

    /// `append_event`: store one event and bump the task's `updated_at`.
    ///
    /// Returns `false` when the task row does not exist, mirroring the source's
    /// early return (an event for a deleted task is dropped, not an error).
    pub fn append_event(&self, event: &NewEvent) -> rusqlite::Result<bool> {
        let exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM tasks WHERE task_id = ?1",
                [&event.task_id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Ok(false);
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO events (
                event_id, task_id, timestamp, category, title, source, data, collapsed
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                event.event_id,
                event.task_id,
                event.timestamp,
                event.category,
                event.title,
                event.source,
                event.data,
                i64::from(event.collapsed),
            ],
        )?;
        tx.execute(
            "UPDATE tasks SET updated_at = ?1 WHERE task_id = ?2",
            params![event.timestamp, event.task_id],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// `get_events` with the payload column, for replaying a session's history.
    pub fn task_events_with_data(&self, task_id: &str) -> rusqlite::Result<Vec<StoredEvent>> {
        let mut stmt = self.conn.prepare(
            "SELECT event_id, task_id, timestamp, category, title, source, data, collapsed
             FROM events
             WHERE task_id = ?1
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([task_id], |row| {
            Ok(StoredEvent {
                event_id: row.get(0)?,
                task_id: row.get(1)?,
                timestamp: row.get(2)?,
                category: row.get(3)?,
                title: row.get(4)?,
                source: row.get(5)?,
                data: row
                    .get::<_, Option<String>>(6)?
                    .unwrap_or_else(|| "{}".to_string()),
                collapsed: row.get::<_, i64>(7)? != 0,
            })
        })?;
        rows.collect()
    }

    /// `get_task_status`: just the status column.
    pub fn task_status(&self, task_id: &str) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT status FROM tasks WHERE task_id = ?1",
                [task_id],
                |row| row.get(0),
            )
            .optional()
    }

    /// Rewrite the status column as a non-final update (e.g. `waiting`).
    pub fn update_task_status(&self, task_id: &str, status: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE tasks SET status = ?1, updated_at = ?2 WHERE task_id = ?3",
            params![status, stamp_now(), task_id],
        )?;
        Ok(())
    }

    /// `finish_task`: settle the row unless the user already stopped or reverted it.
    pub fn finish_task(&self, task_id: &str, finish: &TaskFinish) -> rusqlite::Result<()> {
        let derived = finish
            .status
            .clone()
            .unwrap_or_else(|| if finish.success { "success" } else { "failed" }.to_string());
        let current: Option<String> = self
            .conn
            .query_row(
                "SELECT status FROM tasks WHERE task_id = ?1",
                [task_id],
                |row| row.get(0),
            )
            .optional()?;
        let final_status = match current.as_deref() {
            Some(status) if status == "stopped" || status == "reverted" => status.to_string(),
            _ => derived,
        };
        self.conn.execute(
            "UPDATE tasks SET status = ?1, updated_at = ?2, result = ?3 WHERE task_id = ?4",
            params![
                final_status,
                stamp_now(),
                finish.result.clone().unwrap_or_default(),
                task_id,
            ],
        )?;
        Ok(())
    }

    /// `update_task(name=...)`: rename one task and bump its clock; `false` when
    /// the row is gone.
    pub fn update_task_name(&self, task_id: &str, name: &str) -> rusqlite::Result<bool> {
        let changed = self.conn.execute(
            "UPDATE tasks SET name = ?1, updated_at = ?2 WHERE task_id = ?3",
            params![name, stamp_now(), task_id],
        )?;
        Ok(changed > 0)
    }

    /// `list_unfinished_tasks`: rows still marked in flight by a process that may
    /// no longer exist. Both `running` and `waiting` count as unfinished.
    pub fn list_unfinished_tasks(&self) -> rusqlite::Result<Vec<UnfinishedTask>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.task_id, t.query, t.name, t.status, t.provider, t.created_at,
                    t.updated_at, t.session_id, t.model_id, t.agent_id, m.name AS model_name,
                    t.result, (SELECT COUNT(*) FROM events e WHERE e.task_id = t.task_id),
                    COALESCE(t.resume_count, 0)
             FROM tasks t
             LEFT JOIN models m ON m.model_id = t.model_id
             WHERE t.status IN ('running', 'waiting')
             ORDER BY t.created_at ASC, t.task_id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let task = crate::task_from_row(row)?;
            let resume_count = row.get(13)?;
            Ok(UnfinishedTask { task, resume_count })
        })?;
        rows.collect()
    }

    /// `increase_resume_count`: count one recovery attempt and return the total.
    pub fn increase_resume_count(&self, task_id: &str) -> rusqlite::Result<i64> {
        self.conn.execute(
            "UPDATE tasks
             SET resume_count = COALESCE(resume_count, 0) + 1, updated_at = ?1
             WHERE task_id = ?2",
            params![stamp_now(), task_id],
        )?;
        let count: Option<i64> = self
            .conn
            .query_row(
                "SELECT resume_count FROM tasks WHERE task_id = ?1",
                [task_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(count.unwrap_or(0))
    }

    /// `reset_resume_count`: a resume that made progress does not spend the retry
    /// budget of a task that is stuck.
    pub fn reset_resume_count(&self, task_id: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE tasks SET resume_count = 0 WHERE task_id = ?1",
            [task_id],
        )?;
        Ok(())
    }

    /// `purge_expired_tasks`: drop tasks whose `created_at` is older than the
    /// retention window, together with their events. `<= 0` keeps everything.
    pub fn purge_expired_tasks(&self, retention_days: i64) -> rusqlite::Result<usize> {
        if retention_days <= 0 {
            return Ok(0);
        }
        let cutoff = (chrono::Utc::now() - chrono::Duration::days(retention_days))
            .to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
        let tx = self.conn.unchecked_transaction()?;
        if self.table_exists("event_translations")? {
            tx.execute(
                "DELETE FROM event_translations
                 WHERE event_id IN (
                     SELECT event_id FROM events
                     WHERE task_id IN (SELECT task_id FROM tasks WHERE created_at < ?1)
                 )",
                [&cutoff],
            )?;
        }
        tx.execute(
            "DELETE FROM events
             WHERE task_id IN (SELECT task_id FROM tasks WHERE created_at < ?1)",
            [&cutoff],
        )?;
        let removed = tx.execute("DELETE FROM tasks WHERE created_at < ?1", [&cutoff])?;
        tx.commit()?;
        Ok(removed)
    }
}
