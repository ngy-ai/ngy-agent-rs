//! Provider endpoints and the models they serve, from `dao/llm.py`.
//!
//! `api_key` is deliberately **not** carried. The overview shows a count, and the
//! fixture that judges this port is a file in the repository — copying a
//! credential into it would buy nothing and leak something. `base_url` stays: it
//! is shown in the settings page and is not a secret.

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

impl Store {
    pub fn list_providers(&self) -> rusqlite::Result<Vec<Provider>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.provider_id, p.name, p.protocol, p.base_url, p.rpm_limit,
                    (SELECT COUNT(*) FROM models m WHERE m.provider_id = p.provider_id) AS model_count,
                    p.created_at, p.updated_at
             FROM providers p
             ORDER BY p.created_at ASC",
        )?;
        let rows = stmt.query_map([], provider_from_row)?;
        rows.collect()
    }

    pub fn list_models(&self) -> rusqlite::Result<Vec<Model>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.model_id, m.name, m.provider_id, p.name AS provider_name,
                    p.protocol AS protocol, p.base_url AS base_url,
                    m.supports_tool_calls, m.supports_image_input, m.thinking_mode,
                    m.max_input_tokens, m.max_output_tokens, m.created_at, m.updated_at
             FROM models m
             LEFT JOIN providers p ON p.provider_id = m.provider_id
             ORDER BY m.created_at ASC",
        )?;
        let rows = stmt.query_map([], model_from_row)?;
        rows.collect()
    }

    /// The name of one model, or `None` when the id names nothing.
    ///
    /// This is the whole of `llm.get_model(...)`'s "does it still exist" question as
    /// far as the config page is concerned: a stored translation id whose model was
    /// deleted resolves to "not configured", so the check only needs the row to exist.
    /// Nothing secret is read — `name` is the display string.
    pub fn model_name(&self, model_id: &str) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT name FROM models WHERE model_id = ?",
                [model_id],
                |row| row.get(0),
            )
            .optional()
    }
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

fn normalize_openai_base_url(base_url: &str) -> String {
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

/// `bucket_key`: the identity of one request budget — the canonical protocol plus
/// the URL the adapter will actually post to.
pub fn bucket_key(protocol: &str, base_url: &str) -> String {
    let name = canonical_protocol(protocol);
    let text = base_url.trim().trim_end_matches('/');
    let url = if name == "openai" || name == "anthropic_compatible" {
        normalize_openai_base_url(text)
    } else {
        text.to_string()
    };
    format!("{name}|{url}")
}

// ---------------------------------------------------------------------- writes

/// `POST /api/providers`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderInput {
    pub name: String,
    /// As the form sent it; canonicalised before storage.
    pub protocol: String,
    pub base_url: String,
    pub api_key: String,
    pub rpm_limit: i64,
}

/// `PUT /api/providers/{id}` — every field has its own idea of `null`.
///
/// The route resolves each one against the current row *before* the store sees it,
/// and the three states are not uniform:
///
/// * `name` / `api_key`: `null` and "absent" both mean "leave it alone".
/// * `protocol`: `null` goes through `canonicalize_provider(None)`, i.e. it resets
///   the row to `openai` — not "unchanged".
/// * `base_url`: `null` becomes `""`, so it **clears** the override.
/// * `rpm_limit`: `null` becomes `0`, i.e. unlimited.
///
/// The fixture pins all four; a `Patch` per field is how they stay distinct.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderPatch {
    pub name: Option<String>,
    pub protocol: Patch<String>,
    pub base_url: Patch<String>,
    pub api_key: Option<String>,
    pub rpm_limit: Patch<i64>,
}

/// `POST /api/models`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInput {
    pub name: String,
    pub provider_id: String,
    pub supports_tool_calls: bool,
    pub supports_image_input: bool,
    pub thinking_mode: bool,
    pub max_input_tokens: i64,
    pub max_output_tokens: i64,
}

impl Default for ModelInput {
    fn default() -> Self {
        Self {
            name: String::new(),
            provider_id: String::new(),
            // The schema defaults this one to `true`, unlike the other two flags.
            supports_tool_calls: true,
            supports_image_input: false,
            thinking_mode: false,
            max_input_tokens: 0,
            max_output_tokens: 0,
        }
    }
}

