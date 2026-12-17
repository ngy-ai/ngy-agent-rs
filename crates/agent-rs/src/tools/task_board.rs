//! The rules of the task board: dependencies, claims, completion and the
//! model-facing renderings, from `agent/tools/task_board.py`.
//!
//! Everything here is pure over the rows the store returned. Persistence is a
//! thin layer in `dao-rs` (or the in-memory fallback on `ToolEnv`).

use std::collections::{HashMap, HashSet};

use dao_rs::BoardTask;
use serde_json::{Map, Value};

use crate::prompts::py_text_or_empty;

pub const STATUS_PENDING: &str = "pending";
pub const STATUS_IN_PROGRESS: &str = "in_progress";
pub const STATUS_COMPLETED: &str = "completed";
pub const STATUSES: [&str; 3] = [STATUS_PENDING, STATUS_IN_PROGRESS, STATUS_COMPLETED];
pub const MAX_SUBJECT_CHARS: usize = 200;
pub const MAX_DESCRIPTION_CHARS: usize = 4000;
pub const MAX_DEPENDENCIES: usize = 50;
pub const DEFAULT_OWNER: &str = "agent";

/// A board edit that must be refused; the message is the whole answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskBoardError {
    pub message: String,
    pub reason: String,
}

impl TaskBoardError {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: "invalid_argument".to_string(),
        }
    }

    pub fn with_reason(message: impl Into<String>, reason: &str) -> Self {
        Self {
            message: message.into(),
            reason: reason.to_string(),
        }
    }
}

/// `str(value or "")`, trimmed, for the textual tool arguments.
pub fn argument_text(value: Option<&Value>) -> String {
    py_text_or_empty(value).trim().to_string()
}

pub fn validate_subject(value: Option<&Value>) -> Result<String, TaskBoardError> {
    let text = argument_text(value);
    if text.is_empty() {
        return Err(TaskBoardError::invalid(
            "a task needs a non-empty 'subject'",
        ));
    }
    let length = text.chars().count();
    if length > MAX_SUBJECT_CHARS {
        return Err(TaskBoardError::invalid(format!(
            "subject is {length} characters; keep it under {MAX_SUBJECT_CHARS}"
        )));
    }
    Ok(text)
}

pub fn validate_description(value: Option<&Value>) -> Result<String, TaskBoardError> {
    let text = argument_text(value);
    let length = text.chars().count();
    if length > MAX_DESCRIPTION_CHARS {
        return Err(TaskBoardError::invalid(format!(
            "description is {length} characters; move the detail to a file and keep the task \
             under {MAX_DESCRIPTION_CHARS}"
        )));
    }
    Ok(text)
}

pub fn index_by_id(tasks: &[BoardTask]) -> HashMap<String, BoardTask> {
    let mut index = HashMap::new();
    for task in tasks {
        index.insert(task.task_id.clone(), task.clone());
    }
    index
}

pub fn incomplete_blockers(
    task: &BoardTask,
    index: &HashMap<String, BoardTask>,
) -> Vec<String> {
    task.blocked_by
        .iter()
        .filter(|dependency| {
            index
                .get(*dependency)
                .map(|candidate| candidate.status != STATUS_COMPLETED)
                .unwrap_or(true)
        })
        .cloned()
        .collect()
}

pub fn is_ready(task: &BoardTask, index: &HashMap<String, BoardTask>) -> bool {
    task.status == STATUS_PENDING
        && task
            .owner
            .as_deref()
            .map(str::is_empty)
            .unwrap_or(true)
        && incomplete_blockers(task, index).is_empty()
}

/// The tasks plus the derived state a reader needs, in one pass.
pub fn board_state(tasks: &[BoardTask]) -> Vec<Value> {
    let index = index_by_id(tasks);
    let mut view = Vec::with_capacity(tasks.len());
    for task in tasks {
        let mut object = task_object(task);
        let blocked_by_subjects: Vec<String> = task
            .blocked_by
            .iter()
            .map(|dependency| {
                index
                    .get(dependency)
                    .and_then(|candidate| {
                        let trimmed = candidate.subject.trim();
                        (!trimmed.is_empty()).then(|| candidate.subject.clone())
                    })
                    .unwrap_or_else(|| dependency.clone())
            })
            .collect();
        let incomplete = incomplete_blockers(task, &index);
        let ready = is_ready(task, &index);
        object.insert(
            "blocked_by_subjects".to_string(),
            Value::Array(blocked_by_subjects.into_iter().map(Value::String).collect()),
        );
        object.insert(
            "incomplete_blockers".to_string(),
            Value::Array(incomplete.into_iter().map(Value::String).collect()),
        );
        object.insert("ready".to_string(), Value::Bool(ready));
        view.push(Value::Object(object));
    }
    view
}

