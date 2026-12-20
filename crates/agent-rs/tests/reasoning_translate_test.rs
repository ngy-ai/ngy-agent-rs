//! Reasoning translation rules replayed from the real Python implementation:
//! locale table, chunk splitters, trace extraction and full passes with scripted
//! providers and endpoint budgets.

#![allow(clippy::result_large_err)]

use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use agent_rs::provider::{ChatProvider, CompletionTurn, LlmFailure, ProviderConfig};
use agent_rs::reasoning_translate::{
    LOCALE_LANGUAGES, TranslateResult, TranslationErrorKind, TranslationJobs, TranslationStatus,
    is_supported_locale, language_for, reasoning_traces, result_payload, split_reasoning,
    start_reasoning_translation, translate_missing_reasoning_with, translation_model,
    translation_status,
};
use agent_rs::streaming::StreamDelta;
use dao_rs::Store;
use serde_json::{Map, Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/reasoning.json");

const SCHEMA: &str = "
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
    CREATE TABLE settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE tasks (
        task_id TEXT PRIMARY KEY,
        query TEXT NOT NULL DEFAULT '',
        name TEXT NOT NULL DEFAULT '',
        provider TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL DEFAULT 'success',
        created_at TEXT NOT NULL DEFAULT '',
        updated_at TEXT NOT NULL DEFAULT '',
        session_id TEXT,
        model_id TEXT,
        agent_id TEXT NOT NULL DEFAULT '',
        result TEXT,
        resume_count INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL,
        timestamp TEXT NOT NULL DEFAULT '',
        category TEXT NOT NULL DEFAULT '',
        title TEXT NOT NULL DEFAULT '',
        source TEXT NOT NULL DEFAULT 'agent',
        data TEXT NOT NULL DEFAULT '{}',
        collapsed INTEGER NOT NULL DEFAULT 1
    );
";

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("reasoning fixture is JSON")
}

fn database(directory: &TempDir) -> (Arc<Mutex<Store>>, std::path::PathBuf) {
    let path = directory.path().join("monitor.db");
    let conn = rusqlite::Connection::open(&path).expect("open fixture database");
    conn.execute_batch(SCHEMA).expect("schema");
    drop(conn);
    let store = Store::open(&path).expect("open store");
    (Arc::new(Mutex::new(store)), path)
}

struct ScriptedProvider {
    config: ProviderConfig,
    responses: Arc<Mutex<Vec<Value>>>,
    calls: Arc<Mutex<Vec<Value>>>,
}

impl ChatProvider for ScriptedProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn supports_streaming(&self) -> bool {
        false
    }

    fn chat_completion(&self, payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let messages = payload["messages"].as_array().cloned().unwrap_or_default();
        let system = messages
            .first()
            .and_then(|message| message["content"].as_str())
            .unwrap_or("")
            .to_string();
        let user = messages
            .get(1)
            .and_then(|message| message["content"].as_str())
            .unwrap_or("")
            .to_string();
        self.calls
            .lock()
            .expect("calls")
            .push(json!({"system": system, "user": user}));
        let response = {
            let mut responses = self.responses.lock().expect("responses");
            if responses.is_empty() {
                return Err(LlmFailure {
                    provider: "openai".to_string(),
                    model: "translator".to_string(),
                    endpoint: String::new(),
                    detail: "no scripted response left".to_string(),
                    error_type: "FakeProviderError".to_string(),
                    message: "no scripted response left".to_string(),
                });
            }
            responses.remove(0)
        };
        if let Some(error) = response.get("error").and_then(Value::as_str) {
            let message = response
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            return Err(LlmFailure {
                provider: "openai".to_string(),
                model: "translator".to_string(),
                endpoint: String::new(),
                detail: message.clone(),
                error_type: error.to_string(),
                message,
            });
        }
        let content = response.get("content").cloned().unwrap_or(Value::Null);
        Ok(CompletionTurn {
            message: json!({"role": "assistant", "content": content}),
            finish_reason: Some("stop".to_string()),
            raw_response: json!({}),
        })
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        unreachable!("translation never streams")
    }
}

