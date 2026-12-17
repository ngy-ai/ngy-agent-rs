//! Task-board tool fixture tests: the whole create -> sequence -> claim ->
//! complete flow, validation refusals and owner checks replayed from the real
//! Python registry, plus the database-backed board resolution.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agent_rs::tools::task_tools;
use agent_rs::tools::{PermissionMode, ToolEnv, ToolOutcome};
use dao_rs::{BoardTaskPatch, Store};
use serde_json::{Map, Value, json};

const TASK_TOOLS: &str = include_str!("../fixtures/task_tools.json");

const SCHEMA: &str = "
    CREATE TABLE sessions (
        session_id TEXT PRIMARY KEY,
        name TEXT NOT NULL DEFAULT '',
        workspace_id TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE board_tasks (
        board_id TEXT NOT NULL,
        task_id TEXT NOT NULL,
        subject TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL,
        owner TEXT,
        blocked_by TEXT NOT NULL DEFAULT '[]',
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        PRIMARY KEY (board_id, task_id)
    );
    INSERT INTO sessions VALUES
        ('session-1', 'First', 'ws1', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00'),
        ('session-2', 'Second', 'ws1', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
";

fn parse_json(text: &str) -> Value {
    serde_json::from_str(text).expect("fixture is valid JSON")
}

fn args(value: &Value) -> Map<String, Value> {
    value
        .as_object()
        .cloned()
        .expect("fixture arguments are an object")
}

/// Replace every key once, scanning left to right, so a real id such as
/// `task_2f...` cannot be rewritten again by the `task_2` entry.
fn replace_once_sorted(text: &str, pairs: &HashMap<String, String>) -> String {
    let mut ordered: Vec<(&String, &String)> = pairs.iter().collect();
    ordered.sort_by(|left, right| right.0.len().cmp(&left.0.len()));
    let mut out = String::new();
    let mut index = 0;
    while index < text.len() {
        let rest = &text[index..];
        if let Some((from, to)) = ordered
            .iter()
            .find(|(from, _)| rest.starts_with(from.as_str()))
        {
            out.push_str(to);
            index += from.len();
        } else {
            let character = rest.chars().next().expect("non-empty rest");
            out.push(character);
            index += character.len_utf8();
        }
    }
    out
}

fn substitute(value: &Value, placeholder_to_real: &HashMap<String, String>) -> Value {
    match value {
        Value::String(text) => Value::String(replace_once_sorted(text, placeholder_to_real)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| substitute(item, placeholder_to_real))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                out.insert(key.clone(), substitute(item, placeholder_to_real));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn normalize(value: &Value, real_to_placeholder: &HashMap<String, String>) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                if key == "created_at" || key == "updated_at" {
                    out.insert(key.clone(), Value::String("<stamp>".to_string()));
                } else {
                    out.insert(key.clone(), normalize(item, real_to_placeholder));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| normalize(item, real_to_placeholder)).collect())
        }
        Value::String(text) => Value::String(replace_once_sorted(text, real_to_placeholder)),
        other => other.clone(),
    }
}

fn execute(env: &ToolEnv, tool: &str, arguments: &Map<String, Value>) -> ToolOutcome {
    match tool {
        "task_create" => task_tools::create(env, arguments),
        "task_update" => task_tools::update(env, arguments),
        "task_list" => task_tools::list(env),
        "task_get" => task_tools::get(env, arguments),
        "task_claim" => task_tools::claim(env, arguments),
        "task_complete" => task_tools::complete(env, arguments),
        other => panic!("unknown task tool {other}"),
    }
}

#[test]
fn task_tool_scenarios_match_the_source() {
    let fixture = parse_json(TASK_TOOLS);
    for scenario in fixture["scenarios"].as_array().expect("scenarios") {
        let label = scenario["label"].as_str().expect("label");
        let store = Arc::new(Mutex::new(Store::from_dump(SCHEMA).expect("board schema")));
        let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
        env.store = Some(store);
        let mut placeholder_to_real: HashMap<String, String> = HashMap::new();
        let mut real_to_placeholder: HashMap<String, String> = HashMap::new();

        for (index, step) in scenario["steps"]
            .as_array()
            .expect("steps")
            .iter()
            .enumerate()
        {
            let tool = step["tool"].as_str().expect("tool");
            env.session_id = step["owner"].as_str().expect("owner").to_string();
            let real_args = substitute(&step["args"], &placeholder_to_real);
            let outcome = execute(&env, tool, &args(&real_args));

            if tool == "task_create"
                && outcome.details["success"].as_bool() == Some(true)
            {
                let real_id = outcome.details["task"]["task_id"]
                    .as_str()
                    .expect("created task id")
                    .to_string();
                let placeholder = format!("task_{}", real_to_placeholder.len() + 1);
                real_to_placeholder.insert(real_id.clone(), placeholder.clone());
                placeholder_to_real.insert(placeholder, real_id);
            }

            let actual = normalize(
                &json!({
                    "model_text": outcome.model_text,
                    "details": outcome.details,
                }),
                &real_to_placeholder,
            );
            assert_eq!(
                step["outcome"], actual,
                "{label}: step {index} ({tool})"
            );
        }
    }
}

#[test]
fn an_unbound_board_keeps_its_tasks_in_memory() {
    let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
    env.session_id = "session-local".to_string();
    let created = task_tools::create(&env, &args(&json!({"subject": "local work"})));
    assert!(created.details["success"].as_bool().unwrap());
    let task_id = created.details["task"]["task_id"]
        .as_str()
        .expect("task id")
        .to_string();
    assert_eq!(
        created.details["task"]["board_id"],
        "session:session-local"
    );
    let listed = task_tools::list(&env);
    assert!(listed.model_text.contains("local work"));
    let claimed = task_tools::claim(&env, &args(&json!({"task_id": task_id})));
    assert!(claimed.details["success"].as_bool().unwrap());
    let completed = task_tools::complete(&env, &args(&json!({"task_id": task_id})));
    assert!(completed.details["success"].as_bool().unwrap());
    assert_eq!(env.board_tasks.lock().unwrap()[0].status, "completed");
}

#[test]
fn a_database_board_is_shared_by_the_workspace() {
    let store = Arc::new(Mutex::new(Store::from_dump(SCHEMA).expect("board schema")));
    let mut first = ToolEnv::new(None, PermissionMode::AutoApprove);
    first.store = Some(store.clone());
    first.session_id = "session-1".to_string();
    let created = task_tools::create(&first, &args(&json!({"subject": "shared item"})));
    assert_eq!(created.details["task"]["board_id"], "workspace:ws1");

    let mut second = ToolEnv::new(None, PermissionMode::AutoApprove);
    second.store = Some(store);
    second.session_id = "session-2".to_string();
    let listed = task_tools::list(&second);
    assert!(listed.model_text.contains("shared item"));
    assert_eq!(listed.details["counts"]["total"], 1);
}

#[test]
fn database_board_rows_keep_their_order_and_three_state_owner() {
    let store = Store::from_dump(SCHEMA).expect("board schema");
    let board_id = store
        .resolve_board_id("session-1")
        .expect("resolve board");
    assert_eq!(board_id, "workspace:ws1");
    assert_eq!(
        store.resolve_board_id("missing").unwrap(),
        "session:missing"
    );
    assert_eq!(store.resolve_board_id("").unwrap(), "");
    let first = store
        .create_board_task(&board_id, "first", "")
        .expect("create first");
    let second = store
        .create_board_task(&board_id, "second", "")
        .expect("create second");
    assert_eq!(
        store
            .list_board_tasks(&board_id)
            .unwrap()
            .iter()
            .map(|task| task.subject.clone())
            .collect::<Vec<_>>(),
        vec!["first", "second"]
    );
    let updated = store
        .update_board_task(
            &board_id,
            &second.task_id,
            &BoardTaskPatch {
                blocked_by: Some(vec![first.task_id.clone(), "task_x".to_string()]),
                ..Default::default()
            },
        )
        .unwrap()
        .expect("updated");
    assert_eq!(updated.blocked_by, vec![first.task_id.clone(), "task_x".to_string()]);
    let claimed = store
        .claim_board_task(&board_id, &first.task_id, "session-1")
        .unwrap()
        .expect("claimed once");
    assert_eq!(claimed.status, "in_progress");
    assert_eq!(claimed.owner.as_deref(), Some("session-1"));
    assert!(
        store
            .claim_board_task(&board_id, &first.task_id, "session-2")
            .unwrap()
            .is_none(),
        "the second claim loses"
    );
    let cleared = store
        .update_board_task(
            &board_id,
            &first.task_id,
            &BoardTaskPatch {
                status: Some("completed".to_string()),
                owner: Some(None),
                ..Default::default()
            },
        )
        .unwrap()
        .expect("cleared");
    assert_eq!(cleared.owner, None);
    assert_eq!(cleared.status, "completed");
}
