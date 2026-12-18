//! How the secret is attached to the request: the four auth schemes, from
//! `agent/tools/vault_http/auth.py`.

use base64::Engine;
use pycompat::str_of;
use serde_json::Value;

use crate::jsonutil::truthy;

pub const SCHEME_BEARER: &str = "bearer";
pub const SCHEME_BASIC: &str = "basic";
pub const SCHEME_X_API_KEY: &str = "header_x_api_key";
pub const SCHEME_CUSTOM: &str = "custom";
pub const AUTH_SCHEMES: [&str; 4] = [SCHEME_BEARER, SCHEME_BASIC, SCHEME_X_API_KEY, SCHEME_CUSTOM];
pub const DEFAULT_AUTH_SCHEME: &str = SCHEME_BEARER;

pub const MAX_HEADER_NAME_CHARS: usize = 64;
const FORBIDDEN_HEADER_NAMES: [&str; 6] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "te",
    "upgrade",
];

pub const X_API_KEY_HEADER: &str = "X-Api-Key";
pub const AUTHORIZATION_HEADER: &str = "Authorization";

/// The canonical scheme name, or `None` when it is not one of the four.
pub fn normalize_scheme(raw: Option<&Value>) -> Option<String> {
    let text = match raw {
        Some(value) if truthy(value) => str_of(value),
        _ => String::new(),
    };
    let normalized = text.trim().to_lowercase().replace('-', "_");
    AUTH_SCHEMES
        .contains(&normalized.as_str())
        .then_some(normalized)
}

/// Whether `raw` can be used as a custom header name.
pub fn valid_header_name(raw: Option<&Value>) -> bool {
    let Some(Value::String(raw)) = raw else {
        return false;
    };
    let text = raw.trim();
    let char_count = text.chars().count();
    if char_count == 0 || char_count > MAX_HEADER_NAME_CHARS {
        return false;
    }
    if !text
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
    {
        return false;
    }
    !FORBIDDEN_HEADER_NAMES.contains(&text.to_lowercase().as_str())
}

/// The single header that carries `secret`; callers validate first.
pub fn auth_headers(
    scheme: &str,
    secret: &str,
    header_name: Option<&str>,
) -> Result<Vec<(String, String)>, String> {
    match scheme {
        SCHEME_BEARER => Ok(vec![(
            AUTHORIZATION_HEADER.to_string(),
            format!("Bearer {secret}"),
        )]),
        SCHEME_BASIC => {
            let encoded = base64::engine::general_purpose::STANDARD.encode(secret.as_bytes());
            Ok(vec![(
                AUTHORIZATION_HEADER.to_string(),
                format!("Basic {encoded}"),
            )])
        }
        SCHEME_X_API_KEY => Ok(vec![(X_API_KEY_HEADER.to_string(), secret.to_string())]),
        SCHEME_CUSTOM => {
            let name = header_name.unwrap_or("").trim();
            if name.is_empty() {
                return Err(format!("unsupported auth scheme: {scheme:?}"));
            }
            Ok(vec![(name.to_string(), secret.to_string())])
        }
        other => Err(format!("unsupported auth scheme: {other:?}")),
    }
}