#[test]
fn locales_and_locale_names_match_the_source() {
    let data = fixture();
    let expected: Vec<(String, String)> = data["locales"]["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|entry| {
            (
                entry["locale"].as_str().unwrap().to_string(),
                entry["language"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let actual: Vec<(String, String)> = LOCALE_LANGUAGES
        .iter()
        .map(|(locale, language)| (locale.to_string(), language.to_string()))
        .collect();
    assert_eq!(actual, expected);
    for item in data["locales"]["supported"].as_array().expect("supported") {
        let locale = item["locale"].as_str().unwrap();
        assert_eq!(
            is_supported_locale(locale),
            item["expected"].as_bool().unwrap(),
            "{locale}: supported"
        );
    }
    assert_eq!(language_for("zh-CN"), Some("Simplified Chinese"));
    assert_eq!(language_for("ja"), None);
}

#[test]
fn split_rules_match_the_source() {
    let data = fixture();
    for case in data["split"].as_array().expect("split") {
        let name = case["name"].as_str().unwrap();
        let chunks = split_reasoning(
            case["text"].as_str().unwrap(),
            case["max_chars"].as_u64().unwrap() as usize,
        );
        assert_eq!(
            Value::Array(chunks.into_iter().map(Value::String).collect()),
            case["expected"],
            "{name}: chunks"
        );
    }
}

#[test]
fn trace_extraction_matches_the_source() {
    let data = fixture();
    for case in data["traces"].as_array().expect("traces") {
        let directory = TempDir::new().expect("temp dir");
        let (store, _) = database(&directory);
        let guard = store.lock().unwrap();
        let conn = rusqlite::Connection::open(directory.path().join("monitor.db")).unwrap();
        for event in case["events"].as_array().expect("events") {
            conn.execute(
                "INSERT INTO events (event_id, task_id, category, data) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    event["event_id"].as_str().unwrap(),
                    event["task_id"].as_str().unwrap(),
                    event["category"].as_str().unwrap(),
                    serde_json::to_string(&event["data"]).unwrap(),
                ],
            )
            .unwrap();
        }
        let task_id = case["task_id"].as_str().unwrap();
        let traces = reasoning_traces(&guard, task_id);
        let actual = Value::Array(
            traces
                .into_iter()
                .map(|(event_id, text)| json!([event_id, text]))
                .collect(),
        );
        assert_eq!(actual, case["expected"], "{}", case["name"]);
    }
}

#[test]
fn translation_passes_match_the_source() {
    let data = fixture();
    for case in data["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().expect("name");
        let directory = TempDir::new().expect("temp dir");
        let (store, _path) = database(&directory);

        // Seed providers/models/settings/events/translations through the real store.
        {
            let guard = store.lock().unwrap();
            let conn = rusqlite::Connection::open(directory.path().join("monitor.db")).unwrap();
            for provider in case["providers"].as_array().expect("providers") {
                conn.execute(
                    "INSERT INTO providers (provider_id, name, protocol, base_url, api_key, rpm_limit, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    rusqlite::params![
                        provider["provider_id"].as_str().unwrap(),
                        provider["name"].as_str().unwrap(),
                        provider["protocol"].as_str().unwrap(),
                        provider["base_url"].as_str().unwrap_or(""),
                        provider["api_key"].as_str().unwrap_or(""),
                        provider["rpm_limit"].as_i64().unwrap_or(0),
                        provider["created_at"].as_str().unwrap_or("2026-12-18T03:00:00+00:00"),
                        provider["updated_at"].as_str().unwrap_or("2026-12-18T03:00:00+00:00"),
                    ],
                )
                .unwrap();
            }
            for model in case["models"].as_array().expect("models") {
                conn.execute(
                    "INSERT INTO models (model_id, name, provider_id, supports_tool_calls, supports_image_input, thinking_mode, max_input_tokens, max_output_tokens, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    rusqlite::params![
                        model["model_id"].as_str().unwrap(),
                        model["name"].as_str().unwrap(),
                        model["provider_id"].as_str().unwrap(),
                        model["supports_tool_calls"].as_bool().unwrap_or(true) as i64,
                        model["supports_image_input"].as_bool().unwrap_or(false) as i64,
                        model["thinking_mode"].as_bool().unwrap_or(false) as i64,
                        model["max_input_tokens"].as_i64().unwrap_or(0),
                        model["max_output_tokens"].as_i64().unwrap_or(0),
                        model["created_at"].as_str().unwrap_or("2026-12-18T03:00:00+00:00"),
                        model["updated_at"].as_str().unwrap_or("2026-12-18T03:00:00+00:00"),
                    ],
                )
                .unwrap();
            }
            for event in case["events"].as_array().expect("events") {
                conn.execute(
                    "INSERT INTO events (event_id, task_id, category, data) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![
                        event["event_id"].as_str().unwrap(),
                        event["task_id"].as_str().unwrap(),
                        event["category"].as_str().unwrap(),
                        serde_json::to_string(&event["data"]).unwrap(),
                    ],
                )
                .unwrap();
            }
            let model_id = case["translation_model_id"].as_str().unwrap_or("");
            conn.execute(
                "INSERT OR REPLACE INTO settings (key, value, updated_at) VALUES ('translation_model_id', ?1, '2026-12-18T03:00:00+00:00')",
                [model_id],
            )
            .unwrap();
            for stored in case["stored"].as_array().expect("stored") {
                guard
                    .save_reasoning_translation(
                        stored["event_id"].as_str().unwrap(),
                        stored["locale"].as_str().unwrap(),
                        stored["text"].as_str().unwrap(),
                        stored["model_id"].as_str().unwrap_or(""),
                    )
                    .unwrap();
            }
        }

        let responses = Arc::new(Mutex::new(
            case["responses"].as_array().cloned().unwrap_or_default(),
        ));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let built = Arc::new(Mutex::new(Vec::new()));
        let built_target = built.clone();
        let responses_target = responses.clone();
        let calls_target = calls.clone();
        let mut build =
            |protocol: &str, config: ProviderConfig| -> Result<Arc<dyn ChatProvider>, LlmFailure> {
                built_target.lock().unwrap().push(json!({
                    "protocol": protocol,
                    "base_url": config.base_url,
                    "model": config.model,
                    "api_key": config.api_key,
                }));
                Ok(Arc::new(ScriptedProvider {
                    config,
                    responses: responses_target.clone(),
                    calls: calls_target.clone(),
                }))
            };
        let guard = store.lock().unwrap();
        let budget = case["budget"].as_i64();
        let result = translate_missing_reasoning_with(
            &guard,
            case["task_id"].as_str().unwrap(),
            case["locale"].as_str().unwrap(),
            case["force"].as_bool().unwrap_or(false),
            budget,
            &mut build,
        );
        let expected = &case["expected"];
        if let Some(expected_error) = expected.get("error").and_then(Value::as_str) {
            match result {
                Ok(actual) => panic!(
                    "{name}: expected error {expected_error}, got {}",
                    result_payload(&actual)
                ),
                Err(error) => assert_eq!(
                    format!("{}: {}", error_class(error.kind), error.message),
                    expected_error,
                    "{name}: error"
                ),
            }
            continue;
        }
        let actual = result.unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(result_payload(&actual), *expected, "{name}: result");
        assert_eq!(
            Value::Array(calls.lock().unwrap().clone()),
            case["calls"],
            "{name}: provider calls"
        );
        assert_eq!(
            Value::Array(built.lock().unwrap().clone()),
            case["built"],
            "{name}: built endpoints"
        );
        let stored_rows = guard
            .list_reasoning_translations(
                case["task_id"].as_str().unwrap(),
                case["locale"].as_str().unwrap(),
            )
            .unwrap();
        assert_eq!(
            stored_rows.len(),
            expected["items"].as_object().unwrap().len(),
            "{name}: stored rows"
        );

        // Model resolution matches the source row pair for usable configurations.
        if let Some(entry) = translation_model(&guard) {
            assert_eq!(
                entry.model_id,
                case["translation_model_id"].as_str().unwrap()
            );
        }
    }
}

