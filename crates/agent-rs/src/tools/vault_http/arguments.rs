//! The `vault_http` call, validated before anything leaves the machine, from
//! `agent/tools/vault_http/arguments.py`.
//!
//! The schema is closed: unknown arguments are refused with `unknown_argument`
//! instead of being dropped. Validation order follows the damage each argument
//! can do: URL first, then key name, reason, request shape.

use pycompat::repr;
use serde_json::Value;

use super::auth::{
    AUTH_SCHEMES, DEFAULT_AUTH_SCHEME, SCHEME_CUSTOM, normalize_scheme, valid_header_name,
};
use super::errors::VaultHttpError;
use crate::web_urls::{FetchUrl, parse_url};

pub const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];
pub const DEFAULT_METHOD: &str = "GET";
pub const BODY_METHODS: [&str; 4] = ["POST", "PUT", "PATCH", "DELETE"];

pub const DEFAULT_BODY_CONTENT_TYPE: &str = "application/json";
pub const MAX_BODY_CONTENT_TYPE_CHARS: usize = 128;
pub const MAX_KEY_CHARS: usize = 128;
pub const MAX_REASON_CHARS: usize = 500;

pub const REQUIRED_ARGUMENTS: [&str; 3] = ["url", "vault_auth_key", "reason"];
pub const OPTIONAL_ARGUMENTS: [&str; 5] = [
    "method",
    "auth_scheme",
    "auth_header_name",
    "body",
    "body_content_type",
];
pub const ACCEPTED_ARGUMENTS: [&str; 8] = [
    "url",
    "vault_auth_key",
    "reason",
    "method",
    "auth_scheme",
    "auth_header_name",
    "body",
    "body_content_type",
];

const FORBIDDEN_CHARS: [char; 4] = ['\r', '\n', '\t', '\0'];

/// One validated call: what to request, with which secret, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct VaultCall {
    pub target: FetchUrl,
    pub method: String,
    pub vault_auth_key: String,
    pub reason: String,
    pub auth_scheme: String,
    pub auth_header_name: Option<String>,
    pub body: Option<String>,
    pub body_content_type: String,
}

fn is_absent(value: Option<&Value>) -> bool {
    matches!(value, None | Some(Value::Null))
        || matches!(value, Some(Value::String(text)) if text.is_empty())
}

fn text(raw: Option<&Value>, name: &str) -> Result<String, VaultHttpError> {
    match raw {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(
            VaultHttpError::new(format!("'{name}' must be a string."), "invalid_argument")
                .with("argument", serde_json::json!(name)),
        ),
    }
}

fn clean(raw: Option<&Value>, name: &str, limit: usize) -> Result<String, VaultHttpError> {
    let text = text(raw, name)?;
    let clean = text.trim();
    for forbidden in FORBIDDEN_CHARS {
        if clean.contains(forbidden) {
            return Err(VaultHttpError::new(
                format!("'{name}' must not contain control characters or line breaks."),
                "invalid_argument",
            )
            .with("argument", serde_json::json!(name)));
        }
    }
    if clean.is_empty() {
        return Err(VaultHttpError::new(
            format!("'{name}' must not be empty."),
            "invalid_argument",
        )
        .with("argument", serde_json::json!(name)));
    }
    if clean.chars().count() > limit {
        return Err(VaultHttpError::new(
            format!("'{name}' is longer than {limit} characters."),
            "invalid_argument",
        )
        .with("argument", serde_json::json!(name))
        .with("max_chars", serde_json::json!(limit)));
    }
    Ok(clean.to_string())
}

fn reject_unknown(raw: &serde_json::Map<String, Value>) -> Result<(), VaultHttpError> {
    let mut unknown: Vec<String> = raw
        .keys()
        .filter(|key| !ACCEPTED_ARGUMENTS.contains(&key.as_str()))
        .cloned()
        .collect();
    unknown.sort();
    if unknown.is_empty() {
        return Ok(());
    }
    Err(VaultHttpError::new(
        format!(
            "Unsupported argument(s): {}. Accepted arguments are {}.",
            unknown.join(", "),
            ACCEPTED_ARGUMENTS.join(", ")
        ),
        "unknown_argument",
    )
    .with("unknown_arguments", serde_json::json!(unknown)))
}

fn target(raw: Option<&Value>) -> Result<FetchUrl, VaultHttpError> {
    let text = text(raw, "url")?;
    let target = parse_url(&Value::String(text)).map_err(|error| {
        let mut converted = VaultHttpError::new(error.message, &error.reason);
        for (key, value) in error.details {
            converted.details.insert(key, value);
        }
        converted
    })?;
    if target.scheme != "https" {
        return Err(VaultHttpError::new(
            format!(
                "Only https:// URLs are allowed: a vault key must never be sent over plaintext HTTP (got {}://).",
                target.scheme
            ),
            "https_required",
        )
        .with("scheme", serde_json::json!(target.scheme))
        .with("url", serde_json::json!(target.url)));
    }
    Ok(target)
}

