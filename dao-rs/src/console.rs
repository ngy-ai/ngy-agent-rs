//! The console's write paths and its one derived reading, ported from the
//! routes that served the web admin's task console.
//!
//! Four operations the desktop window needs, all of them plain SQLite:
//! `create_session` (`routes/workspace_api.py`'s POST /api/sessions),
//! `delete_task` (`dao/tasks.py`, events removed explicitly because a database
//! created before the foreign key existed keeps its old `events` table),
//! `fork_session_through_task` (`dao/forks.py`, a branch copy of the chosen
//! turn and everything before it), and `session_context_usage`
//! (`agent/usage.py`, the reading behind the composer's context meter).
//!
//! What is *not* here is on purpose: creating or re-running a turn needs the
//! executor, reverting a turn's file changes needs the checkpoint store, and
//! both live in the Python service only (ADR-041 on the window side).

use rusqlite::OptionalExtension;
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::Store;

/// What one fork produced, from `ForkResult` in `dao/forks.py`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForkResult {
    pub session_id: String,
    pub name: String,
    /// The copied branch point in the new session.
    pub task_id: String,
    pub source_session_id: String,
    pub source_task_id: String,
    pub copied_task_count: usize,
    pub event_count: usize,
}

/// The session's context reading, from `agent/usage.py`'s
/// `session_context_usage`. `limit_source` is `"model"` when the denominator
/// is the model's declared input window, `"loop"` when it is the loop's own
/// character budget folded back into tokens, `"none"` when there is none.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ContextUsage {
    pub session_id: String,
    pub model_id: Option<String>,
    pub model_name: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub used_tokens: i64,
    pub max_tokens: i64,
    pub limit_source: String,
    pub percent: f64,
}

/// How far back the meter looks, from `agent/usage.py`: a reading further back
/// is a stale number wearing a current label.
const MAX_SCANNED_TASKS: usize = 5;
/// The newest turn may be a compaction summary with no usage; a handful of
/// responses is enough to find the last real reading.
const RECENT_RESPONSES: usize = 5;
/// The loop's own budget (`micro_compact.py`) and its characters-per-token.
const DEFAULT_CONTEXT_CHAR_LIMIT: i64 = 200_000;
const CHARS_PER_TOKEN: i64 = 4;

/// Statuses a fork must not copy mid-flight (`task_api.py`): the log is still
/// being written. Refused by the caller; the store refuses too, so both layers
/// fail closed.
const IN_FLIGHT: [&str; 2] = ["running", "waiting"];

/// One source turn as the fork reads it back: the columns `insert_history`
/// copies, in query order.
type ForkRow = (
    String,
    String,
    Option<String>,
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    Option<String>,
);

/// The time-based session name the source's `default_session_name` gives when
/// the caller does not provide one — in **local** time, like Python's
/// `datetime.now()`.
fn default_session_name() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

