//! Event-log filter and search replay, from `event_filter.json`
//! (`dao-rs/fixtures/gen_event_filter.mjs`, which runs the real JS module).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use dao_rs::EventMeta;
use serde_json::{Value, json};

use crate::events::{
    build_event_search_text, collect_event_categories, filter_events, normalize_category,
    normalize_query,
};

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("dao-rs/fixtures/event_filter.json");
    let text = std::fs::read_to_string(&path).expect("event_filter.json");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn events_from(value: &Value) -> Vec<EventMeta> {
    value["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|event| EventMeta {
            event_id: event["event_id"].as_str().expect("id").to_string(),
            task_id: "task".to_string(),
            timestamp: "2026-01-01T00:00:00+00:00".to_string(),
            category: event["category"].as_str().unwrap_or_default().to_string(),
            title: event["title"].as_str().unwrap_or_default().to_string(),
            source: "agent".to_string(),
            collapsed: true,
        })
        .collect()
}

#[test]
fn normalization_matches_the_source() {
    let data = fixture();
    for case in data["normalize_category"].as_array().expect("cases") {
        let input = case["input"].as_str().unwrap_or_default();
        assert_eq!(
            normalize_category(input),
            case["expected"].as_str().expect("expected"),
            "normalizeCategory({:?})",
            case["input"]
        );
    }
    for case in data["normalize_query"].as_array().expect("cases") {
        let input = case["input"].as_str().unwrap_or_default();
        assert_eq!(
            normalize_query(input),
            case["expected"].as_str().expect("expected"),
            "normalizeQuery({input:?})"
        );
    }
}

#[test]
fn search_index_matches_the_source() {
    let data = fixture();
    for event in data["events"].as_array().expect("events") {
        let id = event["event_id"].as_str().expect("id");
        let actual = build_event_search_text(
            event["title"].as_str().unwrap_or_default(),
            event["category"].as_str().unwrap_or_default(),
            event.get("data"),
        );
        assert_eq!(
            json!(actual),
            data["index"][id],
            "search text for {id}"
        );
    }
}

#[test]
fn category_counts_follow_the_log_order() {
    let data = fixture();
    let events = events_from(&data);
    let actual: Vec<Value> = collect_event_categories(&events)
        .into_iter()
        .map(|item| json!({"category": item.category, "count": item.count}))
        .collect();
    assert_eq!(json!(actual), data["categories"]);
}

#[test]
fn filter_cases_match_the_source() {
    let data = fixture();
    let events = events_from(&data);
    let mut index: HashMap<String, String> = HashMap::new();
    for event in data["events"].as_array().expect("events") {
        let id = event["event_id"].as_str().expect("id");
        index.insert(
            id.to_string(),
            build_event_search_text(
                event["title"].as_str().unwrap_or_default(),
                event["category"].as_str().unwrap_or_default(),
                event.get("data"),
            ),
        );
    }
    for case in data["filter"].as_array().expect("filter cases") {
        let selected: HashSet<String> = case["categories"]
            .as_array()
            .expect("categories")
            .iter()
            .map(|value| value.as_str().unwrap_or_default().to_string())
            .collect();
        let query = case["query"].as_str().unwrap_or_default();
        let ids: Vec<String> = filter_events(&events, &selected, query, &index)
            .into_iter()
            .map(|event| event.event_id.clone())
            .collect();
        assert_eq!(json!(ids), case["ids"], "filter {case}");
    }
}
