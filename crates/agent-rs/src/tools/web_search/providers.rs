//! Search backends and the shared filtering layer, from
//! `agent/tools/web_search/{providers,search_apis}.py`.

use std::collections::HashSet;

use serde_json::{Map, Value, json};

use crate::tools::web_search::duckduckgo;
use crate::tools::web_search::hits::{SearchHit, py_text_or_empty};
use crate::tools::web_search::http;
use crate::tools::web_search::limits;
use crate::tools::web_search::query::{SEARCH_TYPE_DEEP, SearchRequest};
use crate::web_error::WebError;
use pycompat::repr;

pub const SUPPORTED: [&str; 5] = ["duckduckgo", "deepseek", "tavily", "serper", "bing"];
const DEEPSEEK_ENDPOINT: &str = "https://api.deepseek.com/v1/tools/search";
const TAVILY_ENDPOINT: &str = "https://api.tavily.com/search";
const SERPER_ENDPOINT: &str = "https://google.serper.dev/search";
const BING_ENDPOINT: &str = "https://api.bing.microsoft.com/v7.0/search";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    DuckDuckGo,
    DeepSeek,
    Tavily,
    Serper,
    Bing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provider {
    pub kind: ProviderKind,
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self.kind {
            ProviderKind::DuckDuckGo => "duckduckgo",
            ProviderKind::DeepSeek => "deepseek",
            ProviderKind::Tavily => "tavily",
            ProviderKind::Serper => "serper",
            ProviderKind::Bing => "bing",
        }
    }

    pub fn endpoint(self) -> &'static str {
        match self.kind {
            ProviderKind::DuckDuckGo => duckduckgo::ENDPOINT,
            ProviderKind::DeepSeek => DEEPSEEK_ENDPOINT,
            ProviderKind::Tavily => TAVILY_ENDPOINT,
            ProviderKind::Serper => SERPER_ENDPOINT,
            ProviderKind::Bing => BING_ENDPOINT,
        }
    }

    pub fn needs_key(self) -> bool {
        !matches!(self.kind, ProviderKind::DuckDuckGo)
    }

    pub fn supports_depth(self) -> bool {
        matches!(self.kind, ProviderKind::Tavily)
    }

    pub fn missing_key_message(self) -> String {
        format!(
            "The '{}' search provider needs an API key: set {} (and optionally {}={}), or leave the provider unset to use the keyless default.",
            self.name(),
            limits::API_KEY_ENV,
            limits::PROVIDER_ENV,
            self.name()
        )
    }
}

pub fn canonical_name(name: &str) -> String {
    let text = name.trim().to_lowercase();
    if text == "deepsearch" {
        "deepseek".to_string()
    } else {
        text
    }
}

pub fn resolve(name: &str, api_key: &str) -> Result<Provider, WebError> {
    let mut text = canonical_name(name);
    if text.is_empty() {
        text = limits::DEFAULT_PROVIDER.to_string();
    }
    let kind = match text.as_str() {
        "duckduckgo" => ProviderKind::DuckDuckGo,
        "deepseek" => ProviderKind::DeepSeek,
        "tavily" => ProviderKind::Tavily,
        "serper" => ProviderKind::Serper,
        "bing" => ProviderKind::Bing,
        _ => {
            return Err(WebError::new(
                format!(
                    "Unknown search provider {}; supported providers are {}.",
                    repr(&Value::String(text.clone())),
                    SUPPORTED.join(", ")
                ),
                "unsupported_provider",
            )
            .with("provider", json!(text))
            .with("supported", json!(SUPPORTED)));
        }
    };
    let provider = Provider { kind };
    if provider.needs_key() && api_key.trim().is_empty() {
        return Err(
            WebError::new(provider.missing_key_message(), "missing_api_key")
                .with("provider", json!(provider.name()))
                .with("env", json!(limits::API_KEY_ENV)),
        );
    }
    Ok(provider)
}

pub fn endpoint_for(provider: Provider, override_url: &str) -> String {
    let text = override_url.trim();
    if text.is_empty() {
        provider.endpoint().to_string()
    } else {
        text.to_string()
    }
}

