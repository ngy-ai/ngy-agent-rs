//! The four ``team_*`` tools and the team protocol replayed from the real
//! Python source: `fixtures/team.json` pins validation, formatting, argument
//! conversion, CPython keyword errors, offline answers and the teammate tool
//! exclusions.

use std::sync::{Arc, Mutex};

use agent_rs::events::EventEmitter;
use agent_rs::team::{TEAMMATE_EXCLUDED_TOOLS, build_system_prompt};
use agent_rs::tools::team_port::TeamPort;
use agent_rs::tools::team_protocol::{
    LEAD, MAX_MESSAGE_CHARS, MAX_PROMPT_CHARS, MAX_ROLE_CHARS, MAX_ROSTER_ITEMS, MAX_WAIT_SECONDS,
    RESERVED_NAMES, STATUSES, TeamError, format_events, make_message, render_roster,
    validate_content, validate_name, validate_prompt, validate_role, validate_wait_seconds,
};
use agent_rs::tools::{IMPLEMENTED_TOOLS, PermissionMode, ToolEnv, ToolRegistry};
use serde_json::{Map, Value, json};

const FIXTURE: &str = include_str!("../fixtures/team.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("team.json")
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("arguments object")
}

struct FakeTeam {
    calls: Mutex<Vec<Value>>,
    roster_items: Vec<Value>,
    events: Mutex<Vec<Value>>,
}

impl FakeTeam {
    fn new(roster_items: Vec<Value>, events: Vec<Value>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            roster_items,
            events: Mutex::new(events),
        }
    }

    fn record(&self, call: Value) {
        self.calls.lock().unwrap().push(call);
    }
}

impl TeamPort for FakeTeam {
    fn spawn(
        &self,
        name: &str,
        role: &str,
        prompt: &str,
        task_id: &str,
    ) -> Result<String, TeamError> {
        self.record(json!(["spawn", name, role, prompt, task_id]));
        let assigned = if task_id.is_empty() {
            String::new()
        } else {
            format!(" for task {task_id}")
        };
        Ok(format!(
            "Teammate '{name}' started as {role}{assigned}. It runs in the background; \
             call team_status with wait_seconds to collect what it reports."
        ))
    }

    fn send(&self, sender: &str, to: &str, content: &str) -> Result<String, TeamError> {
        self.record(json!(["send", sender, to, content]));
        Ok(format!("Sent to {to}"))
    }

    fn roster(&self) -> Vec<Value> {
        self.record(json!(["roster"]));
        self.roster_items.clone()
    }

