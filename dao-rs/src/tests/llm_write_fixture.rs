//! ixtures/llm_write.json: providers and models, replayed through the write path.

use super::*;
use crate::llm::{LlmWriteError, ModelInput, ModelPatch, ProviderInput, ProviderPatch};
use serde_json::{Value, json};
use std::path::PathBuf;

const SCHEMA: &str = "
    CREATE TABLE providers (
        provider_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        protocol TEXT NOT NULL,
        base_url TEXT NOT NULL DEFAULT '',
        api_key TEXT NOT NULL DEFAULT '',
        rpm_limit INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE models (
        model_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        provider_id TEXT NOT NULL,
        supports_tool_calls INTEGER NOT NULL DEFAULT 1,
        supports_image_input INTEGER NOT NULL DEFAULT 0,
        thinking_mode INTEGER NOT NULL DEFAULT 0,
        max_input_tokens INTEGER NOT NULL DEFAULT 0,
        max_output_tokens INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

const MISSING: &str = "11111111-2222-4333-8444-555555555555";

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("llm_write.json");
    let text = std::fs::read_to_string(path).expect("fixtures/llm_write.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SCHEMA).expect("schema");
    Store { conn, path: None }
}

/// pydantic's `int` in lax mode: a JSON integer, an integral float, a bool, or
/// a string that parses. Anything else is the 422 the schema answers with.
fn json_int(value: &Value) -> Result<i64, ()> {
    match value {
        Value::Bool(flag) => Ok(i64::from(*flag)),
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                return Ok(int);
            }
            match number.as_f64() {
                Some(float) if float.fract() == 0.0 && float.abs() < 9.0e18 => Ok(float as i64),
                _ => Err(()),
            }
        }
        Value::String(text) => text.trim().parse::<i64>().map_err(|_| ()),
        _ => Err(()),
    }
}

/// pydantic's `bool` in lax mode, for the "yes" the fixture sends.
fn json_bool(value: &Value) -> Result<bool, ()> {
    match value {
        Value::Bool(flag) => Ok(*flag),
        Value::Number(number) => Ok(number.as_f64().unwrap_or(0.0) != 0.0),
        Value::String(text) => match text.trim().to_lowercase().as_str() {
            "1" | "true" | "t" | "yes" | "y" | "on" => Ok(true),
            "0" | "false" | "f" | "no" | "n" | "off" => Ok(false),
            _ => Err(()),
        },
        _ => Err(()),
    }
}

fn text_of(payload: &Value, key: &str, default: &str) -> Result<String, LlmWriteError> {
    match payload.get(key) {
        None => Ok(default.to_string()),
        Some(Value::String(text)) => Ok(text.clone()),
        Some(_) => Err(LlmWriteError::Invalid("protocol")),
    }
}

/// `ProviderCreateRequest` as FastAPI applies it.
fn provider_input_from(payload: &Value) -> Result<ProviderInput, LlmWriteError> {
    let name = match payload.get("name") {
        Some(Value::String(name)) => name.clone(),
        _ => return Err(LlmWriteError::Invalid("name")),
    };
    let protocol = text_of(payload, "protocol", "openai-compatible")?;
    let base_url = text_of(payload, "base_url", "")?;
    let api_key = text_of(payload, "api_key", "")?;
    let rpm_limit = match payload.get("rpm_limit") {
        None => 0,
        Some(value) => json_int(value).map_err(|_| LlmWriteError::Invalid("rpm_limit"))?,
    };
    Ok(ProviderInput {
        name,
        protocol,
        base_url,
        api_key,
        rpm_limit,
    })
}

