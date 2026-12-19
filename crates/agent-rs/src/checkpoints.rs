//! Task checkpoint facade for the window and task routes, from
//! `agent/checkpoints/store.py`, `agent/runtime/config.py` and
//! `routes/task_api.py` (`changes` / `diff` / `revert` / edit-replay truncation).
//!
//! The pure git history lives in `checkpoint-rs`. This layer resolves a task to
//! its workspace through its session, writes the `Task reverted` debug event,
//! updates the task status only after a clean complete undo, and truncates a
//! session from a turn before an edited or replayed task is launched again.

use std::path::Path;

use checkpoint_rs::{Change, CheckpointStore, RevertResult};
use dao_rs::{NewEvent, Store, Task};
use serde_json::{Map, Value, json};

use crate::jsonutil::dumps;

/// What `GET /api/tasks/{id}/changes` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskChanges {
    pub task_id: String,
    pub available: bool,
    pub reason: String,
    pub files: Vec<Change>,
}

impl TaskChanges {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("task_id".to_string(), json!(self.task_id));
        map.insert("available".to_string(), json!(self.available));
        map.insert("reason".to_string(), json!(self.reason));
        map.insert(
            "files".to_string(),
            Value::Array(self.files.iter().map(Change::to_value).collect()),
        );
        Value::Object(map)
    }
}

/// What the per-file diff endpoint answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskChangeDiff {
    pub task_id: String,
    pub path: String,
    pub diff: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl TaskChangeDiff {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("task_id".to_string(), json!(self.task_id));
        map.insert("path".to_string(), json!(self.path));
        map.insert("diff".to_string(), json!(self.diff));
        map.insert(
            "before".to_string(),
            self.before
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        map.insert(
            "after".to_string(),
            self.after.clone().map(Value::String).unwrap_or(Value::Null),
        );
        Value::Object(map)
    }
}

/// What the revert endpoint answers: the per-file result plus the final status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevertTaskResult {
    pub task_id: String,
    pub result: RevertResult,
    pub status: String,
}

impl RevertTaskResult {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("task_id".to_string(), json!(self.task_id));
        map.insert("restored".to_string(), json!(self.result.restored));
        map.insert("conflicts".to_string(), json!(self.result.conflicts));
        map.insert("skipped".to_string(), json!(self.result.skipped));
        map.insert("clean".to_string(), json!(self.result.clean()));
        map.insert("status".to_string(), json!(self.status));
        Value::Object(map)
    }
}

/// What replacing a turn with an edited or re-run version did to its session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TruncateOutcome {
    pub deleted: bool,
    pub blocked: Vec<String>,
    pub removed: Vec<String>,
}

/// The `/changes` payload for one task.
pub fn task_changes(store: &Store, task_id: &str) -> Result<TaskChanges, String> {
    task_changes_in(store, task_id, None)
}

/// Same with an explicit checkpoint repository root (tests / embedding).
pub fn task_changes_in(
    store: &Store,
    task_id: &str,
    root: Option<&Path>,
) -> Result<TaskChanges, String> {
    let trace = task_record(store, task_id)?;
    let Some(checkpoint) = store_for_task_in(store, &trace, task_id, root) else {
        return Ok(TaskChanges {
            task_id: task_id.to_string(),
            available: false,
            reason: "Checkpointing is disabled for this run.".to_string(),
            files: Vec::new(),
        });
    };
    if !checkpoint.enable() {
        let error = checkpoint.unavailable_reason();
        let reason = if error.is_empty() {
            "Checkpointing is unavailable.".to_string()
        } else {
            error
        };
        return Ok(TaskChanges {
            task_id: task_id.to_string(),
            available: false,
            reason,
            files: Vec::new(),
        });
    }
    Ok(TaskChanges {
        task_id: task_id.to_string(),
        available: true,
        reason: String::new(),
        files: checkpoint.changes(task_id),
    })
}

