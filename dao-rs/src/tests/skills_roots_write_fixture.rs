//! The skills-root write, judged against the real route.
//!
//! Four of the fixture's refusals never reach the route: pydantic refuses the shape
//! before the coroutine runs. The port has one function, so the test rebuilds that
//! layer here, and what it then checks is the part the port owns — which layer each
//! refusal belongs to (422 or 400), what an accepted list leaves in the row
//! character for character, and what the reader answers afterwards.
use super::*;
use std::path::PathBuf;

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("skills_roots_write.json");
    let text = std::fs::read_to_string(path).expect("fixtures/skills_roots_write.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT, updated_at TEXT)")
        .expect("settings schema");
    Store { conn, path: None }
}

/// `SkillsRootsUpdateRequest` as the route receives it: the shape checks pydantic
/// does before the coroutine. The two path bounds are repeated in the dao (see
/// `set_skill_roots`), so the same input is refused at the same layer from either
/// side.
///
/// A complaint about an element (`fields == ["0"]` in the fixture) has no index
/// here — there is no per-element path in this API — so it is reported as a
/// complaint about the list.
fn request_of(body: &serde_json::Value) -> Result<Vec<SkillRoot>, &'static str> {
    let roots = match body.get("roots") {
        // `default_factory=list`.
        None => return Ok(Vec::new()),
        Some(serde_json::Value::Array(items)) => items,
        Some(_) => return Err("roots"),
    };
    let mut out = Vec::new();
    for item in roots {
        let Some(item) = item.as_object() else {
            return Err("roots");
        };
        let Some(path) = item.get("path").and_then(serde_json::Value::as_str) else {
            return Err("path");
        };
        if path.is_empty() || path.chars().count() > MAX_SKILL_ROOT_CHARS {
            return Err("path");
        }
        // pydantic's lax mode: a missing flag is false, `"yes"` and `1` are true.
        let is_default = match item.get("is_default") {
            None => false,
            Some(serde_json::Value::Bool(flag)) => *flag,
            Some(serde_json::Value::Number(number)) => number.as_i64() == Some(1),
            Some(serde_json::Value::String(text)) => !matches!(
                text.to_ascii_lowercase().as_str(),
                "0" | "off" | "f" | "false" | "n" | "no"
            ),
            Some(other) => panic!("unhandled is_default {other:?}"),
        };
        out.push(SkillRoot {
            path: path.to_string(),
            is_default,
        });
    }
    Ok(out)
}

/// `resolve_skills_root`: the marked entry, else the first.
fn default_root(roots: &[SkillRoot]) -> String {
    roots
        .iter()
        .find(|root| root.is_default)
        .or_else(|| roots.first())
        .map(|root| root.path.clone())
        .unwrap_or_default()
}

/// Every `settings` row whose key mentions skills, as text — the legacy row is
/// recorded because a write must leave it exactly where it was.
fn skills_rows(store: &Store) -> serde_json::Value {
    let mut stmt = store
        .conn
        .prepare("SELECT key, value FROM settings WHERE key LIKE '%skills%' ORDER BY key")
        .expect("prepare");
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .expect("query");
    let mut recorded = serde_json::Map::new();
    for row in rows {
        let (key, value) = row.expect("row");
        recorded.insert(key, serde_json::Value::String(value));
    }
    serde_json::Value::Object(recorded)
}

