//! `workflow` engine, tool contract and provider runner replayed from the real
//! Python source: `fixtures/workflow.json` pins meta validation, the registry,
//! schema validation, JSON extraction, journal keys, budgets, the tool contract,
//! `ProviderAgentRunner` requests/tokens and the run lock.

use std::fs;
use std::sync::{Arc, Mutex};

use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, RequestOptions,
};
use agent_rs::streaming::StreamDelta;
use agent_rs::tools::workflow::{NO_RUNNER_TEXT, WorkflowToolRunner, execute as tool_execute};
use agent_rs::workflow::builtin::default_registry;
use agent_rs::workflow::journal::call_key;
use agent_rs::workflow::meta::{MAX_PHASES, parse_meta};
use agent_rs::workflow::primitives::{AGENT_CAP, Budget, CONCURRENCY};
use agent_rs::workflow::registry::{SavedWorkflow, WorkflowRegistry, WorkflowScript};
use agent_rs::workflow::runner::{ProviderAgentRunner, workflow_agent_system_prompt};
use agent_rs::workflow::schema::{parse_json_document, validate};
use agent_rs::workflow::store::{run_lock, workflow_directory};
use agent_rs::workflow::{AgentRunner, RunnerOutput, WorkflowError};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/workflow.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("workflow.json")
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("arguments object")
}

fn check_outcome(result: Result<Value, WorkflowError>, expected: &Value, label: &str) {
    if let Some(value) = expected.get("value") {
        let actual =
            result.unwrap_or_else(|error| panic!("{label}: unexpected error {}", error.message));
        assert_eq!(actual, *value, "{label}: value");
    } else {
        let error = result.expect_err(&format!("{label}: expected an error"));
        assert_eq!(
            json!(error.message),
            expected["error"],
            "{label}: error text"
        );
        if let Some(kind) = expected.get("type").and_then(Value::as_str) {
            assert_eq!(error.name, kind, "{label}: error type");
        }
        if let Some(reason) = expected.get("reason").and_then(Value::as_str) {
            assert_eq!(error.reason, reason, "{label}: error reason");
        }
    }
}

#[test]
fn limits_and_system_prompt_match_the_source() {
    let data = fixture();
    let limits = &data["limits"];
    assert_eq!(limits["agent_cap"].as_u64().unwrap() as usize, AGENT_CAP);
    assert_eq!(
        limits["concurrency"].as_u64().unwrap() as usize,
        CONCURRENCY
    );
    assert_eq!(limits["max_phases"].as_u64().unwrap() as usize, MAX_PHASES);
    assert_eq!(
        data["system_prompt"].as_str().unwrap(),
        workflow_agent_system_prompt()
    );
}

#[test]
fn meta_cases_match_the_source() {
    let data = fixture();
    for (index, case) in data["meta_cases"]
        .as_array()
        .expect("meta_cases")
        .iter()
        .enumerate()
    {
        let result = parse_meta(&case["raw"]).map(|meta| meta.to_dict());
        check_outcome(result, &case["outcome"], &format!("meta case {index}"));
    }
}

#[test]
fn registry_cases_match_the_source() {
    let data = fixture();
    let cases = &data["registry_cases"];
    let default = default_registry();
    let names: Vec<Value> = default.names().into_iter().map(Value::String).collect();
    assert_eq!(Value::Array(names), cases["default_names"]);
    let catalog: Vec<Value> = default
        .catalog()
        .iter()
        .map(|meta| meta.to_dict())
        .collect();
    assert_eq!(Value::Array(catalog), cases["default_catalog"]);

    let mut registry = WorkflowRegistry::new();
    let script: Arc<WorkflowScript> = Arc::new(|_ctx, _args| Ok(json!({"ok": true})));
    registry
        .register(
            &json!({"name": "sample", "description": "one audit step"}),
            script.clone(),
        )
        .unwrap();
    for case in cases["get"].as_array().expect("get") {
        let input = case["input"].as_str().unwrap();
        let result = registry.get(input).map(|workflow| json!(workflow.name()));
        check_outcome(result, &case["outcome"], &format!("registry.get {input:?}"));
    }
    let duplicate = registry
        .register(
            &json!({"name": "sample", "description": "again"}),
            script.clone(),
        )
        .map(|workflow| workflow.meta.to_dict());
    check_outcome(duplicate, &cases["duplicate"], "duplicate");

    let blank_meta = agent_rs::workflow::meta::WorkflowMeta {
        name: String::new(),
        description: "x".to_string(),
        phases: Vec::new(),
    };
    let blank = registry
        .add(Arc::new(SavedWorkflow {
            meta: blank_meta,
            script,
        }))
        .map(|workflow| workflow.meta.to_dict());
    check_outcome(blank, &cases["blank_add"], "blank add");
}

