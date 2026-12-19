//! Crash-recovery plans replayed from the real Python source, plus the startup
//! sweep's settlement, retry-budget and end-to-end resume paths.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

use agent_rs::prompts::PromptBroker;
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, RequestOptions, message_from_payload,
};
use agent_rs::recovery::{
    INTERRUPTED_TOOL_NOTE, ResumeMode, build_resume_plan, reset_recovery_claims,
    resume_interrupted_tasks,
};
use agent_rs::runner::run_prepared_task_with_broker;
use agent_rs::streaming::StreamDelta;
use dao_rs::{NewEvent, Store, StoredEvent};
use serde_json::{Value, json};

const FIXTURE: &str = include_str!("../fixtures/recovery.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("recovery fixture is JSON")
}

fn stored_events(value: &Value) -> Vec<StoredEvent> {
    value
        .as_array()
        .expect("events array")
        .iter()
        .map(|event| StoredEvent {
            event_id: event["event_id"].as_str().unwrap_or("").to_string(),
            task_id: event["task_id"].as_str().unwrap_or("").to_string(),
            timestamp: "2026-01-01T00:00:00+00:00".to_string(),
            category: event["category"].as_str().unwrap_or("").to_string(),
            title: event["title"].as_str().unwrap_or("").to_string(),
            source: event["source"].as_str().unwrap_or("agent").to_string(),
            data: serde_json::to_string(&event["data"]).expect("event data JSON"),
            collapsed: event["collapsed"].as_bool().unwrap_or(true),
        })
        .collect()
}

#[test]
fn resume_plans_match_the_python_source() {
    let data = fixture();
    for case in data["recovery"].as_array().expect("cases") {
        let name = case["name"].as_str().expect("name");
        let events = stored_events(&case["events"]);
        let default_max_steps = case["default_max_steps"].as_u64().unwrap_or(8) as usize;
        let provider = case["provider"].as_str();
        let plan = build_resume_plan(&events, "rename the file", default_max_steps, provider);
        let expected = &case["expected"];
        if expected.is_null() {
            assert!(plan.is_none(), "{name}: expected no plan");
            continue;
        }
        let plan = plan.unwrap_or_else(|| panic!("{name}: expected a plan"));
        assert_eq!(plan.mode.as_str(), expected["mode"], "{name}: mode");
        assert_eq!(
            plan.next_step as i64, expected["next_step"],
            "{name}: next_step"
        );
        assert_eq!(
            plan.max_steps as i64, expected["max_steps"],
            "{name}: max_steps"
        );
        assert_eq!(
            plan.reused_results as i64, expected["reused_tool_results"],
            "{name}: reused"
        );
        assert_eq!(
            plan.unresolved_calls as i64, expected["unresolved_tool_calls"],
            "{name}: unresolved"
        );
        assert_eq!(
            plan.status.as_deref(),
            expected["status"].as_str(),
            "{name}: status"
        );
        assert_eq!(
            plan.result,
            expected["result"].as_str().unwrap(),
            "{name}: result"
        );
        assert_eq!(
            Value::Array(plan.messages.clone()),
            expected["messages"],
            "{name}: messages"
        );
        if name == "unresolved_call_not_replayed" {
            assert_eq!(
                plan.messages.last().unwrap()["content"],
                INTERRUPTED_TOOL_NOTE
            );
        }
        if name == "no_request_restarts" {
            assert_eq!(plan.mode, ResumeMode::Restart);
        }
    }
}

