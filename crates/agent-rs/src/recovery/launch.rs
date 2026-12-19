//! Find the tasks a previous process left running and prepare them to continue,
//! from `task_recovery/launch.py`.

use std::collections::HashSet;
use std::env;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};

use dao_rs::{Agent, DEFAULT_MAX_STEPS, Model, NewEvent, Provider, Store, Task, TaskFinish};
use serde_json::{Map, Value, json};

use crate::agents_md::AgentsMdSettings;
use crate::jsonutil::dumps;
use crate::launch::{LaunchedTask, PreparedTask, ResumeStart, TaskRun};
use crate::modes::get_mode_config;
use crate::provider::{build_provider_config, resolve_provider_protocol};
use crate::recovery::transcript::{ResumeMode, ResumePlan, build_resume_plan, made_progress};
use crate::tools::PermissionMode;

pub const DEFAULT_MAX_ATTEMPTS: i64 = 3;
pub const MAX_ATTEMPTS_ENV: &str = "TASK_RESUME_MAX_ATTEMPTS";
pub const RESUMED_TITLE: &str = "Task resumed after restart";

fn claimed() -> &'static Mutex<HashSet<String>> {
    static CLAIMED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    CLAIMED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Test seam: a fresh process has an empty claim set.
pub fn reset_recovery_claims() {
    if let Ok(mut claims) = claimed().lock() {
        claims.clear();
    }
}

fn claim(task_id: &str) -> bool {
    let Ok(mut claims) = claimed().lock() else {
        return false;
    };
    if claims.contains(task_id) {
        return false;
    }
    if crate::prompts::task_prompts(task_id).is_some() {
        return false;
    }
    if crate::task_stop::is_task_active(task_id) {
        // A live thread owns it: the row is running because it *is* running.
        return false;
    }
    claims.insert(task_id.to_string());
    true
}

