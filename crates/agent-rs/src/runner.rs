//! Running one prepared task to completion, from `agent/runtime/runner.py`.
//!
//! The runner reports the start event, builds the provider and tool registry, runs
//! the ReAct loop and settles the task row (`success` / `failed` / user `stopped`)
//! with the closing debug event. MCP servers selected by the agent are opened for
//! the run and closed before settling; task naming runs on its own thread at start,
//! while session renaming and memory extraction run on their own threads after the
//! task settles (when no test provider is injected). The team/workflow runtimes
//! remain outside this slice.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dao_rs::{Store, TaskFinish};
use serde_json::{Value, json};

use crate::events::{EventEmitter, StoreSink};
use crate::launch::PreparedTask;
use crate::loop_run::{RunSpec, StopCheck, run_react_loop};
use crate::modes::allowed_tool_names;
use crate::prompts::PromptBroker;
use crate::provider::{ChatProvider, build_provider_for};
use crate::tools::{ToolEnv, ToolRegistry, schema_key_for};

/// What the caller (the window) sees when the background run ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub status: String,
    pub result: Option<String>,
    pub error: Option<String>,
    pub error_type: Option<String>,
}

/// Execute one prepared task. `provider_override` lets tests script the model.
pub fn run_prepared_task(
    store: Arc<Mutex<Store>>,
    prepared: PreparedTask,
    provider_override: Option<Arc<dyn ChatProvider>>,
) -> RunReport {
    run_prepared_task_with_broker(store, prepared, provider_override, None)
}

