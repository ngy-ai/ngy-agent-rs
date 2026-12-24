//! The tools page's two network backends, judged against the Python loaders.
//!
//! Every case gets its own in-memory database, for the same reason the config page's
//! cases do: the whole subject is the difference between "no row" and "a row nobody
//! can read", and a shared database would let a case inherit the previous one's row.
//!
//! The environment comes from the fixture, not from this process: `WEB_SEARCH_*` and
//! `WEB_FETCH_*` are the other half of every answer, and a shell that happens to
//! export them must not change what the test checks.
use super::*;
use std::path::PathBuf;

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("web_backends.json");
    let text = std::fs::read_to_string(path).expect("fixtures/web_backends.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn env_from(case: &serde_json::Value, prefix: &str) -> (String, String, String) {
    let get = |suffix: &str| {
        case["env"][format!("{prefix}_{suffix}")]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    (get("PROVIDER"), get("API_KEY"), get("BASE_URL"))
}

/// A settings table with exactly this case's rows. `value` is `TEXT NOT NULL`, so
/// the rows are inserted as text — including the broken JSON and the bare numbers
/// the setters would never write.
fn store_with(settings: &serde_json::Map<String, serde_json::Value>) -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(
        "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL,
                                updated_at TEXT NOT NULL);",
    )
    .expect("schema");
    for (key, value) in settings {
        let text = match value {
            serde_json::Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?)",
            rusqlite::params![key, text, "2026-12-11T03:00:00+00:00"],
        )
        .expect("insert setting");
    }
    Store { conn, path: None }
}

/// The table the page offers is the table the loader accepts: an id missing here
/// is an id the loader silently downgrades, so the two lists have to agree.
#[test]
fn provider_tables_match_python() {
    let fixture = fixture();
    for (side, table, default) in [
        ("search", &SEARCH_PROVIDERS[..], DEFAULT_SEARCH_PROVIDER),
        ("fetch", &FETCH_PROVIDERS[..], DEFAULT_FETCH_PROVIDER),
    ] {
        let recorded = &fixture[side];
        let supported: Vec<&str> = recorded["supported"]
            .as_array()
            .expect("supported")
            .iter()
            .map(|name| name.as_str().expect("name"))
            .collect();
        let names: Vec<&str> = table.iter().map(|spec| spec.name).collect();
        assert_eq!(names, supported, "{side} provider order");
        for spec in table {
            let entry = recorded["providers"]
                .as_array()
                .expect("providers")
                .iter()
                .find(|entry| entry["name"] == spec.name)
                .unwrap_or_else(|| panic!("{side}: {} is not recorded", spec.name));
            assert_eq!(entry["endpoint"], spec.endpoint, "{side}: {}", spec.name);
            assert_eq!(entry["needs_key"], spec.needs_key, "{side}: {}", spec.name);
        }
        assert_eq!(recorded["default_provider"], default, "{side} default");
    }
}

#[test]
fn resolved_backends_match_python() {
    let fixture = fixture();
    for case in fixture["cases"].as_array().expect("cases") {
        let rows = case["settings"].as_object().expect("settings");
        let store = store_with(rows);

        let (provider, key, base) = env_from(case, "WEB_SEARCH");
        let search = store
            .web_search_config(&WebEnv {
                provider: Some(&provider),
                api_key: Some(&key),
                base_url: Some(&base),
            })
            .expect("web_search_config");
        let (provider, key, base) = env_from(case, "WEB_FETCH");
        let fetch = store
            .web_fetch_config(&WebEnv {
                provider: Some(&provider),
                api_key: Some(&key),
                base_url: Some(&base),
            })
            .expect("web_fetch_config");

        let got = serde_json::json!({
            "search": serde_json::to_value(&search).expect("serialises"),
            "fetch": serde_json::to_value(&fetch).expect("serialises"),
        });
        assert_eq!(
            got,
            case["expected"],
            "{}",
            case["label"].as_str().unwrap_or("")
        );
    }
}

/// An alias reaches the answer as its canonical id in both places it can appear,
/// which is the whole reason `canonical_provider` exists.
#[test]
fn aliases_resolve_to_one_id() {
    assert_eq!(canonical_provider(" DeepSearch "), "deepseek");
    assert_eq!(canonical_provider("DEEPSEEK"), "deepseek");
    assert_eq!(canonical_provider("serpapi"), "serpapi");
    assert_eq!(canonical_provider("   "), "");
}

/// The write route: validation messages, canonicalisation, trimming and the row
/// the next loader read returns. One fresh store per case, so a rejected write
/// can be checked for having stored nothing.
#[test]
fn writes_match_python() {
    let fixture = fixture();
    for case in fixture["write_cases"].as_array().expect("write_cases") {
        let label = case["label"].as_str().unwrap_or("");
        let kind = case["kind"].as_str().expect("kind");
        let provider = case["provider"].as_str().expect("provider");
        let api_key = case["api_key"].as_str().expect("api_key");
        let base_url = case["base_url"].as_str().expect("base_url");
        let expected = &case["expected"];
        let store = store_with(&serde_json::Map::new());
        let key = if kind == "search" {
            WEB_SEARCH_CONFIG_KEY
        } else {
            WEB_FETCH_CONFIG_KEY
        };
        let result = if kind == "search" {
            store.set_web_search_config(provider, api_key, base_url)
        } else {
            store.set_web_fetch_config(provider, api_key, base_url)
        };
        if expected["ok"].as_bool().expect("ok") {
            let config = result.unwrap_or_else(|error| panic!("{label}: {error}"));
            assert_eq!(
                serde_json::to_value(&config).expect("serialises"),
                expected["expected"],
                "{label}"
            );
            let loaded = if kind == "search" {
                serde_json::to_value(
                    store
                        .web_search_config(&WebEnv::default())
                        .expect("web_search_config"),
                )
                .expect("serialises")
            } else {
                serde_json::to_value(
                    store
                        .web_fetch_config(&WebEnv::default())
                        .expect("web_fetch_config"),
                )
                .expect("serialises")
            };
            assert_eq!(loaded, expected["expected"], "{label}: loader read back");
        } else {
            let error = result.expect_err(label);
            assert_eq!(
                error.status(),
                expected["status"].as_u64().expect("status") as u16,
                "{label}: status"
            );
            assert_eq!(
                error.detail(),
                expected["detail"].as_str().expect("detail"),
                "{label}: detail"
            );
            assert!(
                store.json_setting(key).expect("settings read").is_none(),
                "{label}: a rejected write must not store a row"
            );
        }
    }
}

/// The Pydantic schema's `max_length=1024` answers 422 before the route; the port
/// carries the same bound. A rejected write must also leave an earlier row alone.
#[test]
fn overlong_endpoint_is_invalid_and_keeps_the_previous_row() {
    let store = store_with(&serde_json::Map::new());
    let saved = store
        .set_web_search_config("tavily", "k", "https://gateway.example/search")
        .expect("first write");
    assert_eq!(saved.provider, "tavily");

    let long = format!("https://gateway.example/{}", "a".repeat(1024));
    let error = store
        .set_web_search_config("tavily", "k", &long)
        .expect_err("overlong endpoint");
    assert_eq!(error.status(), 422);
    let loaded = store
        .web_search_config(&WebEnv::default())
        .expect("web_search_config");
    assert_eq!(loaded.provider, "tavily");
    assert_eq!(loaded.base_url, "https://gateway.example/search");
}
