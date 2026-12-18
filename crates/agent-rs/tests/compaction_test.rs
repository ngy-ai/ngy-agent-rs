//! Compaction rules replayed from the real Python implementations in
//! `fixtures/compaction.json`, plus loop wiring for compaction and the todo nudge.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use agent_rs::context::compact_history::{
    CompactSummary, compact_history, split, summary_enabled, summary_input, summary_input_budget,
    token_cap,
};
use agent_rs::context::micro_compact::{
    ContextSummary, StepSummary, apply_micro_compact, estimate_chars, fit_tool_results, mark_seen,
    prepare_context, resolve_context_limit,
};
use agent_rs::context::result_budget::{ResultBudgetSummary, apply_result_budget};
use agent_rs::context::snip_compact::apply_snip_compact;
use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, RequestOptions, message_from_payload,
};
use agent_rs::streaming::StreamDelta;
use serde_json::{Map, Value, json};

const FIXTURE: &str = include_str!("../fixtures/compaction.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("compaction fixture is JSON")
}

fn normalize_text(text: &str, workspace: &str) -> String {
    let replaced = text.replace(workspace, "<WS>");
    let re = regex::Regex::new(r"transcript-\d{8}-\d{6}-[0-9a-f]{6}").unwrap();
    re.replace_all(&replaced, "transcript-<STAMP>").into_owned()
}

fn normalize_value(value: &Value, workspace: &str) -> Value {
    match value {
        Value::String(text) => Value::String(normalize_text(text, workspace)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| normalize_value(item, workspace))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), normalize_value(item, workspace)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// `after_chars` includes the persisted absolute path, whose length varies with
/// the temporary directory. The tests compare every other field and assert the
/// after count against the messages that were actually produced.
fn strip_after_chars(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(strip_after_chars).collect()),
        Value::Object(map) => {
            let step_summary = map.contains_key("target_chars");
            Value::Object(
                map.iter()
                    .filter(|(key, _)| {
                        key.as_str() != "after_chars"
                            && !(step_summary && key.as_str() == "before_chars")
                    })
                    .map(|(key, item)| (key.clone(), strip_after_chars(item)))
                    .collect(),
            )
        }
        other => other.clone(),
    }
}

fn workspace_text(workspace: &Path) -> String {
    agent_rs::file_access::normalize(workspace)
        .to_string_lossy()
        .replace('\\', "/")
}

fn events_json(sink: &VecSink, workspace: &str) -> Value {
    let events: Vec<Value> = sink
        .snapshot()
        .into_iter()
        .map(|event| {
            let data: Value = serde_json::from_str(&event.data).unwrap_or(Value::Null);
            json!({
                "category": event.category,
                "title": event.title,
                "data": normalize_value(&data, workspace),
                "collapsed": event.collapsed,
            })
        })
        .collect();
    Value::Array(events)
}

fn emitter_for(sink: &Arc<VecSink>) -> EventEmitter {
    EventEmitter::new(
        Some("task-test".to_string()),
        Some(sink.clone() as Arc<dyn EventSink>),
    )
}

#[test]
fn estimates_and_context_limits_match_the_source() {
    let data = fixture();
    for case in data["estimate"].as_array().unwrap() {
        let expected = case["expected"].as_u64().unwrap() as usize;
        assert_eq!(
            estimate_chars(case["messages"].as_array().unwrap()),
            expected,
            "{}",
            case["name"]
        );
    }
    for case in data["limits"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        if name.starts_with("env_") {
            continue;
        }
        let configured = case["configured"].as_i64();
        let model = case["model_max_input_tokens"].as_i64().unwrap();
        assert_eq!(
            resolve_context_limit(configured, model),
            case["expected"].as_i64().unwrap(),
            "{name}"
        );
    }
}

