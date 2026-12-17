//! Schema shaping for tools contributed by connected MCP servers. The remote
//! schema is already an object shape; only the outer provider wrapper changes.

use mcp_probe::McpToolRegistration;
use serde_json::{Value, json};

/// The one dynamic tool schema, in the same shape the source's
/// `ToolRegistry.get_tool_schemas(protocol)` produces for a registered tool.
pub fn schema_entry(tool: &McpToolRegistration, schema_key: &str) -> Value {
    let openai_entry = json!({
        "type": "function",
        "function": {
            "name": &tool.name,
            "description": &tool.description,
            "parameters": &tool.parameters,
            "strict": false,
        },
    });
    crate::tools::reshape_schema(&openai_entry, schema_key)
}