/// One file's diff and full texts for the changes dialog.
pub fn task_change_diff(
    store: &Store,
    task_id: &str,
    path: &str,
) -> Result<TaskChangeDiff, String> {
    task_change_diff_in(store, task_id, path, None)
}

pub fn task_change_diff_in(
    store: &Store,
    task_id: &str,
    path: &str,
    root: Option<&Path>,
) -> Result<TaskChangeDiff, String> {
    let checkpoint = undo_store_in(store, task_id, root)?;
    let sides = checkpoint.sides(task_id, path);
    let diff = checkpoint.diff(task_id, path);
    Ok(TaskChangeDiff {
        task_id: task_id.to_string(),
        path: path.to_string(),
        diff,
        before: sides.before,
        after: sides.after,
    })
}

/// Undo all (or selected) files and record `Task reverted`.
pub fn revert_task(
    store: &Store,
    task_id: &str,
    paths: Option<&[String]>,
    force: bool,
) -> Result<RevertTaskResult, String> {
    revert_task_in(store, task_id, paths, force, None)
}

pub fn revert_task_in(
    store: &Store,
    task_id: &str,
    paths: Option<&[String]>,
    force: bool,
    root: Option<&Path>,
) -> Result<RevertTaskResult, String> {
    let checkpoint = undo_store_in(store, task_id, root)?;
    let result = checkpoint.revert(task_id, paths, force);
    let event_data = revert_event_value(task_id, &result);
    let event = NewEvent::new(task_id, "debug", "Task reverted", dumps(&event_data), true);
    if store.append_event(&event).is_ok() {
        crate::live::publish_task_event(task_id, &event.event_id);
    }
    let completed =
        !result.restored.is_empty() && result.clean() && checkpoint.changes(task_id).is_empty();
    if completed {
        store
            .update_task_status(task_id, "reverted")
            .map_err(|error| error.to_string())?;
    }
    let status = if completed {
        "reverted".to_string()
    } else {
        store
            .task_status(task_id)
            .map_err(|error| error.to_string())?
            .unwrap_or_default()
    };
    if !status.is_empty() {
        crate::live::publish_task_status(task_id, &status);
    }
    Ok(RevertTaskResult {
        task_id: task_id.to_string(),
        result,
        status,
    })
}

fn revert_event_value(task_id: &str, result: &RevertResult) -> Value {
    let mut map = Map::new();
    map.insert("task_id".to_string(), json!(task_id));
    map.insert("restored".to_string(), json!(result.restored));
    map.insert("conflicts".to_string(), json!(result.conflicts));
    map.insert("skipped".to_string(), json!(result.skipped));
    map.insert("clean".to_string(), json!(result.clean()));
    Value::Object(map)
}

/// Delete a task and drop its checkpoint branches. A missing task answers
/// `false`, mirroring the delete route's 404 rather than an error.
pub fn delete_task_with_checkpoints(store: &Store, task_id: &str) -> Result<bool, String> {
    delete_task_with_checkpoints_in(store, task_id, None)
}

pub fn delete_task_with_checkpoints_in(
    store: &Store,
    task_id: &str,
    root: Option<&Path>,
) -> Result<bool, String> {
    let trace = store
        .read_task(task_id)
        .map_err(|error| error.to_string())?;
    let removed = store
        .delete_task(task_id)
        .map_err(|error| error.to_string())?;
    if removed
        && let Some(trace) = trace
        && let Some(checkpoint) = store_for_task_in(store, &trace, task_id, root)
    {
        checkpoint.forget(task_id);
    }
    Ok(removed)
}

/// The source's `truncateSessionFromTask`: undo and delete the turn, then stop
/// and delete every turn that ran after it in the same session.
pub fn truncate_session_from_task(
    store: &Store,
    task_id: &str,
    session_id: Option<&str>,
) -> Result<TruncateOutcome, String> {
    truncate_session_from_task_in(store, task_id, session_id, None)
}

