//! The skills page's configuration half. The fixture's rows were written through the
//! real `_set_setting` and read back through the real `get_skills_roots`, so the
//! cases pin the three shapes: a JSON list, the legacy single-path row, and the
//! several ways a row falls through to "never saved". The file scan is `skill-rs`,
//! tested against the same fixture's trees.
use super::*;
use std::path::PathBuf;

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("skills.json");
    let text = std::fs::read_to_string(path).expect("fixtures/skills.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// One settings table per case: the legacy fallback only runs when the JSON row is
/// absent or unreadable, so the rows have to be the only ones in the database.
fn store_with(rows: &serde_json::Map<String, serde_json::Value>) -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT, updated_at TEXT)")
        .expect("settings schema");
    for (key, value) in rows {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?, ?)",
            rusqlite::params![key, value.as_str().unwrap_or_default()],
        )
        .expect("insert setting");
    }
    Store { conn, path: None }
}

#[test]
fn stored_roots_match_python() {
    let fixture = fixture();
    for case in fixture["store_cases"].as_array().expect("cases") {
        let rows = case["settings"].as_object().expect("settings");
        let store = store_with(rows);
        let got = store
            .stored_skill_roots()
            .expect("stored_skill_roots")
            .map(|roots| serde_json::to_value(roots).expect("serialises"));
        let got = got.unwrap_or(serde_json::Value::Null);
        assert_eq!(
            got,
            case["expected"],
            "{}",
            case["label"].as_str().unwrap_or("")
        );
    }
}

/// The production rows are one of the cases above, recorded last, so the port is
/// judged against the shape this installation really stores rather than only
/// against hand-written ones.
#[test]
fn production_rows_are_a_case() {
    let fixture = fixture();
    let cases = fixture["store_cases"].as_array().expect("cases");
    let production = cases
        .iter()
        .find(|case| case["label"] == "production rows")
        .expect("the production case is recorded");
    assert!(production["expected"].is_array());
}
