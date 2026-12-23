//! Text-encoding fixture replay: canonical names, BOM detection, binary sniff,
//! strict decode/encode errors with suggestions, and command-output capture.
//!
//! The fixture is generated from the real Python module by
//! `fixtures/gen_text_encoding.py` with the source venv's installed
//! `charset-normalizer`, so every suggestion and confidence is pinned.

use agent_rs::text_encoding::{
    IncrementalDecoder, canonical_encoding, decode_capture, decode_file_bytes, detect_bom,
    encode_text, looks_binary, suggest_encodings,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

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

/// The `mbcs` / `oem` fixture rows were generated on a CP936 Windows machine
/// (the same code page recorded in `codec_hashes.json`). Those codecs follow
/// the host's active ANSI / OEM code page, so the fixture rows only apply when
/// the current machine uses CP936 (the same gate as `legacy/tests.rs`).
fn fixture_codepage_matches(encoding: &str) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{GetACP, GetOEMCP};
        let active = unsafe {
            if encoding == "oem" {
                GetOEMCP()
            } else {
                GetACP()
            }
        };
        active == 936
    }
    #[cfg(not(windows))]
    {
        let _ = encoding;
        false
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
        if matches!(encoding, Some("mbcs" | "oem"))
            && !fixture_codepage_matches(encoding.expect("encoding"))
        {
            continue;
        }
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
        assert_eq!(
            actual, *expected,
            "decode_file_bytes({}, {encoding:?})",
            case["raw"]
        );
    }
}

#[test]
fn encode_cases_match_the_source() {
    let data = fixture();
    for case in data["encode"].as_array().expect("encode cases") {
        let text = case["text"].as_str().expect("text");
        let encoding = case["encoding"].as_str().expect("encoding");
        if matches!(encoding, "mbcs" | "oem") && !fixture_codepage_matches(encoding) {
            continue;
        }
        let expected = &case["expected"];
        let actual = match encode_text(text, encoding) {
            Ok(bytes) => json!({"ok": true, "bytes": encode_b64(&bytes)}),
            Err(error) => json!({"ok": false, "error": Value::Object(error.to_dict())}),
        };
        assert_eq!(actual, *expected, "encode_text({text:?}, {encoding:?})");
    }
}

#[test]
fn suggestions_match_the_source_with_detector() {
    let data = fixture();
    for case in data["suggest"].as_array().expect("suggest cases") {
        let raw = decode_b64(case["raw"].as_str().expect("raw"));
        let actual = Value::Array(suggest_encodings(&raw));
        assert_eq!(
            actual, case["expected"],
            "suggest_encodings({})",
            case["raw"]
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

#[test]
fn incremental_decoder_matches_whole_buffer_across_chunk_boundaries() {
    let documents: [(&str, &str); 19] = [
        ("gbk", "第一行：中文\n第二行：内容\n第三行：结束\n"),
        ("big5hkscs", "香港嘅嘢：繁體中文\n第二行\n"),
        ("euc_jp", "日本語と丂と漢字\n二行目\n"),
        ("euc_jis_2004", "日本語殛と俱\n"),
        ("gb18030", "中文😀混合\n第二行😀\n"),
        ("shift_jis_2004", "日本語俱と漢字\n"),
        ("cp949", "똠방각하 한글\n"),
        ("utf-7", "a+日b+～\n第二行 日本語\n"),
        ("hz", "中文~abc\n第二行 中文\n"),
        ("iso2022_jp", "a日¥b本\u{3000}\n二行目\n"),
        ("iso2022_jp_2", "①한中文丂\n二行目\n"),
        ("iso2022_kr", "a한글b\n二行目 한글\n"),
        ("mac_arabic", "Café مرحبا\n"),
        ("palmos", "Café €\n"),
        ("mbcs", "第一行：中文\n第二行：内容\n"),
        ("oem", "第一行：中文\n第二行：内容\n"),
        ("unicode_escape", "a\nb日😀\n第二行\n"),
        ("raw_unicode_escape", "a\nb日😀\n第二行\n"),
        ("idna", "bücher.example"),
    ];
    for (encoding, text) in documents {
        if matches!(encoding, "mbcs" | "oem") && !fixture_codepage_matches(encoding) {
            continue;
        }
        let raw = encode_text(text, encoding).expect("fixture text encodes");
        let canonical = canonical_encoding(encoding).expect("known encoding");
        let whole = decode_file_bytes(&raw, Some(encoding)).expect("whole decode");
        assert_eq!(whole.text, text, "{encoding} round trip");
        for chunk_size in [1_usize, 2, 3, 5, 7, 13, 64] {
            let mut decoder = IncrementalDecoder::new(&canonical);
            let mut out = String::new();
            for chunk in raw.chunks(chunk_size) {
                decoder
                    .decode(chunk, &mut out)
                    .unwrap_or_else(|offset| panic!("{encoding} chunk {chunk_size} at {offset}"));
            }
            decoder.finish(&mut out).expect("finish");
            assert_eq!(out, text, "{encoding} chunk {chunk_size}");
        }
    }
}

#[test]
fn incremental_decoder_reports_the_absolute_bad_offset() {
    let raw = b"abc\x81\x30\x81";
    let canonical = canonical_encoding("gb18030").expect("known encoding");
    let mut decoder = IncrementalDecoder::new(&canonical);
    let mut out = String::new();
    decoder.decode(&raw[..2], &mut out).expect("valid prefix");
    // The trailing quad is incomplete, so it waits for more bytes; EOF settles it.
    decoder
        .decode(&raw[2..], &mut out)
        .expect("incomplete tail buffers");
    assert_eq!(decoder.finish(&mut out), Err(3));
}

#[test]
fn incremental_escape_decoder_holds_incomplete_names() {
    let raw = b"x\\N{SNOWMAN}y\\u65e5z\\U0001F600w\\x41";
    let canonical = canonical_encoding("unicode_escape").expect("known encoding");
    for chunk_size in [1_usize, 2, 3, 5, 7] {
        let mut decoder = IncrementalDecoder::new(&canonical);
        let mut out = String::new();
        for chunk in raw.chunks(chunk_size) {
            decoder
                .decode(chunk, &mut out)
                .unwrap_or_else(|offset| panic!("unicode_escape chunk {chunk_size} at {offset}"));
        }
        decoder.finish(&mut out).expect("finish");
        assert_eq!(out, "x☃y日z😀wA", "chunk {chunk_size}");
    }
}

#[test]
fn codepage_encode_error_names_the_character() {
    // CPython's mbcs/oem encoders report every failure at position 0-1, which
    // makes the source `encode_text` raise TypeError while slicing the empty
    // bad character. This port reports the actual character instead (ADR-300).
    let error = encode_text("a😀b", "mbcs").expect_err("mbcs cannot encode the emoji");
    assert_eq!(error.reason, "unencodable_text");
    assert!(error.message.contains("U+1F600"), "{}", error.message);
    assert!(
        error
            .details
            .iter()
            .any(|(key, value)| key == "character" && value == &json!("😀"))
    );
}