impl Store {
    /// Create a session. `None` names give the time-based default; an unknown
    /// workspace id is refused with `"workspace not found"`, mirroring the
    /// route's 404 (`workspace_api.py`).
    pub fn create_session(
        &self,
        name: Option<&str>,
        workspace_id: Option<&str>,
    ) -> rusqlite::Result<crate::Session> {
        if let Some(workspace_id) = workspace_id {
            let exists: Option<String> = self
                .conn
                .query_row(
                    "SELECT workspace_id FROM workspaces WHERE workspace_id = ?1",
                    [workspace_id],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Err(rusqlite::Error::InvalidParameterName(
                    "workspace not found".to_string(),
                ));
            }
        }
        let name = name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .unwrap_or_else(default_session_name);
        let session_id = Uuid::new_v4().to_string();
        let now = crate::stamp_now();
        self.conn.execute(
            "INSERT INTO sessions (session_id, name, created_at, updated_at, workspace_id)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![session_id, name, now, now, workspace_id],
        )?;
        self.get_session(&session_id)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    /// Read back one session with its task count (`dao/sessions.py`).
    pub fn get_session(&self, session_id: &str) -> rusqlite::Result<Option<crate::Session>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.session_id, s.name, s.workspace_id, s.created_at, s.updated_at,
                    COUNT(t.task_id) AS task_count
             FROM sessions s
             LEFT JOIN tasks t ON t.session_id = s.session_id
             WHERE s.session_id = ?1
             GROUP BY s.session_id, s.name, s.workspace_id, s.created_at, s.updated_at",
        )?;
        stmt.query_row([session_id], crate::session_from_row)
            .optional()
    }

    /// `update_session(name=...)`: rename one conversation and bump `updated_at`;
    /// `false` when the session does not exist.
    pub fn update_session_name(&self, session_id: &str, name: &str) -> rusqlite::Result<bool> {
        let changed = self.conn.execute(
            "UPDATE sessions SET name = ?1, updated_at = ?2 WHERE session_id = ?3",
            rusqlite::params![name, crate::stamp_now(), session_id],
        )?;
        Ok(changed > 0)
    }

    /// Delete a turn and its events; `false` when the turn does not exist.
    ///
    /// The events go explicitly, like the source: a database created before
    /// `ON DELETE CASCADE` was in the schema keeps its old `events` table, and
    /// the cascade would silently not run there.
    pub fn delete_task(&self, task_id: &str) -> rusqlite::Result<bool> {
        self.delete_task_translations(task_id)?;
        self.conn
            .execute("DELETE FROM events WHERE task_id = ?1", [task_id])?;
        let removed = self
            .conn
            .execute("DELETE FROM tasks WHERE task_id = ?1", [task_id])?;
        Ok(removed > 0)
    }

    /// Copy the turn and every earlier turn of its session into a new session
    /// (`dao/forks.py`). `None` when the turn is gone, has no session, or is
    /// still in flight.
    pub fn fork_session_through_task(&self, task_id: &str) -> rusqlite::Result<Option<ForkResult>> {
        let row: Option<(String, Option<String>, String, String)> = self
            .conn
            .query_row(
                "SELECT task_id, session_id, query, name FROM tasks WHERE task_id = ?1",
                [task_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((source_task_id, Some(source_session_id), query, task_name)) = row else {
            return Ok(None);
        };

        let workspace_id: Option<String> = self
            .conn
            .query_row(
                "SELECT workspace_id FROM sessions WHERE session_id = ?1",
                [&source_session_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();

        // Same order as `list_tasks`: the branch covers the rows above this one.
        let mut stmt = self.conn.prepare(
            "SELECT task_id, query, name, provider, status, created_at, updated_at,
                    model_id, agent_id, result
             FROM tasks
             WHERE session_id = ?1
             ORDER BY created_at ASC, task_id ASC",
        )?;
        let rows = stmt.query_map([&source_session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, Option<String>>(9)?,
            ))
        })?;
        let all: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        let target_index = all.iter().position(|row| row.0 == source_task_id);
        let Some(target_index) = target_index else {
            return Ok(None);
        };
        let history = &all[..=target_index];
        if history.iter().any(|row| IN_FLIGHT.contains(&row.4.as_str())) {
            return Ok(None);
        }

        let now = crate::stamp_now();
        let new_session_id = Uuid::new_v4().to_string();
        let name = fork_session_name(None, &task_name, &query);
        let mut copied_task_count = 0usize;
        let mut event_count = 0usize;
        let mut branched_task_id = String::new();

        // One commit, like the source: a half-forked session would be worse
        // than a refused one (`forks.py`'s try/rollback).
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO sessions (session_id, name, created_at, updated_at, workspace_id)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![new_session_id, name, now, now, workspace_id],
        )?;
        insert_history(
            &tx,
            history,
            &new_session_id,
            &mut copied_task_count,
            &mut event_count,
            &mut branched_task_id,
            task_id,
        )?;
        tx.commit()?;

        Ok(Some(ForkResult {
            session_id: new_session_id,
            name,
            task_id: branched_task_id,
            source_session_id,
            source_task_id,
            copied_task_count,
            event_count,
        }))
    }

    /// The session's context reading (`agent/usage.py`). `model_id` is the
    /// model the composer has selected: it decides the denominator even when
    /// the last turn ran on another model.
    pub fn session_context_usage(
        &self,
        session_id: &str,
        model_id: Option<&str>,
    ) -> rusqlite::Result<Option<ContextUsage>> {
        let tasks = self.list_tasks(Some(session_id))?;
        if tasks.is_empty() {
            return Ok(None);
        }
        // The newest task with a reading, scanning at most five back.
        let mut reading: Option<(String, i64, i64)> = None;
        for task in tasks.iter().rev().take(MAX_SCANNED_TASKS) {
            if let Some((input, output)) = self.last_usage_of_task(&task.task_id)? {
                reading = Some((task.task_id.clone(), input, output));
                break;
            }
        }
        let Some((reading_task_id, input_tokens, output_tokens)) = reading else {
            return Ok(None);
        };
        let used_tokens = input_tokens + output_tokens;

        let reading_task = tasks
            .iter()
            .find(|task| task.task_id == reading_task_id);
        let target_model_id = model_id
            .map(str::to_string)
            .or_else(|| {
                reading_task
                    .and_then(|task| task.model_id.clone())
            })
            .or_else(|| tasks.last().and_then(|task| task.model_id.clone()));
        let model: Option<(String, i64)> = match target_model_id.as_deref() {
            Some(id) if !id.is_empty() => self
                .conn
                .query_row(
                    "SELECT name, COALESCE(max_input_tokens, 0) FROM models WHERE model_id = ?1",
                    [id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
                )
                .optional()?,
            _ => None,
        };
        let (max_tokens, limit_source) = match model.as_ref().map(|(_, limit)| *limit) {
            Some(declared) if declared > 0 => (declared, "model"),
            _ => {
                // The loop's character budget folded back into tokens
                // (`_resolve_limit`'s "loop" branch).
                let tokens = DEFAULT_CONTEXT_CHAR_LIMIT / CHARS_PER_TOKEN;
                (tokens, "loop")
            }
        };
        let percent = if max_tokens > 0 {
            (used_tokens as f64 / max_tokens as f64 * 100.0 * 10.0).round() / 10.0
        } else {
            0.0
        };
        Ok(Some(ContextUsage {
            session_id: session_id.to_string(),
            model_id: target_model_id.filter(|id| !id.is_empty()),
            model_name: model.map(|(name, _)| name).unwrap_or_default(),
            input_tokens,
            output_tokens,
            used_tokens,
            max_tokens,
            limit_source: limit_source.to_string(),
            percent,
        }))
    }

    /// Token counts of the task's newest turn that reported any
    /// (`_usage_of_task`): the last `RECENT_RESPONSES` llm_response events,
    /// newest first, first one carrying a usage block wins.
    fn last_usage_of_task(&self, task_id: &str) -> rusqlite::Result<Option<(i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT data FROM events
             WHERE task_id = ?1 AND category = 'llm_response'
             ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![task_id, RECENT_RESPONSES as i64], |row| {
            row.get::<_, String>(0)
        })?;
        for data in rows {
            let data = data?;
            if let Some(counts) = usage_from_event_data(&data) {
                return Ok(Some(counts));
            }
        }
        Ok(None)
    }
}

