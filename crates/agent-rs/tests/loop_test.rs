//! ReAct loop fixture tests: same scripted providers/tools as the Python fixture,
//! same events, requests, executed calls and results (timing values normalized).
//!
//! The Python `unknown_tool` case is skipped here on purpose: the source raises a
//! pydantic `ValidationError` when an unregistered tool returns its dict error and
//! records that version-specific text as the tool result. The Rust registry returns
//! the JSON error string cleanly; the difference is recorded in `DECISIONS.md`.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::jsonutil::dumps;
use agent_rs::loop_run::{RunSpec, run_react_loop};
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, message_from_payload,
};
use agent_rs::streaming::{StreamDelta, ToolCallFragment};
use agent_rs::tools::{ToolError, ToolExecutor, ToolOutcome};
use serde_json::{Map, Value, json};

const LOOP: &str = include_str!("../fixtures/loop.json");

fn parse_json(text: &str) -> Value {
    serde_json::from_str(text).expect("fixture is valid JSON")
}

enum ScriptStep {
    Stream(Vec<StreamDelta>),
    OneShot(CompletionTurn),
}

struct ScriptedProvider {
    config: ProviderConfig,
    supports_streaming: bool,
    script: Mutex<VecDeque<ScriptStep>>,
    requests: Mutex<Vec<Vec<Value>>>,
}

impl ChatProvider for ScriptedProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn supports_streaming(&self) -> bool {
        self.supports_streaming
    }

    fn build_request_payload(
        &self,
        messages: &[Value],
        tools: Option<&[Value]>,
        _options: &agent_rs::provider::RequestOptions,
    ) -> Value {
        self.requests.lock().unwrap().push(messages.to_vec());
        json!({"messages": messages, "tools": tools.unwrap_or(&[])})
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        match self.script.lock().unwrap().pop_front() {
            Some(ScriptStep::OneShot(turn)) => Ok(turn),
            _ => panic!("one-shot request without a scripted one-shot turn"),
        }
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        match self.script.lock().unwrap().pop_front() {
            Some(ScriptStep::Stream(deltas)) => Ok(deltas),
            _ => panic!("stream request without a scripted stream turn"),
        }
    }
}

struct ScriptedTools {
    results: HashMap<String, String>,
    executed: Mutex<Vec<(String, Value)>>,
}

impl ToolExecutor for ScriptedTools {
    fn schemas(&self) -> Vec<Value> {
        Vec::new()
    }

    fn execute_tool(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        _emitter: &EventEmitter,
    ) -> Result<ToolOutcome, ToolError> {
        self.executed
            .lock()
            .unwrap()
            .push((name.to_string(), Value::Object(arguments.clone())));
        let text = self
            .results
            .get(name)
            .cloned()
            .unwrap_or_else(|| format!("{{\"error\": \"Tool '{name}' not found\"}}"));
        Ok(ToolOutcome {
            model_text: text,
            event_category: None,
            event_title: String::new(),
            details: Value::Null,
            images: Vec::new(),
        })
    }
}

fn config() -> ProviderConfig {
    ProviderConfig {
        provider_protocol: "openai".to_string(),
        model: "fake-model".to_string(),
        api_key: String::new(),
        base_url: None,
        max_input_tokens: 0,
        supports_image_input: false,
    }
}

fn provider_with(script: Vec<ScriptStep>, supports_streaming: bool) -> ScriptedProvider {
    ScriptedProvider {
        config: config(),
        supports_streaming,
        script: Mutex::new(script.into()),
        requests: Mutex::new(Vec::new()),
    }
}

fn text(content: &str) -> StreamDelta {
    StreamDelta {
        content: content.to_string(),
        ..Default::default()
    }
}

fn reasoning(content: &str) -> StreamDelta {
    StreamDelta {
        reasoning: content.to_string(),
        ..Default::default()
    }
}

fn tool_fragment(index: i64, id: &str, name: &str, arguments: &str) -> StreamDelta {
    StreamDelta {
        tool_calls: vec![ToolCallFragment {
            index,
            id: id.to_string(),
            name: name.to_string(),
            arguments: arguments.to_string(),
        }],
        ..Default::default()
    }
}

