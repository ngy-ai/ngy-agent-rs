//! Parent-loop wiring for the team runtime: a run with team tools gets a hub,
//! a run without them pays for nothing, and one real ReAct loop spawns a
//! teammate, collects its report through `team_status`, answers, and closes
//! the team on the way out.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::jsonutil::dumps_ascii;
use agent_rs::loop_run::{RunSpec, run_react_loop};
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, RequestOptions,
};
use agent_rs::team::{TEAMMATE_EXCLUDED_TOOLS, TeamHub};
use agent_rs::tools::team_port::sender_of;
use agent_rs::tools::{PermissionMode, ToolEnv, ToolRegistry};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/team.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("team.json")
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

struct RoutingProvider {
    config: ProviderConfig,
    lead_turns: Mutex<VecDeque<Value>>,
    teammate_turns: Mutex<VecDeque<Value>>,
    lead_seen: Mutex<Vec<Vec<Value>>>,
    teammate_tools: Mutex<Vec<String>>,
    calls: AtomicUsize,
}

impl RoutingProvider {
    fn new(lead_turns: Vec<Value>, teammate_turns: Vec<Value>) -> Self {
        Self {
            config: provider_config(),
            lead_turns: Mutex::new(lead_turns.into()),
            teammate_turns: Mutex::new(teammate_turns.into()),
            lead_seen: Mutex::new(Vec::new()),
            teammate_tools: Mutex::new(Vec::new()),
            calls: AtomicUsize::new(0),
        }
    }

    fn is_teammate(messages: &[Value]) -> bool {
        messages
            .first()
            .and_then(|message| message.get("content"))
            .and_then(Value::as_str)
            .is_some_and(|content| content.starts_with("You are 'bob'"))
    }
}