#[test]
fn schema_and_parse_cases_match_the_source() {
    let data = fixture();
    for (index, case) in data["schema_cases"]
        .as_array()
        .expect("schema")
        .iter()
        .enumerate()
    {
        let (ok, error) = validate(&case["value"], &case["schema"]);
        assert_eq!(json!(ok), case["ok"], "schema case {index}: ok");
        assert_eq!(json!(error), case["error"], "schema case {index}: error");
    }
    for (index, case) in data["parse_cases"]
        .as_array()
        .expect("parse")
        .iter()
        .enumerate()
    {
        let text = case["text"].as_str().unwrap();
        let result = parse_json_document(text);
        match case.get("value") {
            Some(value) => assert_eq!(result.unwrap(), *value, "parse case {index}"),
            None => assert_eq!(
                result.unwrap_err(),
                case["error"].as_str().unwrap(),
                "parse case {index}: error"
            ),
        }
    }
}

#[test]
fn call_keys_match_the_source() {
    let data = fixture();
    for case in data["key_cases"].as_array().expect("key_cases") {
        let schema = (!case["schema"].is_null()).then_some(&case["schema"]);
        let key = call_key(
            case["kind"].as_str().unwrap(),
            case["label"].as_str().unwrap(),
            case["prompt"].as_str().unwrap(),
            schema,
        );
        assert_eq!(key, case["key"].as_str().unwrap(), "{case:?}");
    }
}

#[test]
fn budget_cases_match_the_source() {
    let data = fixture();
    let cases = &data["budget_cases"];
    for case in cases["construction"].as_array().expect("construction") {
        let result = Budget::from_value(Some(&case["input"])).map(|budget| json!(budget.total()));
        check_outcome(result, &case["outcome"], "budget construction");
    }
    for case in cases["operations"].as_array().expect("operations") {
        let total = (!case["total"].is_null()).then_some(&case["total"]);
        let mut budget = Budget::from_value(total).unwrap();
        let mut error: Option<String> = None;
        for addition in case["additions"].as_array().unwrap() {
            if let Err(failure) = budget.add(addition.as_i64().unwrap()) {
                error = Some(failure.message);
                break;
            }
        }
        assert_eq!(json!(error), case["error"], "budget {case:?}");
        assert_eq!(json!(budget.spent()), case["spent"], "budget spent");
        if case["remaining"] == "inf" {
            assert!(budget.remaining().is_infinite());
        } else {
            assert_eq!(budget.remaining(), case["remaining"].as_f64().unwrap());
        }
    }
}

struct RecordingToolRunner {
    calls: Mutex<Vec<Value>>,
}

impl WorkflowToolRunner for RecordingToolRunner {
    fn run_workflow(
        &self,
        name: &str,
        args: Option<&Map<String, Value>>,
        resume_from_run_id: Option<&str>,
    ) -> Result<Value, WorkflowError> {
        self.calls.lock().unwrap().push(json!({
            "name": name,
            "args": args.map(|map| Value::Object(map.clone())).unwrap_or(Value::Null),
            "resume": resume_from_run_id,
        }));
        Ok(json!({"status": "completed", "result": {"ok": true}}))
    }
}