/// `PUT /api/models/{id}` — `null` and "absent" both mean "leave it alone", for
/// every field including `provider_id` (the route only re-checks a truthy one).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelPatch {
    pub name: Option<String>,
    pub provider_id: Option<String>,
    pub supports_tool_calls: Option<bool>,
    pub supports_image_input: Option<bool>,
    pub thinking_mode: Option<bool>,
    pub max_input_tokens: Option<i64>,
    pub max_output_tokens: Option<i64>,
}

/// Why an LLM write was refused, in the layers the source has: the schema (422),
/// the route's own sentences (400 / 409 / 404) and the store (500).
#[derive(Debug)]
pub enum LlmWriteError {
    Invalid(&'static str),
    Rejected(String),
    Conflict(String),
    NotFound(String),
    Store(rusqlite::Error),
}

impl LlmWriteError {
    pub fn status(&self) -> u16 {
        match self {
            Self::Invalid(_) => 422,
            Self::Rejected(_) => 400,
            Self::Conflict(_) => 409,
            Self::NotFound(_) => 404,
            Self::Store(_) => 500,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Invalid(field) => match *field {
                "name" => format!("名称需 1–{MAX_PROVIDER_NAME_CHARS} 字。"),
                "base_url" => format!("Base URL 最多 {MAX_PROVIDER_BASE_URL_CHARS} 字。"),
                "rpm_limit" => "RPM 需是不小于 0 的整数。".to_string(),
                "protocol" => "协议需是文本。".to_string(),
                "api_key" => "密钥需是文本。".to_string(),
                "model_name" => format!("模型名需 1–{MAX_MODEL_NAME_CHARS} 字。"),
                "provider_id" => "提供商 id 不能为空。".to_string(),
                "max_input_tokens" | "max_output_tokens" => {
                    "Token 上限需是不小于 0 的整数。".to_string()
                }
                "flag" => "开关需是布尔值。".to_string(),
                _ => "请求字段不合法。".to_string(),
            },
            Self::Rejected(text) | Self::Conflict(text) | Self::NotFound(text) => text.clone(),
            Self::Store(error) => format!("写入模型服务失败：{error}"),
        }
    }
}

impl std::fmt::Display for LlmWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.detail())
    }
}

impl std::error::Error for LlmWriteError {}

impl From<rusqlite::Error> for LlmWriteError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error)
    }
}

fn check_name(name: &str) -> Result<(), LlmWriteError> {
    let length = name.chars().count();
    if length == 0 || length > MAX_PROVIDER_NAME_CHARS {
        return Err(LlmWriteError::Invalid("name"));
    }
    Ok(())
}

fn check_base_url(base_url: &str) -> Result<(), LlmWriteError> {
    if base_url.chars().count() > MAX_PROVIDER_BASE_URL_CHARS {
        return Err(LlmWriteError::Invalid("base_url"));
    }
    Ok(())
}

fn check_rpm(rpm_limit: i64) -> Result<(), LlmWriteError> {
    if rpm_limit < 0 {
        return Err(LlmWriteError::Invalid("rpm_limit"));
    }
    Ok(())
}

/// `_protocol`: canonicalise, then require an adapter to exist for it.
///
/// The refusal names the **raw** input, because that is what the operator typed
/// and what the page echoes back.
fn resolve_protocol(raw: &str) -> Result<String, LlmWriteError> {
    let protocol = canonical_protocol(raw);
    if !SUPPORTED_PROVIDERS.contains(&protocol.as_str()) {
        return Err(LlmWriteError::Rejected(format!(
            "Unknown provider protocol '{raw}'."
        )));
    }
    Ok(protocol)
}

/// `_validate_endpoint`: two rules the schema cannot express.
fn check_endpoint(protocol: &str, base_url: &str, rpm_limit: i64) -> Result<(), LlmWriteError> {
    if protocol == "anthropic_compatible" && base_url.is_empty() {
        return Err(LlmWriteError::Rejected(format!(
            "Provider protocol '{protocol}' requires a base URL."
        )));
    }
    if rpm_limit > RPM_LIMIT_MAX {
        return Err(LlmWriteError::Rejected(format!(
            "rpm_limit must be between 0 and {RPM_LIMIT_MAX}."
        )));
    }
    Ok(())
}

