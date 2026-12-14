//! ixtures/mcp_selection.json: the agent's MCP snapshot, replayed.

use super::*;
use crate::agents::{
    LEGACY_MCP_PREFIX, McpEntry, legacy_mcp_id, resolve_mcp_servers, split_mcp_servers,
    update_entries_json,
};
use serde_json::{Value, json};
use std::path::PathBuf;

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("mcp_selection.json");
    let text = std::fs::read_to_string(path).expect("fixtures/mcp_selection.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn text_of(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

fn server_from(value: &Value) -> McpServer {
    McpServer {
        mcp_id: text_of(value, "mcp_id"),
        name: text_of(value, "name"),
        description: text_of(value, "description"),
        transport: text_of(value, "transport"),
        target: text_of(value, "target"),
        created_at: text_of(value, "created_at"),
        updated_at: text_of(value, "updated_at"),
    }
}

/// The entry as `resolveMcpServers` returns it: a key is present only when the
/// entry carries it, which is what decides whether `PUT` writes it at all.
fn entry_json(entry: &McpEntry) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("name".to_string(), json!(entry.name));
    if let Some(transport) = &entry.transport {
        map.insert("transport".to_string(), json!(transport));
    }
    if let Some(target) = &entry.target {
        map.insert("target".to_string(), json!(target));
    }
    if let Some(id) = &entry.mcp_id {
        map.insert("mcp_id".to_string(), json!(id));
    }
    Value::Object(map)
}

#[test]
fn mcp_selection_matches_the_editor() {
    let data = fixture();
    assert_eq!(
        LEGACY_MCP_PREFIX,
        data["legacy_prefix"].as_str().expect("prefix"),
        "the check list's orphan ids are built from this"
    );
    assert_eq!(legacy_mcp_id("X"), "legacy::X");

    let servers: Vec<McpServer> = data["servers"]
        .as_array()
        .expect("servers")
        .iter()
        .map(server_from)
        .collect();
    let mut checked = 0;
    for case in data["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().unwrap_or("");
        let entries: Vec<Value> = match case.get("entries") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items.clone(),
            other => panic!("{label}: entries is not a list: {other:?}"),
        };

        let split = split_mcp_servers(&entries, &servers);
        assert_eq!(
            json!(split.selection),
            case["split_selection"],
            "{label}: the ticks after opening"
        );
        let legacy: Vec<Value> = split
            .legacy
            .iter()
            .map(|entry| {
                json!({
                    "name": entry.name,
                    "transport": entry.transport,
                    "target": entry.target,
                })
            })
            .collect();
        assert_eq!(Value::Array(legacy), case["legacy"], "{label}: orphans");

        let selection: Vec<String> = case["selection"]
            .as_array()
            .expect("selection")
            .iter()
            .map(|id| id.as_str().expect("id").to_string())
            .collect();
        let resolved = resolve_mcp_servers(&selection, &servers, &split.legacy);
        assert_eq!(
            json!(resolved.iter().map(entry_json).collect::<Vec<_>>()),
            case["resolved"],
            "{label}: the snapshot the form posts"
        );
        assert_eq!(
            update_entries_json(&resolved),
            case["stored"].as_str().expect("stored"),
            "{label}: the column text"
        );
        checked += 1;
    }
    assert_eq!(checked, data["cases"].as_array().expect("cases").len());
    assert!(checked >= 26, "every case ran: {checked}");
}
