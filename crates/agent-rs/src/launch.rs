//! Task launch resolution and record creation, from `agent/runtime/launcher.py`.
//!
//! The validation ladder keeps the source's order and status codes: query length,
//! agent, model, provider, session, then read the session transcript, then insert the
//! task row. Nothing is created when a check fails.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dao_rs::{Agent, DEFAULT_MAX_STEPS, Model, Provider, Store, TaskCreate};
use serde_json::Value;

use crate::agents_md::AgentsMdSettings;
use crate::history::{MAX_MESSAGE_CHARS, build_session_history};
use crate::provider::{ProviderConfig, build_provider_config, resolve_provider_protocol};
use crate::tools::PermissionMode;

/// A request that cannot become a task, carrying the HTTP-shaped status a caller reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskLaunchError {
    pub detail: String,
    pub status_code: u16,
}

impl TaskLaunchError {
    pub fn new(detail: impl Into<String>, status_code: u16) -> Self {
        Self {
            detail: detail.into(),
            status_code,
        }
    }
}

/// The fields a launch request carries (from the composer / API request).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchRequest {
    pub query: String,
    /// Absolute paths of composer image chips. The runner turns readable ones
    /// into `image_url` parts when the model accepts images.
    pub images: Vec<String>,
    pub session_id: Option<String>,
    pub model_id: Option<String>,
    pub agent_id: Option<String>,
    pub permission_mode: Option<String>,
}

/// What the caller answers with: the id and stored record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchedTask {
    pub task_id: String,
    pub status: String,
    pub agent_id: String,
    pub created_at: String,
}

/// The run as the caller resolved it (prompt, budget, confirmation mode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRun {
    pub query: String,
    pub images: Vec<String>,
    pub model_id: String,
    pub session_id: String,
    pub max_steps: usize,
    pub agent_id: String,
    pub permission_mode: Option<String>,
}

/// Everything a background thread needs to execute the task once launched.
pub struct PreparedTask {
    pub launched: LaunchedTask,
    pub task_id: String,
    pub task: TaskRun,
    pub images: Vec<String>,
    pub model: Model,
    pub provider: Provider,
    pub provider_protocol: String,
    pub provider_config: ProviderConfig,
    pub agent: Agent,
    pub base_dir: Option<String>,
    pub history_messages: Vec<Value>,
    pub permission_mode: PermissionMode,
    pub agents_md_settings: AgentsMdSettings,
    pub session_todos: Vec<Value>,
    pub cancel: Arc<AtomicBool>,
    /// Set only by crash recovery: continue from `messages` at `next_step`
    /// instead of composing a fresh prompt and history.
    pub resume: Option<ResumeStart>,
}

impl Drop for PreparedTask {
    fn drop(&mut self) {
        // The run is over (or a prepared task was dropped without running):
        // the stop registry must not keep a flag nobody polls.
        crate::task_stop::unregister_task_stop(&self.task_id, &self.cancel);
    }
}

/// The rebuilt conversation a restarted process continues from.
#[derive(Debug, Clone, PartialEq)]
pub struct ResumeStart {
    pub messages: Vec<Value>,
    pub next_step: usize,
}

pub(crate) fn resolve_session_base_dir(store: &Store, session_id: &str) -> Option<String> {
    let session = store.get_session(session_id).ok().flatten()?;
    let workspace_id = session.workspace_id?;
    let workspace = store.get_workspace(&workspace_id).ok().flatten()?;
    let root_path = workspace.root_path.trim().to_string();
    if root_path.is_empty() {
        None
    } else {
        Some(root_path)
    }
}