/// `ProviderUpdateRequest`: three states per field, and the model's own idea of
/// what `null` means is the route's business, not this parser's.
fn provider_patch_from(payload: &Value) -> Result<ProviderPatch, LlmWriteError> {
    let optional_text = |key: &str| -> Result<Option<String>, LlmWriteError> {
        match payload.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(LlmWriteError::Invalid("protocol")),
        }
    };
    let text_patch = |key: &str| -> Result<Patch<String>, LlmWriteError> {
        match payload.get(key) {
            None => Ok(Patch::Unset),
            Some(Value::Null) => Ok(Patch::Null),
            Some(Value::String(text)) => Ok(Patch::Value(text.clone())),
            Some(_) => Err(LlmWriteError::Invalid("protocol")),
        }
    };
    let rpm = match payload.get("rpm_limit") {
        None => Patch::Unset,
        Some(Value::Null) => Patch::Null,
        Some(value) => {
            Patch::Value(json_int(value).map_err(|_| LlmWriteError::Invalid("rpm_limit"))?)
        }
    };
    Ok(ProviderPatch {
        name: optional_text("name")?,
        protocol: text_patch("protocol")?,
        base_url: text_patch("base_url")?,
        api_key: optional_text("api_key")?,
        rpm_limit: rpm,
    })
}

fn model_input_from(payload: &Value) -> Result<ModelInput, LlmWriteError> {
    let name = match payload.get("name") {
        Some(Value::String(name)) => name.clone(),
        _ => return Err(LlmWriteError::Invalid("name")),
    };
    let provider_id = match payload.get("provider_id") {
        Some(Value::String(id)) => id.clone(),
        _ => return Err(LlmWriteError::Invalid("provider_id")),
    };
    let flag = |key: &str, default: bool| -> Result<bool, LlmWriteError> {
        match payload.get(key) {
            None => Ok(default),
            Some(value) => json_bool(value).map_err(|_| LlmWriteError::Invalid(key_static(key))),
        }
    };
    let limit = |key: &str| -> Result<i64, LlmWriteError> {
        match payload.get(key) {
            None => Ok(0),
            Some(value) => json_int(value).map_err(|_| LlmWriteError::Invalid(key_static(key))),
        }
    };
    Ok(ModelInput {
        name,
        provider_id,
        supports_tool_calls: flag("supports_tool_calls", true)?,
        supports_image_input: flag("supports_image_input", false)?,
        thinking_mode: flag("thinking_mode", false)?,
        max_input_tokens: limit("max_input_tokens")?,
        max_output_tokens: limit("max_output_tokens")?,
    })
}

/// The two token fields are the only ones the fixture refuses, so the field name
/// can be static.
fn key_static(key: &str) -> &'static str {
    match key {
        "max_input_tokens" => "max_input_tokens",
        "max_output_tokens" => "max_output_tokens",
        "supports_tool_calls" | "supports_image_input" | "thinking_mode" => "flag",
        _ => "flag",
    }
}

fn model_patch_from(payload: &Value) -> Result<ModelPatch, LlmWriteError> {
    let text = |key: &str| -> Result<Option<String>, LlmWriteError> {
        match payload.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(LlmWriteError::Invalid("provider_id")),
        }
    };
    let flag = |key: &str| -> Result<Option<bool>, LlmWriteError> {
        match payload.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => json_bool(value)
                .map(Some)
                .map_err(|_| LlmWriteError::Invalid("flag")),
        }
    };
    let limit = |key: &str| -> Result<Option<i64>, LlmWriteError> {
        match payload.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => json_int(value)
                .map(Some)
                .map_err(|_| LlmWriteError::Invalid(key_static(key))),
        }
    };
    Ok(ModelPatch {
        name: text("name")?,
        provider_id: text("provider_id")?,
        supports_tool_calls: flag("supports_tool_calls")?,
        supports_image_input: flag("supports_image_input")?,
        thinking_mode: flag("thinking_mode")?,
        max_input_tokens: limit("max_input_tokens")?,
        max_output_tokens: limit("max_output_tokens")?,
    })
}

