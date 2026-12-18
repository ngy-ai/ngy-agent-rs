//! The six task-board tools, from `agent/tools/task_{create,update,list,get,
//! claim,complete}/`.
//!
//! Each call reads the conversation's board (the workspace's board, or the
//! session's own when it has no workspace), applies the pure rules from
//! `task_board.rs`, and persists through `dao-rs` or the in-memory fallback.

use dao_rs::{BOARD_SESSION_PREFIX, BoardTask, BoardTaskPatch};
use serde_json::{Map, Value, json};

use crate::tools::task_board::{
    DEFAULT_OWNER, TaskBoardError, argument_text, board_state, counts, incomplete_blockers,
    index_by_id, is_ready, merged_dependencies, plan_claim, plan_complete, render_list,
    render_task, task_value, validate_description, validate_subject,
};
use crate::tools::{ToolEnv, ToolOutcome};

pub(crate) enum Failure {
    Board(TaskBoardError),
    Store(String),
}

impl From<TaskBoardError> for Failure {
    fn from(error: TaskBoardError) -> Self {
        Self::Board(error)
    }
}

fn outcome(model_text: String, details: Value) -> ToolOutcome {
    ToolOutcome {
        model_text,
        event_category: None,
        event_title: String::new(),
        details,
        images: Vec::new(),
    }
}

fn run_action(action: impl FnOnce() -> Result<ToolOutcome, Failure>) -> ToolOutcome {
    match action() {
        Ok(outcome) => outcome,
        Err(Failure::Board(error)) => outcome(
            format!("Error: {}", error.message),
            json!({"success": false, "reason": error.reason, "error": error.message}),
        ),
        Err(Failure::Store(error)) => outcome(
            format!("Error: the task board could not be read or written: {error}"),
            json!({"success": false, "reason": "store_error", "error": error}),
        ),
    }
}

fn board_id(env: &ToolEnv) -> Result<String, Failure> {
    if let Some(store) = &env.store {
        let store = store
            .lock()
            .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
        return store
            .resolve_board_id(&env.session_id)
            .map_err(|error| Failure::Store(error.to_string()));
    }
    Ok(if env.session_id.is_empty() {
        String::new()
    } else {
        format!("{BOARD_SESSION_PREFIX}{}", env.session_id)
    })
}

fn claimant(env: &ToolEnv) -> String {
    if let Some(owner) = env
        .board_owner
        .as_deref()
        .map(str::trim)
        .filter(|owner| !owner.is_empty())
    {
        return owner.to_string();
    }
    if env.session_id.is_empty() {
        DEFAULT_OWNER.to_string()
    } else {
        env.session_id.clone()
    }
}

fn stamp_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false)
}

fn new_task_id() -> String {
    let uuid = uuid::Uuid::new_v4();
    let mut task_id = String::with_capacity(13);
    task_id.push_str("task_");
    for byte in &uuid.as_bytes()[..4] {
        task_id.push_str(&format!("{byte:02x}"));
    }
    task_id
}

fn list_tasks(env: &ToolEnv) -> Result<Vec<BoardTask>, Failure> {
    let board_id = board_id(env)?;
    if let Some(store) = &env.store {
        let store = store
            .lock()
            .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
        return store
            .list_board_tasks(&board_id)
            .map_err(|error| Failure::Store(error.to_string()));
    }
    let tasks = env
        .board_tasks
        .lock()
        .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
    Ok(tasks
        .iter()
        .filter(|task| task.board_id == board_id)
        .cloned()
        .collect())
}

fn get_task(env: &ToolEnv, task_id: &str) -> Result<Option<BoardTask>, Failure> {
    if task_id.is_empty() {
        return Ok(None);
    }
    let board_id = board_id(env)?;
    if let Some(store) = &env.store {
        let store = store
            .lock()
            .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
        return store
            .get_board_task(&board_id, task_id)
            .map_err(|error| Failure::Store(error.to_string()));
    }
    let tasks = env
        .board_tasks
        .lock()
        .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
    Ok(tasks
        .iter()
        .find(|task| task.board_id == board_id && task.task_id == task_id)
        .cloned())
}

