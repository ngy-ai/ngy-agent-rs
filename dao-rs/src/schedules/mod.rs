//! Scheduled task definitions and the runs they produced, from `dao/scheduled.py`.
//!
//! Two tables. `schedules` holds what should run and when ("0 9 * * *" plus the
//! prompt); `schedule_runs` holds one row per attempt, pointing at the session and
//! task the attempt created. The run row records only the **launch** outcome —
//! whether a task was created — while the task's own status is joined in when the
//! run is read, so "did this run succeed" is never a second copy that can disagree
//! with the task it describes.
//!
//! Read side: everything the page derives — `next_run_at`, `running`, the latest
//! run — is computed beside it (`routes/schedule_api.py::_schedule_response`),
//! because it is a question about now rather than about the row.
//!
//! Write side: the checks live here rather than in the window for the same reason
//! the read queries do — they are what the source decided, and `gen_schedule_write.py`
//! judges them by running the real routes. The GUI only collects strings and shows
//! the rejection; it does not re-decide what a valid cron or a known agent is.

mod write;

pub use write::*;

use std::fmt;

use chrono::{SecondsFormat, Utc};
use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;
use uuid::Uuid;

use crate::Store;

/// Launch outcomes of one run, from `dao/scheduled.py`.
pub const RUN_STARTED: &str = "started";
pub const RUN_FAILED: &str = "failed";
pub const RUN_SKIPPED: &str = "skipped";
pub const TRIGGER_CRON: &str = "cron";
pub const TRIGGER_MANUAL: &str = "manual";

/// One schedule definition, from `ScheduleEntity`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Schedule {
    pub schedule_id: String,
    /// Empty when unnamed, like the source's `name or ""`.
    pub name: String,
    /// Five-field cron expression, as stored (already whitespace-collapsed by the
    /// create form; a hand-edited row may not be).
    pub cron: String,
    pub prompt: String,
    pub agent_id: String,
    /// `None` uses the global default model.
    pub model_id: Option<String>,
    /// `None` means the task starts in no workspace.
    pub workspace_id: Option<String>,
    /// Empty follows the global confirmation mode; a value pins this schedule's
    /// runs. Nobody is present to answer a prompt, which is why it exists.
    pub permission_mode: String,
    /// Whether the scheduler may fire it.
    pub enabled: bool,
    /// Whether it fires more than once.
    pub recurring: bool,
    /// Minute marker of the last fire; empty when it never fired.
    pub last_fired: String,
    /// When it last fired; `None` when it never fired.
    pub last_run_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// One attempt to launch a schedule, from `ScheduleRunEntity`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScheduleRun {
    pub run_id: String,
    pub schedule_id: String,
    /// Name of the schedule **at read time**, joined rather than copied.
    pub schedule_name: String,
    /// `cron` or `manual`.
    pub trigger: String,
    /// Launch outcome: `started` / `failed` / `skipped`.
    pub status: String,
    /// Task the attempt created; empty when none.
    pub task_id: String,
    /// Session the task belongs to; empty when none.
    pub session_id: String,
    /// Joined task status; `None` when the task is gone (deleted or never created).
    pub task_status: Option<String>,
    /// Joined task query; `None` when the task is gone.
    pub task_query: Option<String>,
    /// Failure reason; empty when the launch started.
    pub error: String,
    pub created_at: String,
}

/// The fields one run record needs, from `ScheduleRunCreate`; the id and the
/// timestamp belong to the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleRunCreate {
    pub schedule_id: String,
    pub trigger: String,
    pub session_id: String,
    pub task_id: String,
    pub status: String,
    pub error: String,
}

/// The columns `_RUN_COLUMNS` selects, with the two joins that supply the name and
/// the task's state at read time.
const RUN_COLUMNS: &str = "
    r.run_id, r.schedule_id, r.trigger, r.session_id, r.task_id, r.status, r.error,
    r.created_at, s.name AS schedule_name, t.status AS task_status, t.query AS task_query
";

