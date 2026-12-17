//! The schedule clock and one-shot firing, from
//! `agent/runtime/scheduling/{loop,runner}.py` (ADR-211).
//!
//! `tick` asks which enabled schedules match this minute and claims each one
//! atomically; `fire_schedule` turns one claimed schedule into a session, a task
//! and a run row. The task itself is returned as a [`PreparedTask`] so the caller
//! decides where it runs: the window spawns it on a background thread, tests
//! script the provider.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{Local, NaiveDateTime};
use dao_rs::{
    Patch, RUN_FAILED, RUN_SKIPPED, RUN_STARTED, Schedule, SchedulePatch, ScheduleRun,
    ScheduleRunCreate, Store, TRIGGER_CRON,
};

use crate::launch::{LaunchRequest, PreparedTask, prepare_launch};

/// `fire_schedule`'s skip sentence, verbatim (shared with `plan_manual_run`).
pub use dao_rs::RUN_IN_FLIGHT_ERROR;

/// One fire at a time: the guard ("is a previous run still in flight") and the
/// session+task pair it protects have to be decided together. The source keeps a
/// module-level `_FIRE_LOCK` for the same reason.
static FIRE_LOCK: Mutex<()> = Mutex::new(());

/// What one fire produced: the run record and, when the launch succeeded, the
/// prepared task the caller has to run.
pub struct FiredSchedule {
    pub run: ScheduleRun,
    pub prepared: Option<PreparedTask>,
}

/// The readable placeholder title for the run's session (`_session_name`).
///
/// The naming thread renames the session from the task's answer anyway; this is
/// what the sidebar shows until then.
pub fn session_name(schedule: &Schedule, at: NaiveDateTime) -> String {
    let collapse = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut label = collapse(&schedule.name);
    if label.is_empty() {
        label = collapse(&schedule.prompt).chars().take(40).collect();
    }
    if label.is_empty() {
        label = "Scheduled run".to_string();
    }
    format!("{} {}", label, at.format("%m-%d %H:%M"))
}

fn store_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Run one schedule now and record the attempt; never fails for a bad reference.
///
/// A schedule that points at a deleted model must not stop the scheduler, and it
/// must not disappear silently either: both cases land in the run history.
pub fn fire_schedule(
    store: &Store,
    schedule: &Schedule,
    trigger: &str,
) -> Result<FiredSchedule, String> {
    let _guard = FIRE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    fire_locked(store, schedule, trigger)
}

fn fire_locked(store: &Store, schedule: &Schedule, trigger: &str) -> Result<FiredSchedule, String> {
    let schedule_id = schedule.schedule_id.clone();
    if store
        .has_active_schedule_run(&schedule_id)
        .map_err(store_error)?
    {
        let run = store
            .create_schedule_run(&ScheduleRunCreate {
                schedule_id,
                trigger: trigger.to_string(),
                session_id: String::new(),
                task_id: String::new(),
                status: RUN_SKIPPED.to_string(),
                error: RUN_IN_FLIGHT_ERROR.to_string(),
            })
            .map_err(store_error)?;
        return Ok(FiredSchedule {
            run,
            prepared: None,
        });
    }

    // A workspace deleted since the schedule was written must not leave a
    // dangling id on the new session; the run simply happens without one.
    let mut workspace_id = schedule.workspace_id.clone().filter(|id| !id.is_empty());
    if let Some(id) = workspace_id.as_deref()
        && store.get_workspace(id).map_err(store_error)?.is_none()
    {
        workspace_id = None;
    }
    let name = session_name(schedule, Local::now().naive_local());
    let session = store
        .create_session(Some(&name), workspace_id.as_deref())
        .map_err(store_error)?;
    let session_id = session.session_id;

    let permission_mode = if schedule.permission_mode.is_empty() {
        None
    } else {
        Some(schedule.permission_mode.clone())
    };
    let request = LaunchRequest {
        query: schedule.prompt.clone(),
        images: Vec::new(),
        session_id: Some(session_id.clone()),
        model_id: schedule.model_id.clone(),
        agent_id: Some(schedule.agent_id.clone()),
        permission_mode,
    };

    match prepare_launch(store, &request) {
        Err(error) => {
            let run = store
                .create_schedule_run(&ScheduleRunCreate {
                    schedule_id,
                    trigger: trigger.to_string(),
                    session_id,
                    task_id: String::new(),
                    status: RUN_FAILED.to_string(),
                    error: error.detail,
                })
                .map_err(store_error)?;
            Ok(FiredSchedule {
                run,
                prepared: None,
            })
        }
        Ok(prepared) => {
            let task_id = prepared.task_id.clone();
            let run = store
                .create_schedule_run(&ScheduleRunCreate {
                    schedule_id: schedule_id.clone(),
                    trigger: trigger.to_string(),
                    session_id,
                    task_id,
                    status: RUN_STARTED.to_string(),
                    error: String::new(),
                })
                .map_err(store_error)?;
            if !schedule.recurring {
                // A one-shot schedule has done its job; pausing it keeps the
                // record without arranging a second run.
                let patch = SchedulePatch {
                    enabled: Patch::Value(false),
                    ..SchedulePatch::default()
                };
                store
                    .update_schedule(&schedule_id, &patch)
                    .map_err(store_error)?;
            }
            Ok(FiredSchedule {
                run,
                prepared: Some(prepared),
            })
        }
    }
}

/// Fire every schedule due at `now`; returns the runs it created (`tick`).
///
/// `now` is injectable so a test can ask "what happens at 09:00" without waiting
/// for 09:00, and it is naive local time - the same clock the cron expression is
/// written against.
pub fn tick(store: &Store, now: &NaiveDateTime) -> Result<Vec<FiredSchedule>, String> {
    let marker = now.format("%Y-%m-%d %H:%M").to_string();
    let mut fired = Vec::new();

    for schedule in store.list_enabled_schedules().map_err(store_error)? {
        // A row already handled this minute (another tick, or the same minute
        // after a restart) is not due again.
        if schedule.last_fired == marker {
            continue;
        }
        match cron_rs::matches(&schedule.cron, now) {
            Ok(true) => {}
            // The write path refuses invalid expressions, so this is a
            // hand-edited row: skipping it keeps the other schedules firing.
            Ok(false) | Err(_) => continue,
        }
        if !store
            .claim_schedule_fire(&schedule.schedule_id, &marker)
            .map_err(store_error)?
        {
            continue;
        }
        fired.push(fire_schedule(store, &schedule, TRIGGER_CRON)?);
    }
    Ok(fired)
}

/// Run one fired task on its own thread with its own connection.
///
/// The task gets a fresh `PromptBroker`; the runner registers it under the task
/// id, so a window that selects this task can answer a confirmation. With no
/// window answering, `ask` waits out its timeout and fails closed - the same
/// shape as the source's unattended runner.
pub fn spawn_scheduled_run(
    database: PathBuf,
    prepared: PreparedTask,
    provider_override: Option<Arc<dyn crate::provider::ChatProvider>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let store = match Store::open(&database) {
            Ok(store) => store,
            Err(error) => {
                eprintln!("[scheduler] could not open the database: {error}");
                return;
            }
        };
        let store = Arc::new(Mutex::new(store));
        let broker = Arc::new(crate::prompts::PromptBroker::new());
        let _ = crate::runner::run_prepared_task_with_broker(
            store,
            prepared,
            provider_override,
            Some(broker),
        );
    })
}
