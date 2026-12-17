//! Running one prepared task to completion, from `agent/runtime/runner.py`.
//!
//! The runner reports the start event, builds the provider and tool registry, runs
//! the ReAct loop and settles the task row (`success` / `failed` / user `stopped`)
//! with the closing debug event. Background task naming, memory extraction, MCP and
//! the team/workflow runtimes are outside this slice; the task row still finishes
//! with its answer.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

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

    // The source repoints the process-wide limiter on every provider write; the
    // desktop window has no such hook for a task started elsewhere, so the task
    // start re-reads the stored endpoints before the first request.
    if let Ok(store) = store.lock() {
        if let Ok(providers) = store.list_providers() {
            crate::rate_limit::provider_throttle().configure_endpoints(&providers);
        }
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
        Err(_) => (
            Vec::new(),
            dao_rs::DEFAULT_MAX_PROMPT_CHARS as usize,
            true,
        ),
    };
    let mut env = ToolEnv::new(prepared.base_dir.as_deref(), prepared.permission_mode);
    env.access.set_policy(access_policy);
    let scratch_dir = crate::output_store::output_root_path(
        prepared.base_dir.as_deref(),
        &prepared.task.session_id,
    );
    env.access.extra_read_roots.push(scratch_dir.clone());
    env.scratch_dir = Some(scratch_dir);
    env.max_tokens = prepared.model.max_input_tokens;
    env.store = Some(store.clone());
    env.memory_enabled = memory_enabled;
    env.prompts = prompts;
    env.session_id = prepared.task.session_id.clone();
    env.task_id = task_id.clone();
    env.should_stop = Some(cancel.clone());
    let tools: Arc<dyn crate::tools::ToolExecutor> = Arc::new(
        ToolRegistry::with_schema_protocol(Arc::new(env), tool_names, &schema_protocol),
    );

    let max_output_tokens = if prepared.model.max_output_tokens > 0 {
        Some(prepared.model.max_output_tokens)
    } else {
        None
    };
    let stop_check: StopCheck = {
        let cancel = cancel.clone();
        Arc::new(move || cancel.load(Ordering::SeqCst))
    };
    let spec = RunSpec {
        user_query: prepared.task.query.clone(),
        user_images: prepared.images.clone(),
        history_messages: Some(prepared.history_messages.clone()),
        initial_messages: None,
        append_user_query: true,
        first_step: 1,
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
        should_stop: Some(stop_check),
        provider,
        tools,
        emitter: emitter.clone(),
        warning: None,
    };

    match run_react_loop(spec) {
        Ok(text) => {
            if cancel.load(Ordering::SeqCst) {
                finish_stopped(&store, &emitter, &task_id, text)
            } else {
                finish_succeeded(&store, &emitter, &task_id, text)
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
    }
}

fn report_start(emitter: &EventEmitter, prepared: &PreparedTask) {
    emitter.debug(
        "Start task execution",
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
            "history_messages": prepared.history_messages.len(),
            "resumed": false,
            "first_step": 1,
            "resume_messages": 0,
        }),
    );
}

fn finish_with(store: &Arc<Mutex<Store>>, task_id: &str, finish: TaskFinish) {
    if let Ok(store) = store.lock() {
        let _ = store.finish_task(task_id, &finish);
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
