//! Process-wide cooperative stop flags, from `commons/state.py`'s task stop
//! registry and `routes/task_api.py::stop_task`.
//!
//! A stop is cooperative: the ReAct loop polls its flag at a step boundary,
//! and a model request already in flight only notices when it returns. What
//! the click must do is visible immediately — settle the row to `stopped` on
//! the spot (a later worker cannot flip it back) and set the flag of whoever
//! owns the thread. This registry is what lets a caller that only knows the
//! task id — the window's stop button, or the truncation that replaces a turn
//! — reach that flag.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use dao_rs::{Store, TaskFinish};

fn registry() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `register_task_stop`: publish the flag a run polls under its task id.
pub fn register_task_stop(task_id: &str, cancel: Arc<AtomicBool>) {
    if let Ok(mut entries) = registry().lock() {
        entries.insert(task_id.to_string(), cancel);
    }
}

/// Remove the registration when the run ends (or a prepared task is dropped
/// without running). A newer run of the same task id may have registered its
/// own flag meanwhile, so only the flag that is still stored is removed.
pub fn unregister_task_stop(task_id: &str, cancel: &Arc<AtomicBool>) {
    if let Ok(mut entries) = registry().lock() {
        let same = entries
            .get(task_id)
            .is_some_and(|stored| Arc::ptr_eq(stored, cancel));
        if same {
            entries.remove(task_id);
        }
    }
}

/// `signal_task_stop`: set the flag when this process has a live run for the
/// task; `false` when no thread is registered under that id.
pub fn signal_task_stop(task_id: &str) -> bool {
    let flag = registry()
        .lock()
        .ok()
        .and_then(|entries| entries.get(task_id).cloned());
    match flag {
        Some(flag) => {
            flag.store(true, Ordering::SeqCst);
            true
        }
        None => false,
    }
}

/// `is_task_active`: whether this process has a live thread for the task.
pub fn is_task_active(task_id: &str) -> bool {
    registry()
        .lock()
        .map(|entries| entries.contains_key(task_id))
        .unwrap_or(false)
}

/// `clear_task_stop`: drop the registration regardless of which flag is stored.
pub fn clear_task_stop(task_id: &str) {
    if let Ok(mut entries) = registry().lock() {
        entries.remove(task_id);
    }
}

/// The settled statuses a stop request has nothing left to do for
/// (`routes/task_api.py::_SETTLED_STATUSES`).
fn settled(status: &str) -> bool {
    let normalized = status
        .trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_");
    matches!(
        normalized.as_str(),
        "success" | "failed" | "stopped" | "reverted"
    )
}

/// `POST /api/tasks/{task_id}/stop`: signal the run, settle the row on the
/// spot, and publish the new status. `Ok(true)` when this click settled the
/// task, `Ok(false)` when it was already settled, and `Err("Task not found.")`
/// when the row does not exist.
pub fn stop_task(store: &Store, task_id: &str) -> Result<bool, String> {
    let task = store
        .read_task(task_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Task not found.".to_string())?;
    if settled(&task.status) {
        return Ok(false);
    }
    signal_task_stop(task_id);
    store
        .finish_task(
            task_id,
            &TaskFinish {
                success: false,
                result: None,
                status: Some("stopped".to_string()),
            },
        )
        .map_err(|error| error.to_string())?;
    if let Ok(Some(status)) = store.task_status(task_id) {
        crate::live::publish_task_status(task_id, &status);
    }
    Ok(true)
}
