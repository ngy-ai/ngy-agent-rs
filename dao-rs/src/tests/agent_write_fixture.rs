//! ixtures/agent_write.json: the agent create, update and delete routes, replayed.

use super::*;
use crate::agents::{AgentInput, AgentPatch, AgentWriteError, McpEntry};
use std::path::PathBuf;

const SCHEMA: &str = "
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
";

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("agent_write.json");
    let text = std::fs::read_to_string(path).expect("fixtures/agent_write.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SCHEMA).expect("schema");
    Store { conn, path: None }
}

/// The agent every case starts from — the same `BASE` the generator posts.
fn seed(store: &Store) -> Agent {
    store
        .create_agent(AgentInput {
            name: "Seed".to_string(),
            icon: "wrench".to_string(),
            description: "基础描述".to_string(),
            system_prompt: "你是种子智能体。".to_string(),
            tool_names: Some(vec!["read_file".to_string(), "grep".to_string()]),
            skill_names: vec!["cite_sources".to_string()],
            mcp_servers: vec![McpEntry {
                name: "seed-mcp".to_string(),
                transport: Some("stdio".to_string()),
                target: Some("cmd /c echo hi".to_string()),
                mcp_id: Some(Some("m-seed".to_string())),
            }],
        })
        .expect("the seed agent is valid")
}

fn text_of(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// One MCP entry as the schema hands it to the store: a missing key stays
/// missing, `null` stays `null`, and a wrong type is refused the way pydantic
/// refuses it.
fn entry_from(value: &serde_json::Value) -> Result<McpEntry, AgentWriteError> {
    let Some(map) = value.as_object() else {
        return Err(AgentWriteError::Invalid("mcp_servers"));
    };
    let string = |key: &str| -> Result<Option<String>, AgentWriteError> {
        match map.get(key) {
            None => Ok(None),
            Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
            Some(serde_json::Value::Null) => Ok(None),
            Some(_) => Err(AgentWriteError::Invalid("mcp_servers")),
        }
    };
    let name = match map.get("name") {
        Some(serde_json::Value::String(name)) => name.clone(),
        Some(_) | None => return Err(AgentWriteError::Invalid("name")),
    };
    let mcp_id = match map.get("mcp_id") {
        None => None,
        Some(serde_json::Value::Null) => Some(None),
        Some(serde_json::Value::String(id)) => Some(Some(id.clone())),
        Some(_) => return Err(AgentWriteError::Invalid("mcp_id")),
    };
    Ok(McpEntry {
        name,
        transport: string("transport").map_err(|_| AgentWriteError::Invalid("transport"))?,
        target: string("target").map_err(|_| AgentWriteError::Invalid("target"))?,
        mcp_id,
    })
}

/// `AgentUpsertRequest` as FastAPI applies it: the defaults live here, and a
/// `null` on a list field the model does not allow to be null is a 422.
fn input_from(payload: &serde_json::Value) -> Result<AgentInput, AgentWriteError> {
    let name = match payload.get("name") {
        Some(serde_json::Value::String(name)) => name.clone(),
        _ => return Err(AgentWriteError::Invalid("name")),
    };
    let entries = match payload.get("mcp_servers") {
        None => Vec::new(),
        Some(serde_json::Value::Null) => return Err(AgentWriteError::Invalid("mcp_servers")),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .map(entry_from)
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err(AgentWriteError::Invalid("mcp_servers")),
    };
    let tool_names = match payload.get("tool_names") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::Array(items)) => Some(
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect(),
        ),
        Some(_) => return Err(AgentWriteError::Invalid("tool_names")),
    };
    let skill_names = match payload.get("skill_names") {
        None => Vec::new(),
        Some(serde_json::Value::Null) => return Err(AgentWriteError::Invalid("skill_names")),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_string)
            .collect(),
        Some(_) => return Err(AgentWriteError::Invalid("skill_names")),
    };
    Ok(AgentInput {
        name,
        icon: text_of(payload, "icon"),
        description: text_of(payload, "description"),
        system_prompt: text_of(payload, "system_prompt"),
        tool_names,
        skill_names,
        mcp_servers: entries,
    })
}

