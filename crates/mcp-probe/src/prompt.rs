//! The prompt section that reports this run's MCP servers, from
//! `agent/mcp/prompt.py`.

use pycompat::str_of;
use serde_json::Value;

use crate::jsonrpc::truthy;

fn py_int(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Bool(flag)) => i64::from(*flag),
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|value| value as i64))
            .unwrap_or(0),
        Some(Value::String(text)) => text.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

/// Append the run's MCP server list, or return `prompt` untouched when there is
/// none. A failed server is named with its reason so a missing tool is not
/// mistaken for a server that was never configured.
pub fn append_server_status(prompt: &str, statuses: &[Value]) -> String {
    let mut lines = Vec::new();
    for status in statuses {
        let Some(status) = status.as_object() else {
            continue;
        };
        let name_value = status.get("name").filter(|value| truthy(value));
        let name = name_value.map(str_of).unwrap_or_else(|| "mcp".to_string());
        if status.get("ok").is_some_and(truthy) {
            let count = py_int(status.get("tool_count").filter(|value| truthy(value)));
            let suffix = if count == 1 { "tool" } else { "tools" };
            lines.push(format!("- {name}: connected, {count} {suffix} available."));
        } else {
            let error_value = status.get("error").filter(|value| truthy(value));
            let reason = error_value
                .map(str_of)
                .unwrap_or_else(|| "unknown error".to_string())
                .trim()
                .replace('\n', " ");
            lines.push(format!(
                "- {name}: not connected, its tools are unavailable ({reason})"
            ));
        }
    }
    if lines.is_empty() {
        return prompt.to_string();
    }
    let mut sections = vec![
        String::new(),
        "## MCP servers".to_string(),
        "Remote tools from the servers below are available as \
         `mcp__<server>__<tool>`; each call needs the user's confirmation."
            .to_string(),
    ];
    sections.extend(lines);
    format!("{prompt}\n{}", sections.join("\n"))
}