/// Seed the four endpoints and two models the generator seeds through the routes.
fn seed(store: &Store, data: &Value) -> (Vec<Provider>, Vec<Model>) {
    let mut providers = Vec::new();
    for item in data["seed_providers"].as_array().expect("seed_providers") {
        let input = provider_input_from(item).expect("the seed is valid");
        providers.push(store.create_provider(input).expect("the seed is accepted"));
    }
    let mut models = Vec::new();
    for (name, index) in [("seed-model", 0usize), ("other-model", 1)] {
        models.push(
            store
                .create_model(ModelInput {
                    name: name.to_string(),
                    provider_id: providers[index].provider_id.clone(),
                    ..ModelInput::default()
                })
                .expect("the seed model is accepted"),
        );
    }
    (providers, models)
}

fn symbols(providers: &[Provider]) -> [(&'static str, String); 4] {
    [
        ("<seed>", providers[0].provider_id.clone()),
        ("<other>", providers[1].provider_id.clone()),
        ("<spare>", providers[2].provider_id.clone()),
        ("<local>", providers[3].provider_id.clone()),
    ]
}

fn symbol_of(id: &str, providers: &[Provider]) -> String {
    for (symbol, real) in symbols(providers) {
        if real == id {
            return symbol.to_string();
        }
    }
    id.to_string()
}

fn provider_response(provider: &Provider, generated: bool) -> Value {
    json!({
        "provider_id": if generated { "<generated>" } else { "<target>" },
        "name": provider.name,
        "protocol": provider.protocol,
        "base_url": provider.base_url,
        "rpm_limit": provider.rpm_limit,
        "model_count": provider.model_count,
        "created_at": "<stamp>",
        "updated_at": "<stamp>",
    })
}

fn model_response(model: &Model, generated: bool, providers: &[Provider]) -> Value {
    json!({
        "model_id": if generated { "<generated>" } else { "<target>" },
        "name": model.name,
        "provider_id": symbol_of(&model.provider_id, providers),
        "provider_name": model.provider_name,
        "protocol": model.protocol,
        "base_url": model.base_url,
        "supports_tool_calls": model.supports_tool_calls,
        "supports_image_input": model.supports_image_input,
        "thinking_mode": model.thinking_mode,
        "max_input_tokens": model.max_input_tokens,
        "max_output_tokens": model.max_output_tokens,
        "created_at": "<stamp>",
        "updated_at": "<stamp>",
    })
}

/// The provider row as SQLite holds it, with the key reduced to its length.
fn stored_provider(store: &Store, id: &str, generated: bool) -> Value {
    let row = store.conn.query_row(
        "SELECT name, protocol, base_url, length(api_key), rpm_limit
         FROM providers WHERE provider_id = ?1",
        [id],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        },
    );
    match row {
        Ok((name, protocol, base_url, key_length, rpm_limit)) => json!({
            "provider_id": if generated { "<generated>" } else { "<target>" },
            "name": name,
            "protocol": protocol,
            "base_url": base_url,
            "api_key": format!("<key:{key_length}>"),
            "rpm_limit": rpm_limit,
            "created_at": "<stamp>",
            "updated_at": "<stamp>",
        }),
        Err(_) => Value::Null,
    }
}

fn stored_model(store: &Store, id: &str, generated: bool, providers: &[Provider]) -> Value {
    let row = store.conn.query_row(
        "SELECT name, provider_id, supports_tool_calls, supports_image_input,
                thinking_mode, max_input_tokens, max_output_tokens
         FROM models WHERE model_id = ?1",
        [id],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)? != 0,
                row.get::<_, i64>(3)? != 0,
                row.get::<_, i64>(4)? != 0,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
            ))
        },
    );
    match row {
        Ok((name, provider_id, tools, images, thinking, input, output)) => json!({
            "model_id": if generated { "<generated>" } else { "<target>" },
            "name": name,
            "provider_id": symbol_of(&provider_id, providers),
            "supports_tool_calls": tools,
            "supports_image_input": images,
            "thinking_mode": thinking,
            "max_input_tokens": input,
            "max_output_tokens": output,
            "created_at": "<stamp>",
            "updated_at": "<stamp>",
        }),
        Err(_) => Value::Null,
    }
}