pub fn truncate_session_from_task_in(
    store: &Store,
    task_id: &str,
    session_id: Option<&str>,
    root: Option<&Path>,
) -> Result<TruncateOutcome, String> {
    let session_tasks = match session_id.filter(|id| !id.is_empty()) {
        Some(id) => store
            .list_tasks(Some(id))
            .map_err(|error| error.to_string())?,
        None => Vec::new(),
    };
    let position = session_tasks
        .iter()
        .position(|task| task.task_id == task_id);
    let later: Vec<Task> = position
        .map(|index| session_tasks[index + 1..].to_vec())
        .unwrap_or_default();
    let first_deleted = revert_and_delete_task_in(store, task_id, root)?;
    if !first_deleted.0 {
        return Ok(TruncateOutcome {
            deleted: false,
            blocked: first_deleted.1,
            removed: Vec::new(),
        });
    }
    let mut removed = vec![task_id.to_string()];
    for task in later {
        if is_running_status(&task.status) {
            // The source's `revertAndDeleteTask` calls `stopTask(laterId)` for
            // every later turn that is still running: settle it and signal its
            // thread before deleting the row (a failed stop still lets the
            // delete through, hence the ignored error).
            let _ = crate::task_stop::stop_task(store, &task.task_id);
        }
        if !delete_task_with_checkpoints_in(store, &task.task_id, root)? {
            return Err("Task not found.".to_string());
        }
        removed.push(task.task_id);
    }
    Ok(TruncateOutcome {
        deleted: true,
        blocked: Vec::new(),
        removed,
    })
}

fn revert_and_delete_task_in(
    store: &Store,
    task_id: &str,
    root: Option<&Path>,
) -> Result<(bool, Vec<String>), String> {
    let changes = task_changes_in(store, task_id, root)?;
    if changes.available && !changes.files.is_empty() {
        let result = revert_task_in(store, task_id, None, false, root)?;
        let mut blocked = result.result.conflicts.clone();
        blocked.extend(result.result.skipped.iter().cloned());
        if !result.result.clean() || !blocked.is_empty() {
            return Ok((false, blocked));
        }
    }
    if !delete_task_with_checkpoints_in(store, task_id, root)? {
        return Err("Task not found.".to_string());
    }
    Ok((true, Vec::new()))
}

fn task_record(store: &Store, task_id: &str) -> Result<Task, String> {
    store
        .read_task(task_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Task not found.".to_string())
}

fn undo_store_in(
    store: &Store,
    task_id: &str,
    root: Option<&Path>,
) -> Result<CheckpointStore, String> {
    let trace = task_record(store, task_id)?;
    let Some(checkpoint) = store_for_task_in(store, &trace, task_id, root) else {
        return Err("Checkpointing is disabled for this run.".to_string());
    };
    if !checkpoint.enable() {
        let error = checkpoint.unavailable_reason();
        return Err(if error.is_empty() {
            "Checkpointing is unavailable.".to_string()
        } else {
            error
        });
    }
    Ok(checkpoint)
}

fn store_for_task_in(
    store: &Store,
    trace: &Task,
    task_id: &str,
    root: Option<&Path>,
) -> Option<CheckpointStore> {
    let base_dir = trace
        .session_id
        .as_deref()
        .and_then(|session_id| store.get_session(session_id).ok().flatten())
        .and_then(|session| session.workspace_id)
        .and_then(|workspace_id| store.get_workspace(&workspace_id).ok().flatten())
        .map(|workspace| workspace.root_path.trim().to_string())
        .filter(|root_path| !root_path.is_empty());
    CheckpointStore::for_run_in(base_dir.as_deref(), task_id, root)
}

fn normalize_status(status: &str) -> String {
    status
        .trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
}

fn is_running_status(status: &str) -> bool {
    matches!(
        normalize_status(status).as_str(),
        "running" | "waiting" | "pending" | "in_progress" | "processing" | "started"
    )
}