const SCHEMA: &str = "
    CREATE TABLE workspaces (
        workspace_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        root_path TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE sessions (
        session_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        workspace_id TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE tasks (
        task_id TEXT PRIMARY KEY,
        query TEXT NOT NULL,
        name TEXT NOT NULL DEFAULT '',
        provider TEXT NOT NULL,
        status TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        session_id TEXT,
        model_id TEXT,
        agent_id TEXT NOT NULL DEFAULT 'build',
        result TEXT,
        resume_count INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL,
        timestamp TEXT NOT NULL,
        category TEXT NOT NULL,
        title TEXT NOT NULL,
        source TEXT NOT NULL,
        data TEXT NOT NULL,
        collapsed INTEGER NOT NULL DEFAULT 1
    );
    CREATE TABLE providers (
        provider_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        protocol TEXT NOT NULL,
        base_url TEXT NOT NULL DEFAULT '',
        api_key TEXT NOT NULL DEFAULT '',
        rpm_limit INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE models (
        model_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        provider_id TEXT NOT NULL,
        supports_tool_calls INTEGER NOT NULL DEFAULT 1,
        supports_image_input INTEGER NOT NULL DEFAULT 0,
        thinking_mode INTEGER NOT NULL DEFAULT 0,
        max_input_tokens INTEGER NOT NULL DEFAULT 0,
        max_output_tokens INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE agents (
        agent_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        icon TEXT NOT NULL DEFAULT '',
        description TEXT NOT NULL DEFAULT '',
        system_prompt TEXT NOT NULL DEFAULT '',
        tool_names TEXT,
        skill_names TEXT NOT NULL DEFAULT '[]',
        mcp_servers TEXT NOT NULL DEFAULT '[]',
        is_builtin INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE session_todos (
        session_id TEXT PRIMARY KEY,
        items TEXT NOT NULL,
        task_id TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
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
";

fn database() -> (tempfile::TempDir, std::path::PathBuf, Store) {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("monitor_tasks.db");
    let conn = rusqlite::Connection::open(&path).expect("open db");
    conn.execute_batch(SCHEMA).expect("schema");
    conn.execute_batch(
        "INSERT INTO workspaces VALUES
            ('ws-1', 'Demo', 'E:/projects/demo', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
         INSERT INTO sessions VALUES
            ('s-1', 'Conversation', 'ws-1', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
         INSERT INTO providers VALUES
            ('p-1', 'Local', 'openai', 'http://127.0.0.1:9/v1', '', 0,
             '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
         INSERT INTO models VALUES
            ('m-1', 'fake-model', 'p-1', 1, 0, 0, 0, 0,
             '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
         INSERT INTO agents VALUES
            ('build', 'Build', '', '', '', '[]', '[]', '[]', 1,
             '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');",
    )
    .expect("seed master rows");
    drop(conn);
    let store = Store::open(&path).expect("open store");
    (directory, path, store)
}

fn add_task(path: &Path, task_id: &str, status: &str, resume_count: i64) {
    let conn = rusqlite::Connection::open(path).expect("open writer");
    conn.execute(
        "INSERT INTO tasks (task_id, query, name, provider, status, created_at, updated_at,
             session_id, model_id, agent_id, result, resume_count)
         VALUES (?1, 'rename the file', '', 'openai', ?2, '2026-01-01T00:00:00+00:00',
             '2026-01-01T00:00:00+00:00', 's-1', 'm-1', 'build', '', ?3)",
        rusqlite::params![task_id, status, resume_count],
    )
    .expect("insert task");
}

fn add_event(store: &Store, task_id: &str, category: &str, title: &str, data: Value) {
    let event = NewEvent::new(
        task_id,
        category,
        title,
        serde_json::to_string(&data).unwrap(),
        true,
    );
    store.append_event(&event).expect("append event");
}

fn resumable_events(store: &Store, task_id: &str) {
    let messages = vec![
        json!({"role": "system", "content": "you are an agent"}),
        json!({"role": "user", "content": "rename the file"}),
    ];
    add_event(
        store,
        task_id,
        "debug",
        "Starting ReAct loop",
        json!({"max_steps": 8, "initial_messages": messages}),
    );
    add_event(
        store,
        task_id,
        "llm_request",
        "LLM request Step 1",
        json!({"step": 1, "provider": "openai", "raw_request": {"messages": messages}}),
    );
}

#[test]
fn startup_sweep_resumes_settles_and_gives_up() {
    reset_recovery_claims();
    let (directory, path, store) = database();

    add_task(&path, "t-continue", "running", 0);
    resumable_events(&store, "t-continue");

    add_task(&path, "t-settle", "running", 0);
    add_event(
        &store,
        "t-settle",
        "debug",
        "Task finished",
        json!({"result": "all done"}),
    );

    add_task(&path, "t-bad-log", "running", 0);
    add_event(
        &store,
        "t-bad-log",
        "llm_request",
        "LLM request Step 1",
        json!({"step": 1, "provider": "anthropic", "raw_request": {"messages": [{"role": "user", "content": "q"}]}}),
    );

    add_task(&path, "t-give-up", "waiting", 3);
    resumable_events(&store, "t-give-up");

    add_task(&path, "t-missing-model", "running", 0);
    resumable_events(&store, "t-missing-model");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE tasks SET model_id = 'gone' WHERE task_id = 't-missing-model'",
        [],
    )
    .unwrap();
    drop(conn);

    let started = resume_interrupted_tasks(&store);
    assert_eq!(started.len(), 1, "only the resumable task starts");
    let prepared = &started[0];
    assert_eq!(prepared.task_id, "t-continue");
    let resume = prepared.resume.as_ref().expect("resume start");
    assert_eq!(resume.next_step, 1);
    assert_eq!(resume.messages.len(), 2);
    assert_eq!(prepared.task.max_steps, 8);
    assert_eq!(prepared.provider_config.model, "fake-model");
    assert_eq!(prepared.agent.tool_names, Some(Vec::new()));

    let resumed_event = store
        .task_events_with_data("t-continue")
        .expect("events")
        .into_iter()
        .find(|event| event.title == "Task resumed after restart")
        .expect("resume event");
    let data: Value = serde_json::from_str(&resumed_event.data).unwrap();
    assert_eq!(data["mode"], "continue");
    assert_eq!(data["resume_count"], 1);
    assert_eq!(data["reused_tool_results"], 0);

    let settled = store.read_task("t-settle").unwrap().unwrap();
    assert_eq!(settled.status, "success");
    assert_eq!(settled.result, "all done");
    let failed = store.read_task("t-bad-log").unwrap().unwrap();
    assert_eq!(failed.status, "failed");
    assert!(
        store
            .task_events_with_data("t-bad-log")
            .unwrap()
            .iter()
            .any(|event| event.title == "Task recovery failed" && event.category == "error")
    );
    let gave_up = store.read_task("t-give-up").unwrap().unwrap();
    assert_eq!(gave_up.status, "failed");
    let gave_up_event = store
        .task_events_with_data("t-give-up")
        .unwrap()
        .into_iter()
        .find(|event| event.title == "Task recovery gave up")
        .expect("gave up event");
    let data: Value = serde_json::from_str(&gave_up_event.data).unwrap();
    assert_eq!(data["reason"], "the task was already resumed 3 time(s)");

    let missing = store.read_task("t-missing-model").unwrap().unwrap();
    assert_eq!(missing.status, "failed");
    let missing_event = store
        .task_events_with_data("t-missing-model")
        .unwrap()
        .into_iter()
        .find(|event| event.title == "Task recovery failed")
        .expect("missing model event");
    let data: Value = serde_json::from_str(&missing_event.data).unwrap();
    assert_eq!(data["reason"], "model gone no longer exists");

    assert!(
        resume_interrupted_tasks(&store).is_empty(),
        "second sweep is idempotent"
    );
    drop(directory);
}

#[test]
fn progress_after_a_resume_resets_the_retry_budget() {
    reset_recovery_claims();
    let (_directory, path, store) = database();
    add_task(&path, "t-progress", "running", 3);
    resumable_events(&store, "t-progress");
    add_event(
        &store,
        "t-progress",
        "debug",
        "Task resumed after restart",
        json!({"mode": "continue"}),
    );
    add_event(
        &store,
        "t-progress",
        "tool_result",
        "Tool result: read_file",
        json!({"tool_call_id": "c1", "result": "x"}),
    );
    let started = resume_interrupted_tasks(&store);
    assert_eq!(started.len(), 1);
    let event = store
        .task_events_with_data("t-progress")
        .unwrap()
        .into_iter()
        .rev()
        .find(|event| event.title == "Task resumed after restart")
        .unwrap();
    let data: Value = serde_json::from_str(&event.data).unwrap();
    assert_eq!(data["resume_count"], 1);
}

#[test]
fn retention_uses_the_stored_window_and_zero_keeps_everything() {
    let (_directory, path, store) = database();
    add_task(&path, "t-old", "success", 0);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
    conn.execute(
        "INSERT INTO tasks (task_id, query, name, provider, status, created_at, updated_at,
             session_id, model_id, agent_id, result, resume_count)
         VALUES ('t-new', 'recent', '', 'openai', 'success', ?1, ?1, 's-1', 'm-1', 'build', '', 0)",
        [&now],
    )
    .unwrap();
    drop(conn);
    store.set_retention_days(7).unwrap();
    let report = agent_rs::purge::purge_expired_tasks(&store).unwrap();
    assert_eq!(report.retention_days, 7);
    assert_eq!(report.removed, 1);
    assert!(store.read_task("t-old").unwrap().is_none());
    assert!(store.read_task("t-new").unwrap().is_some());

    store.set_retention_days(0).unwrap();
    let report = agent_rs::purge::purge_expired_tasks(&store).unwrap();
    assert_eq!(report.removed, 0);
    assert!(store.read_task("t-new").unwrap().is_some());
}

struct ScriptedProvider {
    config: ProviderConfig,
    requests: Mutex<Vec<Vec<Value>>>,
    script: Mutex<VecDeque<String>>,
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
        _options: &RequestOptions,
    ) -> Value {
        self.requests.lock().unwrap().push(messages.to_vec());
        json!({"messages": messages, "tools": tools.unwrap_or(&[])})
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let content = self.script.lock().unwrap().pop_front().unwrap_or_default();
        let message = message_from_payload(&json!({"role": "assistant", "content": content}));
        Ok(CompletionTurn {
            message,
            finish_reason: Some("stop".to_string()),
            raw_response: json!({"choices": [{"message": {"role": "assistant", "content": content}}]}),
        })
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        panic!("no streaming")
    }
}

#[test]
fn a_recovered_task_continues_from_its_rebuilt_conversation() {
    reset_recovery_claims();
    let (directory, path, store) = database();
    add_task(&path, "t-run", "running", 0);
    resumable_events(&store, "t-run");
    let mut started = resume_interrupted_tasks(&store);
    assert_eq!(started.len(), 1);
    let prepared = started.remove(0);
    let provider = Arc::new(ScriptedProvider {
        config: prepared.provider_config.clone(),
        requests: Mutex::new(Vec::new()),
        script: Mutex::new(VecDeque::from(vec!["resumed answer".to_string()])),
    });
    let report = run_prepared_task_with_broker(
        Arc::new(Mutex::new(Store::open(&path).unwrap())),
        prepared,
        Some(provider.clone()),
        Some(Arc::new(PromptBroker::new())),
    );
    assert_eq!(report.status, "success");
    assert_eq!(report.result.as_deref(), Some("resumed answer"));
    let requests = provider.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0],
        vec![
            json!({"role": "system", "content": "you are an agent"}),
            json!({"role": "user", "content": "rename the file"}),
        ],
        "resumed request uses the rebuilt transcript verbatim"
    );
    let events = store.task_events_with_data("t-run").unwrap();
    let start = events
        .iter()
        .find(|event| event.title == "Resume task execution")
        .expect("resume start event");
    let data: Value = serde_json::from_str(&start.data).unwrap();
    assert_eq!(data["resumed"], true);
    assert_eq!(data["first_step"], 1);
    assert_eq!(data["resume_messages"], 2);
    let task = store.read_task("t-run").unwrap().unwrap();
    assert_eq!(task.status, "success");
    assert_eq!(task.result, "resumed answer");
    drop(directory);
}

#[test]
fn a_live_thread_claim_is_not_resumed() {
    reset_recovery_claims();
    let (_directory, path, store) = database();
    add_task(&path, "t-live", "running", 0);
    resumable_events(&store, "t-live");
    let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    agent_rs::task_stop::register_task_stop("t-live", flag.clone());

    assert!(
        resume_interrupted_tasks(&store).is_empty(),
        "a live thread owns the task; startup recovery must not adopt it"
    );

    agent_rs::task_stop::clear_task_stop("t-live");
    assert_eq!(
        resume_interrupted_tasks(&store).len(),
        1,
        "once the thread is gone the unfinished task is resumable"
    );
    reset_recovery_claims();
}
