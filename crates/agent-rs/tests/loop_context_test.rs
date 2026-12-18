//! ReAct-loop wiring for the todo reminder and consumed-result compaction.

use std::sync::{Arc, Mutex};

use agent_rs::context::compact_history::compact_history;
use agent_rs::context::result_budget::apply_result_budget;
use agent_rs::context::todo_reminder::{REMINDER_TEXT, TodoReminder, append_to_last_tool_message};
use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::loop_run::{RunSpec, run_react_loop};
use agent_rs::messages::tool_result_message;
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, RequestOptions, message_from_payload,
};
use agent_rs::streaming::StreamDelta;
use agent_rs::tools::{ToolError, ToolExecutor, ToolOutcome};
use serde_json::{Map, Value, json};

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

    fn build_request_payload(
        &self,
        messages: &[Value],
        tools: Option<&[Value]>,
        _options: &RequestOptions,
    ) -> Value {
        self.requests.lock().unwrap().push(messages.to_vec());
        json!({"messages": messages, "tools": tools.unwrap_or(&[])})
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let raw = self.script.lock().unwrap().remove(0);
        let message = message_from_payload(&raw);
        Ok(CompletionTurn {
            message,
            finish_reason: Some("stop".to_string()),
            raw_response: json!({"choices": [{"message": raw}]}),
        })
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        panic!("no streaming")
    }
}

struct EchoTools {
    result: String,
}

impl ToolExecutor for EchoTools {
    fn schemas(&self) -> Vec<Value> {
        Vec::new()
    }

    fn execute_tool(
        &self,
        _name: &str,
        _arguments: &Map<String, Value>,
        _emitter: &EventEmitter,
    ) -> Result<ToolOutcome, ToolError> {
        Ok(ToolOutcome {
            model_text: self.result.clone(),
            event_category: None,
            event_title: String::new(),
            details: Value::Null,
            images: Vec::new(),
        })
    }
}

fn tool_call_turn(id: &str, name: &str) -> Value {
    json!({
        "role": "assistant",
        "content": "",
        "tool_calls": [{
            "id": id,
            "type": "function",
            "function": {"name": name, "arguments": "{}"},
        }],
    })
}

fn loop_spec(
    provider: Arc<dyn ChatProvider>,
    tools: Arc<dyn ToolExecutor>,
    base_dir: Option<String>,
    todo_reminder: bool,
) -> RunSpec {
    RunSpec {
        user_query: "keep going".to_string(),
        user_images: Vec::new(),
        history_messages: None,
        initial_messages: None,
        append_user_query: true,
        first_step: 1,
        max_steps: 6,
        stream: false,
        enable_tools: true,
        thinking_mode: false,
        max_output_tokens: None,
        agent_id: "build".to_string(),
        base_dir,
        agent: None,
        agents_md_settings: None,
        session_todos: Vec::new(),
        recalled_memories: Vec::new(),
        memory_max_chars: 4000,
        mcp_status: Vec::new(),
        background: None,
        team: None,
        todo_reminder,
        should_stop: None,
        provider,
        tools,
        emitter: EventEmitter::disabled(),
        warning: None,
    }
}

#[test]
fn the_loop_nudges_todos_and_shrinks_consumed_results() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let provider = Arc::new(LoopProvider {
        config: ProviderConfig {
            provider_protocol: "openai".to_string(),
            model: "fake-model".to_string(),
            api_key: String::new(),
            base_url: None,
            max_input_tokens: 2400,
            supports_image_input: false,
        },
        script: Mutex::new(vec![
            tool_call_turn("c1", "read_file"),
            tool_call_turn("c2", "read_file"),
            tool_call_turn("c3", "read_file"),
            tool_call_turn("c4", "read_file"),
            tool_call_turn("c5", "read_file"),
            json!({"role": "assistant", "content": "done"}),
        ]),
        requests: Mutex::new(Vec::new()),
    });
    let tools = Arc::new(EchoTools {
        result: "R".repeat(2000),
    });
    let spec = loop_spec(
        provider.clone(),
        tools,
        Some(workspace.to_string_lossy().into_owned()),
        true,
    );
    assert_eq!(run_react_loop(spec).unwrap(), "done");
    let requests = provider.requests.lock().unwrap();
    assert_eq!(requests.len(), 6);
    let last = &requests[5];
    let tool_messages: Vec<&Value> = last
        .iter()
        .filter(|message| message["role"] == "tool")
        .collect();
    assert_eq!(tool_messages.len(), 5);
    assert!(
        tool_messages[0]["content"]
            .as_str()
            .unwrap()
            .starts_with("[Earlier tool result saved at "),
        "oldest consumed result is shortened first"
    );
    assert_eq!(
        tool_messages[2]["content"]
            .as_str()
            .unwrap()
            .matches("R")
            .count(),
        2000
    );
    assert_eq!(
        tool_messages[3]["content"]
            .as_str()
            .unwrap()
            .matches("R")
            .count(),
        2000
    );
    assert_eq!(
        tool_messages[4]["content"]
            .as_str()
            .unwrap()
            .matches("R")
            .count(),
        2000
    );
    assert!(
        tool_messages[2]["content"]
            .as_str()
            .unwrap()
            .ends_with(REMINDER_TEXT),
        "the third round carries the todo reminder on its last tool result"
    );
}

