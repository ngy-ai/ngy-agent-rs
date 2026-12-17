//! Provider endpoints and the models they serve, from `dao/llm.py`.
//!
//! `api_key` is deliberately **not** carried. The overview shows a count, and the
//! fixture that judges this port is a file in the repository — copying a
//! credential into it would buy nothing and leak something. `base_url` stays: it
//! is shown in the settings page and is not a secret.

mod input;
mod store;

pub use input::*;

use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;

use crate::Store;
use crate::schedules::Patch;
use crate::stamp_now;

/// One configured endpoint, keyed by `provider_id` (ADR 0014 of the source repo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Provider {
    pub provider_id: String,
    pub name: String,
    pub protocol: String,
    pub base_url: String,
    pub rpm_limit: i64,
    /// Models pointing at this provider, counted by the query itself.
    pub model_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

/// One model served by a provider, keyed by `model_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Model {
    pub model_id: String,
    pub name: String,
    pub provider_id: String,
    /// Empty when the `LEFT JOIN` found no provider row: a model whose endpoint is
    /// gone still has to be readable.
    pub provider_name: String,
    pub protocol: String,
    pub base_url: String,
    pub supports_tool_calls: bool,
    pub supports_image_input: bool,
    pub thinking_mode: bool,
    pub max_input_tokens: i64,
    pub max_output_tokens: i64,
    pub created_at: String,
    pub updated_at: String,
}

fn provider_from_row(row: &Row<'_>) -> rusqlite::Result<Provider> {
    Ok(Provider {
        provider_id: row.get(0)?,
        name: row.get(1)?,
        protocol: row.get(2)?,
        // Both columns are `NOT NULL DEFAULT ''`; the source still applies
        // `or ""`, so a stray NULL reads as empty here too.
        base_url: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        rpm_limit: row.get(4)?,
        model_count: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn model_from_row(row: &Row<'_>) -> rusqlite::Result<Model> {
    Ok(Model {
        model_id: row.get(0)?,
        name: row.get(1)?,
        provider_id: row.get(2)?,
        provider_name: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        protocol: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        base_url: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        supports_tool_calls: row.get::<_, i64>(6)? != 0,
        supports_image_input: row.get::<_, i64>(7)? != 0,
        thinking_mode: row.get::<_, i64>(8)? != 0,
        max_input_tokens: row.get(9)?,
        max_output_tokens: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

// ---------------------------------------------------------------------- naming
//
// `agent/provider/naming.py`. Provider names arrive as user configuration, so the
// punctuation people actually write has to fold to one spelling: `openai-compatible`,
// `OpenAI Compatible` and `openai.compatible` all name the same protocol. The rules
// live here and nowhere else, because `bucket_key` uses them too — a limit stored
// against the URL an operator typed must resolve to the URL the adapter posts to.

/// The canonical names an adapter can be built for. A protocol outside this list
/// is refused at write time rather than stored: a row under a protocol nobody can
/// build looks configured while every task using it fails later.
pub const SUPPORTED_PROVIDERS: [&str; 5] = [
    "openai",
    "anthropic",
    "anthropic_compatible",
    "gemini",
    "bedrock",
];

/// What "nothing usable was configured" means.
pub const DEFAULT_PROVIDER: &str = "openai";

/// Where an OpenAI-compatible endpoint goes when none was configured.
pub const DEFAULT_OPENAI_BASE_URL: &str = "http://127.0.0.1:12434/v1";

/// Ceiling for one endpoint's budget: 6000 RPM is 100 requests per second.
pub const RPM_LIMIT_MAX: i64 = 6000;

/// `ProviderCreateRequest`'s bounds.
pub const MAX_PROVIDER_NAME_CHARS: usize = 120;
pub const MAX_PROVIDER_BASE_URL_CHARS: usize = 1024;

/// `ModelUpsertRequest`'s bounds.
pub const MAX_MODEL_NAME_CHARS: usize = 200;

/// The protocols the form offers (`PROVIDER_PROTOCOL_OPTIONS`). `bedrock` is
/// constructible but the source's select does not list it either.
pub const PROVIDER_PROTOCOL_OPTIONS: [&str; 4] =
    ["openai", "anthropic", "anthropic_compatible", "gemini"];

/// `normalize_provider_name`: lower snake case, `-` and `.` folded to `_`.
///
/// `split()` in the source drops surrounding blanks and collapses inner runs, so
/// tabs and repeated spaces normalise too; `split_whitespace` is that half.
fn normalize_provider_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
        .to_lowercase()
        .replace(['-', '.'], "_")
}

/// `canonicalize_provider`: blank input keeps the default, an unknown name comes
/// back normalised rather than guessed, so the caller's refusal can name it.
pub fn canonical_protocol(name: &str) -> String {
    let normalized = normalize_provider_name(name);
    let key = if normalized.is_empty() {
        DEFAULT_PROVIDER
    } else {
        normalized.as_str()
    };
    match key {
        "claude" => "anthropic",
        "aws" => "bedrock",
        "google" => "gemini",
        // Ollama speaks the OpenAI wire format and has no separate client.
        "openai_compatible" | "ollama" => "openai",
        other => other,
    }
    .to_string()
}

/// `normalize_openai_base_url`: the OpenAI-compatible URL always ends in `/v1`.
pub fn normalize_openai_base_url(base_url: &str) -> String {
    let trimmed = base_url.trim();
    let chosen = if trimmed.is_empty() {
        DEFAULT_OPENAI_BASE_URL
    } else {
        trimmed
    };
    let mut normalized = chosen.trim_end_matches('/').to_string();
    if !normalized.ends_with("/v1") {
        normalized.push_str("/v1");
    }
    normalized
}

/// `normalize_base_url`: the URL an adapter will actually post to for `provider`.
///
/// OpenAI-compatible protocols rewrite an empty URL to the local default and append
/// `/v1`; the fixed-endpoint protocols only trim. The rate limiter keys its buckets
/// on this value so a limit saved against the URL an operator typed matches the URL
/// the adapter posts to.
pub fn normalize_base_url(provider: &str, base_url: &str) -> String {
    let name = canonical_protocol(provider);
    let text = base_url.trim().trim_end_matches('/');
    if name == "openai" || name == "anthropic_compatible" {
        normalize_openai_base_url(text)
    } else {
        text.to_string()
    }
}

/// `bucket_key`: the identity of one request budget — the canonical protocol plus
/// the URL the adapter will actually post to.
pub fn bucket_key(protocol: &str, base_url: &str) -> String {
    let name = canonical_protocol(protocol);
    format!("{name}|{}", normalize_base_url(protocol, base_url))
}

// ---------------------------------------------------------------------- writes