/// The copy loop: each source task becomes a new task row, then its events are
/// copied under the new id (`forks.py`'s executemany, row by row because each
/// task needs its own select).
fn insert_history(
    tx: &rusqlite::Transaction<'_>,
    history: &[ForkRow],
    session_id: &str,
    copied: &mut usize,
    events_total: &mut usize,
    branched: &mut String,
    source_task_id: &str,
) -> rusqlite::Result<()> {
    let mut insert = tx.prepare(
        "INSERT INTO tasks (
            task_id, query, name, provider, status, created_at, updated_at,
            session_id, model_id, agent_id, result
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?;
    let mut copy = tx.prepare(
        "INSERT INTO events (
            event_id, task_id, timestamp, category, title, source, data, collapsed
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    let mut select = tx.prepare(
        "SELECT timestamp, category, title, source, data, collapsed
         FROM events WHERE task_id = ?1 ORDER BY id ASC",
    )?;
    for (old_task_id, query, name, provider, status, created_at, updated_at, model_id, agent_id, result) in history {
        let new_task_id = Uuid::new_v4().to_string();
        if old_task_id == source_task_id {
            *branched = new_task_id.clone();
        }
        // A copy is history, not work: a running/waiting copy would be picked
        // up by the startup recovery scan and run a second time.
        let status = if IN_FLIGHT.contains(&status.as_str()) {
            "stopped"
        } else {
            status.as_str()
        };
        insert.execute(rusqlite::params![
            new_task_id,
            query,
            name.clone().unwrap_or_default(),
            provider,
            status,
            created_at,
            updated_at,
            session_id,
            model_id,
            agent_id,
            result.clone().unwrap_or_default(),
        ])?;
        *copied += 1;
        let rows = select.query_map([old_task_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        for row in rows {
            let (timestamp, category, title, source, data, collapsed) = row?;
            copy.execute(rusqlite::params![
                Uuid::new_v4().to_string(),
                new_task_id,
                timestamp,
                category,
                title,
                source,
                data,
                collapsed,
            ])?;
            *events_total += 1;
        }
    }
    Ok(())
}

/// `_fork_session_name`: the caller's name, else the branch point's task name,
/// else the collapsed query, capped at 120 characters.
fn fork_session_name(explicit: Option<&str>, task_name: &str, query: &str) -> String {
    const MAX: usize = 120;
    if let Some(name) = explicit.map(str::trim).filter(|name| !name.is_empty()) {
        return name.chars().take(MAX).collect();
    }
    let label = task_name.trim();
    let label = if label.is_empty() {
        query.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        label.to_string()
    };
    let label = if label.is_empty() { "Fork" } else { &label };
    label.chars().take(MAX).collect()
}

/// The usage block of one `llm_response` event: the source reads
/// `(event.data or {}).get("raw_response")` and hands that to
/// `extract_token_usage` — the usage lives inside the provider's raw response,
/// not at the event's top level.
pub(crate) fn usage_from_event_data(data: &str) -> Option<(i64, i64)> {
    let value: Value = serde_json::from_str(data).ok()?;
    extract_token_usage(value.get("raw_response")?)
}

/// `extract_token_usage` (`agent/telemetry/usage.py`): map a response's usage
/// block onto input/output tokens, accepting both providers' spellings.
/// `None` when the payload carries no usage block at all — a compaction
/// summary, most likely, which must not read as zero.
fn extract_token_usage(value: &Value) -> Option<(i64, i64)> {
    let usage = value.get("usage")?;
    let usage = usage.as_object()?;
    let read = |keys: [&str; 2]| -> Option<i64> {
        keys.iter()
            .find_map(|key| usage.get(*key))
            .and_then(Value::as_i64)
    };
    let input = read(["prompt_tokens", "input_tokens"]);
    let output = read(["completion_tokens", "output_tokens"]);
    if input.is_none() && output.is_none() {
        return None;
    }
    Some((input.unwrap_or(0), output.unwrap_or(0)))
}
