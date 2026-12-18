//! Secret redaction for everything a `vault_http` call reports, from
//! `agent/tools/vault_http/scrub.py`.
//!
//! Matches more than the raw value: URL-encoded forms, padded and unpadded
//! base64, the JSON-escaped form, and (for `user:password` secrets) each half
//! on its own. Longest variant first so a base64 form is replaced before its
//! prefix could be split by the raw value.

use serde_json::{Map, Value, json};

pub const REDACTED: &str = "[REDACTED]";
/// Variants shorter than this are only scrubbed when they are the secret itself.
pub const MIN_FRAGMENT_CHARS: usize = 4;
pub const MAX_HEADER_COUNT: usize = 60;
pub const MAX_HEADER_CHARS: usize = 1000;

/// Python's `urllib.parse.quote(text, safe=...)` with UTF-8 bytes.
fn py_quote(text: &str, keep_slash: bool) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(*byte, b'_' | b'.' | b'-' | b'~')
            || (keep_slash && *byte == b'/');
        if keep {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn json_escaped(text: &str) -> String {
    let quoted = crate::jsonutil::dumps_ascii(&Value::String(text.to_string()));
    quoted[1..quoted.len() - 1].to_string()
}

/// Every form of `secret` that must not appear in a result, longest first.
pub fn variants_of(secret: &str) -> Vec<String> {
    if secret.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<String> = Vec::new();
    let mut add = |value: String| {
        if !value.is_empty() && !found.contains(&value) {
            found.push(value);
        }
    };
    add(secret.to_string());
    add(py_quote(secret, false));
    add(py_quote(secret, true));
    let encoded = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        secret.as_bytes(),
    );
    add(encoded.clone());
    add(encoded.trim_end_matches('=').to_string());
    add(py_quote(&encoded, false));
    add(json_escaped(secret));

    if let Some((user, password)) = secret.split_once(':') {
        for part in [user, password] {
            if part.chars().count() >= MIN_FRAGMENT_CHARS {
                add(part.to_string());
            }
        }
    }

    found.sort_by(|left, right| {
        right
            .chars()
            .count()
            .cmp(&left.chars().count())
            .then_with(|| left.cmp(right))
    });
    found
}

/// Replace every occurrence of every variant in `text`.
pub fn scrub_text(text: &str, variants: &[String]) -> String {
    let mut result = text.to_string();
    for variant in variants {
        if !variant.is_empty() && result.contains(variant.as_str()) {
            result = result.replace(variant.as_str(), REDACTED);
        }
    }
    result
}

/// Response headers, values scrubbed, count and length bounded.
pub fn scrub_headers(headers: &[(String, String)], variants: &[String]) -> Map<String, Value> {
    let mut scrubbed = Map::new();
    for (index, (name, value)) in headers.iter().enumerate() {
        if index >= MAX_HEADER_COUNT {
            scrubbed.insert(
                "x-truncated".to_string(),
                json!(format!(
                    "{} more headers not shown",
                    headers.len() - MAX_HEADER_COUNT
                )),
            );
            break;
        }
        let mut text = scrub_text(value, variants);
        let length = text.chars().count();
        if length > MAX_HEADER_CHARS {
            let kept: String = text.chars().take(MAX_HEADER_CHARS).collect();
            text = format!("{kept}... [{} more characters]", length - MAX_HEADER_CHARS);
        }
        scrubbed.insert(name.clone(), json!(text));
    }
    scrubbed
}