impl Store {
    /// Every schedule, oldest first (`list_schedules`).
    ///
    /// `created_at` is the order the page shows, and the id breaks ties: two
    /// schedules made in the same microsecond would otherwise shuffle between
    /// refreshes.
    pub fn list_schedules(&self) -> rusqlite::Result<Vec<Schedule>> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM schedules ORDER BY created_at ASC, schedule_id ASC")?;
        let rows = stmt.query_map([], schedule_from_row)?;
        rows.collect()
    }

    /// The lists the scheduler walks every tick; a paused one is not due, ever
    /// (`list_enabled_schedules`).
    pub fn list_enabled_schedules(&self) -> rusqlite::Result<Vec<Schedule>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM schedules WHERE enabled = 1 ORDER BY created_at ASC, schedule_id ASC",
        )?;
        let rows = stmt.query_map([], schedule_from_row)?;
        rows.collect()
    }

    /// Mark this minute as fired, or report that somebody already did
    /// (`claim_schedule_fire`).
    ///
    /// One conditional UPDATE instead of "read, then write": two ticks (or a tick
    /// and a restarting process) cannot both observe the old marker and both fire.
    pub fn claim_schedule_fire(
        &self,
        schedule_id: &str,
        minute_marker: &str,
    ) -> rusqlite::Result<bool> {
        let now = stamp_now();
        let changed = self.conn.execute(
            "UPDATE schedules
             SET last_fired = ?, last_run_at = ?, updated_at = ?
             WHERE schedule_id = ?
               AND (last_fired IS NULL OR last_fired != ?)",
            params![minute_marker, now, now, schedule_id, minute_marker],
        )?;
        Ok(changed > 0)
    }

    /// Write one attempt row and read it back with the joined name and task state
    /// (`create_schedule_run`).
    pub fn create_schedule_run(&self, draft: &ScheduleRunCreate) -> rusqlite::Result<ScheduleRun> {
        let run_id = Uuid::new_v4().to_string();
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO schedule_runs (
                 run_id, schedule_id, trigger, session_id, task_id, status, error, created_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                run_id,
                draft.schedule_id,
                draft.trigger,
                draft.session_id,
                draft.task_id,
                draft.status,
                draft.error,
                now,
            ],
        )?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {RUN_COLUMNS}
             FROM schedule_runs r
             LEFT JOIN schedules s ON s.schedule_id = r.schedule_id
             LEFT JOIN tasks t ON t.task_id = r.task_id AND r.task_id != ''
             WHERE r.run_id = ?"
        ))?;
        let mut rows = stmt.query((run_id,))?;
        match rows.next()? {
            Some(row) => run_from_row(row),
            None => Err(rusqlite::Error::QueryReturnedNoRows),
        }
    }

    /// The runs of one schedule, newest first, at most `limit` of them.
    ///
    /// `max(1, int(limit))` is in the source because the route lets the caller ask
    /// for a page size and zero would mean "no rows", which the page cannot render.
    pub fn list_schedule_runs(
        &self,
        schedule_id: &str,
        limit: i64,
    ) -> rusqlite::Result<Vec<ScheduleRun>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {RUN_COLUMNS}
             FROM schedule_runs r
             LEFT JOIN schedules s ON s.schedule_id = r.schedule_id
             LEFT JOIN tasks t ON t.task_id = r.task_id AND r.task_id != ''
             WHERE r.schedule_id = ?
             ORDER BY r.created_at DESC
             LIMIT ?"
        ))?;
        let rows = stmt.query_map((schedule_id, limit.max(1)), run_from_row)?;
        rows.collect()
    }

    /// Runs whose task is still in flight: what "running now" is made of.
    ///
    /// `waiting` counts — a task parked on a confirmation is still running, and
    /// hiding it would hide exactly the run that needs a human note: the joins are
    /// inner, so a run whose task or schedule is gone never appears here.
    pub fn list_running_schedule_runs(&self) -> rusqlite::Result<Vec<ScheduleRun>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {RUN_COLUMNS}
             FROM schedule_runs r
             JOIN tasks t ON t.task_id = r.task_id
             JOIN schedules s ON s.schedule_id = r.schedule_id
             WHERE r.status = ? AND t.status IN ('running', 'waiting')
             ORDER BY r.created_at ASC"
        ))?;
        let rows = stmt.query_map(("started",), run_from_row)?;
        rows.collect()
    }

    /// Whether this schedule already has a task in flight.
    pub fn has_active_schedule_run(&self, schedule_id: &str) -> rusqlite::Result<bool> {
        let mut stmt = self.conn.prepare(
            "SELECT 1
             FROM schedule_runs r
             JOIN tasks t ON t.task_id = r.task_id
             WHERE r.schedule_id = ? AND r.status = ? AND t.status IN ('running', 'waiting')
             LIMIT 1",
        )?;
        let mut rows = stmt.query((schedule_id, "started"))?;
        Ok(rows.next()?.is_some())
    }

    /// What `POST /api/schedules/{id}/run` would do, decided without doing any of it.
    ///
    /// The source's order is the contract: **skip if a run is in flight, open a
    /// session, then ask `launch_task` whether the ids still resolve.** The middle
    /// two are a write and a thread; this window has neither, so it answers the part
    /// that is only reads — and that part is the one an operator never sees until it
    /// is too late. A schedule pointing at a deleted model fails at 09:00, unattended,
    /// and the only record is a `failed` run row nobody is watching.
    ///
    /// Every sentence below is `launch_task`'s own, in its own order: the length
    /// check first, then agent, model, provider. `Ready` means "all of it passed;
    /// the only thing missing is an executor", which is exactly what the desktop
    /// window does not have (ADR-041) — so the page stays silent in that case instead
    /// of offering a button that cannot keep its promise.
    pub fn plan_manual_run(&self, schedule: &Schedule) -> rusqlite::Result<ManualRunPlan> {
        if self.has_active_schedule_run(&schedule.schedule_id)? {
            return Ok(ManualRunPlan::Skipped {
                error: RUN_IN_FLIGHT_ERROR.to_string(),
            });
        }
        let length = schedule.prompt.chars().count();
        if length > MAX_SCHEDULE_PROMPT_CHARS {
            return blocked(format!(
                "Query is too long: {length} characters, the limit is {MAX_SCHEDULE_PROMPT_CHARS}."
            ));
        }
        let agent_id = schedule.agent_id.trim();
        if agent_id.is_empty() {
            return blocked("Agent id is required.");
        }
        if !self.row_exists("SELECT 1 FROM agents WHERE agent_id = ?", agent_id)? {
            return blocked("Agent not found.");
        }
        // An unset model is not "the provider default" here, whatever both forms call
        // the empty option: `launch_task` refuses a blank id outright, so a schedule
        // saved that way fails on every fire. Saying so on the card is the whole point
        // of this function.
        let model_id = schedule.model_id.as_deref().unwrap_or("").trim();
        if model_id.is_empty() {
            return blocked("Model id is required.");
        }
        let provider_id: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT provider_id FROM models WHERE model_id = ?",
                [model_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(provider_id) = provider_id else {
            return blocked("Model not found.");
        };
        let provider_id = provider_id.unwrap_or_default().trim().to_string();
        if provider_id.is_empty() {
            return blocked("Model has no provider.");
        }
        if !self.row_exists(
            "SELECT 1 FROM providers WHERE provider_id = ?",
            &provider_id,
        )? {
            return blocked(format!("Provider {provider_id} not found."));
        }
        Ok(ManualRunPlan::Ready {
            agent_id: agent_id.to_string(),
            model_id: model_id.to_string(),
            provider_id,
        })
    }

    /// One definition by id, or `None` when it is gone (`get_schedule`).
    pub fn get_schedule(&self, schedule_id: &str) -> rusqlite::Result<Option<Schedule>> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM schedules WHERE schedule_id = ?")?;
        let mut rows = stmt.query((schedule_id,))?;
        match rows.next()? {
            Some(row) => Ok(Some(schedule_from_row(row)?)),
            None => Ok(None),
        }
    }

    /// Write one definition, with the id and both timestamps the store owns.
    ///
    /// `last_fired` / `last_run_at` are written as NULL on purpose: the scheduler
    /// owns those, and a newly created schedule has never fired. Filling them here
    /// would make the first tick think it had already run this minute.
    pub fn create_schedule(&self, draft: &NewSchedule) -> rusqlite::Result<Schedule> {
        let schedule_id = Uuid::new_v4().to_string();
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO schedules (
                 schedule_id, name, cron, prompt, agent_id, model_id, workspace_id,
                 permission_mode, enabled, recurring, last_fired, last_run_at,
                 created_at, updated_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL, ?, ?)",
            params![
                schedule_id,
                draft.name,
                draft.cron,
                draft.prompt,
                draft.agent_id,
                draft.model_id,
                draft.workspace_id,
                draft.permission_mode,
                if draft.enabled { 1 } else { 0 },
                if draft.recurring { 1 } else { 0 },
                now,
                now,
            ],
        )?;
        self.get_schedule(&schedule_id)?
            .ok_or_else(|| rusqlite::Error::QueryReturnedNoRows)
    }

    /// Rewrite the fields a patch names; `None` when the schedule does not exist.
    ///
    /// The three patch states are load-bearing: `Unset` leaves a column alone,
    /// `Null` is a real value (detach the model), and `Value` replaces it. A
    /// `NULL` sent for `cron`/`prompt`/`enabled` is rejected by the checker before
    /// this runs, so it can never reach the SQL.
    pub fn update_schedule(
        &self,
        schedule_id: &str,
        patch: &SchedulePatch,
    ) -> rusqlite::Result<Option<Schedule>> {
        if self.get_schedule(schedule_id)?.is_none() {
            return Ok(None);
        }
        let mut assignments = vec!["updated_at = ?".to_string()];
        let mut values: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(stamp_now())];
        let mut set_text = |column: &str, value: &Patch<String>| {
            if let Patch::Value(value) = value {
                assignments.push(format!("{column} = ?"));
                values.push(rusqlite::types::Value::Text(value.clone()));
            }
        };
        set_text("name", &patch.name);
        set_text("cron", &patch.cron);
        set_text("prompt", &patch.prompt);
        set_text("agent_id", &patch.agent_id);
        set_text("permission_mode", &patch.permission_mode);
        if let Patch::Null | Patch::Value(_) = &patch.model_id {
            let value = match &patch.model_id {
                Patch::Value(Some(text)) => rusqlite::types::Value::Text(text.clone()),
                _ => rusqlite::types::Value::Null,
            };
            assignments.push("model_id = ?".to_string());
            values.push(value);
        }
        if let Patch::Null | Patch::Value(_) = &patch.workspace_id {
            let value = match &patch.workspace_id {
                Patch::Value(Some(text)) => rusqlite::types::Value::Text(text.clone()),
                _ => rusqlite::types::Value::Null,
            };
            assignments.push("workspace_id = ?".to_string());
            values.push(value);
        }
        for (column, value) in [("enabled", &patch.enabled), ("recurring", &patch.recurring)] {
            if let Patch::Value(flag) = value {
                assignments.push(format!("{column} = ?"));
                values.push(rusqlite::types::Value::Integer(if *flag { 1 } else { 0 }));
            }
        }
        values.push(rusqlite::types::Value::Text(schedule_id.to_string()));
        self.conn.execute(
            &format!(
                "UPDATE schedules SET {} WHERE schedule_id = ?",
                assignments.join(", ")
            ),
            rusqlite::params_from_iter(values),
        )?;
        self.get_schedule(schedule_id)
    }

    /// The pause switch: the one-field update the page's button sends.
    ///
    /// Returns `false` when the schedule is gone, which is the route's 404 rather
    /// than a silent success.
    pub fn set_schedule_enabled(&self, schedule_id: &str, enabled: bool) -> rusqlite::Result<bool> {
        let changed = self.conn.execute(
            "UPDATE schedules SET enabled = ?, updated_at = ? WHERE schedule_id = ?",
            params![if enabled { 1 } else { 0 }, stamp_now(), schedule_id],
        )?;
        Ok(changed > 0)
    }

    /// Delete the definition and its runs; the tasks those runs started stay.
    ///
    /// The tasks are the record of what happened, so deleting the schedule is a
    /// decision about the future, not permission to erase the past.
    pub fn delete_schedule(&self, schedule_id: &str) -> rusqlite::Result<bool> {
        self.conn.execute(
            "DELETE FROM schedule_runs WHERE schedule_id = ?",
            (schedule_id,),
        )?;
        let changed = self.conn.execute(
            "DELETE FROM schedules WHERE schedule_id = ?",
            (schedule_id,),
        )?;
        Ok(changed > 0)
    }

    fn row_exists(&self, sql: &str, id: &str) -> rusqlite::Result<bool> {
        let mut stmt = self.conn.prepare_cached(sql)?;
        let mut rows = stmt.query((id,))?;
        Ok(rows.next()?.is_some())
    }
}

