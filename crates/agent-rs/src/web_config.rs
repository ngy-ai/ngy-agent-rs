//! The effective `web_search` / `web_fetch` backend for one tool call.
//!
//! The database row wins all three fields, as in `_load_web_*_config`; without a
//! store (the one-shot tool tester) the environment's variables are the fallback.
//! The source pushes a snapshot into the tool package at startup, while the window
//! reads the same row when a call runs so an edit on the settings page takes effect
//! without a restart.

use dao_rs::{
    DEFAULT_FETCH_PROVIDER, DEFAULT_SEARCH_PROVIDER, FETCH_PROVIDERS, SEARCH_PROVIDERS,
    WebBackendConfig, WebEnv, canonical_provider, provider_spec,
};

use crate::tools::ToolEnv;

pub fn search_backend(env: &ToolEnv) -> WebBackendConfig {
    let provider = std::env::var("WEB_SEARCH_PROVIDER").ok();
    let api_key = std::env::var("WEB_SEARCH_API_KEY").ok();
    let base_url = std::env::var("WEB_SEARCH_BASE_URL").ok();
    let web_env = WebEnv {
        provider: provider.as_deref(),
        api_key: api_key.as_deref(),
        base_url: base_url.as_deref(),
    };
    if let Some(store) = &env.store
        && let Ok(store) = store.lock()
        && let Ok(config) = store.web_search_config(&web_env)
    {
        return config;
    }
    env_fallback(&web_env, &SEARCH_PROVIDERS, DEFAULT_SEARCH_PROVIDER)
}

pub fn fetch_backend(env: &ToolEnv) -> WebBackendConfig {
    let provider = std::env::var("WEB_FETCH_PROVIDER").ok();
    let api_key = std::env::var("WEB_FETCH_API_KEY").ok();
    let base_url = std::env::var("WEB_FETCH_BASE_URL").ok();
    let web_env = WebEnv {
        provider: provider.as_deref(),
        api_key: api_key.as_deref(),
        base_url: base_url.as_deref(),
    };
    if let Some(store) = &env.store
        && let Ok(store) = store.lock()
        && let Ok(config) = store.web_fetch_config(&web_env)
    {
        return config;
    }
    env_fallback(&web_env, &FETCH_PROVIDERS, DEFAULT_FETCH_PROVIDER)
}

fn env_fallback(
    web_env: &WebEnv<'_>,
    table: &[dao_rs::ProviderSpec],
    default_provider: &str,
) -> WebBackendConfig {
    let raw = web_env.provider.unwrap_or("").trim();
    let raw = if raw.is_empty() {
        default_provider
    } else {
        raw
    };
    let canonical = canonical_provider(raw);
    WebBackendConfig {
        provider: if provider_spec(table, &canonical).is_some() {
            canonical
        } else {
            default_provider.to_string()
        },
        api_key: web_env.api_key.unwrap_or("").trim().to_string(),
        base_url: web_env.base_url.unwrap_or("").trim().to_string(),
        source: "env".to_string(),
    }
}
