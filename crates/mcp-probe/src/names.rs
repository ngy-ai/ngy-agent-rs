//! How a remote MCP tool is named inside one tool registry, from
//! `agent/mcp/names.py`.

use std::collections::HashSet;

pub const MCP_TOOL_PREFIX: &str = "mcp__";
pub const MAX_TOOL_NAME: usize = 64;
const SEPARATOR: &str = "__";

/// Reduce free text to the characters a provider function name may contain.
pub fn sanitize(part: &str, fallback: &str) -> String {
    let mut cleaned = String::new();
    let mut in_run = false;
    for character in part.trim().chars() {
        if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
            cleaned.push(character);
            in_run = false;
        } else if !in_run {
            cleaned.push('_');
            in_run = true;
        }
    }
    let trimmed = cleaned.trim_matches('_').to_string();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed
    }
}

pub fn server_slug(name: &str) -> String {
    sanitize(name, "server")
}

/// Unique registered name for one remote tool against `taken`.
pub fn tool_name(server: &str, tool: &str, taken: &HashSet<String>) -> String {
    let mut prefix = format!("{MCP_TOOL_PREFIX}{}{SEPARATOR}", server_slug(server));
    if prefix.chars().count() >= MAX_TOOL_NAME {
        prefix = prefix.chars().take(MAX_TOOL_NAME - 1).collect();
    }
    let cleaned = sanitize(tool, "tool");
    let room = MAX_TOOL_NAME.saturating_sub(prefix.chars().count());
    let candidate = format!("{prefix}{}", cleaned.chars().take(room).collect::<String>());
    if !taken.contains(&candidate) {
        return candidate;
    }
    let mut index = 2usize;
    loop {
        let suffix = format!("_{index}");
        let keep = MAX_TOOL_NAME.saturating_sub(suffix.chars().count());
        let stem: String = candidate.chars().take(keep).collect();
        let attempt = format!("{stem}{suffix}");
        if !taken.contains(&attempt) {
            return attempt;
        }
        index += 1;
    }
}

pub fn server_of(name: &str) -> Option<String> {
    let rest = name.strip_prefix(MCP_TOOL_PREFIX)?;
    let server = rest
        .split_once(SEPARATOR)
        .map_or(rest, |(server, _)| server);
    if server.is_empty() {
        None
    } else {
        Some(server.to_string())
    }
}

pub fn remote_of(name: &str) -> Option<String> {
    let rest = name.strip_prefix(MCP_TOOL_PREFIX)?;
    match rest.split_once(SEPARATOR) {
        Some((_server, tool)) => Some(tool.to_string()),
        None => None,
    }
}
