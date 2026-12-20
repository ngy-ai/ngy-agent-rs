//! Text-encoding fixture replay: canonical names, BOM detection, binary sniff,
//! strict decode/encode errors with suggestions, and command-output capture.
//!
//! The fixture is generated from the real Python module by
//! `fixtures/gen_text_encoding.py` with its optional `charset-normalizer` layer
//! disabled (the Rust port has no detector).

use agent_rs::text_encoding::{
    canonical_encoding, decode_capture, decode_file_bytes, detect_bom, encode_text, looks_binary,
    suggest_encodings,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use std::collections::HashSet;

const FIXTURE: &str = include_str!("../fixtures/text_encoding.json");

fn decode_b64(text: &str) -> Vec<u8> {
    STANDARD.decode(text).expect("valid base64 in fixture")
}

fn encode_b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("text_encoding.json")
}

/// Compare the encoding-hint list with the source's documented no-detector
/// path. Python's trial decodes use CPython codecs while Rust uses
/// `encoding_rs`'s WHATWG mappings (whose Big5/EUC-KR/Shift_JIS accept wider
/// byte ranges and map a few extra bytes), so the trial tail can differ. BOM
/// entries must match exactly and the source's best candidate must still be
/// offered; the list shape and latin-1 note are fixed (ADR-270).
fn assert_suggestions(context: &str, actual: &Value, expected: &Value) {
    let actual = actual.as_array().expect("actual suggestions");
    let expected = expected.as_array().expect("expected suggestions");
    assert!(actual.len() <= 5, "more than five suggestions: {actual:?}");
    let mut seen = HashSet::new();
    for item in actual {
        assert!(item["encoding"].is_string(), "{item:?}");
        assert!(item["source"].is_string(), "{item:?}");
        assert!(item.get("confidence").is_some(), "{item:?}");
        if let Some(note) = item.get("note") {
            assert!(note.is_string(), "{item:?}");
        }
        let name = item["encoding"].as_str().expect("encoding");
        assert!(seen.insert(name.to_string()), "duplicate suggestion {name}");
    }
    let bom = |list: &[Value]| list.iter().find(|item| item["source"] == "bom").cloned();
    assert_eq!(bom(actual), bom(expected), "{context}: BOM suggestion");
    if let Some(first) = expected.first() {
        if first["source"] == "bom" {
            assert_eq!(actual.first(), Some(first), "{context}: BOM first");
        } else {
            let name = first["encoding"].as_str().expect("encoding");
            assert!(
                actual.iter().any(|item| item["encoding"] == name),
                "{context}: best candidate {name} missing: {actual:?}"
            );
        }
    }
    if let Some(latin1) = actual.iter().find(|item| item["encoding"] == "iso8859-1") {
        assert!(
            latin1["confidence"] == 0.0
                && latin1["note"] == "decodes any byte sequence, so it proves nothing",
            "{context}: latin-1 note: {latin1:?}"
        );
    }
}

#[test]
fn canonical_names_match_the_source() {
    let data = fixture();
    for case in data["canonical"].as_array().expect("canonical cases") {
        let input = case["input"].as_str().expect("input");
        let expected = case["expected"].as_str().map(str::to_string);
        assert_eq!(
            canonical_encoding(input),
            expected,
            "canonical_encoding({input:?})"
        );
    }
}

#[test]
fn bom_and_binary_sniff_match_the_source() {
    let data = fixture();
    for case in data["boms"].as_array().expect("bom cases") {
        let raw = decode_b64(case["raw"].as_str().expect("raw"));
        let actual = detect_bom(&raw)
            .map(|(bom, encoding)| json!({"bom": encode_b64(bom), "encoding": encoding}));
        let expected = if case["expected"].is_null() {
            None
        } else {
            Some(case["expected"].clone())
        };
        assert_eq!(actual, expected, "detect_bom({})", case["raw"]);
    }
    for case in data["binary"].as_array().expect("binary cases") {
        let raw = decode_b64(case["raw"].as_str().expect("raw"));
        assert_eq!(
            looks_binary(&raw),
            case["expected"].as_bool().expect("bool"),
            "looks_binary({})",
            case["raw"]
        );
    }
}

#[test]
fn decode_cases_match_the_source() {
    let data = fixture();
    for case in data["decode"].as_array().expect("decode cases") {
        let raw = decode_b64(case["raw"].as_str().expect("raw"));
        let encoding = case["encoding"].as_str();
        let expected = &case["expected"];
        let actual = match decode_file_bytes(&raw, encoding) {
            Ok(decoded) => json!({
                "ok": true,
                "text": decoded.text,
                "encoding": decoded.encoding,
                "bom": encode_b64(&decoded.bom),
                "requested": decoded.requested,
            }),
            Err(error) => json!({"ok": false, "error": Value::Object(error.to_dict())}),
        };
        if expected["ok"].as_bool() == Some(false) {
            let mut actual_error = actual["error"].clone();
            let mut expected_error = expected["error"].clone();
            let actual_suggestions = actual_error
                .as_object_mut()
                .expect("error object")
                .remove("suggested_encodings");
            let expected_suggestions = expected_error
                .as_object_mut()
                .expect("error object")
                .remove("suggested_encodings");
            assert_eq!(
                actual_error, expected_error,
                "decode_file_bytes({}, {encoding:?})",
                case["raw"]
            );
            if let (Some(actual_suggestions), Some(expected_suggestions)) =
                (actual_suggestions, expected_suggestions)
            {
                let context = format!("decode_file_bytes({}, {encoding:?})", case["raw"]);
                assert_suggestions(&context, &actual_suggestions, &expected_suggestions);
            }
        } else {
            assert_eq!(
                actual, *expected,
                "decode_file_bytes({}, {encoding:?})",
                case["raw"]
            );
        }
    }
}

#[test]
fn encode_cases_match_the_source() {
    let data = fixture();
    for case in data["encode"].as_array().expect("encode cases") {
        let text = case["text"].as_str().expect("text");
        let encoding = case["encoding"].as_str().expect("encoding");
        let expected = &case["expected"];
        let actual = match encode_text(text, encoding) {
            Ok(bytes) => json!({"ok": true, "bytes": encode_b64(&bytes)}),
            Err(error) => json!({"ok": false, "error": Value::Object(error.to_dict())}),
        };
        assert_eq!(actual, *expected, "encode_text({text:?}, {encoding:?})");
    }
}

#[test]
fn suggestions_match_the_no_detector_source_path() {
    let data = fixture();
    for case in data["suggest"].as_array().expect("suggest cases") {
        let raw = decode_b64(case["raw"].as_str().expect("raw"));
        let actual = Value::Array(suggest_encodings(&raw));
        assert_suggestions(
            &format!("suggest_encodings({})", case["raw"]),
            &actual,
            &case["expected"],
        );
    }
}

#[test]
fn command_output_capture_matches_the_source() {
    let data = fixture();
    for case in data["capture"].as_array().expect("capture cases") {
        let raw = decode_b64(case["raw"].as_str().expect("raw"));
        let (text, encoding, replaced) = decode_capture(&raw);
        let expected = &case["expected"];
        assert_eq!(text, expected["text"].as_str().expect("text"));
        assert_eq!(encoding, expected["encoding"].as_str().expect("encoding"));
        assert_eq!(replaced, expected["replaced"].as_bool().expect("replaced"));
    }
}