fn error_class(kind: TranslationErrorKind) -> &'static str {
    match kind {
        TranslationErrorKind::NotConfigured => "TranslationNotConfigured",
        TranslationErrorKind::UnsupportedLocale => "ValueError",
        TranslationErrorKind::Store => "StoreError",
    }
}

#[test]
fn translation_jobs_dedupe_and_record_the_last_outcome() {
    let jobs = TranslationJobs::new(3600.0);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let first = jobs.start("task-j", "zh-CN", "model-1", false, move |_force| {
        started_tx.send(()).unwrap();
        let _ = release_rx.recv();
        Ok(TranslateResult {
            locale: "zh-CN".to_string(),
            model_id: "model-1".to_string(),
            items: Map::new(),
            translated: 2,
            skipped: 1,
            failed: 0,
            deferred: 0,
            errors: Vec::new(),
        })
    });
    assert!(first.started);
    assert!(first.running);
    assert_eq!(first.model_id, "model-1");
    started_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("worker started");
    let (second_called_tx, second_called_rx) = mpsc::channel();
    let second = jobs.start("task-j", "zh-CN", "model-1", false, move |_force| {
        let _ = second_called_tx.send(());
        Ok(TranslateResult {
            locale: "zh-CN".to_string(),
            model_id: "model-1".to_string(),
            items: Map::new(),
            translated: 99,
            skipped: 0,
            failed: 0,
            deferred: 0,
            errors: Vec::new(),
        })
    });
    assert!(
        !second.started,
        "a running pass joins instead of restarting"
    );
    assert!(second.running);
    assert!(second_called_rx.try_recv().is_err());
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = jobs.status("task-j", "zh-CN");
        if !status.running {
            assert_eq!(status.translated, 2);
            assert_eq!(status.skipped, 1);
            assert_eq!(status.failed, 0);
            assert_eq!(status.deferred, 0);
            break;
        }
        assert!(Instant::now() < deadline, "worker did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(jobs.status("other", "zh-CN"), TranslationStatus::default());
}

fn start_mock(system_prompts: Arc<Mutex<Vec<String>>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let prompts = system_prompts.clone();
            thread::spawn(move || handle_mock(stream, prompts));
        }
    });
    base
}

