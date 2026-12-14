//! Unit tests for the parts of the probe that answer without a server: the
//! transport spellings, the JSON-RPC envelope, and the two result readers.

use super::*;
use serde_json::json;

#[test]
fn streamable_http_spellings_normalize_to_http() {
    for spelling in ["http", "HTTP", "streamable", "streamable-http", "streamable_http"] {
        assert_eq!(normalize_transport(spelling), "http", "spelling: {spelling}");
    }
}

#[test]
fn stdio_and_sse_pass_through_lowercased() {
    assert_eq!(normalize_transport("stdio"), "stdio");
    assert_eq!(normalize_transport(" SSE "), "sse");
    assert_eq!(normalize_transport("websocket"), "websocket");
}

#[test]
fn request_omits_params_when_none() {
    let message = jsonrpc_request(7, "tools/list", None);
    assert_eq!(message["id"], 7);
    assert_eq!(message["method"], "tools/list");
    assert!(message.get("params").is_none());
}

#[test]
fn notification_has_no_id() {
    let message = jsonrpc_notification("notifications/initialized", None);
    assert!(message.get("id").is_none());
    assert_eq!(message["method"], "notifications/initialized");
}

#[test]
fn rpc_error_becomes_the_server_sentence() {
    let message = json!({"jsonrpc": "2.0", "id": 1, "error": {"code": -32601, "message": "no such method"}});
    let error = rpc_result(&message, 1).unwrap_err();
    assert!(error.contains("no such method"));
}

#[test]
fn rpc_result_returns_the_result_field() {
    let message = json!({"jsonrpc": "2.0", "id": 2, "result": {"tools": []}});
    assert_eq!(rpc_result(&message, 2).unwrap(), json!({"tools": []}));
}

#[test]
fn a_reply_for_another_id_is_not_silently_accepted() {
    let message = json!({"jsonrpc": "2.0", "id": 3, "result": {}});
    assert!(rpc_result(&message, 1).is_err());
}

#[test]
fn server_info_reads_all_three_fields() {
    let result = json!({
        "protocolVersion": "2024-11-05",
        "serverInfo": {"name": "everything", "version": "0.6.2"},
    });
    let info = server_info(&result).unwrap();
    assert_eq!(info.name, "everything");
    assert_eq!(info.version, "0.6.2");
    assert_eq!(info.protocol_version, "2024-11-05");
}

#[test]
fn missing_server_info_is_an_error_not_a_panic() {
    assert!(server_info(&json!({})).is_err());
}

#[test]
fn tools_read_name_and_description_with_defaults() {
    let result = json!({"tools": [
        {"name": "add", "description": "Add two numbers"},
        {"name": "echo"},
    ]});
    let tools = tools_from(&result);
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0], McpProbeTool { name: "add".into(), description: "Add two numbers".into() });
    assert_eq!(tools[1].description, "");
}

#[test]
fn an_empty_or_missing_tools_list_reads_as_no_tools() {
    assert!(tools_from(&json!({})).is_empty());
    assert!(tools_from(&json!({"tools": null})).is_empty());
}

#[test]
fn an_empty_target_fails_before_any_transport_runs() {
    let result = probe("stdio", "   ");
    assert!(!result.ok);
    assert!(result.error.unwrap().contains("empty"));
}

#[test]
fn an_unknown_transport_says_which_ones_are_supported() {
    let result = probe("websocket", "anything");
    assert!(!result.ok);
    assert!(result.error.unwrap().contains("use stdio, sse or http"));
}