pub fn task_object(task: &BoardTask) -> Map<String, Value> {
    let mut object = Map::new();
    object.insert("board_id".to_string(), Value::String(task.board_id.clone()));
    object.insert("task_id".to_string(), Value::String(task.task_id.clone()));
    object.insert("subject".to_string(), Value::String(task.subject.clone()));
    object.insert(
        "description".to_string(),
        Value::String(task.description.clone()),
    );
    object.insert("status".to_string(), Value::String(task.status.clone()));
    object.insert(
        "owner".to_string(),
        task.owner
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    object.insert(
        "blocked_by".to_string(),
        Value::Array(task.blocked_by.iter().cloned().map(Value::String).collect()),
    );
    object.insert(
        "created_at".to_string(),
        Value::String(task.created_at.clone()),
    );
    object.insert(
        "updated_at".to_string(),
        Value::String(task.updated_at.clone()),
    );
    object
}

pub fn task_value(task: &BoardTask) -> Value {
    Value::Object(task_object(task))
}

pub fn counts(tasks: &[BoardTask]) -> Value {
    let mut result = Map::new();
    result.insert("total".to_string(), Value::from(tasks.len()));
    for status in STATUSES {
        let count = tasks.iter().filter(|task| task.status == status).count();
        result.insert(status.to_string(), Value::from(count));
    }
    Value::Object(result)
}

fn require_task<'a>(
    tasks: &'a [BoardTask],
    task_id: &str,
) -> Result<&'a BoardTask, TaskBoardError> {
    let wanted = task_id.trim();
    if wanted.is_empty() {
        return Err(TaskBoardError::invalid("task_id is required"));
    }
    tasks
        .iter()
        .rev()
        .find(|task| task.task_id == wanted)
        .ok_or_else(|| TaskBoardError::with_reason(format!("no task {wanted} on this board"), "not_found"))
}

fn depends_on(index: &HashMap<String, BoardTask>, start: &str, target: &str) -> bool {
    let mut pending = vec![start.to_string()];
    let mut seen: HashSet<String> = HashSet::new();
    while let Some(current) = pending.pop() {
        if current == target {
            return true;
        }
        if !seen.insert(current.clone()) {
            continue;
        }
        if let Some(task) = index.get(&current) {
            pending.extend(task.blocked_by.iter().cloned());
        }
    }
    false
}

pub fn merged_dependencies(
    tasks: &[BoardTask],
    task_id: &str,
    add: Option<&Value>,
) -> Result<Vec<String>, TaskBoardError> {
    let task = require_task(tasks, task_id)?;
    if task.status != STATUS_PENDING
        || task
            .owner
            .as_deref()
            .map(|owner| !owner.is_empty())
            .unwrap_or(false)
    {
        return Err(TaskBoardError::with_reason(
            format!(
                "{} is {}; prerequisites can only change while it is pending and unclaimed",
                task.task_id, task.status
            ),
            "conflict",
        ));
    }
    let Some(Value::Array(items)) = add else {
        return Err(TaskBoardError::invalid(
            "add_blocked_by must be a non-empty list of task ids",
        ));
    };
    if items.is_empty() {
        return Err(TaskBoardError::invalid(
            "add_blocked_by must be a non-empty list of task ids",
        ));
    }
    if items.len() > MAX_DEPENDENCIES {
        return Err(TaskBoardError::invalid(format!(
            "at most {MAX_DEPENDENCIES} prerequisites per call"
        )));
    }

    let index = index_by_id(tasks);
    let mut merged = task.blocked_by.clone();
    for raw in items {
        let dependency = py_text_or_empty(Some(raw)).trim().to_string();
        if dependency.is_empty() {
            return Err(TaskBoardError::invalid("task ids cannot be empty"));
        }
        if dependency == task.task_id {
            return Err(TaskBoardError::with_reason(
                "a task cannot depend on itself",
                "conflict",
            ));
        }
        if !index.contains_key(&dependency) {
            return Err(TaskBoardError::with_reason(
                format!("no task {dependency} on this board"),
                "not_found",
            ));
        }
        if merged.contains(&dependency) {
            continue;
        }
        if depends_on(&index, &dependency, &task.task_id) {
            return Err(TaskBoardError::with_reason(
                format!(
                    "cycle: {dependency} already depends on {}",
                    task.task_id
                ),
                "conflict",
            ));
        }
        merged.push(dependency);
    }
    Ok(merged)
}