fn check_provider_input(input: &ProviderInput) -> Result<(), LlmWriteError> {
    check_name(&input.name)?;
    check_base_url(&input.base_url)?;
    check_rpm(input.rpm_limit)
}

fn check_provider_patch(patch: &ProviderPatch) -> Result<(), LlmWriteError> {
    if let Some(name) = &patch.name {
        check_name(name)?;
    }
    if let Patch::Value(base_url) = &patch.base_url {
        check_base_url(base_url)?;
    }
    if let Patch::Value(rpm_limit) = &patch.rpm_limit {
        check_rpm(*rpm_limit)?;
    }
    Ok(())
}

fn check_model_input(input: &ModelInput) -> Result<(), LlmWriteError> {
    let length = input.name.chars().count();
    if length == 0 || length > MAX_MODEL_NAME_CHARS {
        return Err(LlmWriteError::Invalid("model_name"));
    }
    if input.provider_id.is_empty() {
        return Err(LlmWriteError::Invalid("provider_id"));
    }
    if input.max_input_tokens < 0 {
        return Err(LlmWriteError::Invalid("max_input_tokens"));
    }
    if input.max_output_tokens < 0 {
        return Err(LlmWriteError::Invalid("max_output_tokens"));
    }
    Ok(())
}

fn check_model_patch(patch: &ModelPatch) -> Result<(), LlmWriteError> {
    if let Some(name) = &patch.name {
        let length = name.chars().count();
        if length == 0 || length > MAX_MODEL_NAME_CHARS {
            return Err(LlmWriteError::Invalid("model_name"));
        }
    }
    if let Some(provider_id) = &patch.provider_id
        && provider_id.is_empty()
    {
        return Err(LlmWriteError::Invalid("provider_id"));
    }
    if patch.max_input_tokens.is_some_and(|limit| limit < 0) {
        return Err(LlmWriteError::Invalid("max_input_tokens"));
    }
    if patch.max_output_tokens.is_some_and(|limit| limit < 0) {
        return Err(LlmWriteError::Invalid("max_output_tokens"));
    }
    Ok(())
}

impl Store {
    /// One endpoint by id, `None` when the id names nothing.
    pub fn get_provider(&self, provider_id: &str) -> rusqlite::Result<Option<Provider>> {
        self.conn
            .query_row(
                "SELECT p.provider_id, p.name, p.protocol, p.base_url, p.rpm_limit,
                        (SELECT COUNT(*) FROM models m WHERE m.provider_id = p.provider_id),
                        p.created_at, p.updated_at
                 FROM providers p
                 WHERE p.provider_id = ?1",
                [provider_id],
                provider_from_row,
            )
            .optional()
    }

    /// How many models point at this endpoint. The delete route refuses while this
    /// is above zero instead of cascading the models into nothing.
    pub fn provider_model_count(&self, provider_id: &str) -> rusqlite::Result<i64> {
        self.conn.query_row(
            "SELECT COUNT(*) FROM models WHERE provider_id = ?1",
            [provider_id],
            |row| row.get(0),
        )
    }

