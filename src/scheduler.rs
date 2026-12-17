//! The schedule clock (ADR-211): a two-second loop that fires due schedules,
//! runs their tasks on their own threads, and refreshes the pages that show them.
//!
//! The source starts the same clock with the server process and stops it on
//! shutdown (`agent/runtime/scheduling/loop.py`); here it lives as long as the
//! window that owns the database. The claim in `schedules.last_fired` is what
//! makes a restart inside the same minute safe either way.

use std::path::Path;
use std::time::Duration;

use crate::*;

/// The source's `POLL_SECONDS`: minute-granularity schedules are never late by
/// more than this, and an idle window wakes twice a second.
pub(crate) const SCHEDULER_POLL_INTERVAL: Duration = Duration::from_millis(2000);

struct SchedulerTick {
    fired: usize,
    active: bool,
    error: Option<String>,
}

/// One tick on a background thread: open a connection, fire what is due, and
/// start a thread for every launched task.
fn tick_database(path: &Path) -> SchedulerTick {
    let store = match dao_rs::Store::open(path) {
        Ok(store) => store,
        Err(error) => {
            return SchedulerTick {
                fired: 0,
                active: false,
                error: Some(error.to_string()),
            };
        }
    };
    let now = Local::now().naive_local();
    let fired = match agent_rs::scheduling::tick(&store, &now) {
        Ok(fired) => fired,
        Err(error) => {
            return SchedulerTick {
                fired: 0,
                active: false,
                error: Some(error),
            };
        }
    };
    let count = fired.len();
    for item in fired {
        if let Some(prepared) = item.prepared {
            agent_rs::scheduling::spawn_scheduled_run(path.to_path_buf(), prepared, None);
        }
    }
    let active = store
        .list_running_schedule_runs()
        .map(|runs| !runs.is_empty())
        .unwrap_or(false);
    SchedulerTick {
        fired: count,
        active,
        error: None,
    }
}

impl Shell {
    /// Start the schedule clock once the window has a database.
    pub(crate) fn start_scheduler(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(SCHEDULER_POLL_INTERVAL)
                    .await;
                if this.upgrade().is_none() {
                    break;
                }
                let path = database_path();
                let tick = cx
                    .background_executor()
                    .spawn(async move { tick_database(&path) })
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        // `was_active` catches the tick that happens after the
                        // last scheduled run settled: the fresh read says "no
                        // runs", but the page still shows the old `running`.
                        let was_active = !this.data.running_runs.is_empty();
                        if tick.fired > 0 || tick.active || was_active {
                            let _ = this.reload_schedules();
                            let _ = this.reload_console();
                            this.refresh_selected_events();
                            cx.notify();
                        }
                        if let Some(error) = tick.error {
                            this.schedule_write_error = Some(error);
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// `POST /api/schedules/{id}/run`: fire the schedule immediately, whether or
    /// not it is paused, and start the task it created.
    pub(crate) fn run_schedule_now(&mut self, schedule_id: String, cx: &mut Context<Self>) {
        self.selected_schedule = Some(schedule_id.clone());
        let outcome = match self.store.as_ref() {
            Some(store) => match store.get_schedule(&schedule_id) {
                Ok(Some(schedule)) => {
                    agent_rs::scheduling::fire_schedule(store, &schedule, dao_rs::TRIGGER_MANUAL)
                }
                Ok(None) => Err("Scheduled task not found.".to_string()),
                Err(error) => Err(error.to_string()),
            },
            None => Err("Scheduled task not found.".to_string()),
        };
        match outcome {
            Ok(fired) => {
                self.schedule_write_error = None;
                if let Some(prepared) = fired.prepared {
                    agent_rs::scheduling::spawn_scheduled_run(database_path(), prepared, None);
                }
            }
            Err(error) => self.schedule_write_error = Some(error),
        }
        let _ = self.reload_schedules();
        if self.schedule_write_error.is_none() {
            let _ = self.reload_console();
        }
        cx.notify();
    }
}
