//! Bounds for one `web_fetch` call, from `agent/tools/web_fetch/limits.py`.

pub const DEFAULT_TIMEOUT_SECONDS: f64 = 20.0;
pub const MAX_TIMEOUT_SECONDS: f64 = 120.0;
pub const TIMEOUT_ENV: &str = "WEB_FETCH_TIMEOUT_SECONDS";
pub const CONNECT_TIMEOUT_SECONDS: f64 = 10.0;
pub const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_REDIRECTS: usize = 5;
pub const PREVIEW_CHARS: usize = 2000;
pub const MIN_PREVIEW_CHARS: usize = 200;
pub const PERSIST_PREFIX: &str = "fetch-";
pub const USER_AGENT: &str = "ngy-rust-agent-web-fetch/0.1";
pub const ACCEPT: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,text/plain;q=0.9,application/json;q=0.8,*/*;q=0.5";
pub const ACCEPT_LANGUAGE: &str = "en-US,en;q=0.9,zh-CN;q=0.8,zh;q=0.7";
pub const DEFAULT_PROVIDER: &str = "builtin";
pub const PROVIDER_ENV: &str = "WEB_FETCH_PROVIDER";
pub const API_KEY_ENV: &str = "WEB_FETCH_API_KEY";
pub const BASE_URL_ENV: &str = "WEB_FETCH_BASE_URL";

pub fn timeout_seconds() -> f64 {
    std::env::var(TIMEOUT_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<f64>().ok())
        .filter(|value| *value > 0.0)
        .map(|value| value.min(MAX_TIMEOUT_SECONDS))
        .unwrap_or(DEFAULT_TIMEOUT_SECONDS)
}