pub fn max_attempts() -> i64 {
    env::var(MAX_ATTEMPTS_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .map(|value| value.max(0))
        .unwrap_or(DEFAULT_MAX_ATTEMPTS)
}

fn global_max_steps(store: &Store) -> usize {
    store
        .max_steps_config()
        .map(|config| {
            if config.max_steps > 0 {
                config.max_steps as usize
            } else {
                DEFAULT_MAX_STEPS as usize
            }
        })
        .unwrap_or(DEFAULT_MAX_STEPS as usize)
}

fn record(store: &Store, task_id: &str, category: &str, title: &str, data: Value) {
    let event = NewEvent::new(task_id, category, title, dumps(&data), true);
    if store.append_event(&event).is_ok() {
        crate::live::publish_task_event(task_id, &event.event_id);
    }
}

fn settle(
    store: &Store,
    task_id: &str,
    status: &str,
    result: &str,
    title: Option<&str>,
    reason: &str,
) {
    if let Some(title) = title {
        let mut data = Map::new();
        data.insert("status".to_string(), json!(status));
        data.insert("reason".to_string(), json!(reason));
        if !result.is_empty() {
            data.insert("result".to_string(), json!(result));
        }
        let category = if status == "failed" { "error" } else { "debug" };
        record(store, task_id, category, title, Value::Object(data));
    }
    let finish = TaskFinish {
        success: status == "success",
        result: Some(result.to_string()),
        status: if status == "success" {
            None
        } else {
            Some(status.to_string())
        },
    };
    let _ = store.finish_task(task_id, &finish);
    if let Ok(Some(status)) = store.task_status(task_id) {
        crate::live::publish_task_status(task_id, &status);
    }
}

fn synthetic_model(protocol: &str) -> Model {
    Model {
        model_id: String::new(),
        name: String::new(),
        provider_id: String::new(),
        provider_name: String::new(),
        protocol: protocol.to_string(),
        base_url: String::new(),
        supports_tool_calls: true,
        supports_image_input: false,
        thinking_mode: false,
        max_input_tokens: 0,
        max_output_tokens: 0,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

fn synthetic_provider(protocol: &str) -> Provider {
    Provider {
        provider_id: String::new(),
        name: String::new(),
        protocol: protocol.to_string(),
        base_url: String::new(),
        rpm_limit: 0,
        model_count: 0,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

fn synthetic_agent(agent_id: &str) -> Agent {
    let tool_names = get_mode_config(agent_id)
        .tool_names
        .map(|names| names.iter().map(|name| name.to_string()).collect());
    Agent {
        agent_id: agent_id.to_string(),
        name: String::new(),
        icon: String::new(),
        description: String::new(),
        system_prompt: String::new(),
        tool_names,
        skill_names: Vec::new(),
        mcp_servers: Vec::new(),
        is_builtin: false,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

fn resume_one(store: &Store, task: &Task) -> Result<Option<PreparedTask>, String> {
    let task_id = task.task_id.clone();
    let events = store
        .task_events_with_data(&task_id)
        .map_err(|error| error.to_string())?;
    let plan = build_resume_plan(
        &events,
        &task.query,
        global_max_steps(store),
        Some(task.provider.as_str()),
    );
    let Some(plan) = plan else {
        settle(
            store,
            &task_id,
            "failed",
            "",
            Some("Task recovery failed"),
            "the event log does not describe a conversation that can be continued",
        );
        return Ok(None);
    };
    if plan.mode == ResumeMode::Settle {
        record(
            store,
            &task_id,
            "debug",
            "Task recovery settled",
            plan.to_payload(),
        );
        settle(
            store,
            &task_id,
            plan.status.as_deref().unwrap_or("success"),
            &plan.result,
            None,
            "",
        );
        return Ok(None);
    }
    if made_progress(&events) {
        let _ = store.reset_resume_count(&task_id);
    }
    let attempts = store
        .increase_resume_count(&task_id)
        .map_err(|error| error.to_string())?;
    if attempts > max_attempts() {
        settle(
            store,
            &task_id,
            "failed",
            "",
            Some("Task recovery gave up"),
            &format!("the task was already resumed {} time(s)", attempts - 1),
        );
        return Ok(None);
    }

    let model = match task.model_id.as_deref().filter(|text| !text.is_empty()) {
        Some(model_id) => match store
            .get_model(model_id)
            .map_err(|error| error.to_string())?
        {
            Some(model) => model,
            None => {
                settle(
                    store,
                    &task_id,
                    "failed",
                    "",
                    Some("Task recovery failed"),
                    &format!("model {model_id} no longer exists"),
                );
                return Ok(None);
            }
        },
        None => synthetic_model(&task.provider),
    };
    let provider_id = model.provider_id.trim().to_string();
    let provider = if provider_id.is_empty() {
        synthetic_provider(&task.provider)
    } else {
        match store
            .get_provider(&provider_id)
            .map_err(|error| error.to_string())?
        {
            Some(provider) => provider,
            None => {
                let mut fallback = synthetic_provider(&task.provider);
                fallback.protocol = resolve_provider_protocol(Some(&model), None);
                fallback.base_url = model.base_url.clone();
                fallback
            }
        }
    };
    let api_key = if provider_id.is_empty() {
        String::new()
    } else {
        store
            .provider_api_key(&provider_id)
            .map_err(|error| error.to_string())?
            .unwrap_or_default()
    };
    let provider_protocol = resolve_provider_protocol(Some(&model), Some(&provider));
    let provider_config = build_provider_config(&model, Some(&provider), &api_key);
    let agent_id = if task.agent_id.trim().is_empty() {
        "build".to_string()
    } else {
        task.agent_id.clone()
    };
    let agent = store
        .get_agent(&agent_id)
        .map_err(|error| error.to_string())?
        .unwrap_or_else(|| synthetic_agent(&agent_id));
    let session_id = task.session_id.clone().unwrap_or_default();
    let base_dir = if session_id.is_empty() {
        None
    } else {
        crate::launch::resolve_session_base_dir(store, &session_id)
    };
    let global_permission = store
        .permission_mode_config(None)
        .map(|config| config.mode)
        .unwrap_or_else(|_| dao_rs::DEFAULT_PERMISSION_MODE.to_string());
    let permission_mode = PermissionMode::parse(&dao_rs::normalize_mode(&global_permission));
    let agents_md_settings = store
        .agents_md_config()
        .map(|config| AgentsMdSettings {
            enabled: config.enabled,
            max_bytes: config.max_bytes.max(0) as usize,
        })
        .unwrap_or_default();
    let session_todos = if session_id.is_empty() {
        Vec::new()
    } else {
        store.session_todos(&session_id).unwrap_or_default()
    };

    let mut payload = plan.to_payload().as_object().cloned().unwrap_or_default();
    payload.insert("resume_count".to_string(), json!(attempts));
    payload.insert("session_id".to_string(), json!(task.session_id));
    payload.insert("model_id".to_string(), json!(task.model_id));
    payload.insert("base_dir".to_string(), json!(base_dir));
    record(
        store,
        &task_id,
        "debug",
        RESUMED_TITLE,
        Value::Object(payload),
    );

    let resume = if plan.mode == ResumeMode::Continue {
        Some(ResumeStart {
            messages: plan.messages,
            next_step: plan.next_step,
        })
    } else {
        None
    };
    let task_run = TaskRun {
        query: task.query.clone(),
        images: Vec::new(),
        model_id: task.model_id.clone().unwrap_or_default(),
        session_id,
        max_steps: plan.max_steps,
        agent_id: agent_id.clone(),
        permission_mode: None,
    };
    let launched = LaunchedTask {
        task_id: task_id.clone(),
        status: task.status.clone(),
        agent_id,
        created_at: task.created_at.clone(),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    crate::task_stop::register_task_stop(&task_id, cancel.clone());
    Ok(Some(PreparedTask {
        launched,
        task_id,
        task: task_run,
        images: Vec::new(),
        model,
        provider,
        provider_protocol,
        provider_config,
        agent,
        base_dir,
        history_messages: Vec::new(),
        permission_mode,
        agents_md_settings,
        session_todos,
        cancel,
        resume,
    }))
}

/// Continue every task a previous process left unfinished. Returns the prepared
/// tasks that could be started; a bad row is settled, never thrown.
pub fn resume_interrupted_tasks(store: &Store) -> Vec<PreparedTask> {
    let mut started = Vec::new();
    let unfinished = match store.list_unfinished_tasks() {
        Ok(rows) => rows,
        Err(error) => {
            eprintln!("[Task recovery] startup scan failed: {error}");
            return started;
        }
    };
    for row in unfinished {
        let task_id = row.task.task_id.clone();
        if task_id.is_empty() || !claim(&task_id) {
            continue;
        }
        match resume_one(store, &row.task) {
            Ok(Some(prepared)) => started.push(prepared),
            Ok(None) => {}
            Err(error) => {
                settle(
                    store,
                    &task_id,
                    "failed",
                    "",
                    Some("Task recovery failed"),
                    &error,
                );
            }
        }
    }
    if !started.is_empty() {
        eprintln!(
            "[Task recovery] resumed {} interrupted task(s)",
            started.len()
        );
    }
    started
}

/// Keep `ResumePlan` visible for callers and tests that inspect the decision
/// before starting the task.
pub fn resume_plan_for_task(store: &Store, task: &Task) -> Result<Option<ResumePlan>, String> {
    let events = store
        .task_events_with_data(&task.task_id)
        .map_err(|error| error.to_string())?;
    Ok(build_resume_plan(
        &events,
        &task.query,
        global_max_steps(store),
        Some(task.provider.as_str()),
    ))
}