fn finish(reason: &str) -> StreamDelta {
    StreamDelta {
        finish_reason: Some(reason.to_string()),
        ..Default::default()
    }
}

fn read_turn(content: &str, id: &str, name: &str, arguments: &str) -> Vec<StreamDelta> {
    read_turn_thinking("think", content, id, name, arguments)
}

fn read_turn_thinking(
    thinking: &str,
    content: &str,
    id: &str,
    name: &str,
    arguments: &str,
) -> Vec<StreamDelta> {
    let mut deltas = vec![reasoning(thinking)];
    if !content.is_empty() {
        deltas.push(text(content));
    }
    deltas.push(tool_fragment(0, id, name, ""));
    deltas.push(tool_fragment(0, "", "", arguments));
    deltas.push(finish("tool_calls"));
    deltas
}

struct CaseScript {
    provider: ScriptedProvider,
    results: HashMap<String, String>,
    stream: bool,
    max_steps: usize,
    stop_after: Option<usize>,
}

fn script_for(name: &str) -> CaseScript {
    let body = |results: &[(&str, &str)]| -> HashMap<String, String> {
        results
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    };
    match name {
        "streaming_two_steps" => CaseScript {
            provider: provider_with(
                vec![
                    ScriptStep::Stream(read_turn_thinking(
                        "I should read the file. ",
                        "Reading.",
                        "call-1",
                        "read_file",
                        "{\"file_path\": \"a.txt\"}",
                    )),
                    ScriptStep::Stream(vec![
                        reasoning("The file is short."),
                        text("done"),
                        finish("stop"),
                    ]),
                ],
                true,
            ),
            results: body(&[("read_file", "file body")]),
            stream: true,
            max_steps: 4,
            stop_after: None,
        },
        "one_shot" => {
            let message = message_from_payload(&json!({
                "role": "assistant",
                "content": "one shot",
                "reasoning_content": "quiet thinking",
            }));
            let raw_response = json!({
                "object": "chat.completion",
                "choices": [{
                    "index": 0,
                    "message": message,
                    "finish_reason": "stop",
                }],
                "usage": {"prompt_tokens": 3, "completion_tokens": 2, "total_tokens": 5},
            });
            CaseScript {
                provider: provider_with(
                    vec![ScriptStep::OneShot(CompletionTurn {
                        message,
                        finish_reason: Some("stop".to_string()),
                        raw_response,
                    })],
                    false,
                ),
                results: body(&[]),
                stream: false,
                max_steps: 4,
                stop_after: None,
            }
        }
        "step_limit" => CaseScript {
            provider: provider_with(
                vec![
                    ScriptStep::Stream(read_turn(
                        "",
                        "c1",
                        "read_file",
                        "{\"file_path\": \"a.txt\"}",
                    )),
                    ScriptStep::Stream(read_turn(
                        "",
                        "c2",
                        "read_file",
                        "{\"file_path\": \"a.txt\"}",
                    )),
                ],
                true,
            ),
            results: body(&[("read_file", "file body")]),
            stream: true,
            max_steps: 2,
            stop_after: None,
        },
        "stopped_mid_tools" => CaseScript {
            provider: provider_with(
                vec![
                    ScriptStep::Stream(read_turn(
                        "",
                        "c1",
                        "read_file",
                        "{\"file_path\": \"a.txt\"}",
                    )),
                    ScriptStep::Stream(vec![text("never reached")]),
                ],
                true,
            ),
            results: body(&[("read_file", "file body")]),
            stream: true,
            max_steps: 4,
            stop_after: Some(2),
        },
        "fallback_parse" => CaseScript {
            provider: provider_with(
                vec![
                    ScriptStep::Stream(vec![
                        reasoning("think"),
                        text(
                            "{\"name\": \"read_file\", \"arguments\": {\"file_path\": \"f.txt\"}}",
                        ),
                        finish("stop"),
                    ]),
                    ScriptStep::Stream(vec![
                        reasoning("think"),
                        text("fallback done"),
                        finish("stop"),
                    ]),
                ],
                true,
            ),
            results: body(&[("read_file", "file body")]),
            stream: true,
            max_steps: 4,
            stop_after: None,
        },
        other => panic!("no script for case {other}"),
    }
}