#[test]
fn snip_compact_cases_match_the_source() {
    let data = fixture();
    for case in data["snip"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let workspace = directory.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let ws_text = workspace_text(&workspace);
        let expected = &case["expected"];
        let mut messages = expected["before"].as_array().unwrap().clone();
        let max_messages = case["kwargs"]
            .get("max_messages")
            .and_then(Value::as_u64)
            .map(|value| value as usize);
        let sink = Arc::new(VecSink::new());
        let emitter = emitter_for(&sink);
        let summary = apply_snip_compact(
            &mut messages,
            max_messages,
            Some(workspace.to_string_lossy().as_ref()),
            &emitter,
            1,
        );
        assert_eq!(
            normalize_value(&Value::Array(messages.clone()), &ws_text),
            normalize_value(&expected["after"], &ws_text),
            "{name}: messages"
        );
        assert_eq!(
            strip_after_chars(&normalize_value(&summary.to_json(), &ws_text)),
            strip_after_chars(&normalize_value(&expected["summary"], &ws_text)),
            "{name}: summary"
        );
        assert_eq!(
            strip_after_chars(&events_json(&sink, &ws_text)),
            strip_after_chars(&normalize_value(&expected["events"], &ws_text)),
            "{name}: events"
        );
        let transcript_dir = workspace.join(".ngy-agent").join(".transcripts");
        let count = std::fs::read_dir(&transcript_dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "jsonl"))
                    .count()
            })
            .unwrap_or(0);
        assert_eq!(
            count as u64,
            expected["transcript_count"].as_u64().unwrap(),
            "{name}: transcripts"
        );
    }
}

fn budget_summary_json(summary: &ResultBudgetSummary) -> Value {
    json!({
        "step": summary.step,
        "max_chars": summary.max_chars,
        "large_result_char_limit": summary.large_result_char_limit,
        "before_chars": summary.before_chars,
        "after_chars": summary.after_chars,
        "persisted": summary.persisted,
        "failed": summary.failed,
    })
}

#[test]
fn result_budget_cases_match_the_source() {
    let data = fixture();
    for case in data["result_budget"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        if name == "failed_write" {
            continue;
        }
        let directory = tempfile::tempdir().unwrap();
        let workspace = directory.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let ws_text = workspace_text(&workspace);
        let expected = &case["expected"];
        let mut messages = expected["before"].as_array().unwrap().clone();
        let max_chars = case["kwargs"]
            .get("max_chars")
            .and_then(Value::as_u64)
            .map(|value| value as usize);
        let batch_start = case["kwargs"]
            .get("batch_start")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let sink = Arc::new(VecSink::new());
        let emitter = emitter_for(&sink);
        let summary = apply_result_budget(
            &mut messages,
            batch_start,
            Some(workspace.to_string_lossy().as_ref()),
            &emitter,
            1,
            max_chars,
            None,
        );
        assert_eq!(
            normalize_value(&Value::Array(messages.clone()), &ws_text),
            normalize_value(&expected["messages"], &ws_text),
            "{name}: messages"
        );
        assert_eq!(
            strip_after_chars(&normalize_value(&budget_summary_json(&summary), &ws_text)),
            strip_after_chars(&normalize_value(&expected["summary"], &ws_text)),
            "{name}: summary"
        );
        let actual_tool_chars: usize = messages
            .iter()
            .skip(batch_start)
            .filter(|message| message["role"] == "tool")
            .map(|message| {
                message["content"]
                    .as_str()
                    .map(|text| text.chars().count())
                    .unwrap_or(0)
            })
            .sum();
        assert_eq!(
            summary.after_chars, actual_tool_chars,
            "{name}: after chars"
        );
        assert_eq!(
            strip_after_chars(&events_json(&sink, &ws_text)),
            strip_after_chars(&normalize_value(&expected["events"], &ws_text)),
            "{name}: events"
        );
        let result_dir = workspace
            .join(".ngy-agent")
            .join(".task_outputs")
            .join("tool-results");
        if let Some(files) = expected["files"].as_object() {
            for (file_name, info) in files {
                let path = result_dir.join(file_name);
                if file_name == ".gitignore" {
                    assert_eq!(
                        std::fs::read_to_string(&path).unwrap(),
                        info.as_str().unwrap()
                    );
                    continue;
                }
                let bytes = std::fs::read(&path).unwrap();
                assert_eq!(
                    bytes.len() as u64,
                    info["bytes"].as_u64().unwrap(),
                    "{name}: {file_name}"
                );
                assert_eq!(
                    bytes.contains(&0),
                    info["has_nul"].as_bool().unwrap(),
                    "{name}: nul"
                );
            }
        }
    }
}

