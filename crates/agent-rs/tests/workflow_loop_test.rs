//! The parent ReAct loop with `workflow` enabled: the builtin `review-changes`
//! runs its 4 audits + 4 verifications through `ProviderAgentRunner`, the
//! timeline gets the workflow's own events, never the sub-agents' LLM traffic,
//! and the parent conversation sees one tool call whose result is the workflow
//! payload.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use agent_rs::events::{EventEmitter, VecSink};
use agent_rs::jsonutil::dumps_ascii;
use agent_rs::loop_run::{RunSpec, run_react_loop};
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, RequestOptions,
};
use agent_rs::streaming::StreamDelta;
use agent_rs::tools::{PermissionMode, ToolEnv, ToolExecutor, ToolRegistry};
use agent_rs::workflow::store::workflow_directory;
use serde_json::{Value, json};
use tempfile::TempDir;

struct WorkflowProvider {
    config: ProviderConfig,
    parent_calls: AtomicUsize,
    sub_calls: AtomicUsize,
}

impl ChatProvider for WorkflowProvider {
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
        json!({"messages": messages, "tools": tools.unwrap_or(&[])})
    }

    fn chat_completion(&self, payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let messages = payload["messages"].as_array().cloned().unwrap_or_default();
        let system = messages
            .first()
            .and_then(|message| message["content"].as_str())
            .unwrap_or("");
        if system.contains("focused workflow agent") {
            self.sub_calls.fetch_add(1, Ordering::SeqCst);
            let user = messages
                .last()
                .and_then(|message| message["content"].as_str())
                .unwrap_or("");
            let content = if user.contains("Review this change context") {
                json!({"findings": [{"title": "SQL injection", "severity": "high"}]}).to_string()
            } else {
                json!({"isReal": true, "reason": "reproduced"}).to_string()
            };
            return Ok(CompletionTurn {
                message: json!({"role": "assistant", "content": content}),
                finish_reason: Some("stop".to_string()),
                raw_response: json!({}),
            });
        }
        let turn = self.parent_calls.fetch_add(1, Ordering::SeqCst);
        if turn == 0 {
            let arguments =
                json!({"name": "review-changes", "args": {"changes": "query = f'...'"}});
            let message = json!({
                "role": "assistant",
                "content": "",
                "tool_calls": [{
                    "id": "call-parent-1",
                    "type": "function",
                    "function": {
                        "name": "workflow",
                        "arguments": dumps_ascii(&arguments),
                    },
                }],
            });
            Ok(CompletionTurn {
                message,
                finish_reason: Some("tool_calls".to_string()),
                raw_response: json!({}),
            })
        } else {
            Ok(CompletionTurn {
                message: json!({"role": "assistant", "content": "Parent done."}),
                finish_reason: Some("stop".to_string()),
                raw_response: json!({}),
            })
        }
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        panic!("streaming is disabled in this fixture")
    }
}

fn provider_config() -> ProviderConfig {
    ProviderConfig {
        provider_protocol: "openai".to_string(),
        model: "fake-model".to_string(),
        api_key: String::new(),
        base_url: None,
        max_input_tokens: 0,
        supports_image_input: false,
    }
}

#[test]
fn attach_workflow_requires_the_tool() {
    let provider: Arc<dyn ChatProvider> = Arc::new(WorkflowProvider {
        config: provider_config(),
        parent_calls: AtomicUsize::new(0),
        sub_calls: AtomicUsize::new(0),
    });
    let env = Arc::new(ToolEnv::new(None, PermissionMode::DenyAll));
    let mut without = ToolRegistry::new(env.clone(), vec!["read_file".to_string()]);
    without.attach_workflow(provider.clone(), EventEmitter::disabled(), None, None);
    assert!(!without.has_workflow_runner());
    let mut with = ToolRegistry::new(env, vec!["workflow".to_string()]);
    with.attach_workflow(provider, EventEmitter::disabled(), None, None);
    assert!(with.has_workflow_runner());
}

