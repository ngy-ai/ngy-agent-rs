//! The scheduled-task **form**, judged against the Python routes themselves.
//!
//! `gen_schedule_write.py` calls `create_schedule` / `update_schedule` /
//! `delete_schedule` with `state.monitor_store` pointed at a temporary database,
//! so each case is the real answer: the exception the route raised, or the row the
//! store wrote. Reproducing that here means the checks cannot drift into "close
//! enough" — the cron wording, the 8000-character boundary, and the derived name
//! are compared character for character.
//!
//! Timestamps and ids are deliberately absent from the fixture: they differ on
//! every run and are not what these rules decide.
use super::*;
use std::path::PathBuf;

const SCHEMA: &str = "
    CREATE TABLE agents (
        agent_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE models (
        model_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        provider_id TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE workspaces (
        workspace_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        root_path TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE schedules (
        schedule_id TEXT PRIMARY KEY,
        name TEXT NOT NULL DEFAULT '',
        cron TEXT NOT NULL,
        prompt TEXT NOT NULL,
        agent_id TEXT NOT NULL DEFAULT 'build',
        model_id TEXT,
        workspace_id TEXT,
        permission_mode TEXT NOT NULL DEFAULT '',
        enabled INTEGER NOT NULL DEFAULT 1,
        recurring INTEGER NOT NULL DEFAULT 1,
        last_fired TEXT,
        last_run_at TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE schedule_runs (
        run_id TEXT PRIMARY KEY,
        schedule_id TEXT NOT NULL,
        trigger TEXT NOT NULL,
        session_id TEXT NOT NULL DEFAULT '',
        task_id TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL,
        error TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL
    );
";

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("schedule_write.json");
    let text = std::fs::read_to_string(path).expect("fixtures/schedule_write.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// A database with the fixture's reference rows: two agents (the default among
/// them), two models, two workspaces. The routes' existence checks are the
/// subject of several cases, so "known" and "unknown" both have to be real.
fn store(data: &serde_json::Value) -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SCHEMA).expect("schema");
    let now = "2026-12-11T04:00:00.000000+00:00";
    for id in data["agents"].as_array().expect("agents") {
        let id = id.as_str().expect("agent id");
        conn.execute(
            "INSERT INTO agents (agent_id, name, created_at, updated_at) VALUES (?, ?, ?, ?)",
            rusqlite::params![id, id, now, now],
        )
        .expect("insert agent");
    }
    for id in data["models"].as_array().expect("models") {
        let id = id.as_str().expect("model id");
        conn.execute(
            "INSERT INTO models (model_id, name, provider_id, created_at, updated_at)
             VALUES (?, ?, 'provider-a', ?, ?)",
            rusqlite::params![id, id, now, now],
        )
        .expect("insert model");
    }
    for id in data["workspaces"].as_array().expect("workspaces") {
        let id = id.as_str().expect("workspace id");
        conn.execute(
            "INSERT INTO workspaces (workspace_id, name, root_path, created_at, updated_at)
             VALUES (?, ?, 'E:/ws', ?, ?)",
            rusqlite::params![id, id, now, now],
        )
        .expect("insert workspace");
    }
    Store { conn, path: None }
}

fn input_from(payload: &serde_json::Value) -> ScheduleInput {
    let text = |key: &str| payload[key].as_str().unwrap_or("").to_string();
    let optional = |key: &str| {
        payload
            .get(key)
            .and_then(|value| value.as_str())
            .map(str::to_string)
    };
    ScheduleInput {
        name: text("name"),
        cron: text("cron"),
        prompt: text("prompt"),
        agent_id: optional("agent_id"),
        model_id: optional("model_id"),
        workspace_id: optional("workspace_id"),
        permission_mode: optional("permission_mode"),
        enabled: payload["enabled"].as_bool().unwrap_or(true),
        recurring: payload["recurring"].as_bool().unwrap_or(true),
    }
}

/// The patch a route body would send. `null` is `Patch::Null`, a missing key is
/// `Unset`: that distinction is the whole point of the three-state field.
fn patch_from(changes: &serde_json::Value) -> SchedulePatch {
    let mut patch = SchedulePatch::default();
    fn text_field(slot: &mut Patch<String>, value: &serde_json::Value) {
        *slot = match value {
            serde_json::Value::Null => Patch::Null,
            other => Patch::Value(other.as_str().unwrap_or("").to_string()),
        };
    }
    if let Some(value) = changes.get("name") {
        text_field(&mut patch.name, value);
    }
    if let Some(value) = changes.get("cron") {
        text_field(&mut patch.cron, value);
    }
    if let Some(value) = changes.get("prompt") {
        text_field(&mut patch.prompt, value);
    }
    if let Some(value) = changes.get("agent_id") {
        text_field(&mut patch.agent_id, value);
    }
    if let Some(value) = changes.get("permission_mode") {
        text_field(&mut patch.permission_mode, value);
    }
    if let Some(value) = changes.get("model_id") {
        patch.model_id = match value {
            serde_json::Value::Null => Patch::Null,
            other => Patch::Value(Some(other.as_str().unwrap_or("").to_string())),
        };
    }
    if let Some(value) = changes.get("workspace_id") {
        patch.workspace_id = match value {
            serde_json::Value::Null => Patch::Null,
            other => Patch::Value(Some(other.as_str().unwrap_or("").to_string())),
        };
    }
    if let Some(value) = changes.get("enabled") {
        patch.enabled = match value {
            serde_json::Value::Null => Patch::Null,
            other => Patch::Value(other.as_bool().unwrap_or(false)),
        };
    }
    if let Some(value) = changes.get("recurring") {
        patch.recurring = match value {
            serde_json::Value::Null => Patch::Null,
            other => Patch::Value(other.as_bool().unwrap_or(false)),
        };
    }
    patch
}

/// The recorded fields of a stored row, in the fixture's order.
fn record(schedule: &Schedule, fields: &[String]) -> serde_json::Value {
    let value = serde_json::to_value(schedule).expect("schedule serialises");
    let mut recorded = serde_json::Map::new();
    for field in fields {
        recorded.insert(field.clone(), value[field].clone());
    }
    serde_json::Value::Object(recorded)
}

fn create(store: &Store, payload: &serde_json::Value) -> Result<Schedule, ScheduleInputError> {
    let draft = store.check_schedule_create(input_from(payload))?;
    store.create_schedule(&draft).map_err(|error| {
        panic!("store rejected a checked draft: {error}");
    })
}

#[test]
fn create_cases_match_the_routes() {
    let data = fixture();
    let fields: Vec<String> = data["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|field| field.as_str().unwrap_or("").to_string())
        .collect();
    for case in data["cases"].as_array().expect("cases") {
        if case["op"] != "create" {
            continue;
        }
        let label = case["label"].as_str().unwrap_or("");
        let store = store(&data);
        let expected = &case["expected"];
        match create(&store, &case["payload"]) {
            Ok(schedule) => {
                assert!(
                    expected["ok"].as_bool().unwrap_or(false),
                    "{label}: unexpected success"
                );
                assert_eq!(
                    record(&schedule, &fields),
                    expected["value"],
                    "{label}: stored row"
                );
            }
            Err(error) => {
                assert!(
                    !expected["ok"].as_bool().unwrap_or(true),
                    "{label}: unexpected rejection: {error}"
                );
                assert_eq!(error.status() as i64, expected["status"], "{label}: status");
                assert_eq!(error.detail(), expected["detail"], "{label}: detail");
            }
        }
    }
}

#[test]
fn update_cases_match_the_routes() {
    let data = fixture();
    let fields: Vec<String> = data["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|field| field.as_str().unwrap_or("").to_string())
        .collect();
    for case in data["cases"].as_array().expect("cases") {
        if case["op"] != "update" {
            continue;
        }
        let label = case["label"].as_str().unwrap_or("");
        let store = store(&data);
        let expected = &case["expected"];

        let missing = case["missing_id"].as_bool().unwrap_or(false);
        let current = if missing {
            None
        } else {
            Some(create(&store, &case["base"]).expect("base schedule"))
        };
        let patch = patch_from(&case["changes"]);
        let checked = match current.as_ref() {
            None => Err(ScheduleInputError::NotFound),
            Some(current) => store.check_schedule_update(current, patch),
        };
        match checked {
            Ok(checked) => {
                let current = current.expect("a checked update has a current row");
                let updated = store
                    .update_schedule(&current.schedule_id, &checked)
                    .expect("update runs")
                    .expect("row still exists");
                assert!(
                    expected["ok"].as_bool().unwrap_or(false),
                    "{label}: unexpected success"
                );
                assert_eq!(
                    record(&updated, &fields),
                    expected["value"],
                    "{label}: stored row"
                );
            }
            Err(error) => {
                assert!(
                    !expected["ok"].as_bool().unwrap_or(true),
                    "{label}: unexpected rejection: {error}"
                );
                assert_eq!(error.status() as i64, expected["status"], "{label}: status");
                assert_eq!(error.detail(), expected["detail"], "{label}: detail");
            }
        }
    }
}

#[test]
fn delete_cases_match_the_routes() {
    let data = fixture();
    for case in data["cases"].as_array().expect("cases") {
        if case["op"] != "delete" {
            continue;
        }
        let label = case["label"].as_str().unwrap_or("");
        let store = store(&data);
        let schedule = create(&store, &case["base"]).expect("base schedule");

        let first = store
            .delete_schedule(&schedule.schedule_id)
            .expect("delete runs");
        assert!(first, "{label}: first delete removes the row");
        let second = store
            .delete_schedule(&schedule.schedule_id)
            .expect("delete runs");
        assert!(!second, "{label}: second delete reports nothing to remove");

        let expected = &case["expected"];
        let expected_first = &expected["first"];
        assert!(
            expected_first["ok"].as_bool().unwrap_or(false),
            "{label}: first delete"
        );
        assert_eq!(
            expected_first["value"]["deleted"],
            serde_json::json!(true),
            "{label}: deleted flag"
        );
        assert_eq!(
            expected["second"]["status"], 404,
            "{label}: second delete is a miss"
        );
        assert_eq!(
            store.list_schedules().expect("list runs").len() as i64,
            expected["rows_left"],
            "{label}: rows left"
        );
    }
}

/// The form's fallbacks are not errors, so they deserve their own check: a
/// schedule with no name, no agent and no permission pin must still store the
/// defaults the list page expects to read.
#[test]
fn blank_form_falls_back_to_the_documented_defaults() {
    let data = fixture();
    let store = store(&data);
    let draft = store
        .check_schedule_create(ScheduleInput {
            cron: "  0  6  *  *  *  ".to_string(),
            prompt: "  巡检磁盘  ".to_string(),
            enabled: true,
            recurring: true,
            ..ScheduleInput::default()
        })
        .expect("blank form is accepted");
    assert_eq!(draft.cron, "0 6 * * *");
    assert_eq!(draft.prompt, "巡检磁盘");
    assert_eq!(draft.name, "巡检磁盘");
    assert_eq!(draft.agent_id, DEFAULT_AGENT_ID);
    assert_eq!(draft.model_id, None);
    assert_eq!(draft.workspace_id, None);
    assert_eq!(draft.permission_mode, "");
}

/// The peak the ceiling is measured in is characters, not bytes: an 8000-character
/// Chinese prompt is 24000 bytes and must still be accepted.
#[test]
fn prompt_ceiling_counts_characters() {
    let data = fixture();
    let store = store(&data);
    let at_limit = "字".repeat(MAX_SCHEDULE_PROMPT_CHARS);
    assert!(
        store
            .check_schedule_create(ScheduleInput {
                cron: "0 9 * * *".to_string(),
                prompt: at_limit.clone(),
                ..ScheduleInput::default()
            })
            .is_ok()
    );
    let over = format!("{at_limit}字");
    let error = store
        .check_schedule_create(ScheduleInput {
            cron: "0 9 * * *".to_string(),
            prompt: over,
            ..ScheduleInput::default()
        })
        .expect_err("one character over is refused");
    assert_eq!(
        error,
        ScheduleInputError::PromptTooLong {
            length: MAX_SCHEDULE_PROMPT_CHARS + 1,
            limit: MAX_SCHEDULE_PROMPT_CHARS
        }
    );
}