pub fn run(
    provider: Provider,
    request: &SearchRequest,
    endpoint: &str,
    api_key: &str,
    timeout: f64,
) -> Result<(Vec<SearchHit>, usize), WebError> {
    let hits = match provider.kind {
        ProviderKind::DuckDuckGo => duckduckgo::search(request, endpoint, timeout)?,
        ProviderKind::DeepSeek => search_deepseek(request, endpoint, api_key, timeout)?,
        ProviderKind::Tavily => search_tavily(request, endpoint, api_key, timeout)?,
        ProviderKind::Serper => search_serper(request, endpoint, api_key, timeout)?,
        ProviderKind::Bing => search_bing(request, endpoint, api_key, timeout)?,
    };
    let mut kept: Vec<SearchHit> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut filtered = 0_usize;
    for hit in hits {
        if !request.allows(&hit.url) || seen.contains(&hit.url) {
            filtered += 1;
            continue;
        }
        if kept.len() >= request.num_results as usize {
            continue;
        }
        seen.insert(hit.url.clone());
        kept.push(hit);
    }
    Ok((kept, filtered))
}

fn entries<'a>(payload: &'a Value, key: &str) -> Vec<&'a Map<String, Value>> {
    payload
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

fn hits_from(
    entries: Vec<&Map<String, Value>>,
    title: &str,
    url: &str,
    snippet: &str,
) -> Vec<SearchHit> {
    entries
        .into_iter()
        .filter_map(|entry| SearchHit::build(entry.get(title), entry.get(url), entry.get(snippet)))
        .collect()
}

fn search_deepseek(
    request: &SearchRequest,
    endpoint: &str,
    api_key: &str,
    timeout: f64,
) -> Result<Vec<SearchHit>, WebError> {
    let payload = json!({"query": request.query, "count": request.num_results});
    let answer = http::post_json(
        endpoint,
        &payload,
        &[("Authorization", format!("Bearer {api_key}"))],
        timeout,
    )?;
    let mut hits = Vec::new();
    for entry in entries(&answer, "results") {
        let summary = py_text_or_empty(entry.get("summary")).trim().to_string();
        let snippet = if summary.is_empty() {
            entry.get("snippet").cloned()
        } else {
            Some(Value::String(summary))
        };
        if let Some(hit) = SearchHit::build(entry.get("title"), entry.get("url"), snippet.as_ref())
        {
            hits.push(hit);
        }
    }
    Ok(hits)
}

fn search_tavily(
    request: &SearchRequest,
    endpoint: &str,
    api_key: &str,
    timeout: f64,
) -> Result<Vec<SearchHit>, WebError> {
    let mut payload = Map::new();
    payload.insert("api_key".to_string(), json!(api_key));
    payload.insert("query".to_string(), json!(request.query));
    payload.insert("max_results".to_string(), json!(request.num_results));
    payload.insert(
        "search_depth".to_string(),
        json!(if request.search_type == SEARCH_TYPE_DEEP {
            "advanced"
        } else {
            "basic"
        }),
    );
    if !request.allowed_domains.is_empty() {
        payload.insert(
            "include_domains".to_string(),
            json!(request.allowed_domains),
        );
    }
    if !request.blocked_domains.is_empty() {
        payload.insert(
            "exclude_domains".to_string(),
            json!(request.blocked_domains),
        );
    }
    let answer = http::post_json(endpoint, &Value::Object(payload), &[], timeout)?;
    Ok(hits_from(
        entries(&answer, "results"),
        "title",
        "url",
        "content",
    ))
}

fn search_serper(
    request: &SearchRequest,
    endpoint: &str,
    api_key: &str,
    timeout: f64,
) -> Result<Vec<SearchHit>, WebError> {
    let payload = json!({"q": request.query, "num": request.num_results});
    let answer = http::post_json(
        endpoint,
        &payload,
        &[("X-API-KEY", api_key.to_string())],
        timeout,
    )?;
    Ok(hits_from(
        entries(&answer, "organic"),
        "title",
        "link",
        "snippet",
    ))
}

fn search_bing(
    request: &SearchRequest,
    endpoint: &str,
    api_key: &str,
    timeout: f64,
) -> Result<Vec<SearchHit>, WebError> {
    let params = [
        ("q", request.query.clone()),
        ("count", request.num_results.to_string()),
    ];
    let answer = http::get_json(
        endpoint,
        Some(&params),
        &[("Ocp-Apim-Subscription-Key", api_key.to_string())],
        timeout,
    )?;
    let pages = answer.get("webPages").and_then(Value::as_object);
    let entries: Vec<&Map<String, Value>> = pages
        .and_then(|pages| pages.get("value"))
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default();
    Ok(hits_from(entries, "name", "url", "snippet"))
}