/// What a manual trigger would do, short of doing it (`plan_manual_run`).
///
/// The three variants are the source's three run statuses, one rung earlier:
/// `Skipped` is the `skipped` row, `Blocked` is the `failed` one with its reason,
/// and `Ready` is the `started` one — except that nothing starts, because the
/// window has no executor (ADR-041).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManualRunPlan {
    /// A previous run's task is still `running`/`waiting`: the trigger would record
    /// a skipped attempt instead of launching a second one.
    Skipped { error: String },
    /// `launch_task` would refuse before creating a task; `error` is its sentence,
    /// which is also what the run history would show.
    Blocked { error: String },
    /// Every reference resolves. An executor could start it; this window cannot.
    Ready {
        agent_id: String,
        model_id: String,
        provider_id: String,
    },
}

/// `fire_schedule`'s skip sentence, verbatim.
pub const RUN_IN_FLIGHT_ERROR: &str =
    "The previous run is still in flight; this one was skipped.";

impl ManualRunPlan {
    /// The sentence a card should print, if any.
    ///
    /// `Skipped` stays silent on purpose: a run in flight is already a badge on the
    /// card, and "the previous one is still going" is not a failure to warn about.
    /// `Ready` has nothing to say either. Only `Blocked` is a sentence an operator
    /// should read *before* the clock fires, not after.
    pub fn blocker(&self) -> Option<&str> {
        match self {
            Self::Blocked { error } => Some(error),
            Self::Skipped { .. } | Self::Ready { .. } => None,
        }
    }
}