/// Execute one prepared task with the window's confirmation/question channel.
pub fn run_prepared_task_with_broker(
    store: Arc<Mutex<Store>>,
    prepared: PreparedTask,
    provider_override: Option<Arc<dyn ChatProvider>>,
    prompts: Option<Arc<PromptBroker>>,
) -> RunReport {
    let task_id = prepared.task_id.clone();
    let cancel = prepared.cancel.clone();
    let has_provider_override = provider_override.is_some();
    // Publish the run's channels under its task id for the duration of the run;
    // the guard removes them on every return path.
    struct PromptRegistration {
        task_id: String,
    }
    impl Drop for PromptRegistration {
        fn drop(&mut self) {
            crate::prompts::unregister_task_prompts(&self.task_id);
        }
    }
    let _prompt_registration = prompts.as_ref().map(|broker| {
        crate::prompts::register_task_prompts(&task_id, broker.clone());
        PromptRegistration {
            task_id: task_id.clone(),
        }
    });
    let sink = Arc::new(StoreSink {
        store: store.clone(),
    });
    let emitter = EventEmitter::new(Some(task_id.clone()), Some(sink));
    report_start(&emitter, &prepared);
    if !has_provider_override && prepared.resume.is_none() {
        crate::naming::spawn_task_naming(
            store.clone(),
            task_id.clone(),
            prepared.provider_protocol.clone(),
            prepared.provider_config.clone(),
            prepared.task.query.clone(),
        );
    }

    // The source repoints the process-wide limiter on every provider write; the
    // desktop window has no such hook for a task started elsewhere, so the task
    // start re-reads the stored endpoints before the first request.
    if let Ok(store) = store.lock()
        && let Ok(providers) = store.list_providers()
    {
        crate::rate_limit::provider_throttle().configure_endpoints(&providers);
    }

    let enable_tools = prepared.model.supports_tool_calls;
    let canonical = dao_rs::canonical_protocol(&prepared.provider_config.provider_protocol);
    let (wire_protocol, schema_protocol) = if enable_tools {
        match schema_key_for(&canonical) {
            Some(key) => (canonical, key.to_string()),
            // `_build_runtime`: an unknown schema protocol falls back to OpenAI
            // schemas and the OpenAI adapter.
            None => ("openai".to_string(), "openai".to_string()),
        }
    } else {
        (canonical, "openai".to_string())
    };
    let provider: Arc<dyn ChatProvider> = match provider_override {
        Some(provider) => provider,
        None => match build_provider_for(&wire_protocol, prepared.provider_config.clone()) {
            Ok(provider) => provider,
            Err(failure) => {
                return finish_failed(
                    &store,
                    &emitter,
                    &task_id,
                    &cancel,
                    failure.message,
                    failure.error_type,
                );
            }
        },
    };

    let agent_id = if prepared.task.agent_id.trim().is_empty() {
        "build".to_string()
    } else {
        prepared.task.agent_id.clone()
    };
    let tool_names = allowed_tool_names(Some(&prepared.agent), &agent_id, enable_tools);
    let has_todo_write = tool_names.iter().any(|name| name == "todo_write");
    let mut mcp_bridge: Option<Arc<mcp_probe::McpBridge>> = None;
    let mut mcp_status: Vec<Value> = Vec::new();
    if enable_tools {
        let presets: Vec<Value> = prepared
            .agent
            .mcp_servers
            .iter()
            .filter(|preset| preset.is_object())
            .cloned()
            .collect();
        if !presets.is_empty() {
            let db_path = store
                .lock()
                .ok()
                .and_then(|store| store.path().map(|path| path.to_path_buf()));
            let bridge = Arc::new(mcp_probe::McpBridge::open_with_vault(
                &presets,
                Duration::from_secs_f64(mcp_probe::DEFAULT_START_TIMEOUT_SECONDS),
                Duration::from_secs_f64(mcp_probe::DEFAULT_CALL_TIMEOUT_SECONDS),
                Some(crate::vault_store::default_vault_lookup(db_path.as_deref())),
            ));
            mcp_status = bridge.statuses_json();
            mcp_bridge = Some(bridge);
        }
    }
    let access_policy = store
        .lock()
        .ok()
        .and_then(|store| store.file_access_config().ok())
        .unwrap_or_default();
    let (recalled_memories, memory_max_chars, memory_enabled) = match store.lock() {
        Ok(store) => {
            let config = store.memory_config().unwrap_or_default();
            let records = if config.enabled {
                store.list_memories().unwrap_or_default()
            } else {
                Vec::new()
            };
            // `MemoryBook.__init__`: `max(0, int(value or 0)) or DEFAULT`.
            // The settings loader can legitimately hand over 0 for a negative
            // stored value; the book turns it back into the default budget.
            let clamped = config.max_prompt_chars.max(0);
            let max_chars = if clamped == 0 {
                dao_rs::DEFAULT_MAX_PROMPT_CHARS as usize
            } else {
                clamped as usize
            };
            (records, max_chars, config.enabled)
        }
        Err(_) => (Vec::new(), dao_rs::DEFAULT_MAX_PROMPT_CHARS as usize, true),
    };
    let mut env = ToolEnv::new(prepared.base_dir.as_deref(), prepared.permission_mode);
    env.access.set_policy(access_policy);
    env.access
        .extra_read_roots
        .push(crate::output_store::workspace_result_directory(
            prepared.base_dir.as_deref(),
        ));
    env.access
        .extra_read_roots
        .push(crate::output_store::workspace_transcript_directory(
            prepared.base_dir.as_deref(),
        ));
    let scratch_dir = crate::output_store::output_root_path(
        prepared.base_dir.as_deref(),
        &prepared.task.session_id,
    );
    env.access.extra_read_roots.push(scratch_dir.clone());
    env.scratch_dir = Some(scratch_dir);
    env.max_tokens = prepared.model.max_input_tokens;
    env.provider = prepared.provider_protocol.clone();
    env.model = prepared.model.name.clone();
    env.store = Some(store.clone());
    env.skills_root = Some({
        let guard = store.lock().unwrap_or_else(|error| error.into_inner());
        crate::tools::skill_create::resolve_skills_root(&guard)
    });
    env.memory_enabled = memory_enabled;
    env.prompts = prompts;
    env.session_id = prepared.task.session_id.clone();
    env.task_id = task_id.clone();
    env.checkpoint =
        checkpoint_rs::CheckpointStore::for_run(prepared.base_dir.as_deref(), &task_id)
            .map(Arc::new);
    let background = Arc::new(crate::tools::background::BackgroundTasks::new(
        task_id.clone(),
    ));
    env.background = Some(background.clone());
    env.should_stop = Some(cancel.clone());
    let stop_check: StopCheck = {
        let cancel = cancel.clone();
        Arc::new(move || cancel.load(Ordering::SeqCst))
    };
    let mut registry =
        ToolRegistry::with_schema_protocol(Arc::new(env), tool_names, &schema_protocol);
    if let Some(bridge) = &mcp_bridge {
        registry.register_mcp(bridge.clone());
    }
    registry.attach_subagent(
        provider.clone(),
        emitter.clone(),
        Some(stop_check.clone()),
        true,
    );
    registry.attach_workflow(
        provider.clone(),
        emitter.clone(),
        Some(stop_check.clone()),
        prepared.base_dir.as_deref(),
    );
    registry.attach_team(
        provider.clone(),
        emitter.clone(),
        Some(stop_check.clone()),
        true,
    );
    let team = registry.team_hub();
    let tools: Arc<dyn crate::tools::ToolExecutor> = Arc::new(registry);

    let max_output_tokens = if prepared.model.max_output_tokens > 0 {
        Some(prepared.model.max_output_tokens)
    } else {
        None
    };
    let resume = prepared.resume.as_ref();
    let spec = RunSpec {
        user_query: prepared.task.query.clone(),
        user_images: prepared.images.clone(),
        history_messages: if resume.is_some() {
            None
        } else {
            Some(prepared.history_messages.clone())
        },
        initial_messages: resume.map(|start| start.messages.clone()),
        append_user_query: resume.is_none(),
        first_step: resume.map(|start| start.next_step).unwrap_or(1),
        max_steps: prepared.task.max_steps,
        stream: true,
        enable_tools,
        thinking_mode: prepared.model.thinking_mode,
        max_output_tokens,
        agent_id,
        base_dir: prepared.base_dir.clone(),
        agent: Some(prepared.agent.clone()),
        agents_md_settings: Some(prepared.agents_md_settings),
        session_todos: prepared.session_todos.clone(),
        recalled_memories,
        memory_max_chars,
        mcp_status,
        background: Some(background),
        team,
        todo_reminder: enable_tools && has_todo_write,
        should_stop: Some(stop_check),
        provider,
        tools,
        emitter: emitter.clone(),
        warning: None,
    };

    let outcome = run_react_loop(spec);
    // The task boundary stops every background session it still owns, on every
    // outcome (ADR-0008 / ADR-235).
    crate::tools::process_sessions::stop_task(&task_id);
    if let Some(bridge) = &mcp_bridge {
        bridge.close();
    }
    let report = match outcome {
        Ok(text) => {
            if cancel.load(Ordering::SeqCst) {
                finish_stopped(&store, &emitter, &task_id, text)
            } else {
                let report = finish_succeeded(&store, &emitter, &task_id, text.clone());
                if !has_provider_override {
                    crate::memory_extract::spawn_after_task(
                        store.clone(),
                        emitter.clone(),
                        task_id.clone(),
                        prepared.task.query.clone(),
                        text,
                        prepared.provider_protocol.clone(),
                        prepared.provider_config.clone(),
                    );
                }
                report
            }
        }
        Err(error) => finish_failed(
            &store,
            &emitter,
            &task_id,
            &cancel,
            error.message,
            error.error_type,
        ),
    };
    if !has_provider_override && !cancel.load(Ordering::SeqCst) {
        crate::naming::spawn_session_renaming(
            store.clone(),
            Some(prepared.task.session_id.clone()),
            prepared.task.query.clone(),
            prepared.provider_protocol.clone(),
            prepared.provider_config.clone(),
        );
    }
    report
}