fn create_task(
    env: &ToolEnv,
    subject: &str,
    description: &str,
) -> Result<BoardTask, Failure> {
    let board_id = board_id(env)?;
    if let Some(store) = &env.store {
        let store = store
            .lock()
            .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
        return store
            .create_board_task(&board_id, subject, description)
            .map_err(|error| Failure::Store(error.to_string()));
    }
    let mut tasks = env
        .board_tasks
        .lock()
        .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
    let now = stamp_now();
    for _ in 0..100 {
        let task_id = new_task_id();
        if tasks
            .iter()
            .any(|task| task.board_id == board_id && task.task_id == task_id)
        {
            continue;
        }
        let task = BoardTask {
            board_id: board_id.clone(),
            task_id,
            subject: subject.to_string(),
            description: description.to_string(),
            status: "pending".to_string(),
            owner: None,
            blocked_by: Vec::new(),
            created_at: now.clone(),
            updated_at: now,
        };
        tasks.push(task.clone());
        return Ok(task);
    }
    Err(Failure::Store(
        "could not allocate a unique board task id".to_string(),
    ))
}

fn update_task(
    env: &ToolEnv,
    task_id: &str,
    patch: &BoardTaskPatch,
) -> Result<Option<BoardTask>, Failure> {
    let board_id = board_id(env)?;
    if let Some(store) = &env.store {
        let store = store
            .lock()
            .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
        return store
            .update_board_task(&board_id, task_id, patch)
            .map_err(|error| Failure::Store(error.to_string()));
    }
    let mut tasks = env
        .board_tasks
        .lock()
        .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
    let Some(task) = tasks
        .iter_mut()
        .find(|task| task.board_id == board_id && task.task_id == task_id)
    else {
        return Ok(None);
    };
    if let Some(status) = &patch.status {
        task.status = status.clone();
    }
    if let Some(owner) = &patch.owner {
        task.owner = owner.clone();
    }
    if let Some(blocked_by) = &patch.blocked_by {
        task.blocked_by = blocked_by.clone();
    }
    task.updated_at = stamp_now();
    Ok(Some(task.clone()))
}

fn claim_task(
    env: &ToolEnv,
    task_id: &str,
    owner: &str,
) -> Result<Option<BoardTask>, Failure> {
    let board_id = board_id(env)?;
    if let Some(store) = &env.store {
        let store = store
            .lock()
            .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
        return store
            .claim_board_task(&board_id, task_id, owner)
            .map_err(|error| Failure::Store(error.to_string()));
    }
    let mut tasks = env
        .board_tasks
        .lock()
        .map_err(|error| Failure::Store(format!("Lock poisoned: {error}")))?;
    let Some(task) = tasks
        .iter_mut()
        .find(|task| task.board_id == board_id && task.task_id == task_id)
    else {
        return Ok(None);
    };
    let unowned = task
        .owner
        .as_deref()
        .map(str::is_empty)
        .unwrap_or(true);
    if task.status != "pending" || !unowned {
        return Ok(None);
    }
    task.status = "in_progress".to_string();
    task.owner = Some(owner.to_string());
    task.updated_at = stamp_now();
    Ok(Some(task.clone()))
}

/// The board rows this environment sees, for the team runtime's idle scan.
pub(crate) fn list_board(env: &ToolEnv) -> Result<Vec<BoardTask>, Failure> {
    list_tasks(env)
}

/// `TaskBoard.claim`: validate against the current board, then take the row
/// atomically as `owner`.
pub(crate) fn claim_owned(
    env: &ToolEnv,
    task_id: &str,
    owner: &str,
) -> Result<BoardTask, Failure> {
    let wanted = task_id.trim();
    let tasks = list_tasks(env)?;
    plan_claim(&tasks, wanted, owner)?;
    match claim_task(env, wanted, owner)? {
        Some(task) => Ok(task),
        None => Err(Failure::Board(TaskBoardError::with_reason(
            format!("{wanted} was claimed by another agent first"),
            "conflict",
        ))),
    }
}

