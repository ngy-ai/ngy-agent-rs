//! Schema initialization and legacy migration replay, from `schema.json`
//! (`fixtures/gen_schema.py`).
//!
//! The fixture is the real Python store's result after `_init_schema` on an
//! empty database and on a database built with the old tables (`mode` instead
//! of `agent_id`, no `workspace_id` / `icon` / `permission_mode`, and a
//! `models` table carrying endpoints). Rust must produce the same columns,
//! indexes, rows and migrations.

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::Store;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../fixtures/schema.json")).expect("schema.json")
}

fn fresh_store() -> (tempfile::TempDir, Store) {
    let directory = tempfile::tempdir().expect("temp dir");
    let store = Store::open(directory.path().join("fresh.db")).expect("open store");
    store.init_schema().expect("init schema");
    (directory, store)
}

fn table_columns(store: &Store) -> BTreeMap<String, Vec<Vec<Value>>> {
    let mut stmt = store
        .conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type='table'
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .expect("table list");
    let names: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .expect("query table names")
        .map(Result::unwrap)
        .collect();
    drop(stmt);
    let mut out = BTreeMap::new();
    for name in names {
        // The policy tables are Rust-only (ADR-205 / ADR-263): Python kept
        // those rules in JSON files, so the source fixture has no entry for
        // them. They are asserted separately below.
        if name == "permission_rules" || name == "deny_rules" {
            continue;
        }
        let mut info = store
            .conn
            .prepare(&format!("PRAGMA table_info({name})"))
            .expect("table info");
        let rows: Vec<Vec<Value>> = info
            .query_map([], |row| {
                Ok(vec![
                    json!(row.get::<_, String>(1)?),
                    json!(row.get::<_, String>(2)?),
                    json!(row.get::<_, i64>(3)?),
                    json!(row.get::<_, Option<String>>(4)?),
                    json!(row.get::<_, i64>(5)?),
                ])
            })
            .expect("query table info")
            .map(Result::unwrap)
            .collect();
        out.insert(name, rows);
    }
    out
}

fn index_names(store: &Store) -> Vec<String> {
    let mut stmt = store
        .conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type='index'
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .expect("index list");
    stmt.query_map([], |row| row.get(0))
        .expect("query indexes")
        .map(Result::unwrap)
        .collect()
}

fn agent_rows(store: &Store) -> Vec<Value> {
    let mut stmt = store
        .conn
        .prepare(
            "SELECT agent_id, name, icon, description, system_prompt, tool_names,
                    skill_names, mcp_servers, is_builtin
             FROM agents ORDER BY agent_id",
        )
        .expect("agent rows");
    stmt.query_map([], |row| {
        Ok(json!({
            "agent_id": row.get::<_, String>(0)?,
            "name": row.get::<_, String>(1)?,
            "icon": row.get::<_, String>(2)?,
            "description": row.get::<_, String>(3)?,
            "system_prompt": row.get::<_, String>(4)?,
            "tool_names": row.get::<_, Option<String>>(5)?,
            "skill_names": row.get::<_, String>(6)?,
            "mcp_servers": row.get::<_, String>(7)?,
            "is_builtin": row.get::<_, i64>(8)?,
        }))
    })
    .expect("query agents")
    .map(Result::unwrap)
    .collect()
}

fn fresh_state(store: &Store) -> Value {
    let mut stmt = store
        .conn
        .prepare("SELECT name, workspace_id FROM sessions ORDER BY created_at ASC")
        .expect("sessions");
    let sessions: Vec<Value> = stmt
        .query_map([], |row| {
            Ok(json!([
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
            ]))
        })
        .expect("query sessions")
        .map(Result::unwrap)
        .collect();
    json!({
        "tables": table_columns(store),
        "indexes": index_names(store),
        "sessions": sessions,
        "agents": agent_rows(store),
    })
}