fn normalize(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                if key == "first_token_ms" || key == "duration_ms" {
                    out.insert(key.clone(), json!("<timing>"));
                } else {
                    out.insert(key.clone(), normalize(item));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(normalize).collect()),
        Value::String(text) if is_uuid(text) => json!("<uuid>"),
        other => other.clone(),
    }
}

/// A generated tool-call id from `_tool_fallback_parse` differs per run.
fn is_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (index, byte) in bytes.iter().enumerate() {
        let hyphen_slot = matches!(index, 8 | 13 | 18 | 23);
        if hyphen_slot {
            if *byte != b'-' {
                return false;
            }
        } else if !byte.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn event_values(sink: &VecSink) -> Vec<Value> {
    sink.snapshot()
        .into_iter()
        .map(|event| {
            let data: Value = serde_json::from_str(&event.data).expect("event data JSON");
            json!({
                "category": event.category,
                "title": event.title,
                "collapsed": event.collapsed,
                "data": normalize(&data),
            })
        })
        .collect()
}

#[test]
fn loop_cases_match_the_source() {
    let fixture = parse_json(LOOP);
    for case in fixture["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        if name == "unknown_tool" {
            continue; // source pydantic bug; see module comment and DECISIONS.md
        }
        let script = script_for(name);
        let provider = Arc::new(script.provider);
        let tools = Arc::new(ScriptedTools {
            results: script.results,
            executed: Mutex::new(Vec::new()),
        });
        let sink = Arc::new(VecSink::new());
        let emitter = EventEmitter::new(
            Some("task-fixture".to_string()),
            Some(sink.clone() as Arc<dyn EventSink>),
        );
        let counter = Arc::new(AtomicUsize::new(0));
        let stop_check = script.stop_after.map(|limit| {
            let counter = counter.clone();
            let check = move || {
                let count = counter.fetch_add(1, Ordering::SeqCst) + 1;
                count > limit
            };
            Arc::new(check) as agent_rs::loop_run::StopCheck
        });
        let spec = RunSpec {
            user_query: "read a.txt".to_string(),
            user_images: Vec::new(),
            history_messages: None,
            initial_messages: None,
            append_user_query: true,
            first_step: 1,
            max_steps: script.max_steps,
            stream: script.stream,
            enable_tools: true,
            thinking_mode: false,
            max_output_tokens: None,
            agent_id: "build".to_string(),
            base_dir: Some("E:/ws/loop-demo".to_string()),
            agent: None,
            agents_md_settings: None,
            session_todos: Vec::new(),
            recalled_memories: Vec::new(),
            memory_max_chars: 4000,
            mcp_status: Vec::new(),
            background: None,
            team: None,
            todo_reminder: false,
            should_stop: stop_check,
            provider: provider.clone(),
            tools: tools.clone() as Arc<dyn ToolExecutor>,
            emitter,
            warning: None,
        };
        let result = run_react_loop(spec).expect("loop should finish");
        assert_eq!(
            case["result"].as_str().unwrap(),
            result,
            "result for {name}"
        );
        assert_eq!(
            normalize(&case["events"]),
            Value::Array(event_values(&sink)),
            "events for {name}"
        );
        let executed: Vec<Value> = tools
            .executed
            .lock()
            .unwrap()
            .iter()
            .map(|(name, arguments)| json!([name, arguments]))
            .collect();
        assert_eq!(
            case["executed"],
            Value::Array(executed),
            "executed calls for {name}"
        );
        let requests: Vec<Value> = provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|messages| Value::Array(messages.clone()))
            .collect();
        assert_eq!(
            normalize(&case["requests"]),
            normalize(&Value::Array(requests)),
            "requests for {name}"
        );
        let _ = dumps;
    }
}
