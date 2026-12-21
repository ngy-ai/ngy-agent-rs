//! Memory tool fixture tests: search/save outcomes replayed from the real
//! Python tools, the prompt index replayed from the real `PromptComposer`, and
//! the database-backed path that a real task uses.

use std::sync::{Arc, Mutex};

use agent_rs::agents_md::AgentsMdSettings;
use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::file_access::default_workspace_root;
use agent_rs::modes::allowed_tool_names;
use agent_rs::prompt::{PromptInputs, compose_prompt};
use agent_rs::tools::memory_tools;
use agent_rs::tools::{PermissionMode, ToolEnv, ToolRegistry};
use dao_rs::{Memory, Store};
use serde_json::{Map, Value, json};

const MEMORY_TOOLS: &str = include_str!("../fixtures/memory_tools.json");
const MEMORY_PROMPT: &str = include_str!("../fixtures/memory_prompt.json");

fn parse_json(text: &str) -> Value {
    serde_json::from_str(text).expect("fixture is valid JSON")
}

fn args(value: &Value) -> Map<String, Value> {
    value
        .as_object()
        .cloned()
        .expect("fixture arguments are an object")
}

fn memory_from_fixture(value: &Value, in_memory: bool) -> Memory {
    let name = value["name"].as_str().unwrap_or("").to_string();
    Memory {
        memory_id: if in_memory {
            name.clone()
        } else {
            String::new()
        },
        name,
        kind: value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("project")
            .to_string(),
        description: value
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        body: value["body"].as_str().unwrap_or("").to_string(),
        source_task_id: value
            .get("source_task_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        created_at: String::new(),
        updated_at: String::new(),
    }
}

fn seed_memories(env: &ToolEnv, records: &Value) {
    let mut memories = env.memories.lock().expect("memory fallback");
    for record in records.as_array().expect("initial records") {
        memories.push(memory_from_fixture(record, true));
    }
}

fn env_with(enabled: bool, records: &Value, task_id: &str) -> ToolEnv {
    let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
    env.memory_enabled = enabled;
    env.task_id = task_id.to_string();
    seed_memories(&env, records);
    env
}

fn library_items(env: &ToolEnv) -> Vec<Value> {
    env.memories
        .lock()
        .expect("memory fallback")
        .iter()
        .map(|record| {
            json!({
                "name": record.name,
                "type": record.kind,
                "description": record.description,
                "body": record.body,
                "source_task_id": record.source_task_id,
            })
        })
        .collect()
}

#[test]
fn memory_tool_cases_match_the_source() {
    let fixture = parse_json(MEMORY_TOOLS);
    for case in fixture["search_cases"].as_array().expect("search cases") {
        let label = case["label"].as_str().expect("label");
        let env = env_with(
            case["enabled"].as_bool().expect("enabled"),
            &case["initial"],
            "",
        );
        for call in case["calls"].as_array().expect("calls") {
            let outcome = memory_tools::search(&env, &args(&call["args"]));
            assert_eq!(
                call["model_text"].as_str().expect("model text"),
                outcome.model_text,
                "{label}: model text"
            );
            assert_eq!(call["details"], outcome.details, "{label}: details");
        }
    }

    for case in fixture["save_scenarios"]
        .as_array()
        .expect("save scenarios")
    {
        let label = case["label"].as_str().expect("label");
        let env = env_with(
            case["enabled"].as_bool().expect("enabled"),
            &case["initial"],
            case["task_id"].as_str().unwrap_or(""),
        );
        for call in case["calls"].as_array().expect("calls") {
            let outcome = memory_tools::save(&env, &args(&call["args"]));
            assert_eq!(
                call["model_text"].as_str().expect("model text"),
                outcome.model_text,
                "{label}: model text"
            );
            assert_eq!(call["details"], outcome.details, "{label}: details");
        }
        let library = &case["library"];
        if let Some(items) = library.get("items") {
            assert_eq!(
                items,
                &Value::Array(library_items(&env)),
                "{label}: library"
            );
        } else if let Some(count) = library.get("count").and_then(Value::as_u64) {
            assert_eq!(
                count as usize,
                env.memories.lock().expect("memory fallback").len(),
                "{label}: library count"
            );
        }
    }
}

fn replace_root(value: &mut Value, root: &str) {
    match value {
        Value::String(text) => {
            if text.contains(root) {
                *text = text.replace(root, "<default-workspace>");
            }
        }
        Value::Array(items) => {
            for item in items {
                replace_root(item, root);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                replace_root(item, root);
            }
        }
        _ => {}
    }
}

fn prompt_memories(case: &Value) -> Vec<Memory> {
    case["memories"]
        .as_array()
        .expect("memories")
        .iter()
        .map(|record| {
            let mut memory = memory_from_fixture(record, true);
            if !record.get("type").is_some_and(Value::is_string) {
                memory.kind = "user".to_string();
            }
            memory.description = record
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            memory
        })
        .collect()
}

#[test]
fn memory_prompt_cases_match_the_source() {
    let fixture = parse_json(MEMORY_PROMPT);
    let query = fixture["query"].as_str().expect("query");
    let root = default_workspace_root(false)
        .to_string_lossy()
        .replace('\\', "/");
    for case in fixture["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().expect("label");
        let memories = prompt_memories(case);
        let initial: Option<Vec<Value>> = match &case["initial_messages"] {
            Value::Null => None,
            value => Some(value.as_array().expect("initial messages").clone()),
        };
        let enabled = case["enabled"].as_bool().expect("enabled");
        let recalled: &[Memory] = if enabled { &memories } else { &[] };
        let inputs = PromptInputs {
            initial_messages: initial.as_deref(),
            history_messages: None,
            append_user_query: true,
            user_query: query,
            user_images: &[],
            supports_image_input: false,
            agent: None,
            agent_id: "build",
            enable_tools: true,
            base_dir: None,
            mcp_status: &[],
            agents_md_settings: Some(AgentsMdSettings {
                enabled: false,
                max_bytes: 32768,
            }),
            session_todos: &[],
            recalled_memories: recalled,
            memory_max_chars: case["max_chars"].as_u64().expect("max_chars") as usize,
            warning: None,
        };
        let sink = Arc::new(VecSink::new());
        let emitter = EventEmitter::new(
            Some("task-memory".to_string()),
            Some(sink.clone() as Arc<dyn EventSink>),
        );
        let composed = compose_prompt(&inputs, &emitter);
        let mut messages = serde_json::to_value(&composed.messages).expect("messages");
        replace_root(&mut messages, &root);
        assert_eq!(case["messages"], messages, "{label}: messages");

        let events: Vec<Value> = sink
            .snapshot()
            .into_iter()
            .map(|event| {
                let data: Value = serde_json::from_str(&event.data).expect("event data");
                json!({
                    "category": event.category,
                    "title": event.title,
                    "data": data,
                    "collapsed": event.collapsed,
                })
            })
            .collect();
        assert_eq!(case["events"], Value::Array(events), "{label}: events");
    }
}

const MEMORY_SCHEMA: &str = "
    CREATE TABLE memories (
        memory_id TEXT PRIMARY KEY,
        name TEXT NOT NULL UNIQUE,
        type TEXT NOT NULL,
        description TEXT NOT NULL,
        body TEXT NOT NULL,
        source_task_id TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

fn store_env(store: Arc<Mutex<Store>>, task_id: &str) -> ToolEnv {
    let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
    env.store = Some(store);
    env.task_id = task_id.to_string();
    env
}

#[test]
fn registry_and_modes_expose_the_new_tools() {
    let env = Arc::new(ToolEnv::new(None, PermissionMode::AutoApprove));
    let registry = ToolRegistry::new(
        env.clone(),
        vec![
            "memory_search".to_string(),
            "memory_save".to_string(),
            "task_create".to_string(),
            "task_list".to_string(),
        ],
    );
    let schemas: Vec<String> = registry
        .schemas()
        .iter()
        .map(|schema| schema["function"]["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        schemas,
        vec!["memory_search", "memory_save", "task_create", "task_list"]
    );
    let save = registry
        .execute_tool(
            "memory_save",
            &args(&json!({
                "name": "registry-note",
                "type": "project",
                "description": "Saved through the registry",
                "body": "The registry dispatches memory_save.",
                "scope": "persistent",
            })),
            &EventEmitter::disabled(),
        )
        .expect("memory_save runs");
    assert!(save.model_text.contains("Saved memory 'registry-note'"));
    let search = registry
        .execute_tool(
            "memory_search",
            &args(&json!({"query": "registry"})),
            &EventEmitter::disabled(),
        )
        .expect("memory_search runs");
    assert!(search.model_text.contains("registry-note"));
    let created = registry
        .execute_tool(
            "task_create",
            &args(&json!({"subject": "registry task"})),
            &EventEmitter::disabled(),
        )
        .expect("task_create runs");
    assert!(created.model_text.starts_with("Created task_"));
    let listed = registry
        .execute_tool("task_list", &Map::new(), &EventEmitter::disabled())
        .expect("task_list runs");
    assert!(listed.model_text.contains("registry task"));

    let build = allowed_tool_names(None, "build", true);
    assert_eq!(
        &build[..9],
        &[
            "todo_write",
            "memory_search",
            "memory_save",
            "task_create",
            "task_update",
            "task_list",
            "task_get",
            "task_claim",
            "task_complete",
        ]
    );
    let ask = allowed_tool_names(None, "ask", true);
    assert!(ask.contains(&"memory_search".to_string()));
    assert!(!ask.contains(&"memory_save".to_string()));
    assert!(!ask.contains(&"task_create".to_string()));
}

#[test]
fn memory_tools_persist_through_the_store() {
    let store = Arc::new(Mutex::new(
        Store::from_dump(MEMORY_SCHEMA).expect("memory schema"),
    ));
    let env = store_env(store.clone(), "task-9");
    let note = args(&json!({
        "name": "user-prefers-tabs",
        "type": "user",
        "description": "User prefers tabs for indentation",
        "body": "Use tabs, not spaces, for indentation in Python files.",
        "scope": "persistent",
    }));
    let saved = memory_tools::save(&env, &note);
    assert!(saved.details["saved"].as_bool().unwrap());
    assert!(saved.details["memory"].get("created_at").is_some());
    let records = store.lock().unwrap().list_memories().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].source_task_id, "task-9");
    let first_id = records[0].memory_id.clone();

    let found = memory_tools::search(&env, &args(&json!({"query": "tabs"})));
    assert_eq!(found.details["names"], json!(["user-prefers-tabs"]));

    let replaced = memory_tools::save(
        &env,
        &args(&json!({
            "name": "User Prefers Tabs!",
            "type": "user",
            "description": "User prefers tabs for indentation",
            "body": "Tabs everywhere, including YAML.",
            "scope": "persistent",
        })),
    );
    assert!(replaced.details["replaced"].as_bool().unwrap());
    let records = store.lock().unwrap().list_memories().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].memory_id, first_id);
    assert_eq!(records[0].source_task_id, "task-9");

    let duplicate = memory_tools::save(
        &env,
        &args(&json!({
            "name": "tabs-again",
            "type": "user",
            "description": "Another name for the same note",
            "body": "Tabs everywhere, including YAML.",
            "scope": "persistent",
        })),
    );
    assert_eq!(duplicate.details["reason"], "duplicate");
    assert_eq!(store.lock().unwrap().list_memories().unwrap().len(), 1);

    store
        .lock()
        .unwrap()
        .set_memory_config(false, true, 4000)
        .expect("disable memory");
    let disabled = store_env(store.clone(), "task-10");
    let mut disabled = disabled;
    disabled.memory_enabled = false;
    let blocked = memory_tools::search(&disabled, &args(&json!({"query": "tabs"})));
    assert_eq!(blocked.details["reason"], "disabled");
    let rejected = memory_tools::save(&disabled, &note);
    assert_eq!(rejected.details["reason"], "disabled");
}
