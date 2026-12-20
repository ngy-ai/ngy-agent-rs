//! `web_search`: validate, search, render, fit and report, from
//! `agent/tools/web_search/tool.py`.
//!
//! A failure is returned as a tool result (`error` + `reason`) instead of raised;
//! the receipt keeps provider, depth, truncation and timing so the model can tell
//! "nothing matched" from "your filter removed everything" from "the backend was
//! not configured".

pub mod duckduckgo;
pub mod hits;
pub mod http;
pub mod limits;
pub mod providers;
pub mod query;
pub mod render;

use std::time::Instant;

use dao_rs::WebBackendConfig;
use serde_json::{Map, Value, json};

use crate::tools::{ToolEnv, ToolOutcome};
use crate::web_config;
use crate::web_error::WebError;

use hits::SearchHit;
use query::SearchRequest;
use render::{FILTERED_OUT_TEXT, NO_RESULTS_TEXT};

fn base_receipt(
    request: &SearchRequest,
    provider_name: &str,
    duration_ms: i64,
    filtered_out: usize,
    search_type_applied: bool,
) -> Map<String, Value> {
    let mut receipt = Map::new();
    receipt.insert("query".to_string(), json!(request.query));
    receipt.insert("provider".to_string(), json!(provider_name));
    receipt.insert("search_type".to_string(), json!(request.search_type));
    receipt.insert(
        "search_type_applied".to_string(),
        json!(search_type_applied),
    );
    receipt.insert("result_count".to_string(), json!(0));
    receipt.insert("results".to_string(), json!([]));
    receipt.insert("filtered_out".to_string(), json!(filtered_out));
    receipt.insert("context_truncated".to_string(), json!(false));
    receipt.insert("dropped_results".to_string(), json!(0));
    receipt.insert("content_truncated".to_string(), json!(false));
    receipt.insert("persisted_path".to_string(), Value::Null);
    receipt.insert("duration_ms".to_string(), json!(duration_ms));
    receipt
}

fn empty_receipt(
    request: &SearchRequest,
    provider_name: &str,
    duration_ms: i64,
    filtered_out: usize,
    search_type_applied: bool,
) -> Value {
    let mut receipt = base_receipt(
        request,
        provider_name,
        duration_ms,
        filtered_out,
        search_type_applied,
    );
    let content = if filtered_out > 0 {
        FILTERED_OUT_TEXT
    } else {
        NO_RESULTS_TEXT
    };
    receipt.insert("content".to_string(), json!(content));
    Value::Object(receipt)
}

#[allow(clippy::too_many_arguments)]
fn filled_receipt(
    request: &SearchRequest,
    provider_name: &str,
    rendered: &render::Rendered,
    duration_ms: i64,
    filtered_out: usize,
    search_type_applied: bool,
    max_tokens: i64,
    directory: Option<&std::path::Path>,
    provider: &str,
    model: &str,
) -> Value {
    let fitted = render::fit_content(&rendered.content, max_tokens, directory, provider, model);
    let mut receipt = base_receipt(
        request,
        provider_name,
        duration_ms,
        filtered_out,
        search_type_applied,
    );
    let results: Vec<Value> = rendered.hits.iter().map(SearchHit::to_value).collect();
    receipt.insert("result_count".to_string(), json!(rendered.hits.len()));
    receipt.insert("results".to_string(), Value::Array(results));
    receipt.insert("context_truncated".to_string(), json!(rendered.truncated()));
    receipt.insert("dropped_results".to_string(), json!(rendered.dropped));
    for (key, value) in fitted {
        receipt.insert(key, value);
    }
    Value::Object(receipt)
}

pub fn execute(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    let backend = web_config::search_backend(env);
    execute_with(env, arguments, &backend, None)
}

pub fn execute_with(
    env: &ToolEnv,
    arguments: &Map<String, Value>,
    backend: &WebBackendConfig,
    timeout: Option<f64>,
) -> ToolOutcome {
    match run(env, arguments, backend, timeout) {
        Ok(receipt) => ToolOutcome::from_payload(&receipt),
        Err(error) => ToolOutcome::from_payload(&error.to_dict()),
    }
}

fn run(
    env: &ToolEnv,
    arguments: &Map<String, Value>,
    backend: &WebBackendConfig,
    timeout: Option<f64>,
) -> Result<Value, WebError> {
    let request = query::parse_request(arguments)?;
    let provider = providers::resolve(&backend.provider, &backend.api_key)?;
    let endpoint = providers::endpoint_for(provider, &backend.base_url);
    let timeout = timeout.unwrap_or_else(limits::timeout_seconds);
    let started = Instant::now();
    let (hits, filtered_out) =
        providers::run(provider, &request, &endpoint, &backend.api_key, timeout)?;
    let elapsed_ms = started.elapsed().as_millis() as i64;
    if hits.is_empty() {
        return Ok(empty_receipt(
            &request,
            provider.name(),
            elapsed_ms,
            filtered_out,
            provider.supports_depth(),
        ));
    }
    let rendered = render::render_results(
        &request.query,
        provider.name(),
        &hits,
        request.context_max_characters,
    );
    let directory = env.output_directory();
    Ok(filled_receipt(
        &request,
        provider.name(),
        &rendered,
        elapsed_ms,
        filtered_out,
        provider.supports_depth(),
        env.max_tokens,
        Some(directory.as_path()),
        &env.provider,
        &env.model,
    ))
}
