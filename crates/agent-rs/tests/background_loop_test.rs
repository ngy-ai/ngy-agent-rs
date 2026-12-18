//! ReAct-loop wiring for background commands (ADR-235): a command started with
//! `run_in_background` is reported by a user message on a later request, and a
//! `Background command finished` debug event is recorded.

use std::sync::{Arc, Mutex};

use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::loop_run::{RunSpec, run_react_loop};
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, message_from_payload,
};
use agent_rs::streaming::StreamDelta;
use agent_rs::tools::background::BackgroundTasks;
use agent_rs::tools::process_sessions;
use agent_rs::tools::{PermissionMode, ToolEnv, ToolRegistry};
use serde_json::{Value, json};
use tempfile::TempDir;

struct LoopProvider {
    config: ProviderConfig,
    script: Mutex<Vec<Value>>,
    requests: Mutex<Vec<Vec<Value>>>,
}

impl ChatProvider for LoopProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn supports_streaming(&self) -> bool {
        false
    }

    fn chat_completion(&self, payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let messages = payload["messages"].as_array().cloned().unwrap_or_default();
        self.requests.lock().unwrap().push(messages);
        let raw = self.script.lock().unwrap().remove(0);
        Ok(CompletionTurn {
            message: message_from_payload(&raw),
            finish_reason: Some("stop".to_string()),
            raw_response: json!({"choices": [{"message": raw}]}),
        })
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        unreachable!("streaming is disabled")
    }
}

fn tool_call_turn(id: &str, name: &str, arguments: Value) -> Value {
    json!({
        "role": "assistant",
        "content": "",
        "tool_calls": [{
            "id": id,
            "type": "function",
            "function": {"name": name, "arguments": arguments.to_string()},
        }],
    })
}

#[test]
fn finished_background_command_reaches_the_next_request() {
    let directory = TempDir::new().unwrap();
    let workspace = directory.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let task_id = format!("task-loop-bg-{}", uuid::Uuid::new_v4());
    let background = Arc::new(BackgroundTasks::new(task_id.clone()));
    let mut env = ToolEnv::new(
        Some(&workspace.to_string_lossy()),
        PermissionMode::AutoApprove,
    );
    env.task_id = task_id.clone();
    env.session_id = "session-loop-bg".to_string();
    env.scratch_dir = Some(directory.path().join("output"));
    env.background = Some(background.clone());
    let registry = Arc::new(ToolRegistry::new(
        Arc::new(env),
        vec!["exec_command".to_string(), "write_stdin".to_string()],
    ));
    #[cfg(windows)]
    let slow = "Start-Sleep -Milliseconds 1200";
    #[cfg(not(windows))]
    let slow = "sleep 1.2";
    let provider = Arc::new(LoopProvider {
        config: ProviderConfig {
            provider_protocol: "openai".to_string(),
            model: "fake-model".to_string(),
            api_key: String::new(),
            base_url: None,
            max_input_tokens: 0,
            supports_image_input: false,
        },
        script: Mutex::new(vec![
            tool_call_turn(
                "c1",
                "exec_command",
                json!({"command": "Write-Output bg-ok", "run_in_background": true, "description": "say bg-ok"}),
            ),
            tool_call_turn(
                "c2",
                "exec_command",
                json!({"command": slow, "description": "wait"}),
            ),
            json!({"role": "assistant", "content": "all done"}),
        ]),
        requests: Mutex::new(Vec::new()),
    });
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(
        Some(task_id.clone()),
        Some(sink.clone() as Arc<dyn EventSink>),
    );
    let spec = RunSpec {
        user_query: "start something in the background".to_string(),
        user_images: Vec::new(),
        history_messages: None,
        initial_messages: None,
        append_user_query: true,
        first_step: 1,
        max_steps: 5,
        stream: false,
        enable_tools: true,
        thinking_mode: false,
        max_output_tokens: None,
        agent_id: "build".to_string(),
        base_dir: Some(workspace.to_string_lossy().to_string()),
        agent: None,
        agents_md_settings: None,
        session_todos: Vec::new(),
        recalled_memories: Vec::new(),
        memory_max_chars: 4000,
        mcp_status: Vec::new(),
        background: Some(background.clone()),
        team: None,
        todo_reminder: false,
        should_stop: None,
        provider: provider.clone(),
        tools: registry.clone(),
        emitter,
        warning: None,
    };
    let result = run_react_loop(spec).expect("loop");
    assert_eq!(result, "all done");
    let requests = provider.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    let final_messages = &requests[2];
    let notification = final_messages
        .iter()
        .find(|message| {
            message["role"] == "user"
                && message["content"]
                    .as_str()
                    .is_some_and(|text| text.contains("<task_notification>"))
        })
        .unwrap_or_else(|| panic!("no background notification in {final_messages:?}"));
    let content = notification["content"].as_str().unwrap();
    assert!(
        content.contains("Background command finished: say bg-ok"),
        "{content}"
    );
    assert!(content.contains("exit code 0"), "{content}");
    assert!(content.contains("bg-ok"), "{content}");
    let events = sink.snapshot();
    let event = events
        .iter()
        .find(|event| event.title == "Background command finished")
        .expect("background finished event");
    let data: Value = serde_json::from_str(&event.data).unwrap();
    assert_eq!(data["commands"][0]["exit_code"], 0);
    assert_eq!(data["commands"][0]["description"], "say bg-ok");
    assert_eq!(process_sessions::stop_task(&task_id), 0);
}