/// `launch_task`'s validation + record half; the caller spawns [`crate::runner::run_prepared_task`].
pub fn prepare_launch(
    store: &Store,
    request: &LaunchRequest,
) -> Result<PreparedTask, TaskLaunchError> {
    let query_chars = request.query.chars().count();
    if query_chars > MAX_MESSAGE_CHARS {
        return Err(TaskLaunchError::new(
            format!(
                "Query is too long: {query_chars} characters, the limit is {MAX_MESSAGE_CHARS}."
            ),
            400,
        ));
    }
    let agent_key = request.agent_id.as_deref().unwrap_or("").trim().to_string();
    if agent_key.is_empty() {
        return Err(TaskLaunchError::new("Agent id is required.", 400));
    }
    let agent = store
        .get_agent(&agent_key)
        .map_err(store_error)?
        .ok_or_else(|| TaskLaunchError::new("Agent not found.", 404))?;

    let model_key = request.model_id.as_deref().unwrap_or("").trim().to_string();
    if model_key.is_empty() {
        return Err(TaskLaunchError::new("Model id is required.", 400));
    }
    let model = store
        .get_model(&model_key)
        .map_err(store_error)?
        .ok_or_else(|| TaskLaunchError::new("Model not found.", 404))?;
    let provider_id = model.provider_id.trim().to_string();
    if provider_id.is_empty() {
        return Err(TaskLaunchError::new("Model has no provider.", 400));
    }
    let provider = store
        .get_provider(&provider_id)
        .map_err(store_error)?
        .ok_or_else(|| TaskLaunchError::new(format!("Provider {provider_id} not found."), 404))?;

    let session_key = request
        .session_id
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_string();
    if session_key.is_empty() {
        return Err(TaskLaunchError::new("Session id is required.", 400));
    }
    if store
        .get_session(&session_key)
        .map_err(store_error)?
        .is_none()
    {
        return Err(TaskLaunchError::new("Session not found.", 404));
    }

    let provider_protocol = provider.protocol.clone();
    let history_messages = build_session_history(store, Some(&session_key));
    let created = store
        .create_task(&TaskCreate {
            query: request.query.clone(),
            provider: provider_protocol.clone(),
            session_id: Some(session_key.clone()),
            model_id: Some(model_key.clone()),
            agent_id: agent_key.clone(),
        })
        .map_err(store_error)?;
    let task_id = created.task_id.clone();

    let max_steps = store
        .max_steps_config()
        .map(|config| {
            if config.max_steps > 0 {
                config.max_steps as usize
            } else {
                DEFAULT_MAX_STEPS as usize
            }
        })
        .unwrap_or(DEFAULT_MAX_STEPS as usize);
    let global_permission = store
        .permission_mode_config(None)
        .map(|config| config.mode)
        .unwrap_or_else(|_| dao_rs::DEFAULT_PERMISSION_MODE.to_string());
    let permission_raw = match request.permission_mode.as_deref().map(str::trim) {
        Some(value) if !value.is_empty() => value.to_string(),
        _ => global_permission,
    };
    let permission_mode = PermissionMode::parse(&dao_rs::normalize_mode(&permission_raw));
    let agents_md_settings = store
        .agents_md_config()
        .map(|config| AgentsMdSettings {
            enabled: config.enabled,
            max_bytes: config.max_bytes.max(0) as usize,
        })
        .unwrap_or_default();
    let api_key = store
        .provider_api_key(&provider_id)
        .map_err(store_error)?
        .unwrap_or_default();
    let provider_config: ProviderConfig = build_provider_config(&model, Some(&provider), &api_key);
    let _ = resolve_provider_protocol(Some(&model), Some(&provider));
    let base_dir = resolve_session_base_dir(store, &session_key);
    let session_todos = store.session_todos(&session_key).unwrap_or_default();
    let task_run = TaskRun {
        query: request.query.clone(),
        images: request.images.clone(),
        model_id: model_key,
        session_id: session_key,
        max_steps,
        agent_id: agent_key.clone(),
        permission_mode: request.permission_mode.clone(),
    };
    let launched = LaunchedTask {
        task_id: task_id.clone(),
        status: created.status,
        agent_id: created.agent_id,
        created_at: created.created_at,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    crate::task_stop::register_task_stop(&task_id, cancel.clone());
    Ok(PreparedTask {
        launched,
        task_id,
        task: task_run,
        images: request.images.clone(),
        model,
        provider,
        provider_protocol,
        provider_config,
        agent,
        base_dir,
        history_messages,
        permission_mode,
        agents_md_settings,
        session_todos,
        cancel,
        resume: None,
    })
}

fn store_error(error: impl std::fmt::Display) -> TaskLaunchError {
    TaskLaunchError::new(format!("Storage error: {error}"), 500)
}
