//! The client half of an MCP conversation: handshake, tool list and tool calls,
//! from `agent/mcp/session.py`.

use std::time::Duration;

use pycompat::str_of;
use serde_json::{Map, Value, json};

use crate::images::{McpImage, tool_image_from_block};
use crate::jsonrpc::truthy;
use crate::{McpError, McpSession};

pub const MAX_TOOL_PAGES: usize = 20;
pub const NO_CONTENT_TEXT: &str = "(the MCP tool returned no content)";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpServerInfo {
    pub name: String,
    pub version: String,
    pub protocol_version: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct McpToolInfo {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// One remote call: model-facing text plus image files decoded from its blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpCallOutcome {
    pub model_text: String,
    pub images: Vec<McpImage>,
}

fn text_or_empty(value: Option<&Value>) -> String {
    value
        .filter(|value| truthy(value))
        .map(str_of)
        .unwrap_or_default()
}

/// Handshake, then tell the server the handshake is done.
pub fn initialize(
    session: &mut dyn McpSession,
    timeout: Duration,
) -> Result<McpServerInfo, McpError> {
    let result = session.request("initialize", Some(crate::initialize_params()), timeout)?;
    session.notify("notifications/initialized", None)?;
    let server = result
        .get("serverInfo")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    Ok(McpServerInfo {
        name: text_or_empty(server.get("name")),
        version: text_or_empty(server.get("version")),
        protocol_version: text_or_empty(result.get("protocolVersion")),
    })
}

/// Every tool the server offers, following its pagination cursors.
pub fn list_tools(
    session: &mut dyn McpSession,
    timeout: Duration,
) -> Result<Vec<McpToolInfo>, McpError> {
    let mut tools = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_TOOL_PAGES {
        let params = match &cursor {
            Some(cursor) => json!({"cursor": cursor}),
            None => json!({}),
        };
        let result = session.request("tools/list", Some(params), timeout)?;
        if let Some(entries) = result.get("tools").and_then(Value::as_array) {
            for entry in entries {
                if let Some(tool) = tool_info(entry) {
                    tools.push(tool);
                }
            }
        }
        cursor = result
            .get("nextCursor")
            .and_then(Value::as_str)
            .filter(|cursor| !cursor.is_empty())
            .map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    Ok(tools)
}

fn tool_info(entry: &Value) -> Option<McpToolInfo> {
    let entry = entry.as_object()?;
    let name = text_or_empty(entry.get("name")).trim().to_string();
    if name.is_empty() {
        return None;
    }
    let input_schema = match entry.get("inputSchema") {
        Some(Value::Object(map)) => Value::Object(map.clone()),
        _ => Value::Object(Map::new()),
    };
    Some(McpToolInfo {
        name,
        description: text_or_empty(entry.get("description")),
        input_schema,
    })
}

/// Run one remote tool and return the model text plus decoded images.
pub fn call_tool(
    session: &mut dyn McpSession,
    tool: &str,
    arguments: &Map<String, Value>,
    timeout: Duration,
) -> Result<McpCallOutcome, McpError> {
    let result = session.request(
        "tools/call",
        Some(json!({"name": tool, "arguments": Value::Object(arguments.clone())})),
        timeout,
    )?;
    let text = content_text(&result);
    if result.get("isError").is_some_and(truthy) {
        return Err(McpError::tool(text));
    }
    Ok(McpCallOutcome {
        model_text: text,
        images: content_images(&result),
    })
}

fn block_text(block: &Map<String, Value>) -> String {
    let kind = text_or_empty(block.get("type"));
    match kind.as_str() {
        "text" => text_or_empty(block.get("text")),
        "resource" => match block.get("resource") {
            Some(Value::Object(resource)) => {
                let uri = text_or_empty(resource.get("uri"));
                match resource.get("text") {
                    Some(Value::String(body)) if !body.is_empty() => {
                        format!("{uri}\n{body}").trim().to_string()
                    }
                    _ => uri,
                }
            }
            other => text_or_empty(other),
        },
        "image" | "audio" => {
            let media = block
                .get("mimeType")
                .filter(|value| truthy(value))
                .map(str_of)
                .unwrap_or_else(|| "unknown type".to_string());
            format!("[{kind} {media}]")
        }
        _ => pycompat::json_dumps(&Value::Object(block.clone()))
            .chars()
            .take(1000)
            .collect(),
    }
}

/// Flatten `tools/call` result content into the text the model sees.
pub fn content_text(result: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(content) = result.get("content").and_then(Value::as_array) {
        for item in content {
            if let Some(block) = item.as_object() {
                parts.push(block_text(block));
            }
        }
    }
    if !parts.iter().any(|part| !part.trim().is_empty()) {
        if let Some(structured) = result
            .get("structuredContent")
            .filter(|value| !value.is_null())
        {
            parts.push(pretty_json(structured));
        }
    }
    let text = parts
        .iter()
        .filter(|part| !part.trim().is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    let trimmed = text.trim();
    if trimmed.is_empty() {
        NO_CONTENT_TEXT.to_string()
    } else {
        trimmed.to_string()
    }
}

fn pretty_json(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| pycompat::json_dumps(value))
}

fn content_images(result: &Value) -> Vec<McpImage> {
    let mut images = Vec::new();
    if let Some(content) = result.get("content").and_then(Value::as_array) {
        for block in content {
            if block.get("type").and_then(Value::as_str) != Some("image") {
                continue;
            }
            if let Some(image) = tool_image_from_block(block) {
                images.push(image);
            }
        }
    }
    images
}
