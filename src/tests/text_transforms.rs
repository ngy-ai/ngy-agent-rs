//! Event text-tool replay, from `text_transforms.json`
//! (`dao-rs/fixtures/gen_text_transforms.mjs`, which runs the real JS module).

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::events::{
    TEXT_TRANSFORMS, escape_text, fields_to_json_text, format_json_text, from_unicode_escapes,
    is_json_text, json_field_entries, minify_json_text, to_unicode_escapes, unescape_text,
};
use crate::pages::tasks::event_text::{is_long_text, text_preview, transform_text};

fn fixture() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dao-rs/fixtures/text_transforms.json");
    let text = std::fs::read_to_string(&path).expect("text_transforms.json");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn text_cases(data: &Value, key: &str, apply: impl Fn(&str) -> String) {
    for case in data[key].as_array().expect("cases") {
        let input = case["text"].as_str().expect("text");
        assert_eq!(json!(apply(input)), case["expected"], "{key}({input:?})");
    }
}

#[test]
fn transform_chips_match_the_source_order() {
    let data = fixture();
    let actual: Vec<Value> = TEXT_TRANSFORMS
        .iter()
        .map(|item| json!({"label": item.label, "json_only": item.json_only}))
        .collect();
    assert_eq!(json!(actual), data["transforms"]);
}

#[test]
fn json_detection_format_and_minify_match_the_source() {
    let data = fixture();
    for case in data["is_json"].as_array().expect("cases") {
        let input = case["text"].as_str().expect("text");
        assert_eq!(
            json!(is_json_text(input)),
            case["expected"],
            "isJsonText({input:?})"
        );
    }
    text_cases(&data, "format", format_json_text);
    text_cases(&data, "minify", minify_json_text);
}

#[test]
fn unicode_and_escape_pairs_match_the_source() {
    let data = fixture();
    text_cases(&data, "to_unicode", to_unicode_escapes);
    text_cases(&data, "from_unicode", from_unicode_escapes);
    text_cases(&data, "escape", escape_text);
    text_cases(&data, "unescape", unescape_text);
}

#[test]
fn clean_dialog_fields_match_the_source() {
    let data = fixture();
    for case in data["fields"].as_array().expect("cases") {
        let input = case["text"].as_str().expect("text");
        let actual = json_field_entries(input).map(|fields| {
            fields
                .into_iter()
                .map(|field| json!({"name": field.name, "value": field.value}))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            actual.map(Value::Array).unwrap_or(Value::Null),
            case["expected"],
            "jsonFieldEntries({input:?})"
        );
    }
    let fields: Vec<_> = data["fields_to_json"]["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|field| crate::events::JsonFieldEntry {
            name: field["name"].as_str().expect("name").to_string(),
            value: field["value"].as_str().expect("value").to_string(),
        })
        .collect();
    assert_eq!(
        json!(fields_to_json_text(&fields)),
        data["fields_to_json"]["expected"]
    );
}

#[test]
fn transform_labels_dispatch_and_long_text_folds() {
    assert_eq!(
        transform_text("eventTextFormat", "{\"a\":1}"),
        "{\n  \"a\": 1\n}"
    );
    assert_eq!(transform_text("eventTextMinify", "[1, 2]"), "[1,2]");
    assert_eq!(transform_text("eventTextToUnicode", "中"), "\\u4e2d");
    assert_eq!(transform_text("eventTextToChinese", "\\u4e2d"), "中");
    assert_eq!(transform_text("eventTextEscape", "a\nb"), "a\\nb");
    assert_eq!(transform_text("eventTextUnescape", "a\\nb"), "a\nb");
    assert_eq!(transform_text("unknown", "x"), "x");

    assert!(!is_long_text("short"));
    assert!(is_long_text(&"x".repeat(481)));
    assert!(is_long_text(&"line\n".repeat(11)));
    assert_eq!(text_preview("short"), "short…");
    let many_lines = (0..12)
        .map(|index| format!("l{index}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        text_preview(&many_lines),
        "l0\nl1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9…"
    );
}
