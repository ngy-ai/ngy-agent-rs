//! The Rust port of `agent/telemetry/usage.py`.
//!
//! The source reads a usage block without knowing the provider, and tolerates anything: a payload
//! that is not a mapping has no `usage`, a field that is not an integer is not a count. The port
//! keeps that leniency, because the recorded cases cover it (`null`, `[]`, `"text"`, a bool, a
//! float, a string count) and the loop feeds it whatever an adapter returned.
//!
//! `_read`'s `getattr(value, key, None)` fallback has no reachable case through the bridge: a value
//! that is not a mapping crosses as `$repr`/`$object` markers, neither of which carries attributes,
//! so both sides answer `None` for it.

#![forbid(unsafe_code)]

use serde_json::{Map, Value};

/// Port of `_read`: a mapping reads its key, anything else has no attribute here.
fn read(value: &Value, key: &str) -> Option<Value> {
    match value {
        Value::Object(entries) => entries.get(key).cloned(),
        _ => None,
    }
}

/// The value `isinstance(raw, int) and not isinstance(raw, bool)` accepts, as a JSON number.
///
/// A Python int beyond `i64` crosses the bridge as `{"$int": "<digits>"}`; a token count never is
/// one, but reading it back keeps the port from calling a huge count "not a count".
fn as_count(value: &Value) -> Option<Value> {
    match value {
        Value::Number(number) if number.is_i64() || number.is_u64() => Some(value.clone()),
        Value::Object(entries) => {
            let digits = entries.get("$int")?.as_str()?;
            digits
                .parse::<i64>()
                .map(Value::from)
                .or_else(|_| digits.parse::<u64>().map(Value::from))
                .ok()
        }
        _ => None,
    }
}

/// Port of `_first_count`: the first key that holds a count, in the order the caller asks.
fn first_count(usage: &Value, keys: &[&str]) -> Option<Value> {
    keys.iter()
        .find_map(|key| read(usage, key).as_ref().and_then(as_count))
}

/// Port of `extract_token_usage` (`agent/telemetry/usage.py:26`).
pub fn extract_token_usage(payload: Value) -> Result<Value, String> {
    let usage = match read(&payload, "usage") {
        Some(usage) if !usage.is_null() => usage,
        _ => return Ok(Value::Object(Map::new())),
    };

    // The source's dict keeps this order, and the output dict inherits it.
    let names: [(&str, [&str; 2]); 2] = [
        ("input_tokens", ["prompt_tokens", "input_tokens"]),
        ("output_tokens", ["completion_tokens", "output_tokens"]),
    ];
    let mut counts = Map::new();
    for (attribute, keys) in names {
        if let Some(value) = first_count(&usage, &keys) {
            counts.insert(attribute.to_string(), value);
        }
    }
    Ok(Value::Object(counts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_openai_names() {
        let usage =
            extract_token_usage(json!({"usage": {"prompt_tokens": 10, "completion_tokens": 20}}));
        assert_eq!(
            usage.ok(),
            Some(json!({"input_tokens": 10, "output_tokens": 20}))
        );
    }

    #[test]
    fn reads_the_anthropic_names() {
        let usage = extract_token_usage(json!({"usage": {"input_tokens": 5, "output_tokens": 7}}));
        assert_eq!(
            usage.ok(),
            Some(json!({"input_tokens": 5, "output_tokens": 7}))
        );
    }

    #[test]
    fn the_first_name_wins() {
        let usage =
            extract_token_usage(json!({"usage": {"prompt_tokens": 10, "input_tokens": 99}}));
        assert_eq!(usage.ok(), Some(json!({"input_tokens": 10})));
    }

    #[test]
    fn a_bool_or_a_float_is_not_a_count() {
        let boolean =
            extract_token_usage(json!({"usage": {"prompt_tokens": true, "completion_tokens": 3}}));
        assert_eq!(boolean.ok(), Some(json!({"output_tokens": 3})));
        let float =
            extract_token_usage(json!({"usage": {"prompt_tokens": 2.5, "input_tokens": 8}}));
        assert_eq!(float.ok(), Some(json!({"input_tokens": 8})));
    }

    #[test]
    fn zero_is_a_count() {
        let usage =
            extract_token_usage(json!({"usage": {"prompt_tokens": 0, "completion_tokens": 0}}));
        assert_eq!(
            usage.ok(),
            Some(json!({"input_tokens": 0, "output_tokens": 0}))
        );
    }

    #[test]
    fn a_payload_without_a_usage_block_is_empty() {
        for payload in [
            json!(null),
            json!([]),
            json!("text"),
            json!({}),
            json!({"usage": null}),
        ] {
            let usage = extract_token_usage(payload.clone());
            assert_eq!(usage.ok(), Some(json!({})), "{payload}");
        }
    }

    #[test]
    fn a_huge_count_survives_the_int_marker() {
        let wide = json!({"usage": {"prompt_tokens": {"$int": "9223372036854775808"}, "completion_tokens": 1}});
        let usage = extract_token_usage(wide);
        assert_eq!(
            usage.ok(),
            Some(json!({"input_tokens": 9223372036854775808u64, "output_tokens": 1}))
        );
    }
}
