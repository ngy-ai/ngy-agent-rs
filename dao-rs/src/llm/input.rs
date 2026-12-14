//! One half of this module, split out by job.

use super::*;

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

pub(super) fn check_name(name: &str) -> Result<(), LlmWriteError> {
    let length = name.chars().count();
    if length == 0 || length > MAX_PROVIDER_NAME_CHARS {
        return Err(LlmWriteError::Invalid("name"));
    }
    Ok(())
}

pub(super) fn check_base_url(base_url: &str) -> Result<(), LlmWriteError> {
    if base_url.chars().count() > MAX_PROVIDER_BASE_URL_CHARS {
        return Err(LlmWriteError::Invalid("base_url"));
    }
    Ok(())
}

pub(super) fn check_rpm(rpm_limit: i64) -> Result<(), LlmWriteError> {
    if rpm_limit < 0 {
        return Err(LlmWriteError::Invalid("rpm_limit"));
    }
    Ok(())
}

/// `_protocol`: canonicalise, then require an adapter to exist for it.
///
/// The refusal names the **raw** input, because that is what the operator typed
/// and what the page echoes back.
pub(super) fn resolve_protocol(raw: &str) -> Result<String, LlmWriteError> {
    let protocol = canonical_protocol(raw);
    if !SUPPORTED_PROVIDERS.contains(&protocol.as_str()) {
        return Err(LlmWriteError::Rejected(format!(
            "Unknown provider protocol '{raw}'."
        )));
    }
    Ok(protocol)
}

/// `_validate_endpoint`: two rules the schema cannot express.
pub(super) fn check_endpoint(
    protocol: &str,
    base_url: &str,
    rpm_limit: i64,
) -> Result<(), LlmWriteError> {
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

pub(super) fn check_provider_input(input: &ProviderInput) -> Result<(), LlmWriteError> {
    check_name(&input.name)?;
    check_base_url(&input.base_url)?;
    check_rpm(input.rpm_limit)
}

pub(super) fn check_provider_patch(patch: &ProviderPatch) -> Result<(), LlmWriteError> {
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

pub(super) fn check_model_input(input: &ModelInput) -> Result<(), LlmWriteError> {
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

pub(super) fn check_model_patch(patch: &ModelPatch) -> Result<(), LlmWriteError> {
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
