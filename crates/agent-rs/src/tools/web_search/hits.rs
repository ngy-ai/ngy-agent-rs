//! The one shape every search backend reduces to, from
//! `agent/tools/web_search/hits.py`.

use serde_json::{Map, Value, json};

use crate::jsonutil::truthy;
use crate::tools::web_search::limits::{MAX_SNIPPET_CHARS, MAX_TITLE_CHARS};
use pycompat::str_of;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

pub fn py_text_or_empty(value: Option<&Value>) -> String {
    match value {
        Some(item) if truthy(item) => str_of(item),
        _ => String::new(),
    }
}

pub fn clean_field(value: Option<&Value>, limit: usize) -> String {
    let text = py_text_or_empty(value)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() <= limit {
        return text;
    }
    let head: String = text.chars().take(limit.saturating_sub(1)).collect();
    format!("{}…", head.trim_end())
}

impl SearchHit {
    pub fn build(
        title: Option<&Value>,
        url: Option<&Value>,
        snippet: Option<&Value>,
    ) -> Option<Self> {
        let target = py_text_or_empty(url).trim().to_string();
        if !(target.starts_with("http://") || target.starts_with("https://")) {
            return None;
        }
        let title = clean_field(title, MAX_TITLE_CHARS);
        Some(Self {
            title: if title.is_empty() {
                target.clone()
            } else {
                title
            },
            url: target,
            snippet: clean_field(snippet, MAX_SNIPPET_CHARS),
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("title".to_string(), json!(self.title));
        map.insert("url".to_string(), json!(self.url));
        map.insert("snippet".to_string(), json!(self.snippet));
        Value::Object(map)
    }
}