fn method(raw: Option<&Value>) -> Result<String, VaultHttpError> {
    if is_absent(raw) {
        return Ok(DEFAULT_METHOD.to_string());
    }
    let raw = raw.unwrap_or(&Value::Null);
    let text = match raw {
        Value::String(text) => text.clone(),
        other => pycompat::str_of(other),
    };
    let upper = text.trim().to_uppercase();
    if !METHODS.contains(&upper.as_str()) {
        return Err(VaultHttpError::new(
            format!(
                "Unsupported method {}; use one of {}.",
                repr(raw),
                METHODS.join(", ")
            ),
            "invalid_argument",
        )
        .with("argument", serde_json::json!("method"))
        .with("allowed_methods", serde_json::json!(METHODS)));
    }
    Ok(upper)
}

fn scheme_and_header(
    raw_scheme: Option<&Value>,
    raw_header: Option<&Value>,
) -> Result<(String, Option<String>), VaultHttpError> {
    let scheme = if is_absent(raw_scheme) {
        DEFAULT_AUTH_SCHEME.to_string()
    } else {
        match normalize_scheme(raw_scheme) {
            Some(scheme) => scheme,
            None => {
                return Err(VaultHttpError::new(
                    format!(
                        "Unsupported auth_scheme {}; use one of {}.",
                        repr(raw_scheme.unwrap_or(&Value::Null)),
                        AUTH_SCHEMES.join(", ")
                    ),
                    "invalid_argument",
                )
                .with("argument", serde_json::json!("auth_scheme"))
                .with("allowed_auth_schemes", serde_json::json!(AUTH_SCHEMES)));
            }
        }
    };

    if scheme != SCHEME_CUSTOM {
        if !is_absent(raw_header) {
            return Err(VaultHttpError::new(
                "auth_header_name is only used with auth_scheme=custom; drop it or set auth_scheme=custom.",
                "invalid_argument",
            )
            .with("argument", serde_json::json!("auth_header_name")));
        }
        return Ok((scheme, None));
    }

    if is_absent(raw_header) {
        return Err(VaultHttpError::new(
            "auth_scheme=custom needs auth_header_name (the header that carries the key).",
            "missing_argument",
        )
        .with("argument", serde_json::json!("auth_header_name")));
    }
    if !valid_header_name(raw_header) {
        return Err(VaultHttpError::new(
            "auth_header_name must be 1-64 letters, digits, '_' or '-' and must not be a message-framing header such as host or content-length.",
            "invalid_argument",
        )
        .with("argument", serde_json::json!("auth_header_name")));
    }
    let header = raw_header
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    Ok((scheme, Some(header)))
}

fn body(
    raw_body: Option<&Value>,
    raw_content_type: Option<&Value>,
    method: &str,
) -> Result<(Option<String>, String), VaultHttpError> {
    let mut content_type = DEFAULT_BODY_CONTENT_TYPE.to_string();
    if !is_absent(raw_content_type) {
        content_type = clean(
            raw_content_type,
            "body_content_type",
            MAX_BODY_CONTENT_TYPE_CHARS,
        )?;
    }

    if is_absent(raw_body) {
        return Ok((None, content_type));
    }
    let body = text(raw_body, "body")?;
    if !BODY_METHODS.contains(&method) {
        return Err(VaultHttpError::new(
            format!(
                "A {method} request cannot carry a body; use one of {}.",
                BODY_METHODS.join(", ")
            ),
            "body_not_allowed",
        )
        .with("method", serde_json::json!(method))
        .with("body_methods", serde_json::json!(BODY_METHODS)));
    }
    Ok((Some(body), content_type))
}

/// Validate raw tool arguments into a `VaultCall`.
pub fn parse_call(raw: &serde_json::Map<String, Value>) -> Result<VaultCall, VaultHttpError> {
    reject_unknown(raw)?;

    let missing: Vec<&str> = REQUIRED_ARGUMENTS
        .iter()
        .filter(|name| is_absent(raw.get(**name)))
        .copied()
        .collect();
    if !missing.is_empty() {
        return Err(VaultHttpError::new(
            format!("Missing required argument(s): {}.", missing.join(", ")),
            "missing_argument",
        )
        .with("missing_arguments", serde_json::json!(missing)));
    }

    let target = target(raw.get("url"))?;
    let key = clean(raw.get("vault_auth_key"), "vault_auth_key", MAX_KEY_CHARS)?;
    if key.is_empty()
        || key.chars().count() > MAX_KEY_CHARS
        || !key.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | ':' | '-')
        })
    {
        return Err(VaultHttpError::new(
            "vault_auth_key must be 1-128 letters, digits, '.', '_', ':' or '-'.",
            "invalid_argument",
        )
        .with("argument", serde_json::json!("vault_auth_key")));
    }
    let reason = clean(raw.get("reason"), "reason", MAX_REASON_CHARS)?;
    let method = method(raw.get("method"))?;
    let (auth_scheme, auth_header_name) =
        scheme_and_header(raw.get("auth_scheme"), raw.get("auth_header_name"))?;
    let (body, body_content_type) = body(raw.get("body"), raw.get("body_content_type"), &method)?;

    Ok(VaultCall {
        target,
        method,
        vault_auth_key: key,
        reason,
        auth_scheme,
        auth_header_name,
        body,
        body_content_type,
    })
}
