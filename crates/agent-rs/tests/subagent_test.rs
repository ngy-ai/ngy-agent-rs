//! `subagent` replayed from the real Python source: `fixtures/subagent.json`
//! pins the tool contract, child-registry exclusions, text clippers and every
//! nested-loop scenario (events, report, provider requests, stop checks).

use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use agent_rs::events::{EventEmitter, VecSink};
use agent_rs::jsonutil::dumps_ascii;
use agent_rs::loop_run::{RunSpec, StopCheck, run_react_loop};
use agent_rs::provider::{
    ChatProvider, CompletionTurn, FailureKind, LlmFailure, ProviderConfig, RequestOptions,
};
use agent_rs::streaming::StreamDelta;
use agent_rs::subagent::{
    CHILD_EXCLUDED_TOOLS, DEFAULT_SUBAGENT_MAX_STEPS, EVENT_TEXT_LIMIT, SubagentRunner,
    TITLE_LIMIT, clip_text, clip_value, first_line,
};
use agent_rs::tools::subagent::{self as subagent_tool, NO_RUNNER_TEXT};
use agent_rs::tools::{IMPLEMENTED_TOOLS, PermissionMode, ToolEnv, ToolExecutor, ToolRegistry};
use regex::Regex;
use serde_json::{Map, Value, json};
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/subagent.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("subagent.json")
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("arguments object")
}

fn normalize_string(text: &str, root: &Path, canonical: &Path) -> String {
    let mut normalized = text.to_string();
    for path in [root, canonical] {
        let raw = path.to_string_lossy().to_string();
        let forward = raw.replace('\\', "/");
        normalized = normalized.replace(&raw, "<root>");
        normalized = normalized.replace(&forward, "<root>");
    }
    normalized
}

fn normalize_value(value: &Value, root: &Path, canonical: &Path) -> Value {
    match value {
        Value::String(text) => Value::String(normalize_string(text, root, canonical)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| normalize_value(item, root, canonical))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), normalize_value(item, root, canonical)))
                .collect(),
        ),
        other => other.clone(),
    }
}

struct RecordingRunner {
    seen: Mutex<Vec<String>>,
    report: Box<dyn Fn(&str) -> String + Send + Sync>,
}

impl RecordingRunner {
    fn echo(prefix: &'static str) -> Self {
        Self {
            seen: Mutex::new(Vec::new()),
            report: Box::new(move |prompt| format!("{prefix}{prompt}")),
        }
    }
}

impl SubagentRunner for RecordingRunner {
    fn run(&self, prompt: &str) -> String {
        self.seen.lock().unwrap().push(prompt.to_string());
        (self.report)(prompt)
    }
}

fn assert_outcome(
    name: &str,
    side: &str,
    expected: &Value,
    actual: Result<String, (String, Option<String>)>,
) {
    if let Some(value) = expected.get("value") {
        let text = actual
            .unwrap_or_else(|error| panic!("{name} ({side}): expected value, got {}", error.0));
        assert_eq!(text, value.as_str().unwrap(), "{name} ({side}): value");
    } else {
        let message = expected["error"].as_str().unwrap();
        let reason = expected["reason"].as_str().map(str::to_string);
        let (actual_message, actual_reason) = actual
            .err()
            .unwrap_or_else(|| panic!("{name} ({side}): expected error {message:?}"));
        assert_eq!(actual_message, message, "{name} ({side}): error text");
        assert_eq!(actual_reason, reason, "{name} ({side}): error reason");
    }
}

#[test]
fn tool_contract_matches_the_source() {
    let data = fixture();
    assert_eq!(data["no_runner_text"].as_str().unwrap(), NO_RUNNER_TEXT);
    for case in data["tool_cases"].as_array().expect("tool_cases") {
        let name = case["name"].as_str().unwrap();
        let arguments = args(case["arguments"].clone());

        let without = subagent_tool::execute(&arguments, None)
            .map(|outcome| outcome.model_text)
            .map_err(|error| (error.message, error.reason));
        assert_outcome(name, "without_runner", &case["without_runner"], without);

        let runner = RecordingRunner::echo("report: ");
        let with = subagent_tool::execute(&arguments, Some(&runner))
            .map(|outcome| outcome.model_text)
            .map_err(|error| (error.message, error.reason));
        assert_outcome(name, "with_runner", &case["with_runner"], with);
        let expected_seen: Vec<String> = case["with_runner"]["received"]
            .as_array()
            .expect("received")
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            *runner.seen.lock().unwrap(),
            expected_seen,
            "{name}: runner prompt"
        );
    }
}

