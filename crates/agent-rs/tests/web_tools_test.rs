//! Pure web-tool fixture tests: URL rules, HTML conversion, search argument
//! validation, hit normalization, rendering, DuckDuckGo parsing, content
//! extraction and the network permission payload, all replayed from the real
//! Python functions in `fixtures/web_tools.json`.

use std::sync::Arc;

use agent_rs::events::{EventEmitter, VecSink};
use agent_rs::tools::web_fetch::extract::extract_content;
use agent_rs::tools::web_fetch::fetch::FetchedPage;
use agent_rs::tools::web_fetch::html_text::html_to_text;
use agent_rs::tools::web_search::duckduckgo::{looks_like_challenge, parse_results, unwrap};
use agent_rs::tools::web_search::hits::SearchHit;
use agent_rs::tools::web_search::query::parse_request;
use agent_rs::tools::web_search::render::render_results;
use agent_rs::tools::{PermissionMode, ToolEnv, ToolRegistry};
use agent_rs::web_urls::parse_url;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/web_tools.json")).expect("web fixture")
}

fn object(value: &Value) -> Map<String, Value> {
    value.as_object().cloned().expect("arguments object")
}

#[test]
fn url_cases_match_the_source() {
    let fixture = fixture();
    for case in fixture["url_cases"].as_array().expect("url cases") {
        let input = &case["input"];
        let got = match parse_url(input) {
            Ok(target) => {
                let mut map = Map::new();
                map.insert("ok".to_string(), json!(true));
                map.insert("url".to_string(), json!(target.url));
                map.insert("scheme".to_string(), json!(target.scheme));
                map.insert("host".to_string(), json!(target.host));
                map.insert("authority".to_string(), json!(target.authority));
                map.insert("origin".to_string(), json!(target.origin()));
                Value::Object(map)
            }
            Err(error) => {
                let mut map = Map::new();
                map.insert("error".to_string(), error.to_dict());
                Value::Object(map)
            }
        };
        assert_eq!(got, case["expected"], "url case {input}");
    }
}

#[test]
fn html_cases_match_the_source() {
    let fixture = fixture();
    for case in fixture["html_cases"].as_array().expect("html cases") {
        let label = case["label"].as_str().expect("label");
        let markup = case["markup"].as_str().expect("markup");
        let base_url = case["base_url"].as_str().unwrap_or("");
        let page = html_to_text(markup, base_url);
        assert_eq!(page.text, case["expected"]["text"], "{label}: text");
        assert_eq!(page.title, case["expected"]["title"], "{label}: title");
    }
}

#[test]
fn query_cases_match_the_source() {
    let fixture = fixture();
    for case in fixture["query_cases"].as_array().expect("query cases") {
        let label = case["label"].as_str().expect("label");
        let args = object(&case["args"]);
        let got = match parse_request(&args) {
            Ok(request) => {
                let mut map = Map::new();
                map.insert("query".to_string(), json!(request.query));
                map.insert("num_results".to_string(), json!(request.num_results));
                map.insert("search_type".to_string(), json!(request.search_type));
                map.insert(
                    "allowed_domains".to_string(),
                    json!(request.allowed_domains),
                );
                map.insert(
                    "blocked_domains".to_string(),
                    json!(request.blocked_domains),
                );
                map.insert(
                    "context_max_characters".to_string(),
                    json!(request.context_max_characters),
                );
                let mut outer = Map::new();
                outer.insert("request".to_string(), Value::Object(map));
                Value::Object(outer)
            }
            Err(error) => {
                let mut outer = Map::new();
                outer.insert("error".to_string(), error.to_dict());
                Value::Object(outer)
            }
        };
        assert_eq!(got, case["expected"], "{label}");
    }
}

#[test]
fn hit_cases_match_the_source() {
    let fixture = fixture();
    for case in fixture["hit_cases"].as_array().expect("hit cases") {
        let hit = SearchHit::build(
            Some(&case["title"]),
            Some(&case["url"]),
            Some(&case["snippet"]),
        );
        let got = hit.map(|item| item.to_value()).unwrap_or(Value::Null);
        assert_eq!(got, case["expected"], "{}", case["label"]);
    }
}