#[test]
fn skills_root_writes_match_the_route() {
    let data = fixture();
    let mut checked = 0;
    for case in data["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().unwrap_or("");
        let store = store();
        if let Some(legacy) = case["legacy"].as_str() {
            store
                .conn
                .execute(
                    "INSERT INTO settings (key, value, updated_at)
                     VALUES ('skills_root', ?1, '2026-12-11T04:00:00.000000+00:00')",
                    rusqlite::params![legacy],
                )
                .expect("legacy row");
        }
        let expected_ok = case["ok"].as_bool().unwrap_or(false);
        let expected_status = case["status"].as_u64().unwrap_or(0) as u16;

        let outcome = match request_of(&case["request"]) {
            Err(field) => Err(SkillRootsError::Invalid(field)),
            Ok(roots) => store.set_skill_roots(&roots),
        };

        match outcome {
            Ok(roots) => {
                assert!(expected_ok, "{label}: unexpected success");
                assert_eq!(
                    serde_json::to_value(&roots).expect("serialises"),
                    case["response"]["skills_roots"],
                    "{label}: response list"
                );
                assert_eq!(
                    default_root(&roots),
                    case["response"]["skills_root"].as_str().unwrap_or(""),
                    "{label}: default root"
                );
                assert_eq!(
                    "database",
                    case["response"]["skills_root_source"]
                        .as_str()
                        .unwrap_or(""),
                    "{label}: source"
                );
                let reloaded = match store.stored_skill_roots().expect("read back") {
                    None => serde_json::Value::Null,
                    Some(roots) => serde_json::to_value(roots).expect("serialises"),
                };
                assert_eq!(reloaded, case["reloaded"], "{label}: read back");
            }
            Err(error) => {
                assert!(!expected_ok, "{label}: unexpected refusal: {error}");
                assert_eq!(
                    i64::from(error.status()),
                    i64::from(expected_status),
                    "{label}: status"
                );
                if error.status() == 422 {
                    let field = match &error {
                        SkillRootsError::Invalid(field) => *field,
                        other => panic!("{label}: expected a 422, got {other:?}"),
                    };
                    let fields: Vec<&str> = case["fields"]
                        .as_array()
                        .expect("fields")
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .collect();
                    // pydantic names the element's index when the element itself
                    // is wrong; that has no spelling in this API.
                    let expected = if fields.as_slice() == ["path"] {
                        "path"
                    } else {
                        "roots"
                    };
                    assert_eq!(field, expected, "{label}: refused field");
                } else {
                    assert_eq!(
                        error.detail(),
                        case["detail"].as_str().unwrap_or(""),
                        "{label}: detail"
                    );
                }
            }
        }

        assert_eq!(
            skills_rows(&store),
            case["settings"],
            "{label}: settings rows"
        );
        checked += 1;
    }
    assert_eq!(checked, 29, "every fixture case ran");
}

/// The two copies of `normalize_roots`, fed the same paths. One lives here
/// because the write needs it; the other in `skill-rs`, which owns the scan.
/// Neither crate may depend on the other for it, so this is what keeps them
/// from drifting.
#[test]
fn both_normalize_copies_agree() {
    let cases: [&[(&str, bool)]; 11] = [
        &[],
        &[("E:/skills", false)],
        &[("  E:/skills  ", false)],
        &[("E:/a", false), ("E:/b", false)],
        &[("E:/a", true), ("E:/b", true)],
        &[("E:/Skills", false), ("e:/skills", true)],
        &[("E:/skills", false), ("E://skills//", true)],
        &[("E:/skills", false), ("E:/skills/.", false)],
        &[(" ", false), ("E:/a", false), ("E:/b", true)],
        &[("E:/..", false), ("E:/a/../b", false)],
        &[("C:", false), ("c://", true)],
    ];
    for case in cases {
        let mine: Vec<SkillRoot> = case
            .iter()
            .map(|(path, is_default)| SkillRoot {
                path: path.to_string(),
                is_default: *is_default,
            })
            .collect();
        let theirs: Vec<skill_rs::SkillRoot> = case
            .iter()
            .map(|(path, is_default)| skill_rs::SkillRoot {
                path: path.to_string(),
                is_default: *is_default,
            })
            .collect();
        let left: Vec<(String, bool)> = crate::skills::normalize_roots(&mine)
            .into_iter()
            .map(|root| (root.path, root.is_default))
            .collect();
        let right: Vec<(String, bool)> = skill_rs::normalize_roots(&theirs)
            .into_iter()
            .map(|root| (root.path, root.is_default))
            .collect();
        assert_eq!(left, right, "{case:?}");
    }
}