#[test]
fn parent_loop_gets_workflow_events_not_sub_agent_llm_calls() {
    let directory = TempDir::new().unwrap();
    let root = directory.path();
    let root_string = root.to_string_lossy().to_string();
    let mut env = ToolEnv::new(Some(&root_string), PermissionMode::AutoApprove);
    env.task_id = "task-1".to_string();
    let mut registry =
        ToolRegistry::with_schema_protocol(Arc::new(env), vec!["workflow".to_string()], "openai");
    let provider = Arc::new(WorkflowProvider {
        config: provider_config(),
        parent_calls: AtomicUsize::new(0),
        sub_calls: AtomicUsize::new(0),
    });
    let dynamic: Arc<dyn ChatProvider> = provider.clone();
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(Some("task-1".to_string()), Some(sink.clone()));
    registry.attach_workflow(dynamic.clone(), emitter.clone(), None, Some(&root_string));
    let tools: Arc<dyn ToolExecutor> = Arc::new(registry);

    let spec = RunSpec {
        user_query: "review this change".to_string(),
        user_images: Vec::new(),
        history_messages: None,
        initial_messages: None,
        append_user_query: true,
        first_step: 1,
        max_steps: 4,
        stream: false,
        enable_tools: true,
        thinking_mode: false,
        max_output_tokens: None,
        agent_id: "build".to_string(),
        base_dir: Some(root_string.clone()),
        agent: None,
        agents_md_settings: None,
        session_todos: Vec::new(),
        recalled_memories: Vec::new(),
        memory_max_chars: 4000,
        mcp_status: Vec::new(),
        background: None,
        team: None,
        todo_reminder: false,
        should_stop: None,
        provider: dynamic,
        tools,
        emitter: emitter.clone(),
        warning: None,
    };
    let result = run_react_loop(spec).expect("parent loop finishes");
    assert_eq!(result, "Parent done.");
    assert_eq!(provider.sub_calls.load(Ordering::SeqCst), 8);
    assert_eq!(provider.parent_calls.load(Ordering::SeqCst), 2);

    let events = sink.snapshot();
    let workflow_events: Vec<Value> = events
        .iter()
        .filter(|event| event.category == "workflow")
        .map(|event| serde_json::from_str::<Value>(&event.data).unwrap())
        .collect();
    let kinds: Vec<&str> = workflow_events
        .iter()
        .map(|data| data["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds.first(), Some(&"started"));
    assert_eq!(kinds.last(), Some(&"finished"));
    assert_eq!(kinds.iter().filter(|kind| **kind == "agent").count(), 8);
    let finished = workflow_events.last().unwrap();
    assert_eq!(finished["status"], json!("completed"));
    assert_eq!(finished["agents"], json!(8));
    let serialized = serde_json::to_string(&workflow_events).unwrap();
    assert!(serialized.contains("SQL injection"));

    assert_eq!(
        events
            .iter()
            .filter(|event| event.category == "llm_request")
            .count(),
        2,
        "only the parent's two turns are LLM traffic"
    );
    let tool_calls: Vec<String> = events
        .iter()
        .filter(|event| event.category == "tool_call")
        .map(|event| {
            serde_json::from_str::<Value>(&event.data).unwrap()["name"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(tool_calls, vec!["workflow"]);
    let tool_results: Vec<Value> = events
        .iter()
        .filter(|event| event.category == "tool_result")
        .map(|event| serde_json::from_str::<Value>(&event.data).unwrap())
        .collect();
    assert_eq!(tool_results.len(), 1);
    let result_text = tool_results[0]["result"].as_str().unwrap();
    assert!(result_text.contains("\"status\": \"completed\""));
    let payload: Value = serde_json::from_str(result_text).unwrap();
    let run_id = payload["run_id"].as_str().unwrap();
    assert!(run_id.starts_with("wf_review-changes_"));
    let workflow_dir = workflow_directory(Some(&root_string));
    for suffix in [".json", ".journal.jsonl", ".output.json", ".lock"] {
        assert!(
            workflow_dir.join(format!("{run_id}{suffix}")).exists(),
            "missing {suffix}"
        );
    }
}
