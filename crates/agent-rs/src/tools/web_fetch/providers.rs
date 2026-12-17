//! The `web_fetch` backends, from `agent/tools/web_fetch/providers.py`.

use serde_json::Value;

use crate::tools::web_fetch::deepseek;
use crate::tools::web_fetch::fetch::{FetchedPage, fetch_page};
use crate::tools::web_fetch::limits;
use crate::web_error::WebError;
use crate::web_urls::FetchUrl;
use pycompat::repr;

pub const SUPPORTED: [&str; 2] = ["builtin", "deepseek"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Builtin,
    DeepSeek,
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::DeepSeek => deepseek::NAME,
        }
    }

    pub fn endpoint(self) -> &'static str {
        match self {
            Self::Builtin => "",
            Self::DeepSeek => deepseek::ENDPOINT,
        }
    }

    pub fn needs_key(self) -> bool {
        matches!(self, Self::DeepSeek)
    }

    pub fn missing_key_message(self) -> String {
        format!(
            "The '{}' fetch provider needs an API key: set {} (and optionally {}={}), or leave the provider unset to use the local fetcher.",
            self.name(),
            limits::API_KEY_ENV,
            limits::PROVIDER_ENV,
            self.name()
        )
    }
}

pub fn canonical_name(name: &str) -> String {
    let text = name.trim().to_lowercase();
    if text == deepseek::ALIAS {
        deepseek::NAME.to_string()
    } else {
        text
    }
}

pub fn endpoint_for(provider: Provider, base_url: &str) -> String {
    let text = base_url.trim();
    if text.is_empty() {
        provider.endpoint().to_string()
    } else {
        text.to_string()
    }
}

pub fn resolve(name: &str, api_key: &str) -> Result<Provider, WebError> {
    let mut text = canonical_name(name);
    if text.is_empty() {
        text = limits::DEFAULT_PROVIDER.to_string();
    }
    let provider = match text.as_str() {
        "builtin" => Provider::Builtin,
        "deepseek" => Provider::DeepSeek,
        _ => {
            return Err(WebError::new(
                format!(
                    "Unknown fetch provider {}; supported providers are {}.",
                    repr(&Value::String(text.clone())),
                    SUPPORTED.join(", ")
                ),
                "unsupported_provider",
            )
            .with("provider", serde_json::json!(text))
            .with("supported", serde_json::json!(SUPPORTED)));
        }
    };
    if provider.needs_key() && api_key.trim().is_empty() {
        return Err(
            WebError::new(provider.missing_key_message(), "missing_api_key")
                .with("provider", serde_json::json!(provider.name()))
                .with("env", serde_json::json!(limits::API_KEY_ENV)),
        );
    }
    Ok(provider)
}

pub fn fetch(
    provider: Provider,
    target: &FetchUrl,
    endpoint: &str,
    api_key: &str,
    timeout: f64,
) -> Result<FetchedPage, WebError> {
    match provider {
        Provider::Builtin => fetch_page(target, timeout),
        Provider::DeepSeek => deepseek::fetch_page(target, endpoint, api_key, timeout),
    }
}