#[test]
fn registry_binding_matches_the_source() {
    let data = fixture();
    for case in data["registry_cases"].as_array().expect("registry_cases") {
        let name = case["name"].as_str().unwrap();
        let arguments = args(case["arguments"].clone());
        let env = Arc::new(ToolEnv::new(None, PermissionMode::DenyAll));
        let mut registry = ToolRegistry::new(env, vec!["subagent".to_string()]);
        let runner: Arc<RecordingRunner> = Arc::new(RecordingRunner::echo("final: "));
        let expected_seen: Vec<String> = case["seen"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect();
        if !expected_seen.is_empty() {
            let dynamic: Arc<dyn SubagentRunner> = runner.clone();
            registry.set_subagent_runner(dynamic);
        }
        let outcome = registry
            .execute_tool("subagent", &arguments, &EventEmitter::disabled())
            .map(|outcome| outcome.model_text)
            .map_err(|error| (error.message, error.reason));
        assert_outcome(name, "registry", &case["outcome"], outcome);
        assert_eq!(
            *runner.seen.lock().unwrap(),
            expected_seen,
            "{name}: seen prompts"
        );
    }
}

#[test]
fn text_helpers_match_the_source() {
    let data = fixture();
    let helpers = &data["text_helpers"];
    let limits = &helpers["limits"];
    assert_eq!(
        limits["event_text_limit"].as_u64().unwrap() as usize,
        EVENT_TEXT_LIMIT
    );
    assert_eq!(
        limits["title_limit"].as_u64().unwrap() as usize,
        TITLE_LIMIT
    );
    assert_eq!(
        limits["default_max_steps"].as_u64().unwrap() as usize,
        DEFAULT_SUBAGENT_MAX_STEPS
    );
    for case in helpers["clip_text"].as_array().unwrap() {
        assert_eq!(
            json!(clip_text(&case["value"], EVENT_TEXT_LIMIT)),
            case["result"],
            "clip_text {:?}",
            case["value"]
        );
    }
    for case in helpers["clip"].as_array().unwrap() {
        assert_eq!(
            clip_value(&case["value"], 5),
            case["result"],
            "clip {:?}",
            case["value"]
        );
    }
    for case in helpers["first_line"].as_array().unwrap() {
        assert_eq!(
            json!(first_line(&case["value"], TITLE_LIMIT)),
            case["result"],
            "first_line {:?}",
            case["value"]
        );
    }
}

#[test]
fn child_tool_list_matches_the_source() {
    let data = fixture();
    let info = &data["child_registry"];
    let expected_excluded: Vec<String> = info["excluded_tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect();
    let mut actual_excluded: Vec<String> = CHILD_EXCLUDED_TOOLS
        .iter()
        .map(|name| name.to_string())
        .collect();
    actual_excluded.sort();
    assert_eq!(actual_excluded, expected_excluded);

    let child_names: Vec<String> = IMPLEMENTED_TOOLS
        .iter()
        .filter(|name| !CHILD_EXCLUDED_TOOLS.contains(name))
        .map(|name| name.to_string())
        .collect();
    let mut expected_child: Vec<String> = info["child_tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .filter(|name| IMPLEMENTED_TOOLS.contains(&name.as_str()))
        .collect();
    expected_child.sort();
    let mut actual_sorted = child_names.clone();
    actual_sorted.sort();
    assert_eq!(actual_sorted, expected_child);
    assert!(!child_names.iter().any(|name| name == "subagent"));
    assert!(!child_names.iter().any(|name| name.starts_with("task_")));
    for name in ["todo_write", "exec_command", "read_file", "write_file"] {
        assert!(
            child_names.iter().any(|tool| tool == name),
            "missing {name}"
        );
    }
}

struct ScriptedProvider {
    config: ProviderConfig,
    turns: Mutex<VecDeque<Value>>,
    requests: Mutex<Vec<Value>>,
    saw_extra_options: AtomicBool,
}

impl ChatProvider for ScriptedProvider {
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
        options: &RequestOptions,
    ) -> Value {
        if options.max_tokens.is_some() || options.thinking_mode {
            self.saw_extra_options.store(true, Ordering::SeqCst);
        }
        let tool_names: Vec<String> = tools
            .unwrap_or(&[])
            .iter()
            .filter_map(|entry| {
                entry
                    .get("function")
                    .and_then(|function| function.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect();
        self.requests.lock().unwrap().push(json!({
            "messages": messages,
            "tool_names": tool_names,
            "kwargs": {"tool_choice": options.tool_choice},
        }));
        json!({"messages": messages, "tools": tools.unwrap_or(&[])})
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let turn = self
            .turns
            .lock()
            .unwrap()
            .pop_front()
            .expect("the subagent asked for more turns than scripted");
        if let Some(message) = turn.get("raise").and_then(Value::as_str) {
            return Err(LlmFailure::describe(
                &self.config,
                FailureKind::Unknown,
                None,
                message,
                "RuntimeError",
            ));
        }
        let content = turn.get("content").and_then(Value::as_str).unwrap_or("");
        let calls: Vec<Value> = turn
            .get("calls")
            .and_then(Value::as_array)
            .map(|calls| {
                calls
                    .iter()
                    .map(|call| {
                        let parts = call.as_array().expect("call tuple");
                        json!({
                            "id": parts[2].as_str().unwrap(),
                            "type": "function",
                            "function": {
                                "name": parts[0].as_str().unwrap(),
                                "arguments": dumps_ascii(&parts[1]),
                            },
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut message = json!({"role": "assistant", "content": content});
        if !calls.is_empty() {
            message
                .as_object_mut()
                .unwrap()
                .insert("tool_calls".to_string(), Value::Array(calls));
        }
        Ok(CompletionTurn {
            message,
            finish_reason: None,
            raw_response: json!({}),
        })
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

/// Normalize ids/times and verify one event's `subagent_id` shape.
fn normalize_event_data(data: &mut Value, root: &Path, canonical: &Path) -> Result<String, String> {
    *data = normalize_value(data, root, canonical);
    let object = data.as_object_mut().expect("event data object");
    let id = object
        .get("subagent_id")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing subagent_id".to_string())?
        .to_string();
    let id_pattern = Regex::new(r"^sa-[0-9a-f]{8}$").unwrap();
    if !id_pattern.is_match(&id) {
        return Err(format!("bad subagent_id: {id}"));
    }
    object.insert("subagent_id".to_string(), json!("<sa>"));
    if object.contains_key("duration_ms") {
        object.insert("duration_ms".to_string(), json!("<ms>"));
    }
    Ok(id)
}

#[test]
fn nested_loop_scenarios_match_the_source() {
    let data = fixture();
    let child_names: Vec<String> = IMPLEMENTED_TOOLS
        .iter()
        .filter(|name| !CHILD_EXCLUDED_TOOLS.contains(name))
        .map(|name| name.to_string())
        .collect();
    for scenario in data["scenarios"].as_array().expect("scenarios") {
        let name = scenario["name"].as_str().unwrap();
        let directory = TempDir::new().unwrap();
        let root = directory.path();
        fs::write(root.join("notes.txt"), b"hello subagent\n").unwrap();
        let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());

        let mut env = ToolEnv::new(
            Some(&root.to_string_lossy().to_string()),
            PermissionMode::AutoApprove,
        );
        env.task_id = "task-subagent".to_string();
        let mut parent = ToolRegistry::with_schema_protocol(
            Arc::new(env),
            IMPLEMENTED_TOOLS
                .iter()
                .map(|name| name.to_string())
                .collect(),
            "openai",
        );

        let turns: VecDeque<Value> = scenario["turns"]
            .as_array()
            .map(|turns| turns.iter().cloned().collect())
            .unwrap_or_default();
        let provider = Arc::new(ScriptedProvider {
            config: provider_config(),
            turns: Mutex::new(turns),
            requests: Mutex::new(Vec::new()),
            saw_extra_options: AtomicBool::new(false),
        });
        let sink = Arc::new(VecSink::new());
        let emitter = EventEmitter::new(Some("task-subagent".to_string()), Some(sink.clone()));
        let stop_counter = Arc::new(AtomicUsize::new(0));
        let threshold = scenario["stop_threshold"].as_u64();
        let stop_check: StopCheck = {
            let counter = stop_counter.clone();
            Arc::new(move || {
                let count = counter.fetch_add(1, Ordering::SeqCst) + 1;
                threshold.is_some_and(|limit| count as u64 >= limit)
            })
        };
        let max_steps = scenario["max_steps"].as_u64().unwrap() as usize;
        parent.attach_subagent_with_steps(
            provider.clone(),
            emitter.clone(),
            Some(stop_check),
            false,
            max_steps,
        );

        let mut arguments = Map::new();
        arguments.insert("prompt".to_string(), scenario["prompt"].clone());
        let outcome = parent
            .execute_tool("subagent", &arguments, &emitter)
            .unwrap_or_else(|error| panic!("{name}: tool error {}", error.message));
        assert_eq!(
            outcome.model_text,
            scenario["report"].as_str().unwrap(),
            "{name}: report"
        );

        let mut actual_events = Vec::new();
        let mut ids = Vec::new();
        for event in sink.snapshot() {
            if event.category != "subagent" {
                continue;
            }
            let mut event_data: Value = serde_json::from_str(&event.data).expect("event data");
            let id = normalize_event_data(&mut event_data, root, &canonical)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            ids.push(id);
            assert!(event.collapsed, "{name}: subagent events are collapsed");
            actual_events.push(json!({
                "task_id": event.task_id,
                "category": event.category,
                "title": event.title,
                "data": event_data,
            }));
        }
        assert_eq!(
            Value::Array(actual_events),
            scenario["events"],
            "{name}: subagent events"
        );
        if !ids.is_empty() {
            assert!(
                ids.iter().all(|id| id == &ids[0]),
                "{name}: all events share one subagent id"
            );
        }

        let expected_requests = scenario["requests"].as_array().unwrap();
        let actual_requests = provider.requests.lock().unwrap().clone();
        assert_eq!(
            actual_requests.len(),
            expected_requests.len(),
            "{name}: request count"
        );
        for (index, (actual, expected)) in actual_requests
            .iter()
            .zip(expected_requests.iter())
            .enumerate()
        {
            let actual_messages = normalize_value(&actual["messages"], root, &canonical);
            assert_eq!(
                actual_messages,
                expected["messages"],
                "{name}: request {} messages",
                index + 1
            );
            assert_eq!(
                actual["kwargs"],
                expected["kwargs"],
                "{name}: request {} kwargs",
                index + 1
            );
            let tool_names: Vec<String> = actual["tool_names"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_string())
                .collect();
            assert_eq!(
                tool_names,
                child_names,
                "{name}: request {} tools",
                index + 1
            );
        }
        assert!(
            !provider.saw_extra_options.load(Ordering::SeqCst),
            "{name}: child requests must carry only tool_choice"
        );
        assert_eq!(
            stop_counter.load(Ordering::SeqCst) as u64,
            scenario["stop_calls"].as_u64().unwrap(),
            "{name}: stop checks"
        );
    }
}

#[test]
fn attach_subagent_requires_the_tool_and_runs_in_the_parent_loop() {
    let base_config = provider_config();
    let plain_provider: Arc<dyn ChatProvider> = Arc::new(ScriptedProvider {
        config: base_config,
        turns: Mutex::new(VecDeque::new()),
        requests: Mutex::new(Vec::new()),
        saw_extra_options: AtomicBool::new(false),
    });
    let env = Arc::new(ToolEnv::new(None, PermissionMode::DenyAll));
    let mut without = ToolRegistry::new(env.clone(), vec!["read_file".to_string()]);
    without.attach_subagent(plain_provider.clone(), EventEmitter::disabled(), None, true);
    assert!(!without.has_subagent_runner());
    let mut with = ToolRegistry::new(env, vec!["subagent".to_string()]);
    with.attach_subagent(plain_provider, EventEmitter::disabled(), None, true);
    assert!(with.has_subagent_runner());

    // A real parent ReAct loop: the timeline gets one `subagent` tool pair, the
    // child's read_file never becomes a parent event or parent message.
    let directory = TempDir::new().unwrap();
    let root = directory.path();
    fs::write(root.join("notes.txt"), b"hello subagent\n").unwrap();
    let mut env = ToolEnv::new(
        Some(&root.to_string_lossy().to_string()),
        PermissionMode::AutoApprove,
    );
    env.task_id = "task-parent".to_string();
    let mut registry = ToolRegistry::with_schema_protocol(
        Arc::new(env),
        IMPLEMENTED_TOOLS
            .iter()
            .map(|name| name.to_string())
            .collect(),
        "openai",
    );
    let script = json!([
        {"calls": [["subagent", {"prompt": "Read notes.txt and report"}, "call-parent-1"]]},
        {"calls": [["read_file", {"file_path": "notes.txt", "encoding": "utf-8"}, "call-child-1"]]},
        {"content": "The notes say hello."},
        {"content": "Parent done."},
    ]);
    let provider = Arc::new(ScriptedProvider {
        config: provider_config(),
        turns: Mutex::new(script.as_array().unwrap().iter().cloned().collect()),
        requests: Mutex::new(Vec::new()),
        saw_extra_options: AtomicBool::new(false),
    });
    let dynamic: Arc<dyn ChatProvider> = provider.clone();
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(Some("task-parent".to_string()), Some(sink.clone()));
    registry.attach_subagent(dynamic.clone(), emitter.clone(), None, false);
    let tools: Arc<dyn ToolExecutor> = Arc::new(registry);

    let spec = RunSpec {
        user_query: "delegate the reading".to_string(),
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
        base_dir: Some(root.to_string_lossy().to_string()),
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

    let events = sink.snapshot();
    let tool_call_names: Vec<String> = events
        .iter()
        .filter(|event| event.category == "tool_call")
        .map(|event| {
            serde_json::from_str::<Value>(&event.data).unwrap()["name"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(tool_call_names, vec!["subagent"]);
    let phases: Vec<String> = events
        .iter()
        .filter(|event| event.category == "subagent")
        .map(|event| {
            serde_json::from_str::<Value>(&event.data).unwrap()["phase"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(phases, vec!["started", "tool", "done"]);

    let requests = provider.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 4);
    let child_request = &requests[1];
    let child_messages = child_request["messages"].as_array().unwrap();
    assert_eq!(child_messages[0]["role"], "system");
    assert!(
        child_messages[0]["content"]
            .as_str()
            .unwrap()
            .starts_with("You are a subagent.")
    );
    assert_eq!(child_messages[1]["content"], "Read notes.txt and report");
    let child_second = requests[2]["messages"].as_array().unwrap();
    assert_eq!(child_second.last().unwrap()["name"], "read_file");

    let parent_final = requests[3]["messages"].as_array().unwrap();
    let parent_tool_names: Vec<&str> = parent_final
        .iter()
        .filter(|message| message["role"] == "tool")
        .filter_map(|message| message["name"].as_str())
        .collect();
    assert_eq!(parent_tool_names, vec!["subagent"]);
    assert!(
        parent_final
            .iter()
            .any(|message| message["content"] == "The notes say hello.")
    );
    assert!(
        !parent_final
            .iter()
            .any(|message| message["name"] == "read_file")
    );
}