pub fn plan_claim(
    tasks: &[BoardTask],
    task_id: &str,
    _owner: &str,
) -> Result<(), TaskBoardError> {
    let task = require_task(tasks, task_id)?;
    if task.status != STATUS_PENDING {
        return Err(TaskBoardError::with_reason(
            format!(
                "{} is {}; only a pending task can be claimed",
                task.task_id, task.status
            ),
            "conflict",
        ));
    }
    if let Some(owner) = task.owner.as_deref().filter(|owner| !owner.is_empty()) {
        return Err(TaskBoardError::with_reason(
            format!("{} is already claimed by {owner}", task.task_id),
            "conflict",
        ));
    }
    let index = index_by_id(tasks);
    let blockers = incomplete_blockers(task, &index);
    if !blockers.is_empty() {
        return Err(TaskBoardError::with_reason(
            format!("{} is blocked by {}", task.task_id, blockers.join(", ")),
            "blocked",
        ));
    }
    Ok(())
}

pub fn plan_complete(
    tasks: &[BoardTask],
    task_id: &str,
    owner: &str,
) -> Result<Vec<BoardTask>, TaskBoardError> {
    let task = require_task(tasks, task_id)?;
    if task.status != STATUS_IN_PROGRESS {
        return Err(TaskBoardError::with_reason(
            format!(
                "{} is {}; only an in_progress task can be completed",
                task.task_id, task.status
            ),
            "conflict",
        ));
    }
    let task_owner = task.owner.as_deref().unwrap_or("");
    if task_owner != owner {
        let shown = if task_owner.is_empty() {
            "nobody"
        } else {
            task_owner
        };
        return Err(TaskBoardError::with_reason(
            format!(
                "{} is owned by {shown}, not by this conversation; it cannot be completed here",
                task.task_id
            ),
            "owner_mismatch",
        ));
    }

    let before = index_by_id(tasks);
    let ready_before: HashSet<String> = tasks
        .iter()
        .filter(|candidate| !candidate.blocked_by.is_empty() && is_ready(candidate, &before))
        .map(|candidate| candidate.task_id.clone())
        .collect();
    let mut after = before.clone();
    if let Some(current) = after.get_mut(&task.task_id) {
        current.status = STATUS_COMPLETED.to_string();
    }
    let unblocked = tasks
        .iter()
        .filter(|candidate| {
            candidate.task_id != task.task_id
                && !candidate.blocked_by.is_empty()
                && !ready_before.contains(&candidate.task_id)
                && is_ready(candidate, &after)
        })
        .cloned()
        .collect();
    Ok(unblocked)
}

fn owner_label(task: &BoardTask, owner: &str) -> String {
    let Some(task_owner) = task.owner.as_deref().filter(|value| !value.is_empty()) else {
        return String::new();
    };
    let claimant = if owner.is_empty() { DEFAULT_OWNER } else { owner };
    if task_owner == claimant {
        "owner: this conversation".to_string()
    } else {
        "owner: another conversation".to_string()
    }
}

pub fn render_list(tasks: &[BoardTask], owner: &str) -> String {
    if tasks.is_empty() {
        return "Task board is empty. Use task_create to add work.".to_string();
    }
    let index = index_by_id(tasks);
    let summary = counts(tasks);
    let completed = summary
        .get("completed")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total = summary.get("total").and_then(Value::as_u64).unwrap_or(0);
    let mut lines = vec![format!("Task board ({completed}/{total} completed)")];
    for task in tasks {
        let marker = match task.status.as_str() {
            STATUS_PENDING => "[ ]",
            STATUS_IN_PROGRESS => "[>]",
            STATUS_COMPLETED => "[x]",
            _ => "[?]",
        };
        let mut parts = vec![format!("{marker} {}: {}", task.task_id, task.subject)];
        let label = owner_label(task, owner);
        if !label.is_empty() {
            parts.push(label);
        }
        if task.status == STATUS_PENDING {
            let blockers = incomplete_blockers(task, &index);
            if blockers.is_empty() {
                parts.push("ready to claim".to_string());
            } else {
                parts.push(format!("blocked by {}", blockers.join(", ")));
            }
        }
        lines.push(parts.join(" | "));
    }
    lines.join("\n")
}

pub fn render_task(task: &BoardTask, owner: &str) -> String {
    let mut lines = vec![format!("Task {}: {}", task.task_id, task.subject)];
    let label = owner_label(task, owner);
    let status_line = if label.is_empty() {
        format!("status: {}", task.status)
    } else {
        format!("status: {} ({label})", task.status)
    };
    lines.push(status_line);
    let blocked_by = if task.blocked_by.is_empty() {
        "none".to_string()
    } else {
        task.blocked_by.join(", ")
    };
    lines.push(format!("blocked by: {blocked_by}"));
    let description = task.description.trim();
    if !description.is_empty() {
        lines.push(String::new());
        lines.push(description.to_string());
    }
    lines.join("\n")
}
