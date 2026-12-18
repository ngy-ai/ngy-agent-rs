//! The global-config page's five answers, judged against the Python loaders.
//!
//! Every case gets its own in-memory database. The difference between "row absent"
//! and "row present but unreadable" is the whole subject of this page, and a shared
//! database would let a case inherit the previous one's rows.
use super::*;
use std::path::PathBuf;

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("settings.json");
    let text = std::fs::read_to_string(path).expect("fixtures/settings.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn to_json<T: Serialize + ?Sized>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).expect("serialises")
}

/// The two tables the config page reads. `models` is here because the translation
/// panel asks whether its stored id still names a model; the rest of the model
/// table (provider, token caps) is not part of that question.
fn store_with(settings: &serde_json::Map<String, serde_json::Value>) -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(
        "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL,
                                updated_at TEXT NOT NULL);
         CREATE TABLE models (model_id TEXT PRIMARY KEY, name TEXT NOT NULL,
                              provider_id TEXT NOT NULL,
                              supports_tool_calls INTEGER NOT NULL DEFAULT 1,
                              supports_image_input INTEGER NOT NULL DEFAULT 0,
                              thinking_mode INTEGER NOT NULL DEFAULT 0,
                              max_input_tokens INTEGER NOT NULL DEFAULT 0,
                              max_output_tokens INTEGER NOT NULL DEFAULT 0,
                              created_at TEXT NOT NULL, updated_at TEXT NOT NULL);",
    )
    .expect("schema");
    // The fixture's model row is the one `translation existing model` resolves;
    // every case gets it so the answer never depends on which case ran first.
    let model_id = "model-fixture-0001";
    conn.execute(
        "INSERT INTO models (model_id, name, provider_id, created_at, updated_at)
         VALUES (?1, 'fixture-translator', 'provider-fixture',
                 '2026-12-11T02:00:00+00:00', '2026-12-11T02:00:00+00:00')",
        [model_id],
    )
    .expect("model row");
    for (key, value) in settings {
        conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?)",
            rusqlite::params![
                key,
                value.as_str().unwrap_or_default(),
                "2026-12-11T02:00:00+00:00"
            ],
        )
        .expect("insert setting");
    }
    Store { conn, path: None }
}

#[test]
fn resolved_config_matches_python() {
    let fixture = fixture();
    for case in fixture["cases"].as_array().expect("cases") {
        let rows = case["settings"].as_object().expect("settings");
        let store = store_with(rows);
        // The environment is handed in, so the case pins both sides of the
        // permission-mode fallback instead of whatever this shell exports.
        let env = case["env"]["PERMISSION_MODE"].as_str();
        let got = serde_json::json!({
            "max_steps": to_json(&store.max_steps_config().expect("max_steps_config")),
            "agents_md": to_json(&store.agents_md_config().expect("agents_md_config")),
            "permission_mode": to_json(
                &store.permission_mode_config(env).expect("permission_mode_config")
            ),
            "translation": to_json(&store.translation_config().expect("translation_config")),
            "retention": to_json(&store.retention_config().expect("retention_config")),
        });
        assert_eq!(
            got,
            case["expected"],
            "{}",
            case["label"].as_str().unwrap_or("")
        );
    }
}

/// `int()` accepts whitespace and single underscores, which `str::parse` does
/// not. Both spellings are in the fixture; this pins the helper directly so a
/// regression says which rule broke instead of which panel did.
#[test]
fn integer_parsing_follows_python() {
    assert_eq!(super::settings::py_int_for_test(" 42 "), Some(42));
    assert_eq!(super::settings::py_int_for_test("1_000"), Some(1000));
    assert_eq!(super::settings::py_int_for_test("+7"), Some(7));
    assert_eq!(super::settings::py_int_for_test("-5"), Some(-5));
    assert_eq!(super::settings::py_int_for_test("_1"), None);
    assert_eq!(super::settings::py_int_for_test("1_"), None);
    assert_eq!(super::settings::py_int_for_test("1__0"), None);
    assert_eq!(super::settings::py_int_for_test("abc"), None);
    assert_eq!(super::settings::py_int_for_test(""), None);
}
