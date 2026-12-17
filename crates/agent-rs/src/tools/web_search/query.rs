//! Search argument validation, from `agent/tools/web_search/query.py`.

use serde_json::{Map, Value, json};

use crate::tools::web_search::hits::py_text_or_empty;
use crate::tools::web_search::limits;
use crate::web_error::WebError;
use crate::web_urls::{host_of, loose_host};
use pycompat::repr;

pub const SEARCH_TYPE_AUTO: &str = "auto";
pub const SEARCH_TYPE_FAST: &str = "fast";
pub const SEARCH_TYPE_DEEP: &str = "deep";
pub const SEARCH_TYPES: [&str; 3] = [SEARCH_TYPE_AUTO, SEARCH_TYPE_FAST, SEARCH_TYPE_DEEP];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    pub query: String,
    pub num_results: i64,
    pub search_type: String,
    pub allowed_domains: Vec<String>,
    pub blocked_domains: Vec<String>,
    pub context_max_characters: i64,
}

impl SearchRequest {
    pub fn allows(&self, url: &str) -> bool {
        let Some(host) = host_of(&Value::String(url.to_string())) else {
            return false;
        };
        if !self.allowed_domains.is_empty()
            && !self
                .allowed_domains
                .iter()
                .any(|domain| domain_matches(&host, domain))
        {
            return false;
        }
        !self
            .blocked_domains
            .iter()
            .any(|domain| domain_matches(&host, domain))
    }
}

pub fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

fn as_int(
    value: Option<&Value>,
    default: i64,
    maximum: i64,
    argument: &str,
) -> Result<i64, WebError> {
    let Some(value) = value else {
        return Ok(default);
    };
    if value.is_null() || matches!(value, Value::String(text) if text.trim().is_empty()) {
        return Ok(default);
    }
    if value.is_boolean() {
        return Err(WebError::new(
            format!("'{argument}' must be a number."),
            "invalid_argument",
        )
        .with("argument", json!(argument)));
    }
    let number = match value {
        Value::String(text) => text.trim().parse::<i64>().ok(),
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_u64().and_then(|value| i64::try_from(value).ok()))
            .or_else(|| number.as_f64().map(|value| value.trunc() as i64)),
        _ => None,
    };
    let Some(number) = number else {
        return Err(WebError::new(
            format!("'{argument}' must be a number, got {}.", repr(value)),
            "invalid_argument",
        )
        .with("argument", json!(argument)));
    };
    Ok(number.clamp(1, maximum))
}

fn normalize_domain(value: &Value) -> Result<String, WebError> {
    let mut text = py_text_or_empty(Some(value)).trim().to_lowercase();
    if text.contains("://") {
        text = loose_host(&text).unwrap_or_default();
    }
    let mut text = text
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches('.')
        .to_string();
    if let Some(stripped) = text.strip_prefix("*.") {
        text = stripped.to_string();
    }
    if !valid_domain(&text) {
        return Err(WebError::new(
            format!(
                "{} is not a domain; pass a bare host name such as 'example.com'.",
                repr(value)
            ),
            "invalid_domain",
        )
        .with("domain", json!(py_text_or_empty(Some(value)))));
    }
    Ok(text)
}

fn valid_domain(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let Some(last) = text.chars().last() else {
        return false;
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    if !last.is_ascii_lowercase() && !last.is_ascii_digit() {
        return false;
    }
    text.chars().all(|character| {
        character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || matches!(character, '.' | '_' | '-')
    })
}

fn normalize_domains(value: Option<&Value>, argument: &str) -> Result<Vec<String>, WebError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let items: Vec<&Value> = match value {
        Value::String(text) => {
            if text.trim().is_empty() {
                Vec::new()
            } else {
                vec![value]
            }
        }
        Value::Array(items) => items.iter().collect(),
        _ => {
            return Err(WebError::new(
                format!("'{argument}' must be a list of domain names."),
                "invalid_argument",
            )
            .with("argument", json!(argument)));
        }
    };
    let mut domains: Vec<String> = Vec::new();
    for item in items {
        let domain = normalize_domain(item)?;
        if !domains.contains(&domain) {
            domains.push(domain);
        }
    }
    Ok(domains)
}

fn query_text(value: Option<&Value>) -> Result<String, WebError> {
    let Some(Value::String(raw)) = value else {
        return Err(
            WebError::new("'query' must be a string.", "invalid_argument")
                .with("argument", json!("query")),
        );
    };
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let length = text.chars().count();
    if length < limits::MIN_QUERY_CHARS {
        return Err(WebError::new(
            format!(
                "'query' is too short: give at least {} characters describing what to search for.",
                limits::MIN_QUERY_CHARS
            ),
            "invalid_query",
        )
        .with("query", json!(text))
        .with("min_chars", json!(limits::MIN_QUERY_CHARS)));
    }
    if length > limits::MAX_QUERY_CHARS {
        return Err(WebError::new(
            format!(
                "'query' is longer than {} characters; shorten it to the words that matter.",
                limits::MAX_QUERY_CHARS
            ),
            "invalid_query",
        )
        .with("query_length", json!(length))
        .with("max_chars", json!(limits::MAX_QUERY_CHARS)));
    }
    Ok(text)
}

fn search_type(value: Option<&Value>) -> Result<String, WebError> {
    let Some(value) = value else {
        return Ok(SEARCH_TYPE_AUTO.to_string());
    };
    if value.is_null() || matches!(value, Value::String(text) if text.trim().is_empty()) {
        return Ok(SEARCH_TYPE_AUTO.to_string());
    }
    let Value::String(raw) = value else {
        return Err(WebError::new(
            format!("'search_type' must be one of {}.", SEARCH_TYPES.join(", ")),
            "invalid_argument",
        )
        .with("argument", json!("search_type")));
    };
    let text = raw.trim().to_lowercase();
    if !SEARCH_TYPES.contains(&text.as_str()) {
        return Err(WebError::new(
            format!(
                "'search_type' must be one of {}; got {}.",
                SEARCH_TYPES.join(", "),
                repr(value)
            ),
            "invalid_argument",
        )
        .with("argument", json!("search_type"))
        .with("supported", json!(SEARCH_TYPES)));
    }
    Ok(text)
}

pub fn parse_request(arguments: &Map<String, Value>) -> Result<SearchRequest, WebError> {
    let text = query_text(arguments.get("query"))?;
    let allowed = normalize_domains(arguments.get("allowed_domains"), "allowed_domains")?;
    let blocked = normalize_domains(arguments.get("blocked_domains"), "blocked_domains")?;
    if !allowed.is_empty() && !blocked.is_empty() {
        return Err(WebError::new(
            "'allowed_domains' and 'blocked_domains' cannot be combined: pass only one of them.",
            "conflicting_domain_filters",
        ));
    }
    let num_results = as_int(
        arguments.get("num_results"),
        limits::default_num_results(),
        limits::MAX_NUM_RESULTS,
        "num_results",
    )?;
    let mut context = as_int(
        arguments.get("context_max_characters"),
        limits::DEFAULT_CONTEXT_MAX_CHARACTERS,
        limits::MAX_CONTEXT_MAX_CHARACTERS,
        "context_max_characters",
    )?;
    context = context.max(limits::MIN_CONTEXT_MAX_CHARACTERS);
    Ok(SearchRequest {
        query: text,
        num_results,
        search_type: search_type(arguments.get("search_type"))?,
        allowed_domains: allowed,
        blocked_domains: blocked,
        context_max_characters: context,
    })
}
