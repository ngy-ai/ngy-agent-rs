//! `skill_create` replayed from the real Python tool: every sentence, details
//! object and written file comes from `fixtures/skill_create.json`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::tools::skill_create::{execute, resolve_skills_root, skill_create_impl};
use agent_rs::tools::{IMPLEMENTED_TOOLS, PermissionMode, ToolEnv, ToolRegistry};
use dao_rs::{SkillRoot, Store};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/skill_create.json");

fn normalize(value: &Value, root: &str) -> Value {
    match value {
        Value::String(text) => Value::String(text.replace(root, "<root>")),
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| normalize(item, root)).collect())
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), normalize(item, root)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn snapshot(root: &Path) -> BTreeMap<String, String> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, root, out);
            } else if path.is_file() {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(relative, fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn skill_create_cases_match_the_source() {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("skill_create.json");
    for case in fixture["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().expect("case name");
        let directory = TempDir::new().unwrap();
        let root = directory.path().to_string_lossy().into_owned();
        let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
        env.skills_root = if case["skills_root"].is_null() {
            None
        } else {
            Some(root.clone())
        };
        for call in case["calls"].as_array().expect("calls") {
            let outcome = execute(&env, &call["arguments"]);
            let actual_text = outcome.model_text.replace(&root, "<root>");
            assert_eq!(
                call["model_text"].as_str().unwrap(),
                actual_text,
                "{name}: model text"
            );
            assert_eq!(
                normalize(&call["details"], &root),
                normalize(&outcome.details, &root),
                "{name}: details"
            );
        }
        let expected: BTreeMap<String, String> = case["tree"]
            .as_object()
            .expect("tree")
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_string()))
            .collect();
        assert_eq!(expected, snapshot(directory.path()), "{name}: tree");
    }
}

#[test]
fn skill_create_is_implemented_and_never_asks_for_permission() {
    assert!(IMPLEMENTED_TOOLS.contains(&"skill_create"));
    let directory = TempDir::new().unwrap();
    let root = directory.path().to_string_lossy().into_owned();
    let mut env = ToolEnv::new(None, PermissionMode::DenyAll);
    env.skills_root = Some(root);
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(
        Some("task-skill".to_string()),
        Some(sink.clone() as Arc<dyn EventSink>),
    );
    let registry = ToolRegistry::new(Arc::new(env), vec!["skill_create".to_string()]);
    let mut arguments = Map::new();
    arguments.insert("name".to_string(), json!("demo"));
    arguments.insert(
        "files".to_string(),
        json!([{"path": "SKILL.md", "content": "---\nname: Demo\n---\n"}]),
    );
    let outcome = registry
        .execute_tool("skill_create", &arguments, &emitter)
        .expect("execute");
    assert_eq!(
        outcome.details["success"],
        json!(true),
        "{}",
        outcome.model_text
    );
    // The source's `_target` finds no `file_path` for this tool, so even deny_all
    // never enters the permission broker (it leaves no permission_decision event).
    assert!(sink.snapshot().is_empty());
}

#[test]
fn empty_root_is_not_configured() {
    let error = skill_create_impl("demo", &[], Some("")).unwrap_err();
    assert_eq!(error.reason(), "invalid");
    assert_eq!(error.detail(), "The skill library root is not configured.");
    assert_eq!(
        skill_create_impl("demo", &[], None).unwrap_err().detail(),
        "The skill library root is not configured."
    );
}

#[test]
fn root_resolution_prefers_stored_roots_and_falls_back_beside_the_database() {
    let directory = TempDir::new().unwrap();
    let db_path = directory.path().join("monitor.db");
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT, updated_at TEXT)",
        )
        .unwrap();
    }
    let store = Store::open(&db_path).unwrap();
    assert_eq!(store.path(), Some(db_path.as_path()));
    let expected_default = directory
        .path()
        .join("skills")
        .to_string_lossy()
        .into_owned();
    assert_eq!(resolve_skills_root(&store), expected_default);

    let stored = directory
        .path()
        .join("custom-skills")
        .to_string_lossy()
        .into_owned();
    store
        .set_skill_roots(&[SkillRoot {
            path: stored.clone(),
            is_default: true,
        }])
        .unwrap();
    assert_eq!(resolve_skills_root(&store), stored);
}

#[test]
fn descriptions_snapshot_still_matches_the_tool_schema_fixture() {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("skill_create.json");
    let schemas: Value =
        serde_json::from_str(include_str!("../fixtures/tool_schemas.json")).expect("schemas");
    let function = &schemas["skill_create"]["function"];
    assert_eq!(function["description"], fixture["description"]);
    assert_eq!(function["parameters"], fixture["parameters"]);
}