fn step_summary_json(summary: &StepSummary) -> Value {
    summary.to_json()
}

fn context_summary_json(summary: &ContextSummary) -> Value {
    json!({
        "step": summary.step,
        "context_limit": summary.context_limit,
        "before_chars": summary.before_chars,
        "after_chars": summary.after_chars,
        "micro": step_summary_json(&summary.micro),
        "fit": step_summary_json(&summary.fit),
        "still_over": summary.still_over,
        "reason": summary.reason,
    })
}

#[test]
fn micro_compact_cases_match_the_source() {
    let data = fixture();
    for case in data["micro"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        if name == "failed_write" {
            continue;
        }
        if name == "mark_seen" {
            let mut seen = HashSet::new();
            mark_seen(&mut seen, case["messages"].as_array().unwrap());
            let mut ids: Vec<String> = seen.into_iter().collect();
            ids.sort();
            assert_eq!(json!(ids), case["expected"]);
            continue;
        }
        let directory = tempfile::tempdir().unwrap();
        let workspace = directory.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let ws_text = workspace_text(&workspace);
        let expected = &case["expected"];
        let mut messages = expected["before"].as_array().unwrap().clone();
        let seen: HashSet<String> = case["seen"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let sink = Arc::new(VecSink::new());
        let emitter = emitter_for(&sink);
        let base_dir = Some(workspace.to_string_lossy().into_owned());
        let before_chars = estimate_chars(&messages);
        if name.starts_with("prepare_") {
            let context_limit = case["context_limit"].as_i64();
            let summary = prepare_context(
                &mut messages,
                &seen,
                base_dir.as_deref(),
                &emitter,
                1,
                context_limit,
                0,
            );
            assert_eq!(
                strip_after_chars(&normalize_value(&context_summary_json(&summary), &ws_text)),
                strip_after_chars(&normalize_value(&expected["summary"], &ws_text)),
                "{name}: summary"
            );
            match summary.reason.as_str() {
                "compacted" | "still over the limit" => assert_eq!(
                    summary.after_chars,
                    estimate_chars(&messages),
                    "{name}: after chars"
                ),
                "under the limit" => assert_eq!(
                    summary.after_chars, summary.before_chars,
                    "{name}: after chars"
                ),
                _ => assert_eq!(summary.after_chars, 0, "{name}: after chars"),
            }
            if summary.reason != "context limit disabled" {
                assert_eq!(summary.before_chars, before_chars, "{name}: before chars");
            }
            if summary.micro.before_chars > 0 {
                assert_eq!(
                    summary.micro.before_chars, before_chars,
                    "{name}: micro before chars"
                );
            }
        } else {
            let target = case["target"].as_u64().unwrap() as usize;
            let summary = if name.starts_with("fit_") {
                fit_tool_results(
                    &mut messages,
                    &seen,
                    target,
                    base_dir.as_deref(),
                    &emitter,
                    1,
                )
            } else {
                apply_micro_compact(
                    &mut messages,
                    &seen,
                    target,
                    base_dir.as_deref(),
                    &emitter,
                    1,
                )
            };
            assert_eq!(
                strip_after_chars(&normalize_value(&step_summary_json(&summary), &ws_text)),
                strip_after_chars(&normalize_value(&expected["summary"], &ws_text)),
                "{name}: summary"
            );
            assert_eq!(
                summary.after_chars,
                estimate_chars(&messages),
                "{name}: after chars"
            );
            assert_eq!(summary.before_chars, before_chars, "{name}: before chars");
        }
        assert_eq!(
            normalize_value(&Value::Array(messages.clone()), &ws_text),
            normalize_value(&expected["messages"], &ws_text),
            "{name}: messages"
        );
        assert_eq!(
            strip_after_chars(&events_json(&sink, &ws_text)),
            strip_after_chars(&normalize_value(&expected["events"], &ws_text)),
            "{name}: events"
        );
        if let Some(files) = expected["files"].as_array() {
            let path = workspace
                .join(".ngy-agent")
                .join(".task_outputs")
                .join("tool-results");
            let mut actual: Vec<String> = std::fs::read_dir(&path)
                .map(|entries| {
                    entries
                        .filter_map(Result::ok)
                        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "txt"))
                        .map(|entry| entry.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            actual.sort();
            let expected_files: Vec<String> = files
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            assert_eq!(actual, expected_files, "{name}: files");
        }
    }
}

struct FakeProvider {
    config: ProviderConfig,
    reply: String,
    fail: bool,
    requests: Mutex<Vec<Value>>,
    payloads: Mutex<Vec<Value>>,
}

impl FakeProvider {
    fn new(reply: &str, fail: bool, protocol: &str) -> Self {
        Self {
            config: ProviderConfig {
                provider_protocol: protocol.to_string(),
                model: "fake-model".to_string(),
                api_key: String::new(),
                base_url: None,
                max_input_tokens: 0,
                supports_image_input: false,
            },
            reply: reply.to_string(),
            fail,
            requests: Mutex::new(Vec::new()),
            payloads: Mutex::new(Vec::new()),
        }
    }
}

impl ChatProvider for FakeProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn supports_streaming(&self) -> bool {
        false
    }

    fn build_request_payload(
        &self,
        messages: &[Value],
        _tools: Option<&[Value]>,
        options: &RequestOptions,
    ) -> Value {
        self.requests.lock().unwrap().push(json!(messages));
        let mut payload = Map::new();
        payload.insert("model".to_string(), json!(self.config.model));
        payload.insert("messages".to_string(), json!(messages));
        if let Some(max_tokens) = options.max_tokens {
            payload.insert("max_tokens".to_string(), json!(max_tokens));
        }
        if self.config.provider_protocol == "gemini" {
            payload.insert(
                "generationConfig".to_string(),
                json!({"maxOutputTokens": 1024}),
            );
        }
        Value::Object(payload)
    }

    fn chat_completion(&self, payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        self.payloads.lock().unwrap().push(payload.clone());
        if self.fail {
            return Err(LlmFailure::plain(
                &self.config,
                "provider down".to_string(),
                "ProviderError",
            ));
        }
        let message = message_from_payload(&json!({
            "role": "assistant",
            "content": self.reply,
        }));
        Ok(CompletionTurn {
            message,
            finish_reason: Some("stop".to_string()),
            raw_response: json!({"choices": [{"message": {"role": "assistant", "content": self.reply}}]}),
        })
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        panic!("no streaming")
    }
}

fn compact_summary_json(summary: &CompactSummary) -> Value {
    json!({
        "step": summary.step,
        "enabled": summary.enabled,
        "reason": summary.reason,
        "before_chars": summary.before_chars,
        "after_chars": summary.after_chars,
        "compacted_messages": summary.compacted_messages,
        "kept_messages": summary.kept_messages,
        "summary_chars": summary.summary_chars,
        "transcript": summary.transcript,
        "model": summary.model,
    })
}

#[test]
fn compact_history_cases_match_the_source() {
    let data = fixture();
    for case in data["compact"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        if let Some(rest) = name.strip_prefix("split_") {
            let _ = rest;
            let messages = case["messages"].as_array().unwrap();
            let (head, old, tail) = split(messages);
            assert_eq!(json!(head), case["expected"]["head"], "{name}: head");
            assert_eq!(json!(old), case["expected"]["old"], "{name}: old");
            assert_eq!(json!(tail), case["expected"]["tail"], "{name}: tail");
            continue;
        }
        if name.starts_with("summary_input_") {
            let messages = case["messages"].as_array().unwrap();
            let limit = case["limit"].as_i64().unwrap();
            assert_eq!(
                summary_input(messages, limit),
                case["expected"]["input"].as_str().unwrap(),
                "{name}: input"
            );
            assert_eq!(
                summary_input_budget(limit) as u64,
                case["expected"]["budget"].as_u64().unwrap(),
                "{name}: budget"
            );
            continue;
        }
        if name.starts_with("token_cap_") {
            let protocol = if name.ends_with("gemini") {
                "gemini"
            } else {
                "openai"
            };
            assert_eq!(token_cap(protocol), case["expected"], "{name}");
            continue;
        }
        if name == "summary_enabled" {
            assert_eq!(
                summary_enabled(None),
                case["expected"]["default"].as_bool().unwrap()
            );
            assert_eq!(
                summary_enabled(Some(false)),
                case["expected"]["explicit_false"].as_bool().unwrap()
            );
            assert_eq!(
                summary_enabled(Some(true)),
                case["expected"]["explicit_true"].as_bool().unwrap()
            );
            continue;
        }
        if name == "transcript_write_fails" {
            continue;
        }
        let directory = tempfile::tempdir().unwrap();
        let workspace = directory.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let ws_text = workspace_text(&workspace);
        let expected = &case["expected"];
        let mut messages = expected["before"].as_array().unwrap().clone();
        let provider_meta = &case["provider"];
        let fake = FakeProvider::new(
            provider_meta["reply"].as_str().unwrap_or(""),
            provider_meta["error"].as_bool().unwrap_or(false),
            provider_meta["protocol"].as_str().unwrap_or("openai"),
        );
        let active_request = if name == "compacted_with_request" {
            "fix the failing test"
        } else {
            "do the thing"
        };
        let target_chars = case["kwargs"]
            .get("target_chars")
            .and_then(Value::as_u64)
            .map(|value| value as usize);
        let enabled = case["kwargs"].get("enabled").and_then(Value::as_bool);
        let sink = Arc::new(VecSink::new());
        let emitter = emitter_for(&sink);
        let summary = compact_history(
            &mut messages,
            active_request,
            &fake,
            Some(workspace.to_string_lossy().as_ref()),
            &emitter,
            1,
            0,
            target_chars,
            enabled,
        );
        assert_eq!(
            normalize_value(&Value::Array(messages.clone()), &ws_text),
            normalize_value(&expected["messages"], &ws_text),
            "{name}: messages"
        );
        let path_dependent = expected["summary"]["reason"] == "compacted";
        let actual_summary = normalize_value(&compact_summary_json(&summary), &ws_text);
        let expected_summary = normalize_value(&expected["summary"], &ws_text);
        if path_dependent {
            assert_eq!(
                strip_after_chars(&actual_summary),
                strip_after_chars(&expected_summary),
                "{name}: summary"
            );
            assert_eq!(
                summary.after_chars,
                estimate_chars(&messages),
                "{name}: after chars"
            );
        } else {
            assert_eq!(actual_summary, expected_summary, "{name}: summary");
        }
        assert_eq!(
            strip_after_chars(&events_json(&sink, &ws_text)),
            strip_after_chars(&normalize_value(&expected["events"], &ws_text)),
            "{name}: events"
        );
        let requests = fake.requests.lock().unwrap();
        let payloads = fake.payloads.lock().unwrap();
        let expected_calls = expected["calls"].as_array().unwrap();
        assert_eq!(
            requests.len(),
            expected_calls.len(),
            "{name}: summary calls"
        );
        if let Some(expected_call) = expected_calls.first() {
            assert_eq!(
                requests[0], expected_call["messages"],
                "{name}: summary messages"
            );
            let protocol = provider_meta["protocol"].as_str().unwrap_or("openai");
            if protocol == "gemini" {
                assert_eq!(
                    payloads[0]["generationConfig"]["maxOutputTokens"],
                    expected_call["kwargs"]["max_output_tokens"],
                    "{name}: gemini cap"
                );
            } else {
                assert_eq!(
                    payloads[0]["max_tokens"], expected_call["kwargs"]["max_tokens"],
                    "{name}: max_tokens cap"
                );
            }
        }
    }
}