#[test]
fn render_cases_match_the_source() {
    let fixture = fixture();
    for case in fixture["render_cases"].as_array().expect("render cases") {
        let hits: Vec<SearchHit> = case["hits"]
            .as_array()
            .expect("hits")
            .iter()
            .map(|hit| SearchHit {
                title: hit["title"].as_str().unwrap_or("").to_string(),
                url: hit["url"].as_str().unwrap_or("").to_string(),
                snippet: hit["snippet"].as_str().unwrap_or("").to_string(),
            })
            .collect();
        let rendered = render_results(
            case["query"].as_str().unwrap_or(""),
            case["provider"].as_str().unwrap_or(""),
            &hits,
            case["max_characters"].as_i64().unwrap_or(0),
        );
        let mut got = Map::new();
        got.insert("content".to_string(), json!(rendered.content));
        got.insert(
            "hits".to_string(),
            Value::Array(rendered.hits.iter().map(SearchHit::to_value).collect()),
        );
        got.insert("dropped".to_string(), json!(rendered.dropped));
        assert_eq!(Value::Object(got), case["expected"], "{}", case["label"]);
    }
}

#[test]
fn duckduckgo_cases_match_the_source() {
    let fixture = fixture();
    let duck = &fixture["duckduckgo"];
    for case in duck["parse_cases"].as_array().expect("parse cases") {
        let markup = case["markup"].as_str().expect("markup");
        let hits = parse_results(markup);
        assert_eq!(
            Value::Array(hits.iter().map(SearchHit::to_value).collect()),
            case["expected"]["hits"],
            "{}: hits",
            case["label"]
        );
        assert_eq!(
            looks_like_challenge(markup),
            case["expected"]["challenge"].as_bool().expect("challenge"),
            "{}: challenge",
            case["label"]
        );
    }
    for case in duck["unwrap_cases"].as_array().expect("unwrap cases") {
        let href = case["href"].as_str().expect("href");
        assert_eq!(unwrap(href), case["expected"], "href {href}");
    }
}

#[test]
fn extract_cases_match_the_source() {
    let fixture = fixture();
    for case in fixture["extract_cases"].as_array().expect("extract cases") {
        let body = STANDARD
            .decode(case["body_b64"].as_str().expect("body"))
            .expect("base64 body");
        let url = case["url"].as_str().expect("url").to_string();
        let title = case["page_title"].as_str().unwrap_or("").to_string();
        let page = FetchedPage {
            requested_url: url.clone(),
            url,
            status: 200,
            reason: "OK".to_string(),
            content_type: case["content_type"].as_str().unwrap_or("").to_string(),
            body,
            body_truncated: false,
            elapsed_ms: 0,
            redirects: 0,
            redirect_to: None,
            title: title.clone(),
            provider: if title.is_empty() {
                "builtin".to_string()
            } else {
                "deepseek".to_string()
            },
        };
        let extracted = extract_content(&page);
        let mut got = Map::new();
        got.insert("kind".to_string(), json!(extracted.kind));
        got.insert("text".to_string(), json!(extracted.text));
        got.insert("title".to_string(), json!(extracted.title));
        got.insert("media_type".to_string(), json!(extracted.media_type));
        got.insert("encoding".to_string(), json!(extracted.encoding));
        assert_eq!(Value::Object(got), case["expected"], "{}", case["label"]);
    }
}

#[test]
fn network_permission_payloads_match_the_source() {
    let fixture = fixture();
    for case in fixture["permission_cases"]
        .as_array()
        .expect("permission cases")
    {
        let tool = case["tool"].as_str().expect("tool");
        let args = object(&case["args"]);
        let env = Arc::new(ToolEnv::new(None, PermissionMode::Ask));
        let registry =
            ToolRegistry::new(env, vec!["web_search".to_string(), "web_fetch".to_string()]);
        let sink = Arc::new(VecSink::new());
        let emitter = EventEmitter::new(Some("task-1".to_string()), Some(sink.clone()));
        let _ = registry.execute_tool(tool, &args, &emitter);
        let request = sink
            .snapshot()
            .into_iter()
            .find(|event| event.category == "permission_request")
            .map(|event| {
                let mut data: Value = serde_json::from_str(&event.data).expect("request data");
                if let Value::Object(map) = &mut data {
                    map.remove("request_id");
                    map.remove("created_at");
                    map.remove("timeout_seconds");
                }
                data
            });
        let expected = if case["expected"].is_null() {
            None
        } else {
            Some(case["expected"].clone())
        };
        assert_eq!(request, expected, "{}", case["label"]);
    }
}