    /// The stored key's length, for the form's "already configured (N chars)"
    /// line. The key itself is never read: the window has no password field, and a
    /// screenshot of it would be a leaked credential (the reason ADR-025 gives for
    /// the web-backend panels).
    pub fn provider_api_key_length(&self, provider_id: &str) -> rusqlite::Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT length(api_key) FROM providers WHERE provider_id = ?1",
                [provider_id],
                |row| row.get(0),
            )
            .optional()
    }

    /// One model by id, with the endpoint it resolves to.
    pub fn get_model(&self, model_id: &str) -> rusqlite::Result<Option<Model>> {
        self.conn
            .query_row(
                "SELECT m.model_id, m.name, m.provider_id, p.name AS provider_name,
                        p.protocol AS protocol, p.base_url AS base_url,
                        m.supports_tool_calls, m.supports_image_input, m.thinking_mode,
                        m.max_input_tokens, m.max_output_tokens, m.created_at, m.updated_at
                 FROM models m
                 LEFT JOIN providers p ON p.provider_id = m.provider_id
                 WHERE m.model_id = ?1",
                [model_id],
                model_from_row,
            )
            .optional()
    }

    /// One endpoint, one budget: refuse a second row for the same protocol + URL.
    ///
    /// The limiter is keyed by exactly that pair, so two rows would overwrite each
    /// other and the operator would have no way to tell which one is in force.
    fn ensure_endpoint_is_free(
        &self,
        protocol: &str,
        base_url: &str,
        ignore: Option<&str>,
    ) -> Result<(), LlmWriteError> {
        let key = bucket_key(protocol, base_url);
        for existing in self.list_providers()? {
            if ignore == Some(existing.provider_id.as_str()) {
                continue;
            }
            if bucket_key(&existing.protocol, &existing.base_url) == key {
                // A 400, not a 409: the source refuses this as a bad request, and
                // only the delete route's "still has models" is a conflict.
                return Err(LlmWriteError::Rejected(format!(
                    "Provider '{}' already uses this endpoint; one endpoint has one request budget.",
                    existing.name
                )));
            }
        }
        Ok(())
    }

    /// `_require_provider`: a model whose endpoint does not exist cannot be built,
    /// so the reference is refused at write time.
    fn require_provider(&self, provider_id: &str) -> Result<(), LlmWriteError> {
        if self.get_provider(provider_id)?.is_none() {
            return Err(LlmWriteError::Rejected(format!(
                "Unknown provider '{provider_id}'."
            )));
        }
        Ok(())
    }

    /// `POST /api/providers`. Both stamps are the same string: one insert, one
    /// clock reading.
    pub fn create_provider(&self, input: ProviderInput) -> Result<Provider, LlmWriteError> {
        check_provider_input(&input)?;
        let protocol = resolve_protocol(&input.protocol)?;
        let base_url = input.base_url.trim().to_string();
        check_endpoint(&protocol, &base_url, input.rpm_limit)?;
        self.ensure_endpoint_is_free(&protocol, &base_url, None)?;

        let provider_id = uuid::Uuid::new_v4().to_string();
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO providers (provider_id, name, protocol, base_url, api_key,
                rpm_limit, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![
                provider_id,
                input.name,
                protocol,
                base_url,
                input.api_key,
                input.rpm_limit,
                now,
            ],
        )?;
        Ok(self
            .get_provider(&provider_id)?
            .expect("the row was just inserted"))
    }

    /// `PUT /api/providers/{id}`.
    ///
    /// The schema runs before the lookup (FastAPI validates the body first), so an
    /// unknown id with an over-long name is a 422, not a 404.
    pub fn update_provider(
        &self,
        provider_id: &str,
        patch: ProviderPatch,
    ) -> Result<Provider, LlmWriteError> {
        check_provider_patch(&patch)?;
        let current = self
            .get_provider(provider_id)?
            .ok_or_else(|| LlmWriteError::NotFound("Provider not found.".to_string()))?;

        // `_protocol(changes.get("protocol", current.protocol))`: an explicit `null`
        // resolves to the default, which is what `canonicalize(None)` answers.
        let raw_protocol = match &patch.protocol {
            Patch::Unset => current.protocol.clone(),
            Patch::Null => String::new(),
            Patch::Value(text) => text.clone(),
        };
        let protocol = resolve_protocol(&raw_protocol)?;
        // `_base_url`: `str(raw or "").strip()`, so `null` clears the override.
        let base_url = match &patch.base_url {
            Patch::Unset => current.base_url.trim().to_string(),
            Patch::Null => String::new(),
            Patch::Value(text) => text.trim().to_string(),
        };
        let rpm_limit = match &patch.rpm_limit {
            Patch::Unset => current.rpm_limit,
            Patch::Null => 0,
            Patch::Value(limit) => *limit,
        };
        check_endpoint(&protocol, &base_url, rpm_limit)?;
        self.ensure_endpoint_is_free(&protocol, &base_url, Some(provider_id))?;

        self.conn.execute(
            "UPDATE providers
             SET name = ?1, protocol = ?2, base_url = ?3,
                 api_key = COALESCE(?4, api_key), rpm_limit = ?5,
                 updated_at = ?6
             WHERE provider_id = ?7",
            params![
                patch.name.as_deref().unwrap_or(&current.name),
                protocol,
                base_url,
                // `null` on the key means "keep the stored one": the form never shows
                // it, so there is nothing to compare the field against. `COALESCE`
                // keeps the column's bytes without reading them into this process.
                patch.api_key.clone(),
                rpm_limit,
                stamp_now(),
                provider_id,
            ],
        )?;
        Ok(self
            .get_provider(provider_id)?
            .expect("the row was just updated"))
    }

    /// `DELETE /api/providers/{id}` — refused with a 409 while models point at it.
    pub fn delete_provider(&self, provider_id: &str) -> Result<(), LlmWriteError> {
        let used_by = self.provider_model_count(provider_id)?;
        if used_by > 0 {
            return Err(LlmWriteError::Conflict(format!(
                "Provider still has {used_by} model(s); move or delete them first."
            )));
        }
        let deleted = self.conn.execute(
            "DELETE FROM providers WHERE provider_id = ?1",
            [provider_id],
        )?;
        if deleted == 0 {
            return Err(LlmWriteError::NotFound("Provider not found.".to_string()));
        }
        Ok(())
    }

    /// `POST /api/models`.
    pub fn create_model(&self, input: ModelInput) -> Result<Model, LlmWriteError> {
        check_model_input(&input)?;
        self.require_provider(&input.provider_id)?;

        let model_id = uuid::Uuid::new_v4().to_string();
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO models (model_id, name, provider_id, supports_tool_calls,
                supports_image_input, thinking_mode, max_input_tokens, max_output_tokens,
                created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
            params![
                model_id,
                input.name,
                input.provider_id,
                i64::from(input.supports_tool_calls),
                i64::from(input.supports_image_input),
                i64::from(input.thinking_mode),
                input.max_input_tokens,
                input.max_output_tokens,
                now,
            ],
        )?;
        Ok(self
            .get_model(&model_id)?
            .expect("the row was just inserted"))
    }

    /// `PUT /api/models/{id}`.
    ///
    /// A named `provider_id` is checked **before** the row is looked up, so an
    /// unknown model with an unknown provider is a 400, not a 404 — the fixture has
    /// that pair.
    pub fn update_model(&self, model_id: &str, patch: ModelPatch) -> Result<Model, LlmWriteError> {
        check_model_patch(&patch)?;
        if let Some(provider_id) = &patch.provider_id {
            self.require_provider(provider_id)?;
        }
        let current = self
            .get_model(model_id)?
            .ok_or_else(|| LlmWriteError::NotFound("Model not found.".to_string()))?;

        self.conn.execute(
            "UPDATE models
             SET name = ?1, provider_id = ?2, supports_tool_calls = ?3,
                 supports_image_input = ?4, thinking_mode = ?5, max_input_tokens = ?6,
                 max_output_tokens = ?7, updated_at = ?8
             WHERE model_id = ?9",
            params![
                patch.name.as_deref().unwrap_or(&current.name),
                patch.provider_id.as_deref().unwrap_or(&current.provider_id),
                i64::from(
                    patch
                        .supports_tool_calls
                        .unwrap_or(current.supports_tool_calls)
                ),
                i64::from(
                    patch
                        .supports_image_input
                        .unwrap_or(current.supports_image_input)
                ),
                i64::from(patch.thinking_mode.unwrap_or(current.thinking_mode)),
                patch.max_input_tokens.unwrap_or(current.max_input_tokens),
                patch.max_output_tokens.unwrap_or(current.max_output_tokens),
                stamp_now(),
                model_id,
            ],
        )?;
        Ok(self.get_model(model_id)?.expect("the row was just updated"))
    }

    /// `DELETE /api/models/{id}`.
    pub fn delete_model(&self, model_id: &str) -> Result<(), LlmWriteError> {
        let deleted = self
            .conn
            .execute("DELETE FROM models WHERE model_id = ?1", [model_id])?;
        if deleted == 0 {
            return Err(LlmWriteError::NotFound("Model not found.".to_string()));
        }
        Ok(())
    }
}