pub fn create(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    run_action(|| {
        let subject = validate_subject(arguments.get("subject"))?;
        let description = validate_description(arguments.get("description"))?;
        let task = create_task(env, &subject, &description)?;
        Ok(outcome(
            format!(
                "Created {}: {}\nAdd its prerequisites with task_update using ids returned \
                 by task_create, then claim it with task_claim when it can start.",
                task.task_id, task.subject
            ),
            json!({"success": true, "task": task_value(&task)}),
        ))
    })
}

pub fn update(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    run_action(|| {
        let wanted = argument_text(arguments.get("task_id"));
        let tasks = list_tasks(env)?;
        let blocked_by = merged_dependencies(&tasks, &wanted, arguments.get("add_blocked_by"))?;
        let update = BoardTaskPatch {
            blocked_by: Some(blocked_by),
            ..Default::default()
        };
        let updated = update_task(env, &wanted, &update)?.ok_or_else(|| {
            TaskBoardError::with_reason(format!("no task {wanted} on this board"), "not_found")
        })?;
        let after = list_tasks(env)?;
        let index = index_by_id(&after);
        let waiting = incomplete_blockers(&updated, &index);
        let note = if is_ready(&updated, &index) {
            "\nIt can be claimed now.".to_string()
        } else if !waiting.is_empty() {
            format!("\nStill blocked by {}.", waiting.join(", "))
        } else {
            String::new()
        };
        let blocked = if updated.blocked_by.is_empty() {
            "none".to_string()
        } else {
            updated.blocked_by.join(", ")
        };
        Ok(outcome(
            format!(
                "Updated {} blocked by: {blocked}{note}",
                updated.task_id
            ),
            json!({"success": true, "task": task_value(&updated)}),
        ))
    })
}

pub fn list(env: &ToolEnv) -> ToolOutcome {
    run_action(|| {
        let tasks = list_tasks(env)?;
        let text = render_list(&tasks, &claimant(env));
        let state = board_state(&tasks);
        let summary = counts(&tasks);
        Ok(outcome(
            text,
            json!({"success": true, "tasks": state, "counts": summary}),
        ))
    })
}

pub fn get(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    run_action(|| {
        let wanted = argument_text(arguments.get("task_id"));
        let task = get_task(env, &wanted)?;
        let Some(task) = task else {
            return Err(TaskBoardError::with_reason(
                format!("no task {wanted} on this board"),
                "not_found",
            )
            .into());
        };
        Ok(outcome(
            render_task(&task, &claimant(env)),
            json!({"success": true, "task": task_value(&task)}),
        ))
    })
}

pub fn claim(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    run_action(|| {
        let wanted = argument_text(arguments.get("task_id"));
        let owner = claimant(env);
        let tasks = list_tasks(env)?;
        plan_claim(&tasks, &wanted, &owner)?;
        let updated = claim_task(env, &wanted, &owner)?.ok_or_else(|| {
            TaskBoardError::with_reason(
                format!("{wanted} was claimed by another agent first"),
                "conflict",
            )
        })?;
        Ok(outcome(
            format!("Claimed {} ({})", updated.task_id, updated.subject),
            json!({"success": true, "task": task_value(&updated)}),
        ))
    })
}

pub fn complete(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    run_action(|| {
        let wanted = argument_text(arguments.get("task_id"));
        let owner = claimant(env);
        let tasks = list_tasks(env)?;
        let unblocked = plan_complete(&tasks, &wanted, &owner)?;
        let update = BoardTaskPatch {
            status: Some("completed".to_string()),
            ..Default::default()
        };
        let updated = update_task(env, &wanted, &update)?.ok_or_else(|| {
            TaskBoardError::with_reason(format!("no task {wanted} on this board"), "not_found")
        })?;
        let mut text = format!("Completed {} ({})", updated.task_id, updated.subject);
        if !unblocked.is_empty() {
            let listed: Vec<String> = unblocked
                .iter()
                .map(|task| format!("{} ({})", task.task_id, task.subject))
                .collect();
            text.push_str("\nUnblocked: ");
            text.push_str(&listed.join(", "));
        }
        let ids: Vec<String> = unblocked
            .iter()
            .map(|task| task.task_id.clone())
            .collect();
        Ok(outcome(
            text,
            json!({
                "success": true,
                "task": task_value(&updated),
                "unblocked": ids,
            }),
        ))
    })
}
