//! Deterministic stdio MCP server used by integration tests.
//!
//! It is intentionally tiny and test-only: one echo tool, one failing tool, one
//! image tool and one malformed image, matching the scenarios the Python bridge
//! tests pin. `--broken` writes a diagnostic to stderr and exits without speaking.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn send(value: Value) {
    println!(
        "{}",
        serde_json::to_string(&value).expect("encode fixture reply")
    );
    let _ = std::io::stdout().flush();
}

fn answer(message: &Value) -> Option<Value> {
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "fake-tools", "version": "1.0.0"},
            },
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "echo",
                        "description": "Echo the text back",
                        "inputSchema": {
                            "type": "object",
                            "properties": {"text": {"type": "string"}},
                        },
                    },
                    {
                        "name": "fail",
                        "description": "Always fails",
                        "inputSchema": {"type": "object", "properties": {}},
                    },
                    {
                        "name": "echo-json",
                        "description": "Echo the arguments as sorted JSON",
                        "inputSchema": {
                            "type": "object",
                            "properties": {"text": {"type": "string"}},
                        },
                    },
                    {
                        "name": "no-schema",
                        "description": "",
                    },
                    {
                        "name": "shot",
                        "description": "Returns a tiny PNG",
                        "inputSchema": {"type": "object", "properties": {}},
                    },
                    {
                        "name": "bad-image",
                        "description": "Returns base64 that is not an image",
                        "inputSchema": {"type": "object", "properties": {}},
                    },
                ],
            },
        })),
        "tools/call" => {
            let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match name {
                "echo" => {
                    let text = arguments
                        .get("text")
                        .map(pycompat::str_of)
                        .unwrap_or_default();
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {"content": [{"type": "text", "text": format!("echo: {text}")}]},
                    }))
                }
                "echo-json" => {
                    let text = pycompat::json_dumps_sorted(&arguments);
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {"content": [{"type": "text", "text": format!("echo {text}")}]},
                    }))
                }
                "fail" => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{"type": "text", "text": "it broke"}],
                        "isError": true,
                    },
                })),
                "shot" => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [
                            {"type": "text", "text": "here is the window"},
                            {
                                "type": "image",
                                "data": "iVBORw0KGgo=",
                                "mimeType": "image/png",
                            },
                        ],
                    },
                })),
                "bad-image" => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [
                            {"type": "image", "data": "!!!!", "mimeType": "image/png"},
                        ],
                    },
                })),
                _ => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {"code": -32602, "message": "Unknown tool"},
                })),
            }
        }
        "notifications/initialized" => None,
        _ => {
            if id.is_null() {
                None
            } else {
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {},
                }))
            }
        }
    }
}

fn main() {
    if std::env::args().any(|argument| argument == "--broken") {
        eprintln!("fixture server diagnostic");
        std::process::exit(3);
    }
    let stdin = std::io::stdin();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            eprintln!("fixture received invalid JSON");
            continue;
        };
        if let Some(reply) = answer(&message) {
            send(reply);
        }
    }
}