#[test]
fn tool_contract_matches_the_source() {
    let data = fixture();
    let tool = &data["tool"];
    assert_eq!(tool["no_runner_text"].as_str().unwrap(), NO_RUNNER_TEXT);
    for case in tool["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().unwrap();
        let arguments = args(case["arguments"].clone());
        let runner = RecordingToolRunner {
            calls: Mutex::new(Vec::new()),
        };
        let with_runner = case["with_runner"].as_bool().unwrap();
        let result = tool_execute(
            &arguments,
            with_runner.then_some(&runner as &dyn WorkflowToolRunner),
        );
        let mapped: Result<Value, WorkflowError> = match result {
            Ok(outcome) => Ok(Value::String(outcome.model_text)),
            Err(error) => Err(WorkflowError {
                message: error.message,
                reason: error.reason.unwrap_or_default(),
                name: "WorkflowToolError",
            }),
        };
        let expected = &case["outcome"];
        if let Some(value) = expected.get("value") {
            assert_eq!(mapped.unwrap(), *value, "{name}: value");
        } else {
            let error = mapped.expect_err(&format!("{name}: expected error"));
            assert_eq!(json!(error.message), expected["error"], "{name}: error");
            let expected_reason = expected["reason"].as_str().map(str::to_string);
            let actual_reason = (!error.reason.is_empty()).then_some(error.reason.clone());
            assert_eq!(actual_reason, expected_reason, "{name}: reason");
        }
        assert_eq!(
            Value::Array(runner.calls.lock().unwrap().clone()),
            case["calls"],
            "{name}: runner calls"
        );
    }
}

struct RecordingProvider {
    config: ProviderConfig,
    content: String,
    usage: Value,
    calls: Mutex<Vec<Value>>,
}

impl ChatProvider for RecordingProvider {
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
        let mut kwargs = Map::new();
        if !options.tool_choice.is_empty() {
            kwargs.insert("tool_choice".to_string(), json!(options.tool_choice));
        }
        if let Some(max_tokens) = options.max_tokens {
            kwargs.insert("max_tokens".to_string(), json!(max_tokens));
        }
        if options.thinking_mode {
            kwargs.insert("thinking_mode".to_string(), json!(true));
        }
        self.calls.lock().unwrap().push(json!({
            "messages": messages,
            "tools": tools,
            "kwargs": Value::Object(kwargs),
        }));
        json!({"messages": messages, "tools": tools.unwrap_or(&[])})
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let message = json!({"role": "assistant", "content": self.content});
        let mut raw = json!({
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": message,
                "finish_reason": "stop",
            }],
        });
        if !self.usage.is_null() {
            raw["usage"] = self.usage.clone();
        }
        Ok(CompletionTurn {
            message: json!({"role": "assistant", "content": self.content}),
            finish_reason: Some("stop".to_string()),
            raw_response: raw,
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

#[test]
fn provider_agent_runner_matches_the_source() {
    let data = fixture();
    for case in data["provider_cases"].as_array().expect("provider_cases") {
        let name = case["name"].as_str().unwrap();
        let provider = Arc::new(RecordingProvider {
            config: provider_config(),
            content: case["content"].as_str().unwrap().to_string(),
            usage: case["usage"].clone(),
            calls: Mutex::new(Vec::new()),
        });
        let runner = ProviderAgentRunner::new(provider.clone(), false);
        let schema = (!case["schema"].is_null()).then_some(case["schema"].clone());
        let output: RunnerOutput = runner
            .run(case["prompt"].as_str().unwrap(), schema.as_ref(), None)
            .unwrap_or_else(|error| panic!("{name}: {}", error.message));
        assert_eq!(
            json!({"value": output.value, "tokens": output.tokens}),
            case["outcome"],
            "{name}: outcome"
        );
        assert_eq!(
            Value::Array(provider.calls.lock().unwrap().clone()),
            case["calls"],
            "{name}: provider calls"
        );
    }
}

#[test]
fn run_lock_is_reentrant_guarded_and_reacquirable() {
    let data = fixture();
    let lock = &data["lock"];
    let run_id = lock["run_id"].as_str().unwrap();
    let directory = TempDir::new().unwrap();
    let target = workflow_directory(Some(&directory.path().to_string_lossy()));
    fs::create_dir_all(&target).unwrap();
    let first = run_lock(run_id, &target).expect("first lock");
    let nested = run_lock(run_id, &target);
    let error = nested.err().expect("nested lock must fail");
    assert_eq!(json!(error.message), lock["nested"]["error"]);
    assert_eq!(json!(error.name), lock["nested"]["type"]);
    assert_eq!(json!(error.reason), lock["nested"]["reason"]);
    drop(first);
    assert!(lock["reacquired"].as_bool().unwrap());
    let _again = run_lock(run_id, &target).expect("lock is released on drop");
}
