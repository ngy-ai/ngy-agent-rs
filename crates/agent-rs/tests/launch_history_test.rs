//! Fixture tests for task launch resolution and session history rebuilding.

use agent_rs::history::{build_session_history, build_session_history_with_budget};
use agent_rs::launch::{LaunchRequest, prepare_launch};
use agent_rs::tools::PermissionMode;
use dao_rs::Store;
use serde_json::{Value, json};

const LAUNCH: &str = include_str!("../fixtures/launch.json");
const HISTORY: &str = include_str!("../fixtures/history.json");

fn parse_json(text: &str) -> Value {
    serde_json::from_str(text).expect("fixture is valid JSON")
}

fn request_from(input: &Value) -> LaunchRequest {
    LaunchRequest {
        query: input["query"].as_str().unwrap_or("").to_string(),
        images: Vec::new(),
        session_id: input["session_id"].as_str().map(str::to_string),
        model_id: input["model_id"].as_str().map(str::to_string),
        agent_id: input["agent_id"].as_str().map(str::to_string),
        permission_mode: input["permission_mode"].as_str().map(str::to_string),
    }
}

#[test]
fn launch_validation_and_resolution_match_the_source() {
    let fixture = parse_json(LAUNCH);
    let dump = fixture["dump_sql"].as_str().unwrap();
    for case in fixture["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let store = Store::from_dump(dump).expect("fixture store");
        let before = store.list_tasks(None).unwrap().len();
        let request = request_from(&case["input"]);
        let expect = &case["expect"];
        match prepare_launch(&store, &request) {
            Ok(prepared) => {
                assert!(
                    expect["ok"].as_bool().unwrap(),
                    "case {name} unexpectedly launched"
                );
                let after = store.list_tasks(None).unwrap().len();
                assert_eq!(
                    expect["task_count"].as_u64().unwrap() as usize,
                    after - before,
                    "task_count for {name}"
                );
                assert_eq!(expect["status"].as_str().unwrap(), prepared.launched.status);
                assert_eq!(
                    expect["agent_id"].as_str().unwrap(),
                    prepared.launched.agent_id
                );
                assert!(!prepared.launched.task_id.is_empty());
                let want = &expect["prepared"];
                assert_eq!(
                    want["query"].as_str().unwrap(),
                    prepared.task.query,
                    "{name}"
                );
                assert_eq!(
                    want["model_id"].as_str().unwrap(),
                    prepared.task.model_id,
                    "{name}"
                );
                assert_eq!(
                    want["session_id"].as_str().unwrap(),
                    prepared.task.session_id,
                    "{name}"
                );
                assert_eq!(
                    want["max_steps"].as_u64().unwrap() as usize,
                    prepared.task.max_steps,
                    "{name}"
                );
                assert_eq!(
                    want["agent_id"].as_str().unwrap(),
                    prepared.task.agent_id,
                    "{name}"
                );
                assert_eq!(
                    want["provider_protocol"].as_str().unwrap(),
                    prepared.provider_protocol,
                    "{name}"
                );
                let raw_permission = case["input"].get("permission_mode").and_then(Value::as_str);
                let expected_mode = match raw_permission {
                    Some(mode) => PermissionMode::parse(mode),
                    // The fixture world switched the global mode to deny_all.
                    None => PermissionMode::DenyAll,
                };
                assert_eq!(expected_mode, prepared.permission_mode, "{name}");
                let config = &want["config"];
                assert_eq!(
                    config["provider_protocol"].as_str().unwrap(),
                    prepared.provider_config.provider_protocol,
                    "{name}"
                );
                assert_eq!(
                    config["model"].as_str().unwrap(),
                    prepared.provider_config.model
                );
                assert_eq!(
                    config["api_key"].as_str().unwrap(),
                    prepared.provider_config.api_key
                );
                assert_eq!(
                    config["base_url"].as_str().map(str::to_string),
                    prepared.provider_config.base_url,
                    "{name}"
                );
                assert_eq!(
                    config["max_input_tokens"].as_i64().unwrap(),
                    prepared.provider_config.max_input_tokens
                );
                assert_eq!(
                    config["supports_image_input"].as_bool().unwrap(),
                    prepared.provider_config.supports_image_input
                );
                assert_eq!(
                    want["base_dir"].as_str().map(str::to_string),
                    prepared.base_dir,
                    "{name}"
                );
                assert_eq!(
                    want["history_messages"].as_u64().unwrap() as usize,
                    prepared.history_messages.len(),
                    "{name}"
                );
                let stored = store
                    .read_task(&prepared.launched.task_id)
                    .unwrap()
                    .expect("task row");
                assert_eq!("running", stored.status);
                assert_eq!(prepared.provider_protocol, stored.provider);
                assert!(
                    store
                        .session_todos(&prepared.task.session_id)
                        .unwrap()
                        .len()
                        <= 1
                );
            }
            Err(error) => {
                assert!(
                    !expect["ok"].as_bool().unwrap(),
                    "case {name} failed: {}",
                    error.detail
                );
                assert_eq!(
                    expect["status_code"].as_u64().unwrap() as u16,
                    error.status_code,
                    "{name}"
                );
                assert_eq!(expect["detail"].as_str().unwrap(), error.detail, "{name}");
                let after = store.list_tasks(None).unwrap().len();
                assert_eq!(
                    expect["task_count"].as_u64().unwrap() as usize,
                    after - before,
                    "task_count for {name}"
                );
            }
        }
    }
}

#[test]
fn session_history_matches_the_source() {
    let fixture = parse_json(HISTORY);
    let store = Store::from_dump(fixture["dump_sql"].as_str().unwrap()).expect("fixture store");
    let session_id = fixture["session_id"].as_str().unwrap();
    let full = build_session_history(&store, Some(session_id));
    assert_eq!(fixture["full"], json!(full));
    let (budgeted, _) = build_session_history_with_budget(&store, session_id, 4, 50000, None);
    assert_eq!(fixture["budgeted"], json!(budgeted));
    let (tight, _) = build_session_history_with_budget(&store, session_id, 60, 900, None);
    assert_eq!(fixture["tight"], json!(tight));
    assert!(build_session_history(&store, Some("missing")).is_empty());
}