fn report_start(emitter: &EventEmitter, prepared: &PreparedTask) {
    let resume = prepared.resume.as_ref();
    let title = if resume.is_some() {
        "Resume task execution"
    } else {
        "Start task execution"
    };
    emitter.debug(
        title,
        json!({
            "provider": prepared.provider_protocol,
            "provider_id": prepared.provider.provider_id,
            "base_url": prepared.provider.base_url,
            "model": prepared.model.name,
            "model_id": prepared.model.model_id,
            "session_id": prepared.task.session_id,
            "base_dir": prepared.base_dir,
            "agent_id": prepared.agent.agent_id,
            "max_steps": prepared.task.max_steps,
            "query": prepared.task.query,
            "supports_tool_calls": prepared.model.supports_tool_calls,
            "thinking_mode": prepared.model.thinking_mode,
            "max_output_tokens": prepared.model.max_output_tokens,
            "history_messages": if resume.is_some() { 0 } else { prepared.history_messages.len() },
            "resumed": resume.is_some(),
            "first_step": resume.map(|start| start.next_step).unwrap_or(1),
            "resume_messages": resume.map(|start| start.messages.len()).unwrap_or(0),
        }),
    );
}

fn finish_with(store: &Arc<Mutex<Store>>, task_id: &str, finish: TaskFinish) {
    let status = {
        let Ok(store) = store.lock() else {
            return;
        };
        let _ = store.finish_task(task_id, &finish);
        store.task_status(task_id).ok().flatten()
    };
    if let Some(status) = status {
        crate::live::publish_task_status(task_id, &status);
    }
}

