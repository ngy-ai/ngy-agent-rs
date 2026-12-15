//! The task window's background run and running poll (ADR-100): the two pure
//! decisions the timer loop rests on — which statuses count as still running, and
//! when the loop has to keep going.

use crate::pages::tasks::runtime::{live_task_work, task_running_status};

#[test]
fn running_statuses_follow_the_source_set() {
    for status in [
        "running",
        "waiting",
        "pending",
        "in_progress",
        "processing",
        "started",
        "  Running ",
        "In  Progress",
    ] {
        assert!(task_running_status(status), "{status:?} is still in flight");
    }
    for status in ["success", "failed", "stopped", "reverted", "", "completed"] {
        assert!(!task_running_status(status), "{status:?} is settled");
    }
}

#[test]
fn the_poll_lives_while_own_run_or_selected_turn_is_in_flight() {
    assert!(live_task_work(true, None));
    assert!(live_task_work(true, Some("failed")));
    assert!(live_task_work(false, Some("running")));
    assert!(live_task_work(false, Some("waiting")));
    // Its own run finished and the selected turn settled: the one-second timer
    // stops instead of waking an idle window forever.
    assert!(!live_task_work(false, None));
    assert!(!live_task_work(false, Some("success")));
    assert!(!live_task_work(false, Some("stopped")));
}
