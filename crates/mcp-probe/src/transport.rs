//! Which transport a preset asks for and how to open it, from
//! `agent/mcp/transport.py`.

use std::sync::Arc;

use pycompat::str_of;
use serde_json::{Map, Value};

use crate::jsonrpc::truthy;
use crate::remote::{SseSession, StreamableHttpSession};
use crate::stdio::StdioSession;
use crate::{McpError, McpSession};

pub const SUPPORTED_TRANSPORTS: [&str; 3] = ["stdio", "sse", "http"];
pub const DEFAULT_TRANSPORT: &str = "stdio";
pub const VAULT_REFERENCE_PREFIX: &str = "vault:";

/// Resolves a `vault:<key>` header value to its secret. The task runtime binds
/// this to `agent_rs::vault_store::VaultStore`; tests can inject a map. The
/// error is the vault's own message and never contains a secret value.
pub type VaultLookup = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

/// The stored transport name, with the spellings people use for Streamable HTTP.
pub fn normalize_transport(value: &str) -> String {
    if value.is_empty() {
        return DEFAULT_TRANSPORT.to_string();
    }
    let transport = value.trim().to_lowercase();
    match transport.as_str() {
        "streamable" | "streamable-http" | "streamable_http" => "http".to_string(),
        other => other.to_string(),
    }
}

pub(crate) fn preset_transport(value: Option<&Value>) -> String {
    let raw = value
        .filter(|value| truthy(value))
        .map(str_of)
        .unwrap_or_else(|| DEFAULT_TRANSPORT.to_string());
    normalize_transport(&raw)
}

fn preset_target(value: Option<&Value>) -> String {
    value
        .filter(|value| truthy(value))
        .map(str_of)
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn header_text(value: Option<&Value>) -> String {
    value
        .filter(|value| truthy(value))
        .map(str_of)
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn usable_header_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// The preset's headers, in whichever shape they were stored.
pub fn header_pairs(raw: Option<&Value>) -> Result<Vec<(String, String)>, McpError> {
    let Some(raw) = raw.filter(|value| truthy(value)) else {
        return Ok(Vec::new());
    };
    let entries: Vec<(String, String)> = match raw {
        Value::Object(map) => map
            .iter()
            .map(|(name, value)| {
                (
                    header_text(Some(&Value::String(name.clone()))),
                    header_text(Some(value)),
                )
            })
            .collect(),
        Value::Array(items) => {
            let mut pairs = Vec::with_capacity(items.len());
            for entry in items {
                match entry {
                    Value::Object(map) => {
                        pairs.push((header_text(map.get("name")), header_text(map.get("value"))))
                    }
                    Value::Array(parts) if parts.len() == 2 => {
                        pairs.push((header_text(parts.first()), header_text(parts.get(1))));
                    }
                    _ => {
                        return Err(McpError::session(
                            "Each MCP header needs a name and a value.",
                        ));
                    }
                }
            }
            pairs
        }
        _ => {
            return Err(McpError::session(
                "MCP headers must be a list of name/value pairs.",
            ));
        }
    };

    let mut pairs = Vec::new();
    for (name, value) in entries {
        if name.is_empty() {
            continue;
        }
        if !usable_header_name(&name) {
            return Err(McpError::session(format!(
                "{} is not a usable HTTP header name.",
                pycompat::repr(&Value::String(name))
            )));
        }
        if value.is_empty() {
            continue;
        }
        pairs.push((name, value));
    }
    Ok(pairs)
}

fn resolve_value(
    name: &str,
    value: String,
    vault: Option<&VaultLookup>,
) -> Result<String, McpError> {
    let Some(reference) = value.strip_prefix(VAULT_REFERENCE_PREFIX) else {
        return Ok(value);
    };
    let key = reference.trim();
    let Some(lookup) = vault else {
        return Err(McpError::session(format!(
            "Header {} could not be filled from the vault: \
             The vault is not available in this runtime.",
            pycompat::repr(&Value::String(name.to_string()))
        )));
    };
    match lookup(key) {
        Ok(secret) => Ok(secret),
        Err(message) => Err(McpError::session(format!(
            "Header {} could not be filled from the vault: {message}",
            pycompat::repr(&Value::String(name.to_string()))
        ))),
    }
}

/// Header pairs for a preset, with `vault:<name>` values resolved.
pub fn resolve_headers(raw: Option<&Value>) -> Result<Vec<(String, String)>, McpError> {
    resolve_headers_with(raw, None)
}

/// Like [`resolve_headers`], with an injected vault lookup for `vault:<name>`
/// references. Without one, a reference is refused with the runtime message.
pub fn resolve_headers_with(
    raw: Option<&Value>,
    vault: Option<&VaultLookup>,
) -> Result<Vec<(String, String)>, McpError> {
    let mut resolved: Vec<(String, String)> = Vec::new();
    for (name, value) in header_pairs(raw)? {
        let value = resolve_value(&name, value, vault)?;
        if let Some(existing) = resolved.iter_mut().find(|(key, _)| key == &name) {
            existing.1 = value;
        } else {
            resolved.push((name, value));
        }
    }
    Ok(resolved)
}

/// The session a preset describes. Refusals become `McpError` sentences, never
/// panics: a configuration mistake belongs in the server status line.
pub fn open_session(preset: &Map<String, Value>) -> Result<Box<dyn McpSession>, McpError> {
    open_session_with(preset, None)
}

/// Like [`open_session`], resolving `vault:<name>` headers through `vault`.
pub fn open_session_with(
    preset: &Map<String, Value>,
    vault: Option<&VaultLookup>,
) -> Result<Box<dyn McpSession>, McpError> {
    let transport = preset_transport(preset.get("transport"));
    let target = preset_target(preset.get("target"));
    if !SUPPORTED_TRANSPORTS.contains(&transport.as_str()) {
        return Err(McpError::session(format!(
            "The '{transport}' transport is not supported; use stdio, sse or http."
        )));
    }
    if target.is_empty() {
        return Err(McpError::session(
            "The MCP target is empty, so there is nothing to connect to.",
        ));
    }
    let headers = resolve_headers_with(preset.get("headers"), vault)?;
    if transport == "stdio" {
        if !headers.is_empty() {
            return Err(McpError::session(
                "Headers only apply to the sse and http transports, not to a stdio command.",
            ));
        }
        return Ok(Box::new(StdioSession::new(target)));
    }
    if transport == "sse" {
        return Ok(Box::new(SseSession::new(target, headers)?));
    }
    Ok(Box::new(StreamableHttpSession::new(target, headers)?))
}
