//! The five global-config **writes**, judged against the real routes.
//!
//! `settings_fixture` pins what the loaders say about a given row; this pins what the
//! setters are willing to put there. The two halves fail differently: a read port that
//! gets `source` wrong shows the wrong badge, while a write port that gets a bound
//! wrong stores a value the next task will obey.
//!
//! Three layers can refuse a write in the source, and the fixture records all of them
//! (see `gen_settings_write.py`). This test compares what a port can compare: the
//! **status** for every case, the route's own sentence for the 400s, and for the
//! accepted cases the response, the row text and what the loaders answer afterwards.
//! A 422's message is pydantic's English — replicating it would be theatre, so the
//! test only pins that the value is refused.
use super::*;
use std::path::PathBuf;

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("settings_write.json");
    let text = std::fs::read_to_string(path).expect("fixtures/settings_write.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// A fresh empty database plus the one model the translation cases name.
///
/// Fresh because every case writes: a shared database would let case 3 see case
/// 2's row and the "nothing stored" starting point would stop being true.
fn store() -> Store {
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
    conn.execute(
        "INSERT INTO models (model_id, name, provider_id, created_at, updated_at)
         VALUES ('model-fixture-0001', 'fixture-translator', 'provider-fixture',
                 '2026-12-11T02:00:00+00:00', '2026-12-11T02:00:00+00:00')",
        [],
    )
    .expect("model row");
    Store { conn, path: None }
}

fn rows(store: &Store) -> serde_json::Value {
    let mut statement = store
        .conn
        .prepare("SELECT key, value FROM settings ORDER BY key")
        .expect("prepare");
    let mut map = serde_json::Map::new();
    let mut rows = statement.query([]).expect("query");
    while let Some(row) = rows.next().expect("next") {
        let key: String = row.get(0).expect("key");
        let value: String = row.get(1).expect("value");
        map.insert(key, serde_json::Value::String(value));
    }
    serde_json::Value::Object(map)
}

fn after(store: &Store) -> serde_json::Value {
    serde_json::json!({
        "max_steps": store.max_steps_config().expect("max_steps_config"),
        "agents_md": store.agents_md_config().expect("agents_md_config"),
        "permission_mode": store
            .permission_mode_config(None)
            .expect("permission_mode_config"),
        "translation": store.translation_config().expect("translation_config"),
        "retention": store.retention_config().expect("retention_config"),
    })
}

/// pydantic's decoding of an `int` field, for the three shapes the fixture sends.
///
/// `true` becomes 1 and `"7"` becomes 7 because the source's request model accepts
/// both; `3.5` and a missing field are refused. None of this is business logic, so
/// it lives in the test — the setters only ever see a real integer.
fn decode_int(request: &serde_json::Value, key: &str) -> Result<i64, ConfigWriteError> {
    let missing = || ConfigWriteError::Invalid("Field required".to_string());
    match request.get(key) {
        None | Some(serde_json::Value::Null) => Err(missing()),
        Some(serde_json::Value::Bool(flag)) => Ok(i64::from(*flag)),
        Some(serde_json::Value::Number(number)) => number.as_i64().ok_or_else(|| {
            ConfigWriteError::Invalid(
                "Input should be a valid integer, got a number with a fractional part".to_string(),
            )
        }),
        Some(serde_json::Value::String(text)) => parse_int_input(text),
        Some(_) => Err(missing()),
    }
}

/// pydantic's decoding of a `bool` field: the JSON boolean, or the two strings it
/// is willing to read as one. `"false"` is `false` in the source (see the
/// `agents md enabled as a string` case), so it has to be here too.
fn decode_bool(request: &serde_json::Value, key: &str) -> Result<bool, ConfigWriteError> {
    match request.get(key) {
        Some(serde_json::Value::Bool(flag)) => Ok(*flag),
        Some(serde_json::Value::String(text)) => match text.trim().to_lowercase().as_str() {
            "true" | "1" => Ok(true),
            "false" | "0" => Ok(false),
            _ => Err(ConfigWriteError::Invalid(
                "Input should be a valid boolean".to_string(),
            )),
        },
        _ => Err(ConfigWriteError::Invalid("Field required".to_string())),
    }
}

/// `TranslationConfigRequest.model_id` defaults to `""`, so a missing key is the
/// documented way to turn translation off rather than an error; `null` is not.
fn decode_model_id(request: &serde_json::Value) -> Result<String, ConfigWriteError> {
    match request.get("model_id") {
        None => Ok(String::new()),
        Some(serde_json::Value::String(text)) => Ok(text.clone()),
        _ => Err(ConfigWriteError::Invalid(
            "Input should be a valid string".to_string(),
        )),
    }
}

fn dispatch(
    store: &Store,
    case: &serde_json::Value,
) -> Result<serde_json::Value, ConfigWriteError> {
    let request = &case["request"];
    let response = match case["path"].as_str().expect("path") {
        "/api/admin/retention" => {
            let mut value = serde_json::to_value(
                store.set_retention_days(decode_int(request, "retention_days")?)?,
            )
            .expect("serialises");
            // The route reports the inline purge it did not run. The port has no
            // sweep to report on, so the field is the response's, not the store's.
            value["removed_tasks"] = serde_json::json!(0);
            value
        }
        "/api/admin/max-steps" => {
            serde_json::to_value(store.set_max_steps(decode_int(request, "max_steps")?)?)
                .expect("serialises")
        }
        "/api/admin/agents-md" => serde_json::to_value(store.set_agents_md(
            decode_bool(request, "enabled")?,
            decode_int(request, "max_bytes")?,
        )?)
        .expect("serialises"),
        "/api/admin/permission-mode" => {
            let mode = request["mode"]
                .as_str()
                .ok_or_else(|| ConfigWriteError::Invalid("Field required".to_string()))?;
            serde_json::to_value(store.set_permission_mode(mode)?).expect("serialises")
        }
        "/api/admin/translation" => {
            serde_json::to_value(store.set_translation_model(&decode_model_id(request)?)?)
                .expect("serialises")
        }
        other => panic!("fixture names a route this test does not know: {other}"),
    };
    Ok(response)
}

#[test]
fn config_writes_match_python() {
    let fixture = fixture();
    for case in fixture["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().unwrap_or("");
        let store = store();
        let outcome = dispatch(&store, case);
        let status = case["status"].as_u64().expect("status") as u16;
        match status {
            200 => {
                let response = outcome
                    .unwrap_or_else(|error| panic!("{label}: expected acceptance, got {error:?}"));
                assert_eq!(response, case["response"], "{label}");
                assert_eq!(rows(&store), case["rows"], "{label}");
                assert_eq!(after(&store), case["after"], "{label}");
            }
            other => {
                let error = outcome
                    .err()
                    .unwrap_or_else(|| panic!("{label}: expected a refusal"));
                assert_eq!(error.status(), other, "{label}: {error:?}");
                // Only the route's own sentence is worth copying. A 422 is the
                // schema's English, and the page prints a sentence of its own.
                if other == 400 {
                    assert_eq!(
                        error.detail(),
                        case["detail"].as_str().expect("detail"),
                        "{label}"
                    );
                }
            }
        }
    }
}

/// The one rule `set_max_steps` must not quietly fix: a value over the cap is
/// refused, not clamped to the cap. The source clamps after pydantic has already
/// rejected the value, so its clamp is unreachable — a port that clamps here would
/// accept a typo the web page rejects, and store a number nobody asked for.
#[test]
fn steps_over_the_cap_are_refused_not_clamped() {
    let store = store();
    let error = store.set_max_steps(50_000).expect_err("refused");
    assert_eq!(error.status(), 422);
    assert_eq!(
        store.max_steps_config().expect("read").max_steps,
        DEFAULT_MAX_STEPS
    );
}

/// Text from an entry field: the whitespace pydantic ignores is ignored, and the
/// two spellings it does not accept are not accepted here either.
#[test]
fn entry_text_decoding_follows_the_schema() {
    assert_eq!(parse_int_input(" 42 ").expect("plain"), 42);
    assert_eq!(parse_int_input("+7").expect("signed"), 7);
    assert_eq!(parse_int_input("-5").expect("negative"), -5);
    assert!(parse_int_input("1_000").is_err());
    assert!(parse_int_input("3.5").is_err());
    assert!(parse_int_input("").is_err());
}