impl ChatProvider for RoutingProvider {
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
        if Self::is_teammate(messages) {
            if let Ok(mut seen) = self.teammate_tools.lock() {
                *seen = tools
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|tool| tool["function"]["name"].as_str())
                    .map(str::to_string)
                    .collect();
            }
        } else {
            self.lead_seen.lock().unwrap().push(messages.to_vec());
        }
        json!({"messages": messages, "tools": tools.unwrap_or(&[])})
    }

    fn chat_completion(&self, payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let messages = payload["messages"].as_array().cloned().unwrap_or_default();
        let teammate = Self::is_teammate(&messages);
        if teammate {
            thread::sleep(Duration::from_millis(150));
        }
        self.calls.fetch_add(1, Ordering::SeqCst);
        let turn = if teammate {
            self.teammate_turns
                .lock()
                .unwrap()
                .pop_front()
                .expect("teammate turn")
        } else {
            self.lead_turns
                .lock()
                .unwrap()
                .pop_front()
                .expect("lead turn")
        };
        let content = turn.get("content").and_then(Value::as_str).unwrap_or("");
        let mut message = Map::new();
        message.insert("role".to_string(), json!("assistant"));
        message.insert("content".to_string(), json!(content));
        let calls: Vec<Value> = turn
            .get("calls")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|call| {
                        json!({
                            "id": call[2].as_str().unwrap(),
                            "type": "function",
                            "function": {
                                "name": call[0].as_str().unwrap(),
                                "arguments": dumps_ascii(&call[1]),
                            },
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let has_calls = !calls.is_empty();
        if has_calls {
            message.insert("tool_calls".to_string(), Value::Array(calls));
        }
        Ok(CompletionTurn {
            message: Value::Object(message),
            finish_reason: Some(if has_calls { "tool_calls" } else { "stop" }.to_string()),
            raw_response: json!({}),
        })
    }

    fn stream_chat_completion(
        &self,
        _payload: &Value,
    ) -> Result<Vec<agent_rs::streaming::StreamDelta>, LlmFailure> {
        panic!("the routing provider is not streaming")
    }
}

#[test]
fn attach_team_requires_team_tools_and_shares_the_right_environment() {
    let data = fixture();
    let env = Arc::new(ToolEnv::new(None, PermissionMode::DenyAll));
    let provider: Arc<dyn ChatProvider> = Arc::new(RoutingProvider::new(Vec::new(), Vec::new()));
    let mut without = ToolRegistry::new(env.clone(), vec!["read_file".to_string()]);
    without.attach_team(provider.clone(), EventEmitter::disabled(), None, true);
    assert!(without.team_hub().is_none());
    assert_eq!(without.team_sender(), "lead");

    let mut with = ToolRegistry::new(env.clone(), vec!["team_spawn".to_string()]);
    with.attach_team(provider, EventEmitter::disabled(), None, true);
    assert!(with.team_hub().is_some());

    let child = env.for_teammate("bob");
    assert_eq!(child.session_id, env.session_id);
    assert_eq!(child.task_id, env.task_id);
    assert_eq!(child.board_owner.as_deref(), Some("bob"));
    assert!(child.todo_private);
    assert!(Arc::ptr_eq(&child.board_tasks, &env.board_tasks));
    assert!(Arc::ptr_eq(&child.memories, &env.memories));
    assert!(Arc::ptr_eq(&child.session_rules, &env.session_rules));
    let stamp = agent_rs::tools::ReadStamp {
        modified_ns: 1,
        size: 2,
    };
    env.record_read("parent-only", stamp);
    assert!(!child.has_full_read("parent-only", stamp));

    let registry = &data["registry"];
    assert_eq!(
        json!(sender_of(
            &registry["team_sender"].as_str().unwrap().to_string()
        )),
        registry["team_sender"]
    );
    assert_eq!(
        json!(child.board_owner.clone().unwrap()),
        registry["claimant"]
    );
    for excluded in TEAMMATE_EXCLUDED_TOOLS {
        assert!(
            registry["excluded_tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|name| name == excluded)
        );
    }
}

#[test]
fn parent_loop_collects_a_teammate_report_and_closes_the_team() {
    let data = fixture();
    let scenario = &data["scenarios"]["loop_integration"];
    let directory = TempDir::new().unwrap();
    let root = directory.path().to_string_lossy().to_string();
    let mut env = ToolEnv::new(Some(&root), PermissionMode::AutoApprove);
    env.task_id = String::new();
    let env = Arc::new(env);
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(
        Some(String::new()),
        Some(sink.clone() as Arc<dyn EventSink>),
    );
    let provider = Arc::new(RoutingProvider::new(
        scenario["lead_turns"].as_array().unwrap().clone(),
        scenario["teammate_turns"].as_array().unwrap().clone(),
    ));
    let mut registry = ToolRegistry::with_schema_protocol(
        env,
        vec![
            "team_spawn".to_string(),
            "team_send".to_string(),
            "team_status".to_string(),
            "team_shutdown".to_string(),
            "read_file".to_string(),
        ],
        "openai",
    );
    registry.attach_team(provider.clone(), emitter.clone(), None, false);
    let team: TeamHub = registry.team_hub().expect("team hub");
    let tools: Arc<dyn agent_rs::tools::ToolExecutor> = Arc::new(registry);
    let spec = RunSpec {
        user_query: "split the work".to_string(),
        user_images: Vec::new(),
        history_messages: None,
        initial_messages: None,
        append_user_query: true,
        first_step: 1,
        max_steps: 10,
        stream: false,
        enable_tools: true,
        thinking_mode: false,
        max_output_tokens: None,
        agent_id: "build".to_string(),
        base_dir: Some(root),
        agent: None,
        agents_md_settings: None,
        session_todos: Vec::new(),
        recalled_memories: Vec::new(),
        memory_max_chars: 4000,
        mcp_status: Vec::new(),
        background: None,
        team: Some(team.clone()),
        todo_reminder: false,
        should_stop: None,
        provider: provider.clone(),
        tools,
        emitter: emitter.clone(),
        warning: None,
    };
    let answer = run_react_loop(spec).expect("loop should finish");
    assert_eq!(json!(answer), scenario["answer"]);

    let last = provider
        .lead_seen
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("lead requests");
    let delivered: Vec<String> = last
        .iter()
        .filter(|message| {
            matches!(
                message.get("role").and_then(Value::as_str),
                Some("user" | "tool")
            )
        })
        .map(|message| message["content"].as_str().unwrap_or("").to_string())
        .collect();
    let expected: Vec<String> = scenario["delivered"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect();
    assert_eq!(delivered[0], expected[0]);
    assert_eq!(delivered[1], expected[1]);
    // The source's test explicitly allows the report to arrive either inside
    // `team_status` or as a step-between event; the conversation must contain
    // each line once either way.
    let conversation = delivered[2..].join("\n---\n");
    assert_eq!(
        conversation
            .matches("[result] bob: Auth is refactored.")
            .count(),
        1
    );
    assert_eq!(
        conversation
            .matches("[idle_notification] bob: Waiting for more work.")
            .count(),
        1
    );
    assert!(conversation.contains("Team: 1 active teammate(s)"));
    let roster_line = conversation
        .lines()
        .find(|line| line.starts_with("- bob:"))
        .expect("roster line");
    assert!(roster_line.contains("role: aut"), "{roster_line}");
    assert!(
        roster_line.contains("working") || roster_line.contains("idle"),
        "{roster_line}"
    );
    assert_eq!(json!(team.roster()), scenario["roster_after"]);

    let teammate_tools = provider.teammate_tools.lock().unwrap().clone();
    assert!(teammate_tools.iter().any(|tool| tool == "team_send"));
    assert!(!teammate_tools.iter().any(|tool| tool == "team_spawn"));
    assert!(
        !teammate_tools
            .iter()
            .any(|tool| tool == "ask_user_question")
    );
}
