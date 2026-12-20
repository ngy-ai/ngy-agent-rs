//! `web_fetch`: validate the URL, fetch, extract, fit and report, from
//! `agent/tools/web_fetch/tool.py`.

pub mod deepseek;
pub mod extract;
pub mod fetch;
pub mod html_text;
pub mod limits;
pub mod providers;
pub mod render;

use std::path::Path;

use dao_rs::WebBackendConfig;
use serde_json::{Map, Value, json};

use crate::output_store::format_count;
use crate::tools::{ToolEnv, ToolOutcome};
use crate::web_config;
use crate::web_error::WebError;
use crate::web_urls::parse_url;

use extract::{Extracted, KIND_BINARY, extract_content};
use fetch::FetchedPage;

pub const EMPTY_PAGE_TEXT: &str = "The page returned no readable text. It may render its content with JavaScript, require a login, or be empty; report that to the user instead of retrying.";

fn receipt(page: &FetchedPage) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("url".to_string(), json!(page.url));
    out.insert("requested_url".to_string(), json!(page.requested_url));
    out.insert("code".to_string(), json!(page.status));
    out.insert("code_text".to_string(), json!(page.reason));
    out.insert("content_type".to_string(), json!(page.content_type));
    out.insert("bytes".to_string(), json!(page.body.len()));
    out.insert("duration_ms".to_string(), json!(page.elapsed_ms));
    out.insert("redirected".to_string(), json!(page.redirects > 0));
    out.insert("response_truncated".to_string(), json!(page.body_truncated));
    out.insert("provider".to_string(), json!(page.provider));
    out
}

fn redirect_result(page: &FetchedPage) -> Value {
    let target = page.redirect_to.clone().unwrap_or_default();
    let mut out = receipt(page);
    out.insert(
        "content".to_string(),
        json!(format!(
            "REDIRECT DETECTED: {} answered {} and points at a different host: {target}\nThat host has not been approved for this task, so the redirect was not followed. Fetch the new URL as a separate call if its content is needed.",
            page.url, page.status
        )),
    );
    out.insert("content_truncated".to_string(), json!(false));
    out.insert("persisted_path".to_string(), Value::Null);
    out.insert("redirect_to".to_string(), json!(target));
    Value::Object(out)
}

fn binary_result(page: &FetchedPage, extracted: &Extracted, directory: Option<&Path>) -> Value {
    let (path, error) = render::save_binary(page.body.as_slice(), directory, &extracted.media_type);
    let size = format!("{} bytes", format_count(page.body.len()));
    let content = match &path {
        Some(path) => format!(
            "The fetched resource is binary ({}, {size}) and was saved unchanged at {path}. It cannot be shown as text; use code_interpreter to inspect the bytes, or ask the user how to proceed.",
            extracted.media_type
        ),
        None => format!(
            "The fetched resource is binary ({}, {size}) and was not saved ({}).",
            extracted.media_type,
            error.unwrap_or_default()
        ),
    };
    let mut out = receipt(page);
    out.insert("content".to_string(), json!(content));
    out.insert("content_truncated".to_string(), json!(false));
    out.insert(
        "persisted_path".to_string(),
        path.map(Value::String).unwrap_or(Value::Null),
    );
    out.insert("media_type".to_string(), json!(extracted.media_type));
    Value::Object(out)
}

fn text_result(
    page: &FetchedPage,
    extracted: &Extracted,
    max_tokens: i64,
    directory: Option<&Path>,
    provider: &str,
    model: &str,
) -> Value {
    let mut text = extracted.text.clone();
    if page.body_truncated {
        text.push_str(
            "\n\n[The response was cut at the fetch size limit; the page is larger than this tool reads.]",
        );
    }
    if text.trim().is_empty() {
        let mut out = receipt(page);
        out.insert("content".to_string(), json!(EMPTY_PAGE_TEXT));
        out.insert("content_truncated".to_string(), json!(false));
        out.insert("persisted_path".to_string(), Value::Null);
        out.insert("title".to_string(), json!(extracted.title));
        out.insert("media_type".to_string(), json!(extracted.media_type));
        out.insert("encoding".to_string(), json!(extracted.encoding));
        return Value::Object(out);
    }
    let fitted = render::fit_content(&text, max_tokens, directory, provider, model);
    let mut out = receipt(page);
    out.insert("title".to_string(), json!(extracted.title));
    out.insert("media_type".to_string(), json!(extracted.media_type));
    out.insert("encoding".to_string(), json!(extracted.encoding));
    for (key, value) in fitted {
        out.insert(key, value);
    }
    Value::Object(out)
}

pub fn execute(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    let backend = web_config::fetch_backend(env);
    execute_with(env, arguments, &backend, None)
}

pub fn execute_with(
    env: &ToolEnv,
    arguments: &Map<String, Value>,
    backend: &WebBackendConfig,
    timeout: Option<f64>,
) -> ToolOutcome {
    match run(env, arguments, backend, timeout) {
        Ok(result) => ToolOutcome::from_payload(&result),
        Err(error) => ToolOutcome::from_payload(&error.to_dict()),
    }
}

fn run(
    env: &ToolEnv,
    arguments: &Map<String, Value>,
    backend: &WebBackendConfig,
    timeout: Option<f64>,
) -> Result<Value, WebError> {
    let raw_url = arguments.get("url").cloned().unwrap_or(Value::Null);
    let target = parse_url(&raw_url).map_err(|error| {
        let mut mapped = WebError::new(error.message, &error.reason);
        for (key, value) in error.details {
            mapped.details.insert(key, value);
        }
        mapped
    })?;
    let provider = providers::resolve(&backend.provider, &backend.api_key)?;
    let endpoint = providers::endpoint_for(provider, &backend.base_url);
    let timeout = timeout.unwrap_or_else(limits::timeout_seconds);
    let page = providers::fetch(provider, &target, &endpoint, &backend.api_key, timeout)?;
    if page.redirect_to.is_some() {
        return Ok(redirect_result(&page));
    }
    let extracted = extract_content(&page);
    let directory = env.output_directory();
    if extracted.kind == KIND_BINARY {
        return Ok(binary_result(&page, &extracted, Some(directory.as_path())));
    }
    Ok(text_result(
        &page,
        &extracted,
        env.max_tokens,
        Some(directory.as_path()),
        &env.provider,
        &env.model,
    ))
}