fn legacy_state(store: &Store) -> Value {
    let default_session: String = store
        .conn
        .query_row(
            "SELECT session_id FROM sessions ORDER BY created_at ASC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("default session");
    let mask_session = |session_id: String| {
        if session_id == default_session {
            "<default>".to_string()
        } else {
            session_id
        }
    };
    let mut stmt = store
        .conn
        .prepare("SELECT session_id, name, workspace_id FROM sessions ORDER BY created_at ASC")
        .expect("sessions");
    let sessions: Vec<Value> = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .expect("query sessions")
        .map(Result::unwrap)
        .map(|(id, name, workspace)| json!([mask_session(id), name, workspace]))
        .collect();
    drop(stmt);

    let mut stmt = store
        .conn
        .prepare(
            "SELECT task_id, agent_id, session_id, model_id, result, name, resume_count
             FROM tasks ORDER BY task_id",
        )
        .expect("tasks");
    let tasks: Vec<Value> = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })
        .expect("query tasks")
        .map(Result::unwrap)
        .map(
            |(task_id, agent_id, session_id, model_id, result, name, resume_count)| {
                json!([
                    task_id,
                    agent_id,
                    session_id.map(mask_session),
                    model_id,
                    result,
                    name,
                    resume_count,
                ])
            },
        )
        .collect();
    drop(stmt);

    let mut stmt = store
        .conn
        .prepare(
            "SELECT provider_id, name, protocol, base_url, api_key, rpm_limit
             FROM providers ORDER BY rowid",
        )
        .expect("providers");
    let provider_rows: Vec<(String, String, String, String, String, i64)> = stmt
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .expect("query providers")
        .map(Result::unwrap)
        .collect();
    drop(stmt);
    let provider_ids: std::collections::HashMap<String, String> = provider_rows
        .iter()
        .enumerate()
        .map(|(index, row)| (row.0.clone(), format!("<provider:{index}>")))
        .collect();
    let providers: Vec<Value> = provider_rows
        .iter()
        .map(|row| json!([provider_ids[&row.0], row.1, row.2, row.3, row.4, row.5,]))
        .collect();

    let mut stmt = store
        .conn
        .prepare(
            "SELECT model_id, name, provider_id, supports_tool_calls, supports_image_input,
                    thinking_mode, max_input_tokens, max_output_tokens
             FROM models ORDER BY model_id",
        )
        .expect("models");
    let models: Vec<Value> = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
            ))
        })
        .expect("query models")
        .map(Result::unwrap)
        .map(
            |(model_id, name, provider_id, tools, images, thinking, max_in, max_out)| {
                json!([
                    model_id,
                    name,
                    provider_ids
                        .get(&provider_id)
                        .cloned()
                        .unwrap_or(provider_id),
                    tools,
                    images,
                    thinking,
                    max_in,
                    max_out,
                ])
            },
        )
        .collect();
    drop(stmt);

    let mut stmt = store
        .conn
        .prepare("SELECT schedule_id, permission_mode FROM schedules ORDER BY schedule_id")
        .expect("schedules");
    let schedules: Vec<Value> = stmt
        .query_map([], |row| {
            Ok(json!([row.get::<_, String>(0)?, row.get::<_, String>(1)?,]))
        })
        .expect("query schedules")
        .map(Result::unwrap)
        .collect();

    json!({
        "tables": table_columns(store),
        "indexes": index_names(store),
        "sessions": sessions,
        "tasks": tasks,
        "agents": agent_rows(store),
        "providers": providers,
        "models": models,
        "schedules": schedules,
    })
}

#[test]
fn fresh_schema_matches_the_source() {
    let data = fixture();
    let (_directory, store) = fresh_store();
    for table in ["permission_rules", "deny_rules"] {
        let exists: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .expect("policy table lookup");
        assert_eq!(exists, 1, "{table} is created by init_schema");
    }
    assert_eq!(fresh_state(&store), data["fresh"]);
}

#[test]
fn legacy_database_migrates_like_the_source() {
    let data = fixture();
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("legacy.db");
    let connection = Connection::open(&path).expect("open legacy database");
    connection
        .execute_batch(data["legacy_sql"].as_str().expect("legacy sql"))
        .expect("replay legacy schema");
    drop(connection);

    let store = Store::open(&path).expect("open store");
    store.init_schema().expect("init schema");
    assert_eq!(legacy_state(&store), data["legacy"]);
}

#[test]
fn init_schema_is_idempotent() {
    let data = fixture();
    let (_directory, store) = fresh_store();
    store.init_schema().expect("second init schema");
    let sessions: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
        .expect("count sessions");
    let agents: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM agents", [], |row| row.get(0))
        .expect("count agents");
    assert_eq!(
        json!({"sessions": sessions, "agents": agents}),
        data["idempotent"]
    );
}