    fn drain(&self, timeout: f64) -> Vec<Value> {
        self.record(json!(["drain", timeout]));
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    fn shutdown(&self, name: &str) -> Result<String, TeamError> {
        self.record(json!(["shutdown", name]));
        Ok(format!("Shutdown requested from {name}"))
    }
}

#[test]
fn limits_and_system_prompt_match_the_source() {
    let data = fixture();
    let limits = &data["limits"];
    assert_eq!(
        limits["default_close_seconds"].as_f64().unwrap(),
        agent_rs::team::DEFAULT_CLOSE_SECONDS
    );
    assert_eq!(
        limits["event_text_limit"].as_u64().unwrap() as usize,
        agent_rs::team::EVENT_TEXT_LIMIT
    );
    assert_eq!(
        limits["drain_poll_seconds"].as_f64().unwrap(),
        agent_rs::team::DRAIN_POLL_SECONDS
    );
    assert_eq!(
        limits["default_teammate_max_steps"].as_u64().unwrap() as usize,
        agent_rs::team::DEFAULT_TEAMMATE_MAX_STEPS
    );
    assert_eq!(
        limits["idle_poll_seconds"].as_f64().unwrap(),
        agent_rs::team::IDLE_POLL_SECONDS
    );
    assert_eq!(
        limits["max_resumes_per_task"].as_u64().unwrap() as usize,
        agent_rs::team::MAX_RESUMES_PER_TASK
    );
    let mut excluded: Vec<String> = TEAMMATE_EXCLUDED_TOOLS
        .iter()
        .map(|name| name.to_string())
        .collect();
    excluded.sort();
    assert_eq!(json!(excluded), limits["excluded_tools"]);

    let root = std::path::Path::new("E:/ws/team-demo");
    let prompt = build_system_prompt("bob", "reader", Some(&root.to_string_lossy()));
    let expected = data["system_prompt"]
        .as_str()
        .unwrap()
        .replace("<root>", &root.to_string_lossy());
    assert_eq!(prompt, expected);
}

#[test]
fn protocol_cases_match_the_source() {
    let data = fixture();
    let constants = &data["protocol"]["constants"];
    assert_eq!(constants["lead"], json!(LEAD));
    let mut reserved: Vec<String> = RESERVED_NAMES.iter().map(|name| name.to_string()).collect();
    reserved.sort();
    assert_eq!(json!(reserved), constants["reserved_names"]);
    assert_eq!(
        json!(
            STATUSES
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>()
        ),
        constants["statuses"]
    );
    assert_eq!(constants["max_role_chars"], json!(MAX_ROLE_CHARS));
    assert_eq!(constants["max_prompt_chars"], json!(MAX_PROMPT_CHARS));
    assert_eq!(constants["max_message_chars"], json!(MAX_MESSAGE_CHARS));
    assert_eq!(constants["max_roster_items"], json!(MAX_ROSTER_ITEMS));
    assert_eq!(constants["max_wait_seconds"], json!(MAX_WAIT_SECONDS));
    assert_eq!(
        constants["offline_text"],
        json!(agent_rs::tools::team_port::OFFLINE_TEXT)
    );
    let mut excluded: Vec<String> = TEAMMATE_EXCLUDED_TOOLS
        .iter()
        .map(|name| name.to_string())
        .collect();
    excluded.sort();
    assert_eq!(constants["excluded_tools"], json!(excluded));

    let check = |expected: &Value, actual: Result<String, TeamError>, label: &str| {
        if let Some(value) = expected.get("value") {
            assert_eq!(
                Value::String(actual.unwrap_or_else(|error| panic!("{label}: {}", error.message))),
                *value,
                "{label}: value"
            );
        } else {
            let error = actual.expect_err(&format!("{label}: expected an error"));
            assert_eq!(json!(error.message), expected["error"], "{label}: error");
            assert_eq!(json!(error.reason), expected["reason"], "{label}: reason");
        }
    };

    for case in data["protocol"]["names"].as_array().unwrap() {
        check(
            &case["outcome"],
            validate_name(case.get("input")),
            &format!("name {:?}", case["input"]),
        );
    }
    for case in data["protocol"]["roles"].as_array().unwrap() {
        check(
            &case["outcome"],
            validate_role(case.get("input")),
            &format!("role {:?}", case["input"]),
        );
    }
    for case in data["protocol"]["prompts"].as_array().unwrap() {
        check(
            &case["outcome"],
            validate_prompt(case.get("input")),
            &format!("prompt {:?}", case["input"]),
        );
    }
    for case in data["protocol"]["contents"].as_array().unwrap() {
        check(
            &case["outcome"],
            validate_content(case.get("input")),
            &format!("content {:?}", case["input"]),
        );
    }
    for case in data["protocol"]["waits"].as_array().unwrap() {
        let expected = &case["outcome"];
        let actual = validate_wait_seconds(case.get("input"));
        if let Some(value) = expected.get("value") {
            assert_eq!(json!(actual.unwrap()), *value, "wait {:?}", case["input"]);
        } else {
            let error = actual.expect_err("wait should fail");
            assert_eq!(json!(error.message), expected["error"]);
            assert_eq!(json!(error.reason), expected["reason"]);
        }
    }

    let message_cases = data["protocol"]["messages"].as_array().unwrap();
    let first = &message_cases[0];
    let arguments = first["arguments"].as_object().unwrap();
    let metadata = arguments
        .get("metadata")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let message = make_message(
        arguments["sender"].as_str().unwrap(),
        arguments["to"].as_str().unwrap(),
        arguments["content"].as_str().unwrap(),
        arguments["msg_type"].as_str().unwrap(),
        metadata,
    );
    assert_eq!(json!(message), first["value"], "make_message");

    let second = &message_cases[1];
    let long = "x".repeat(MAX_MESSAGE_CHARS + 5);
    let long_message = make_message("lead", "bob", &long, "message", Map::new());
    assert_eq!(
        long_message["content"].as_str().unwrap().chars().count(),
        MAX_MESSAGE_CHARS
    );
    assert_eq!(long_message, second["value"]);

    for case in data["protocol"]["format_events"].as_array().unwrap() {
        let messages = case["messages"].as_array().unwrap();
        assert_eq!(
            json!(format_events(messages)),
            case["text"],
            "format_events {:?}",
            case["messages"]
        );
    }
    for case in data["protocol"]["render_roster"].as_array().unwrap() {
        let roster = case["roster"].as_array().unwrap();
        assert_eq!(json!(render_roster(roster)), case["text"], "render_roster");
    }
}

#[test]
fn tool_contract_matches_the_source() {
    let data = fixture();
    for case in data["tool_cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let tool = case["tool"].as_str().unwrap();
        let arguments = args(case["arguments"].clone());
        let env = Arc::new(ToolEnv::new(None, PermissionMode::AutoApprove));
        let mut registry = ToolRegistry::new(env, vec![tool.to_string()]);
        let fake = if case["team"].as_bool().unwrap() {
            let roster = case["roster"].as_array().cloned().unwrap_or_default();
            let events = case["events"].as_array().cloned().unwrap_or_default();
            let fake = Arc::new(FakeTeam::new(roster, events));
            registry.set_team_port(fake.clone(), case["sender"].as_str().unwrap());
            Some(fake)
        } else {
            None
        };

        let actual = match registry.execute_tool(tool, &arguments, &EventEmitter::disabled()) {
            Ok(outcome) => json!({
                "value": {
                    "model_text": outcome.model_text,
                    "details": outcome.details,
                }
            }),
            Err(error) => json!({
                "error": error.message,
                "type": "TypeError",
                "reason": error.reason,
            }),
        };
        assert_eq!(actual, case["result"], "{name}: result");
        let calls = fake
            .as_ref()
            .map(|fake| Value::Array(fake.calls.lock().unwrap().clone()))
            .unwrap_or_else(|| Value::Array(Vec::new()));
        assert_eq!(calls, case["calls"], "{name}: calls");
    }
}

#[test]
fn teammate_exclusions_and_child_tool_order_match_the_source() {
    let data = fixture();
    let registry = &data["registry"];
    let parent: Vec<String> = IMPLEMENTED_TOOLS
        .iter()
        .map(|name| name.to_string())
        .collect();
    assert_eq!(json!(parent), registry["parent_tools"]);
    let excluded: Vec<String> = TEAMMATE_EXCLUDED_TOOLS
        .iter()
        .map(|name| name.to_string())
        .collect();
    let expected: Vec<String> = parent
        .iter()
        .filter(|name| !excluded.contains(name))
        .cloned()
        .collect();
    assert_eq!(json!(expected), registry["child_tools"]);
    let mut sorted = expected.clone();
    sorted.sort();
    assert_eq!(json!(sorted), registry["sorted_child_tools"]);
    assert_eq!(registry["team_sender"], json!("bob"));
    assert_eq!(registry["claimant"], json!("bob"));
    assert_eq!(registry["same_board_store"], json!(true));
    assert_eq!(registry["own_todo_board"], json!(true));
    assert_eq!(registry["ask_broker_none"], json!(true));
}
