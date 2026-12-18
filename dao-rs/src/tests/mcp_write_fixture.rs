//! ixtures/mcp_write.json: the MCP service routes, replayed.

use super::*;
use crate::mcp::{MCP_TRANSPORTS, McpServerInput, McpServerPatch, McpWriteError};
use serde_json::{Value, json};
use std::path::PathBuf;

const SCHEMA: &str = "
    CREATE TABLE mcp_servers (
        mcp_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        transport TEXT NOT NULL DEFAULT 'stdio',
        target TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

const MISSING: &str = "11111111-2222-4333-8444-555555555555";

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("mcp_write.json");
    let text = std::fs::read_to_string(path).expect("fixtures/mcp_write.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SCHEMA).expect("schema");
    Store { conn, path: None }
}

/// `McpServerUpsertRequest`: every string field refuses `null`, and `name` has a
/// floor of one character.
fn input_from(payload: &Value) -> Result<McpServerInput, McpWriteError> {
    let text = |key: &str, default: &str| -> Result<String, McpWriteError> {
        match payload.get(key) {
            None => Ok(default.to_string()),
            Some(Value::String(text)) => Ok(text.clone()),
            Some(_) => Err(McpWriteError::Invalid(field_name(key))),
        }
    };
    let name = match payload.get("name") {
        Some(Value::String(name)) => name.clone(),
        _ => return Err(McpWriteError::Invalid("name")),
    };
    Ok(McpServerInput {
        name,
        description: text("description", "")?,
        transport: text("transport", "stdio")?,
        target: text("target", "")?,
    })
}

/// `McpServerUpdateRequest`: `null` and "absent" are the same thing — unchanged.
fn patch_from(payload: &Value) -> Result<McpServerPatch, McpWriteError> {
    let text = |key: &str| -> Result<Option<String>, McpWriteError> {
        match payload.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(McpWriteError::Invalid(field_name(key))),
        }
    };
    Ok(McpServerPatch {
        name: text("name")?,
        description: text("description")?,
        transport: text("transport")?,
        target: text("target")?,
    })
}

fn field_name(key: &str) -> &'static str {
    match key {
        "name" => "name",
        "description" => "description",
        "transport" => "transport",
        "target" => "target",
        _ => "name",
    }
}

fn server_json(server: &McpServer, generated: bool) -> Value {
    json!({
        "mcp_id": if generated { "<generated>" } else { "<target>" },
        "name": server.name,
        "description": server.description,
        "transport": server.transport,
        "target": server.target,
        "created_at": "<stamp>",
        "updated_at": "<stamp>",
    })
}

fn stored(store: &Store, id: &str, generated: bool) -> Value {
    let row = store.conn.query_row(
        "SELECT name, description, transport, target FROM mcp_servers WHERE mcp_id = ?1",
        [id],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        },
    );
    match row {
        Ok((name, description, transport, target)) => json!({
            "mcp_id": if generated { "<generated>" } else { "<target>" },
            "name": name,
            "description": description,
            "transport": transport,
            "target": target,
            "created_at": "<stamp>",
            "updated_at": "<stamp>",
        }),
        Err(_) => Value::Null,
    }
}

fn stamps(store: &Store, id: &str) -> Option<(String, String)> {
    store
        .conn
        .query_row(
            "SELECT created_at, updated_at FROM mcp_servers WHERE mcp_id = ?1",
            [id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .ok()
}

#[test]
fn mcp_writes_match_the_routes() {
    let data = fixture();
    assert_eq!(
        json!(MCP_TRANSPORTS),
        data["transports"],
        "the refusal lists these in this order"
    );
    let mut checked = 0;
    for case in data["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().unwrap_or("");
        let op = case["op"].as_str().unwrap_or("");
        let target = case["target"].as_str().unwrap_or("");
        let expected = &case["expected"];
        let store = store();

        let mut seed_ids = Vec::new();
        for item in data["seed"].as_array().expect("seed") {
            seed_ids.push(
                store
                    .create_mcp_server(input_from(item).expect("the seed is valid"))
                    .expect("the seed is accepted")
                    .mcp_id,
            );
        }

        let mut generated = false;
        let mut id = match target {
            "seed" => seed_ids[0].clone(),
            "remote" => seed_ids[1].clone(),
            "missing" => MISSING.to_string(),
            "create" => String::new(),
            other => panic!("{label}: unknown target {other:?}"),
        };
        let before = stamps(&store, &id);
        let payload = case["payload"].clone();

        let outcome: Result<Value, McpWriteError> = match op {
            "create" => input_from(&payload)
                .and_then(|input| store.create_mcp_server(input))
                .map(|server| {
                    generated = true;
                    id = server.mcp_id.clone();
                    server_json(&server, true)
                }),
            "update" => patch_from(&payload)
                .and_then(|patch| store.update_mcp_server(&id, patch))
                .map(|server| server_json(&server, false)),
            "delete" => store
                .delete_mcp_server(&id)
                .map(|()| json!({"mcp_id": "<target>", "deleted": true})),
            other => panic!("{label}: unknown op {other:?}"),
        };

        match outcome {
            Ok(value) => {
                assert_eq!(
                    expected["status"].as_i64(),
                    Some(200),
                    "{label}: unexpected success"
                );
                assert_eq!(value, expected["value"], "{label}: response");
                assert_eq!(
                    stored(&store, &id, generated),
                    expected["stored"],
                    "{label}: stored row"
                );
                if op == "delete" {
                    match store.delete_mcp_server(&id) {
                        Err(error) => {
                            assert_eq!(
                                i64::from(error.status()),
                                expected["second_status"].as_i64().unwrap_or(0),
                                "{label}: second delete"
                            );
                            assert_eq!(
                                json!({"detail": error.detail()}),
                                expected["second_body"],
                                "{label}: second delete body"
                            );
                        }
                        Ok(()) => panic!("{label}: the row was still there"),
                    }
                } else if let Some(kept) = expected["created_at_kept"].as_bool() {
                    let after = stamps(&store, &id).expect("stamps");
                    assert_eq!(
                        after.0 == before.as_ref().expect("before").0,
                        kept,
                        "{label}: created_at kept"
                    );
                    if let Some(changed) = expected["updated_at_changed"].as_bool() {
                        assert_eq!(
                            after.1 != before.as_ref().expect("before").1,
                            changed,
                            "{label}: updated_at changed"
                        );
                    }
                }
            }
            Err(error) => {
                assert_ne!(
                    expected["status"].as_i64(),
                    Some(200),
                    "{label}: unexpected refusal"
                );
                assert_eq!(
                    i64::from(error.status()),
                    expected["status"].as_i64().unwrap_or(0),
                    "{label}: status, error: {error}"
                );
                match &error {
                    McpWriteError::Invalid(field) => {
                        assert_eq!(json!([field]), expected["fields"], "{label}: field")
                    }
                    other => {
                        if let Some(detail) = expected["detail"].as_str() {
                            assert_eq!(other.detail(), detail, "{label}: detail");
                        }
                    }
                }
                if let Some(row) = expected["stored"].as_object() {
                    assert_eq!(
                        stored(&store, &id, false),
                        Value::Object(row.clone()),
                        "{label}: the refusal left the row alone"
                    );
                }
            }
        }
        checked += 1;
    }
    assert_eq!(checked, data["cases"].as_array().expect("cases").len());
    assert!(checked >= 30, "every case ran: {checked}");
}