fn handle_mock(mut stream: TcpStream, prompts: Arc<Mutex<Vec<String>>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 4096];
    let header_end;
    loop {
        let Ok(count) = stream.read(&mut buffer) else {
            return;
        };
        if count == 0 {
            return;
        }
        raw.extend_from_slice(&buffer[..count]);
        if let Some(index) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = index + 4;
            break;
        }
    }
    let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let content_length: usize = head
        .split("\r\n")
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().ok())
                .flatten()
        })
        .unwrap_or(0);
    while raw.len() < header_end + content_length {
        let Ok(count) = stream.read(&mut buffer) else {
            return;
        };
        if count == 0 {
            break;
        }
        raw.extend_from_slice(&buffer[..count]);
    }
    let body: Value = serde_json::from_slice(&raw[header_end..header_end + content_length])
        .unwrap_or(Value::Null);
    let system = body["messages"][0]["content"]
        .as_str()
        .unwrap_or("")
        .to_string();
    prompts.lock().unwrap().push(system);
    let response = json!({
        "id": "mock",
        "object": "chat.completion",
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": " 翻译结果 "},
            "finish_reason": "stop",
        }],
        "usage": {"prompt_tokens": 2, "completion_tokens": 2, "total_tokens": 4},
    });
    let payload = serde_json::to_vec(&response).unwrap();
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&payload);
    let _ = stream.flush();
}

#[test]
fn background_translation_writes_through_the_provider_and_stores_the_result() {
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let base = start_mock(prompts.clone());
    let directory = TempDir::new().expect("temp dir");
    let path = directory.path().join("monitor.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute(
        "INSERT INTO providers (provider_id, name, protocol, base_url, api_key, rpm_limit, created_at, updated_at)
         VALUES ('provider-1', 'Mock', 'openai', ?1, 'sk-test', 0, '2026-12-18T03:00:00+00:00', '2026-12-18T03:00:00+00:00')",
        [format!("{base}/v1")],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO models (model_id, name, provider_id, created_at, updated_at)
         VALUES ('model-1', 'translator', 'provider-1', '2026-12-18T03:00:00+00:00', '2026-12-18T03:00:00+00:00')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES ('translation_model_id', 'model-1', '2026-12-18T03:00:00+00:00')",
        [],
    )
    .unwrap();
    let task_id = format!("task-live-{}", uuid::Uuid::new_v4());
    conn.execute(
        "INSERT INTO events (event_id, task_id, category, data) VALUES (?1, ?2, 'llm_response', ?3)",
        rusqlite::params![
            format!("{task_id}-e1"),
            task_id,
            json!({"reasoning": "first thought"}).to_string()
        ],
    )
    .unwrap();
    drop(conn);
    let store = Store::open(&path).unwrap();
    let started = start_reasoning_translation(&store, path.clone(), &task_id, "zh-CN", false)
        .expect("start translation");
    assert!(started.started);
    assert_eq!(started.model_id, "model-1");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let status = translation_status(&task_id, "zh-CN");
        if !status.running {
            assert_eq!(status.translated, 1);
            assert_eq!(status.failed, 0);
            assert_eq!(status.deferred, 0);
            break;
        }
        assert!(Instant::now() < deadline, "translation did not finish");
        thread::sleep(Duration::from_millis(50));
    }
    let rows = store
        .list_reasoning_translations(&task_id, "zh-CN")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].text, "翻译结果");
    assert_eq!(rows[0].model_id, "model-1");
    let prompts = prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("Translate the user's text into Simplified Chinese"));
}