fn finish_succeeded(
    store: &Arc<Mutex<Store>>,
    emitter: &EventEmitter,
    task_id: &str,
    result: String,
) -> RunReport {
    emitter.debug("Task finished", json!({"result": result}));
    finish_with(
        store,
        task_id,
        TaskFinish {
            success: true,
            result: Some(result.clone()),
            status: None,
        },
    );
    RunReport {
        status: "success".to_string(),
        result: Some(result),
        error: None,
        error_type: None,
    }
}

fn finish_stopped(
    store: &Arc<Mutex<Store>>,
    emitter: &EventEmitter,
    task_id: &str,
    result: String,
) -> RunReport {
    emitter.debug("Task stopped", json!({"result": result}));
    finish_with(
        store,
        task_id,
        TaskFinish {
            success: false,
            result: Some(result.clone()),
            status: Some("stopped".to_string()),
        },
    );
    RunReport {
        status: "stopped".to_string(),
        result: Some(result),
        error: None,
        error_type: None,
    }
}

fn finish_failed(
    store: &Arc<Mutex<Store>>,
    emitter: &EventEmitter,
    task_id: &str,
    cancel: &Arc<std::sync::atomic::AtomicBool>,
    error: String,
    error_type: String,
) -> RunReport {
    let stopped = cancel.load(Ordering::SeqCst);
    emitter.debug("Task failed", json!({"error": error, "type": error_type}));
    finish_with(
        store,
        task_id,
        TaskFinish {
            success: false,
            result: None,
            status: if stopped {
                Some("stopped".to_string())
            } else {
                None
            },
        },
    );
    RunReport {
        status: if stopped { "stopped" } else { "failed" }.to_string(),
        result: None,
        error: Some(error),
        error_type: Some(error_type),
    }
}

/// Re-exported so callers can tell which JSON shape events carry.
pub fn latest_result(events: &[Value]) -> Option<String> {
    for event in events.iter().rev() {
        if event.get("category").and_then(Value::as_str) != Some("debug") {
            continue;
        }
        if let Some(result) = event
            .get("data")
            .and_then(|data| data.get("result"))
            .and_then(Value::as_str)
        {
            return Some(result.to_string());
        }
    }
    None
}

/// Run one prepared task on its own thread and database connection. Used by
/// scheduled fires and startup recovery; the fresh prompt broker lets a window
/// that selects the task answer its confirmations.
pub fn spawn_prepared_task(
    database: PathBuf,
    prepared: PreparedTask,
    provider_override: Option<Arc<dyn ChatProvider>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let store = match Store::open(&database) {
            Ok(store) => store,
            Err(error) => {
                eprintln!("[runner] could not open the database: {error}");
                return;
            }
        };
        let store = Arc::new(Mutex::new(store));
        let broker = Arc::new(PromptBroker::new());
        let _ = run_prepared_task_with_broker(store, prepared, provider_override, Some(broker));
    })
}