/// `AgentUpdateRequest`: absent and `null` are the same for text fields, and the
/// three list fields carry the third state (`Unset`) the JSON needs `get` for.
fn patch_from(payload: &serde_json::Value) -> Result<AgentPatch, AgentWriteError> {
    let string = |key: &str| {
        payload
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    };
    let names = |key: &str| -> Result<Patch<Vec<String>>, AgentWriteError> {
        match payload.get(key) {
            None => Ok(Patch::Unset),
            Some(serde_json::Value::Null) => Ok(Patch::Null),
            Some(serde_json::Value::Array(items)) => Ok(Patch::Value(
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect(),
            )),
            Some(_) => Err(AgentWriteError::Invalid("mcp_servers")),
        }
    };
    let entries = match payload.get("mcp_servers") {
        None => Patch::Unset,
        Some(serde_json::Value::Null) => Patch::Null,
        Some(serde_json::Value::Array(items)) => Patch::Value(
            items
                .iter()
                .map(entry_from)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Some(_) => return Err(AgentWriteError::Invalid("mcp_servers")),
    };
    Ok(AgentPatch {
        name: string("name"),
        icon: string("icon"),
        description: string("description"),
        system_prompt: string("system_prompt"),
        tool_names: names("tool_names")?,
        skill_names: names("skill_names")?,
        mcp_servers: entries,
    })
}

/// The row as SQLite holds it, with the clock dropped and the id masked.
fn stored_row(store: &Store, agent_id: &str, generated: bool) -> Option<serde_json::Value> {
    store
        .conn
        .prepare(
            "SELECT name, icon, description, system_prompt, tool_names,
                    skill_names, mcp_servers, is_builtin FROM agents WHERE agent_id = ?1",
        )
        .expect("statement")
        .query_row([agent_id], |row| {
            Ok(serde_json::json!({
                "agent_id": if generated { "<generated>" } else { "<target>" },
                "name": row.get::<_, String>(0)?,
                "icon": row.get::<_, String>(1)?,
                "description": row.get::<_, String>(2)?,
                "system_prompt": row.get::<_, String>(3)?,
                "tool_names": row.get::<_, Option<String>>(4)?,
                "skill_names": row.get::<_, String>(5)?,
                "mcp_servers": row.get::<_, String>(6)?,
                "is_builtin": row.get::<_, i64>(7)? != 0,
            }))
        })
        .ok()
}

fn stamps(store: &Store, agent_id: &str) -> Option<(String, String)> {
    store
        .conn
        .query_row(
            "SELECT created_at, updated_at FROM agents WHERE agent_id = ?1",
            [agent_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .ok()
}

/// The body a page would see: the response shape, with the clock masked.
fn response_json(agent: &Agent, generated: bool) -> serde_json::Value {
    serde_json::json!({
        "agent_id": if generated { "<generated>" } else { "<target>" },
        "name": agent.name,
        "icon": agent.icon,
        "description": agent.description,
        "system_prompt": agent.system_prompt,
        "tool_names": agent.tool_names,
        "skill_names": agent.skill_names,
        "mcp_servers": agent.mcp_servers,
        "is_builtin": agent.is_builtin,
        "created_at": "<stamp>",
        "updated_at": "<stamp>",
    })
}

fn assert_refusal(label: &str, error: &AgentWriteError, expected: &serde_json::Value) {
    assert_eq!(
        i64::from(error.status()),
        expected["status"].as_i64().unwrap_or(0),
        "{label}: status, error: {error}"
    );
    match error {
        AgentWriteError::Invalid(field) => assert_eq!(
            serde_json::json!([field]),
            expected["fields"],
            "{label}: refused field"
        ),
        other => {
            if let Some(detail) = expected["detail"].as_str() {
                assert_eq!(other.detail(), detail, "{label}: detail");
            }
        }
    }
}

/// `uuid4()` as a string: 36 characters, 8-4-4-4-12, lower-case hex.
fn looks_like_uuid4(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.len() == 5
        && [8, 4, 4, 4, 12]
            == [
                parts[0].len(),
                parts[1].len(),
                parts[2].len(),
                parts[3].len(),
                parts[4].len(),
            ]
        && parts.iter().all(|part| {
            part.chars()
                .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character))
        })
}

#[test]
fn agent_writes_match_the_routes() {
    let data = fixture();
    let mut checked = 0;
    for case in data["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().unwrap_or("");
        let store = store();
        let seeded = seed(&store);
        let expected = &case["expected"];
        let payload = &case["payload"];
        let target = case["target"].as_str().unwrap_or("");

        // Which row the case is about; `missing` names one that cannot exist.
        let agent_id = match target {
            "seed" => seeded.agent_id.clone(),
            "builtin" => "ask".to_string(),
            "missing" => "11111111-2222-4333-8444-555555555555".to_string(),
            _ => String::new(),
        };
        if target == "builtin" {
            // The route refuses before it deletes, so the row only has to exist
            // and be built in; its text is not this side's business.
            store
                .conn
                .execute(
                    "INSERT INTO agents (agent_id, name, is_builtin, created_at, updated_at)
                     VALUES ('ask', 'Ask', 1, '2026-12-11T00:00:00.000000+00:00',
                             '2026-12-11T00:00:00.000000+00:00')",
                    [],
                )
                .expect("built-in row");
        }
        let before = stamps(&store, &agent_id);

        let outcome: Result<Option<Agent>, AgentWriteError> = match case["op"].as_str() {
            Some("create") => input_from(payload)
                .and_then(|input| store.create_agent(input))
                .map(Some),
            Some("update") => patch_from(payload)
                .and_then(|patch| store.update_agent(&agent_id, patch))
                .map(Some),
            Some("delete") => store.delete_agent(&agent_id).map(|()| None),
            other => panic!("{label}: unknown op {other:?}"),
        };

        match outcome {
            Ok(agent) => {
                assert_eq!(
                    expected["status"].as_i64(),
                    Some(200),
                    "{label}: unexpected success"
                );
                if let Some(agent) = agent {
                    let generated = expected["agent_id_generated"].as_bool().unwrap_or(false);
                    if generated {
                        assert!(
                            looks_like_uuid4(&agent.agent_id),
                            "{label}: {:?} is not a uuid4",
                            agent.agent_id
                        );
                    }
                    assert_eq!(
                        response_json(&agent, generated),
                        expected["value"],
                        "{label}: response"
                    );
                    assert_eq!(
                        stored_row(&store, &agent.agent_id, generated),
                        Some(expected["stored"].clone()),
                        "{label}: stored row"
                    );
                    let after = stamps(&store, &agent.agent_id).expect("stamps");
                    if let Some(kept) = expected["created_at_kept"].as_bool() {
                        assert_eq!(
                            after.0 == before.as_ref().expect("before").0,
                            kept,
                            "{label}: created_at kept"
                        );
                    }
                    if let Some(changed) = expected["updated_at_changed"].as_bool() {
                        assert_eq!(
                            after.1 != before.as_ref().expect("before").1,
                            changed,
                            "{label}: updated_at changed"
                        );
                    }
                } else {
                    assert_eq!(
                        expected["stored"],
                        serde_json::Value::Null,
                        "{label}: row gone"
                    );
                    // The second delete is the interesting one: nothing is left.
                    let second = store.delete_agent(&agent_id).expect_err("the row is gone");
                    assert_eq!(
                        i64::from(second.status()),
                        expected["second_status"].as_i64().unwrap_or(0),
                        "{label}: second delete"
                    );
                    assert_eq!(
                        second.detail(),
                        expected["second_body"]["detail"].as_str().unwrap_or(""),
                        "{label}: second delete detail"
                    );
                }
            }
            Err(error) => {
                assert!(
                    expected["status"].as_i64() != Some(200),
                    "{label}: unexpected refusal: {error}"
                );
                assert_refusal(label, &error, expected);
                // A refusal writes nothing: the row is either untouched or absent.
                // The built-in case is the exception: the fixture's row is the one
                // the source seeds, and this side only needed one to refuse.
                if let Some(wanted) = expected["stored"].as_object()
                    && target != "builtin"
                {
                    let stored = stored_row(&store, &agent_id, false).expect("row kept");
                    assert_eq!(
                        stored,
                        serde_json::Value::Object(wanted.clone()),
                        "{label}: stored row"
                    );
                }
            }
        }
        checked += 1;
    }
    assert_eq!(checked, data["cases"].as_array().expect("cases").len());
    assert!(checked >= 45, "every case ran: {checked}");
}

/// A name that is only whitespace passes `min_length` and is a legal agent. The
/// page trims before sending, so this is about the schema, not the form.
#[test]
fn a_blank_name_is_still_a_name() {
    let store = store();
    let created = store
        .create_agent(AgentInput {
            name: "   ".to_string(),
            ..AgentInput::default()
        })
        .expect("the schema has no rule against it");
    assert_eq!(created.name, "   ");
}

/// The three JSON columns are written the way `json.dumps` writes them: `", "`
/// between items and `\uXXXX` for everything outside ASCII.
#[test]
fn json_columns_are_python_json() {
    let store = store();
    let created = store
        .create_agent(AgentInput {
            name: "A".to_string(),
            tool_names: Some(vec!["read_file".to_string(), "web搜索".to_string()]),
            skill_names: vec!["a\tb".to_string()],
            mcp_servers: vec![McpEntry {
                name: "srv".to_string(),
                target: Some("https://例子.cn/mcp".to_string()),
                mcp_id: Some(None),
                ..McpEntry::default()
            }],
            ..AgentInput::default()
        })
        .expect("valid");
    let row = stored_row(&store, &created.agent_id, true).expect("row");
    assert_eq!(
        row["tool_names"],
        serde_json::json!("[\"read_file\", \"web\\u641c\\u7d22\"]")
    );
    assert_eq!(row["skill_names"], serde_json::json!("[\"a\\tb\"]"));
    assert_eq!(
        row["mcp_servers"],
        serde_json::json!(
            "[{\"name\": \"srv\", \"transport\": \"stdio\", \"target\": \"https://\\u4f8b\\u5b50.cn/mcp\", \"mcp_id\": null}]"
        )
    );
}
