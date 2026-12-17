//! Bounds and environment overrides for one `web_search` call, from
//! `agent/tools/web_search/limits.py`.

pub const PROVIDER_ENV: &str = "WEB_SEARCH_PROVIDER";
pub const DEFAULT_PROVIDER: &str = "duckduckgo";
pub const API_KEY_ENV: &str = "WEB_SEARCH_API_KEY";
pub const BASE_URL_ENV: &str = "WEB_SEARCH_BASE_URL";
pub const TIMEOUT_ENV: &str = "WEB_SEARCH_TIMEOUT_SECONDS";
pub const NUM_RESULTS_ENV: &str = "WEB_SEARCH_DEFAULT_NUM_RESULTS";

pub const DEFAULT_TIMEOUT_SECONDS: f64 = 15.0;
pub const MAX_TIMEOUT_SECONDS: f64 = 60.0;
pub const CONNECT_TIMEOUT_SECONDS: f64 = 8.0;
pub const DEFAULT_NUM_RESULTS: i64 = 8;
pub const MAX_NUM_RESULTS: i64 = 20;
pub const DEFAULT_CONTEXT_MAX_CHARACTERS: i64 = 10_000;
pub const MIN_CONTEXT_MAX_CHARACTERS: i64 = 500;
pub const MAX_CONTEXT_MAX_CHARACTERS: i64 = 50_000;
pub const MIN_QUERY_CHARS: usize = 2;
pub const MAX_QUERY_CHARS: usize = 1000;
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_SNIPPET_CHARS: usize = 500;
pub const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
pub const PREVIEW_CHARS: usize = 2000;
pub const MIN_PREVIEW_CHARS: usize = 200;
pub const PERSIST_PREFIX: &str = "search-";
pub const USER_AGENT: &str = "ngy-rust-agent-web-search/0.1";

pub fn timeout_seconds() -> f64 {
    std::env::var(TIMEOUT_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<f64>().ok())
        .filter(|value| *value > 0.0)
        .map(|value| value.min(MAX_TIMEOUT_SECONDS))
        .unwrap_or(DEFAULT_TIMEOUT_SECONDS)
}

pub fn default_num_results() -> i64 {
    std::env::var(NUM_RESULTS_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .filter(|value| *value > 0)
        .map(|value| value.min(MAX_NUM_RESULTS))
        .unwrap_or(DEFAULT_NUM_RESULTS)
}