/// One `Blocked` answer without repeating the wrapping five times.
fn blocked(error: impl Into<String>) -> rusqlite::Result<ManualRunPlan> {
    Ok(ManualRunPlan::Blocked {
        error: error.into(),
    })
}

/// The agent a blank form falls back to (`agent/modes.py::DEFAULT_MODE`).
pub const DEFAULT_AGENT_ID: &str = "build";

/// Every run hands its prompt to the agent as a task query, which is capped like
/// any other message (`commons/limits.py::MAX_MESSAGE_CHARS`). Refusing an overlong
/// one while the form is open beats failing unattended on every fire.
pub const MAX_SCHEDULE_PROMPT_CHARS: usize = 8000;
/// A derived name is a label, not a summary: the prompt's first line, cut short.
pub const SCHEDULE_NAME_CHARS: usize = 40;
/// The spellings the pin accepts, in the order the error message lists them.
pub const PERMISSION_MODES: [&str; 3] = ["ask", "auto_approve", "deny_all"];

/// `datetime.now(UTC).isoformat()`, with the same microsecond precision the Python
/// store writes, so a mixed database has one timestamp shape.
fn stamp_now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Micros, false)
}

fn schedule_from_row(row: &Row) -> rusqlite::Result<Schedule> {
    let name: Option<String> = row.get("name")?;
    let permission_mode: Option<String> = row.get("permission_mode")?;
    let last_fired: Option<String> = row.get("last_fired")?;
    Ok(Schedule {
        schedule_id: row.get("schedule_id")?,
        name: name.unwrap_or_default(),
        cron: row.get("cron")?,
        prompt: row.get("prompt")?,
        agent_id: row.get("agent_id")?,
        model_id: row.get("model_id")?,
        workspace_id: row.get("workspace_id")?,
        permission_mode: permission_mode.unwrap_or_default(),
        // `bool(row["enabled"])`: integer 0 is false, and so is a NULL that a
        // hand-edited row left behind.
        enabled: row.get::<_, Option<i64>>("enabled")?.unwrap_or(0) != 0,
        recurring: row.get::<_, Option<i64>>("recurring")?.unwrap_or(0) != 0,
        last_fired: last_fired.unwrap_or_default(),
        last_run_at: row.get("last_run_at")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn run_from_row(row: &Row) -> rusqlite::Result<ScheduleRun> {
    let schedule_name: Option<String> = row.get("schedule_name")?;
    let task_id: Option<String> = row.get("task_id")?;
    let session_id: Option<String> = row.get("session_id")?;
    let error: Option<String> = row.get("error")?;
    Ok(ScheduleRun {
        run_id: row.get("run_id")?,
        schedule_id: row.get("schedule_id")?,
        schedule_name: schedule_name.unwrap_or_default(),
        trigger: row.get("trigger")?,
        status: row.get("status")?,
        task_id: task_id.unwrap_or_default(),
        session_id: session_id.unwrap_or_default(),
        task_status: row.get("task_status")?,
        task_query: row.get("task_query")?,
        error: error.unwrap_or_default(),
        created_at: row.get("created_at")?,
    })
}