fn stamps(store: &Store, provider_side: bool, id: &str) -> Option<(String, String)> {
    let sql = if provider_side {
        "SELECT created_at, updated_at FROM providers WHERE provider_id = ?1"
    } else {
        "SELECT created_at, updated_at FROM models WHERE model_id = ?1"
    };
    store
        .conn
        .query_row(sql, [id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .ok()
}

fn assert_refusal(label: &str, error: &LlmWriteError, expected: &Value) {
    assert_eq!(
        i64::from(error.status()),
        expected["status"].as_i64().unwrap_or(0),
        "{label}: status, error: {error}"
    );
    match error {
        LlmWriteError::Invalid(field) => {
            // `model_name` is this side's tag for "the model's `name` field",
            // which pydantic reports under the same key as the provider's.
            let reported = if *field == "model_name" {
                "name"
            } else {
                *field
            };
            assert_eq!(
                json!([reported]),
                expected["fields"],
                "{label}: refused field"
            );
        }
        other => {
            if let Some(detail) = expected["detail"].as_str() {
                assert_eq!(other.detail(), detail, "{label}: detail");
            }
        }
    }
}

#[test]
fn llm_writes_match_the_routes() {
    let data = fixture();
    let mut checked = 0;
    for case in data["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().unwrap_or("");
        let kind = case["kind"].as_str().unwrap_or("");
        let op = case["op"].as_str().unwrap_or("");
        let target = case["target"].as_str().unwrap_or("");
        let expected = &case["expected"];
        let store = store();
        let (providers, models) = seed(&store, &data);

        let provider_side = kind == "provider";
        let mut generated = false;
        let mut id = match (provider_side, target) {
            (true, "seed") => providers[0].provider_id.clone(),
            (true, "other") => providers[1].provider_id.clone(),
            (true, "spare") => providers[2].provider_id.clone(),
            (true, "local") => providers[3].provider_id.clone(),
            (false, "model") => models[0].model_id.clone(),
            (false, "other-model") => models[1].model_id.clone(),
            (_, "missing") => MISSING.to_string(),
            (_, "create") => String::new(),
            other => panic!("{label}: unknown target {other:?}"),
        };
        let before = stamps(&store, provider_side, &id);

        // The payload carries provider symbols; the store gets this run's ids.
        let mut payload = case["payload"].clone();
        if let Some(Value::String(text)) = payload.get("provider_id").cloned()
            && text.starts_with('<')
            && text != "<missing>"
            && let Some((_, real)) = symbols(&providers)
                .iter()
                .find(|(symbol, _)| *symbol == text.as_str())
        {
            payload["provider_id"] = json!(real);
        } else if payload.get("provider_id") == Some(&json!("<missing>")) {
            payload["provider_id"] = json!(MISSING);
        }

        let mut outcome: Result<Value, LlmWriteError> = match (provider_side, op) {
            (true, "create") => provider_input_from(&payload)
                .and_then(|input| store.create_provider(input))
                .map(|provider| {
                    generated = true;
                    id = provider.provider_id.clone();
                    provider_response(&provider, true)
                }),
            (true, "update") => provider_patch_from(&payload)
                .and_then(|patch| store.update_provider(&id, patch))
                .map(|provider| provider_response(&provider, false)),
            (true, "delete") => store
                .delete_provider(&id)
                .map(|()| json!({"provider_id": "<target>", "deleted": true})),
            (false, "create") => model_input_from(&payload)
                .and_then(|input| store.create_model(input))
                .map(|model| {
                    generated = true;
                    id = model.model_id.clone();
                    model_response(&model, true, &providers)
                }),
            (false, "update") => model_patch_from(&payload)
                .and_then(|patch| store.update_model(&id, patch))
                .map(|model| model_response(&model, false, &providers)),
            (false, "delete") => store
                .delete_model(&id)
                .map(|()| json!({"model_id": "<target>", "deleted": true})),
            other => panic!("{label}: unknown operation {other:?}"),
        };

        match &mut outcome {
            Ok(value) => {
                assert_eq!(
                    expected["status"].as_i64(),
                    Some(200),
                    "{label}: unexpected success"
                );
                assert_eq!(*value, expected["value"], "{label}: response");
                let stored = if provider_side {
                    stored_provider(&store, &id, generated)
                } else {
                    stored_model(&store, &id, generated, &providers)
                };
                assert_eq!(stored, expected["stored"], "{label}: stored row");
                if op == "delete" {
                    let mut second = if provider_side {
                        store.delete_provider(&id).map(|()| Value::Null)
                    } else {
                        store.delete_model(&id).map(|()| Value::Null)
                    };
                    match &mut second {
                        Err(error) => {
                            assert_eq!(
                                i64::from(error.status()),
                                expected["second_status"].as_i64().unwrap_or(0),
                                "{label}: second delete"
                            );
                            assert_eq!(
                                json!({"detail": error.detail()}),
                                expected["second_body"],
                                "{label}: second delete body"
                            );
                        }
                        Ok(_) => panic!("{label}: the row was still there"),
                    }
                } else if let Some(kept) = expected["created_at_kept"].as_bool() {
                    let after = stamps(&store, provider_side, &id).expect("stamps");
                    assert_eq!(
                        after.0 == before.as_ref().expect("before").0,
                        kept,
                        "{label}: created_at kept"
                    );
                    if let Some(changed) = expected["updated_at_changed"].as_bool() {
                        assert_eq!(
                            after.1 != before.as_ref().expect("before").1,
                            changed,
                            "{label}: updated_at changed"
                        );
                    }
                }
            }
            Err(error) => {
                assert_ne!(
                    expected["status"].as_i64(),
                    Some(200),
                    "{label}: unexpected refusal"
                );
                assert_refusal(label, error, expected);
                if let Some(stored) = expected["stored"].as_object() {
                    let actual = if provider_side {
                        stored_provider(&store, &id, false)
                    } else {
                        stored_model(&store, &id, false, &providers)
                    };
                    assert_eq!(
                        actual,
                        Value::Object(stored.clone()),
                        "{label}: the refusal left the row alone"
                    );
                }
            }
        }
        checked += 1;
    }
    assert_eq!(checked, data["cases"].as_array().expect("cases").len());
    assert!(checked >= 65, "every case ran: {checked}");
}

/// The spellings the source folds, and the URL normalisation the endpoint
/// identity depends on. Neither has a fixture row of its own.
#[test]
fn protocol_spellings_and_endpoint_keys() {
    assert_eq!(canonical_protocol(" Claude "), "anthropic");
    assert_eq!(canonical_protocol("OpenAI-Compatible"), "openai");
    assert_eq!(canonical_protocol("openai.compatible"), "openai");
    assert_eq!(canonical_protocol("  "), "openai");
    assert_eq!(canonical_protocol("mistral"), "mistral");

    // One endpoint, one budget: the empty URL resolves to the default one, and
    // an OpenAI-compatible URL always ends in `/v1`.
    assert_eq!(
        bucket_key("openai", ""),
        bucket_key("openai", "http://127.0.0.1:12434/v1/")
    );
    assert_eq!(
        bucket_key("openai", "http://x"),
        bucket_key("openai", "http://x/v1")
    );
    // A protocol that posts to a fixed endpoint keeps the URL as typed.
    assert_ne!(bucket_key("gemini", ""), bucket_key("openai", ""));
    assert_eq!(bucket_key("gemini", "  https://g/ "), "gemini|https://g");
}