#[test]
fn todo_reminder_rules_match_the_source() {
    let mut reminder = TodoReminder::default();
    assert_eq!(reminder.record(["read_file"]), None);
    assert_eq!(reminder.record(["read_file", "grep"]), None);
    assert_eq!(
        reminder.record(["exec_command"]),
        Some(REMINDER_TEXT.to_string())
    );
    assert_eq!(reminder.record(["todo_write", "read_file"]), None);
    assert_eq!(reminder.record(["read_file"]), None);
    assert_eq!(reminder.record(["read_file"]), None);
    assert_eq!(
        reminder.record(["read_file"]),
        Some(REMINDER_TEXT.to_string())
    );

    let mut messages = vec![
        json!({"role": "assistant", "content": ""}),
        tool_result_message("c1", "read_file", "first"),
        tool_result_message("c2", "read_file", "second"),
    ];
    assert!(append_to_last_tool_message(&mut messages, 1, REMINDER_TEXT));
    assert_eq!(messages[1]["content"], "first");
    assert_eq!(messages[2]["content"], format!("second\n\n{REMINDER_TEXT}"));
}

#[test]
fn write_failures_keep_the_full_context() {
    let directory = tempfile::tempdir().unwrap();
    let blocker = directory.path().join("not-a-dir");
    std::fs::write(&blocker, b"x").unwrap();
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(
        Some("task-test".to_string()),
        Some(sink.clone() as Arc<dyn EventSink>),
    );

    let long = "x".repeat(250_000);
    let mut messages = vec![tool_result_message("call-fail", "read_file", &long)];
    let summary = apply_result_budget(
        &mut messages,
        0,
        Some(blocker.to_string_lossy().as_ref()),
        &emitter,
        1,
        None,
        None,
    );
    assert_eq!(summary.failed.len(), 1);
    assert_eq!(messages[0]["content"], long);
    let events = sink.snapshot();
    assert_eq!(
        events.last().unwrap().title,
        "Tool result budget failed: read_file"
    );

    let mut history = vec![
        json!({"role": "system", "content": "system"}),
        json!({"role": "user", "content": "q"}),
        json!({"role": "assistant", "content": "o".repeat(3000)}),
        json!({"role": "assistant", "content": "o".repeat(3000)}),
        json!({"role": "assistant", "content": "o".repeat(3000)}),
        json!({"role": "user", "content": "recent-1"}),
        json!({"role": "user", "content": "recent-2"}),
        json!({"role": "user", "content": "recent-3"}),
        json!({"role": "user", "content": "recent-4"}),
        json!({"role": "user", "content": "recent-5"}),
    ];
    let before = history.clone();
    let provider = LoopProvider {
        config: ProviderConfig {
            provider_protocol: "openai".to_string(),
            model: "fake-model".to_string(),
            api_key: String::new(),
            base_url: None,
            max_input_tokens: 0,
            supports_image_input: false,
        },
        script: Mutex::new(Vec::new()),
        requests: Mutex::new(Vec::new()),
    };
    let summary = compact_history(
        &mut history,
        "do the thing",
        &provider,
        Some(blocker.to_string_lossy().as_ref()),
        &emitter,
        1,
        0,
        Some(1_000_000),
        None,
    );
    assert!(summary.reason.starts_with("transcript write failed:"));
    assert_eq!(history, before);
}
