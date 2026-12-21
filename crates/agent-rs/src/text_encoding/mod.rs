//! Strict text decoding and encoding hints shared by the file tools, from
//! `agent/tools/text_encoding.py`.
//!
//! The file tools never guess an encoding silently. When decoding fails they
//! report the failure together with candidate encodings that would decode the
//! bytes, and the model retries with an explicit `encoding` argument. A BOM is
//! definitive and outranks the argument.
//!
//! Python ranks candidates with the optional `charset-normalizer` package and
//! falls back to trial decodes when it is unavailable. Rust ports the
//! detector's 3.4.9 ranking and uses CPython-compatible trial decoding
//! (`detector.rs`), so the suggestion list follows the source with the
//! package installed. Explicit file decoding still uses the codecs in
//! `codec.rs` (WHATWG mappings for legacy encodings); UTF-16/32, ASCII,
//! latin-1 and cp1252 are implemented directly.

mod codec;
mod detector;
mod mess;

use codec::{Codec, codec_for_canonical, decode_body, decode_lossy_body, encode_body};
use serde_json::{Map, Value, json};

/// Incremental strict decoder (`read_file`'s streaming reader, ADR-284).
///
/// Feed byte chunks in file order, then [`Self::finish`]. An error carries the
/// absolute byte offset of the first invalid sequence, like
/// [`decode_file_bytes`] does for a whole buffer.
pub struct IncrementalDecoder {
    inner: codec::IncrementalDecoder,
}

impl IncrementalDecoder {
    pub fn new(canonical: &str) -> Self {
        let codec = codec_for_canonical(canonical).expect("canonical codec is supported");
        Self {
            inner: codec::IncrementalDecoder::new(codec),
        }
    }

    pub fn decode(&mut self, chunk: &[u8], out: &mut String) -> Result<(), usize> {
        self.inner.decode(chunk, out)
    }

    pub fn finish(&mut self, out: &mut String) -> Result<(), usize> {
        self.inner.finish(out)
    }
}

pub const DEFAULT_ENCODING: &str = "utf-8";
pub const BINARY_SNIFF_BYTES: usize = 8192;
pub const REASON_DECODE_FAILED: &str = "decode_failed";
pub const REASON_UNKNOWN_ENCODING: &str = "unknown_encoding";
pub const REASON_UNENCODABLE_TEXT: &str = "unencodable_text";

const DETECTION_SAMPLE_BYTES: usize = 64 * 1024;
const MAX_SUGGESTIONS: usize = 5;

/// Longest BOM first: UTF-32-LE starts with the UTF-16-LE bytes.
const BOMS: [(&[u8], &str); 5] = [
    (&[0xFF, 0xFE, 0x00, 0x00], "utf-32-le"),
    (&[0x00, 0x00, 0xFE, 0xFF], "utf-32-be"),
    (&[0xEF, 0xBB, 0xBF], "utf-8"),
    (&[0xFF, 0xFE], "utf-16-le"),
    (&[0xFE, 0xFF], "utf-16-be"),
];

/// Trial decoded only to enrich the hint. `latin-1` decodes any byte sequence,
/// so it comes last and is reported as carrying no information.
const TRIAL_ENCODINGS: [&str; 6] = [
    "gb18030",
    "big5",
    "shift_jis",
    "euc-kr",
    "cp1252",
    "latin-1",
];

/// A file decoded to text, with the BOM kept aside for a byte-faithful write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedText {
    pub text: String,
    pub encoding: String,
    pub bom: Vec<u8>,
    pub requested: Option<String>,
}

impl DecodedText {
    pub fn has_bom(&self) -> bool {
        !self.bom.is_empty()
    }
}

/// `DecodeError` / `EncodeError`: `{"error", "reason", **details}`.
#[derive(Debug, Clone, PartialEq)]
pub struct TextEncodingError {
    pub message: String,
    pub reason: String,
    pub details: Vec<(String, Value)>,
}

impl TextEncodingError {
    fn new(message: String, reason: &str, details: Vec<(String, Value)>) -> Self {
        Self {
            message,
            reason: reason.to_string(),
            details,
        }
    }

    pub fn to_dict(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("error".to_string(), json!(self.message));
        map.insert("reason".to_string(), json!(self.reason));
        for (key, value) in &self.details {
            map.insert(key.clone(), value.clone());
        }
        map
    }
}

/// Python's `codecs.lookup(name).name` for the codecs this port supports.
pub fn canonical_encoding(name: &str) -> Option<String> {
    let trimmed = name.trim();
    let cleaned = if trimmed.is_empty() {
        DEFAULT_ENCODING
    } else {
        trimmed
    };
    let mut key = String::with_capacity(cleaned.len());
    for character in cleaned.chars() {
        key.push(match character {
            ' ' | '\t' | '\n' | '\r' | '-' | '.' => '_',
            other => other.to_ascii_lowercase(),
        });
    }
    let canonical = match key.as_str() {
        "utf_8" | "utf8" | "u8" | "utf" | "cp65001" => "utf-8",
        "utf_8_sig" | "utf8_sig" => "utf-8-sig",
        "utf_16" | "utf16" | "u16" => "utf-16",
        "utf_16_le" | "utf16le" | "utf_16le" => "utf-16-le",
        "utf_16_be" | "utf16be" | "utf_16be" => "utf-16-be",
        "utf_32" | "utf32" | "u32" => "utf-32",
        "utf_32_le" | "utf32le" | "utf_32le" => "utf-32-le",
        "utf_32_be" | "utf32be" | "utf_32be" => "utf-32-be",
        "gb18030" | "gb_18030" => "gb18030",
        "gbk" | "cp936" | "ms936" | "936" | "windows_936" => "gbk",
        "big5" | "big5_tw" | "csbig5" => "big5",
        "shift_jis" | "shiftjis" | "sjis" | "csshiftjis" => "shift_jis",
        "cp932" | "ms932" | "windows_31j" | "sjis_open" => "cp932",
        "euc_kr" | "euckr" | "korean" | "ksc5601" | "ks_c_5601" | "ksc_5601" => "euc_kr",
        "cp1252" | "windows_1252" | "1252" => "cp1252",
        "latin_1" | "latin1" | "latin" | "iso_8859_1" | "iso8859_1" | "iso8859" | "l1"
        | "cp819" | "8859" => "iso8859-1",
        "ascii" | "us_ascii" | "646" | "cp367" | "csascii" | "ibm367" | "iso646_us"
        | "iso_ir_6" | "us" => "ascii",
        _ => return None,
    };
    Some(canonical.to_string())
}

/// Return `(bom_bytes, encoding)` when `raw` starts with a known BOM.
pub fn detect_bom(raw: &[u8]) -> Option<(&'static [u8], &'static str)> {
    for (bom, encoding) in BOMS {
        if raw.starts_with(bom) {
            return Some((bom, encoding));
        }
    }
    None
}

/// Heuristic used only when no BOM is present (a BOM is definitive evidence of
/// text, so the caller must check it first).
pub fn looks_binary(raw: &[u8]) -> bool {
    raw[..raw.len().min(BINARY_SNIFF_BYTES)].contains(&0)
}

/// Decode file bytes, keeping any BOM aside for a byte-faithful write.
///
/// A BOM outranks the requested encoding: it is what the file itself declares.
/// On failure a `TextEncodingError` carrying encoding suggestions is returned.
pub fn decode_file_bytes(
    raw: &[u8],
    encoding: Option<&str>,
) -> Result<DecodedText, TextEncodingError> {
    let requested = encoding.map(str::to_string);
    if let Some((bom, bom_encoding)) = detect_bom(raw) {
        let body = &raw[bom.len()..];
        let codec = codec_for_canonical(bom_encoding).expect("BOM codec is supported");
        return match decode_body(codec, body) {
            Ok(text) => Ok(DecodedText {
                text,
                encoding: bom_encoding.to_string(),
                bom: bom.to_vec(),
                requested,
            }),
            Err(offset) => Err(decode_failed(bom_encoding, offset, raw)),
        };
    }
    let label = encoding.unwrap_or(DEFAULT_ENCODING);
    let Some(canonical) = canonical_encoding(label) else {
        let details = vec![
            (
                "encoding".to_string(),
                json!(encoding.unwrap_or_default().to_string()),
            ),
            (
                "suggested_encodings".to_string(),
                Value::Array(suggest_encodings(raw)),
            ),
        ];
        return Err(TextEncodingError::new(
            format!(
                "Unknown encoding {}.",
                pycompat::repr(&Value::String(encoding.unwrap_or_default().to_string()))
            ),
            REASON_UNKNOWN_ENCODING,
            details,
        ));
    };
    let codec = codec_for_canonical(&canonical).expect("canonical codec is supported");
    match decode_body(codec, raw) {
        Ok(text) => Ok(DecodedText {
            text,
            encoding: canonical,
            bom: Vec::new(),
            requested,
        }),
        Err(offset) => Err(decode_failed(&canonical, offset, raw)),
    }
}

fn decode_failed(encoding: &str, offset: usize, raw: &[u8]) -> TextEncodingError {
    TextEncodingError::new(
        format!("Cannot decode the file as {encoding}; retry with the correct 'encoding'."),
        REASON_DECODE_FAILED,
        vec![
            ("encoding".to_string(), json!(encoding)),
            ("byte_offset".to_string(), json!(offset)),
            (
                "suggested_encodings".to_string(),
                Value::Array(suggest_encodings(raw)),
            ),
        ],
    )
}

/// Decode bytes replacing malformed sequences, from grep's `scan.read_text`:
/// a BOM picks the codec; otherwise NUL bytes mean binary and the rest is
/// UTF-8 with replacement.
pub fn decode_search_text(raw: &[u8]) -> Option<String> {
    let head = &raw[..raw.len().min(BINARY_SNIFF_BYTES)];
    if let Some((bom, encoding)) = detect_bom(head) {
        let codec = codec_for_canonical(encoding).expect("BOM codec is supported");
        return Some(decode_lossy_body(codec, &raw[bom.len()..]));
    }
    if looks_binary(head) {
        return None;
    }
    Some(decode_lossy_body(Codec::Utf8, raw))
}

/// Candidate encodings that could decode `raw`, best first.
///
/// Never applied automatically: callers only report them so the model can
/// retry with an explicit `encoding`. Mirrors the source's `suggest_encodings`
/// when `charset-normalizer` is installed: BOM, detector's top three matches
/// with confidence `1 - chaos`, then CPython-compatible trial decodes.
pub fn suggest_encodings(raw: &[u8]) -> Vec<Value> {
    let mut suggestions: Vec<Value> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let add = |name: &str,
               source: &str,
               confidence: Option<f64>,
               note: Option<&str>,
               suggestions: &mut Vec<Value>,
               seen: &mut Vec<String>| {
        let Some(canonical) = canonical_hint_encoding(name) else {
            return;
        };
        if seen.contains(&canonical) {
            return;
        }
        seen.push(canonical.clone());
        let mut entry = Map::new();
        entry.insert("encoding".to_string(), json!(canonical));
        entry.insert("source".to_string(), json!(source));
        entry.insert("confidence".to_string(), json!(confidence));
        if let Some(note) = note {
            entry.insert("note".to_string(), json!(note));
        }
        suggestions.push(Value::Object(entry));
    };
    if let Some((_, encoding)) = detect_bom(raw) {
        add(
            encoding,
            "bom",
            Some(1.0),
            None,
            &mut suggestions,
            &mut seen,
        );
    }
    for (name, confidence) in detector::candidates(raw) {
        add(
            &name,
            "charset-normalizer",
            confidence,
            None,
            &mut suggestions,
            &mut seen,
        );
    }
    let sample = &raw[..raw.len().min(DETECTION_SAMPLE_BYTES)];
    for name in TRIAL_ENCODINGS {
        if detector::decode(name, sample).is_none() {
            continue;
        }
        if name == "latin-1" {
            add(
                name,
                "trial",
                Some(0.0),
                Some("decodes any byte sequence, so it proves nothing"),
                &mut suggestions,
                &mut seen,
            );
        } else {
            add(name, "trial", None, None, &mut suggestions, &mut seen);
        }
    }
    suggestions.truncate(MAX_SUGGESTIONS);
    suggestions
}

/// `codecs.lookup(name).name` for the names `charset-normalizer` can return.
///
/// `canonical_encoding` intentionally stays limited to the codecs this crate
/// decodes explicitly; detector hints also name encodings such as `cp1251` or
/// `mac-iceland`, whose CPython canonical spelling still belongs in the hint.
fn canonical_hint_encoding(name: &str) -> Option<String> {
    if let Some(canonical) = canonical_encoding(name) {
        return Some(canonical);
    }
    let normalized: String = name
        .trim()
        .chars()
        .map(|character| match character {
            ' ' | '\t' | '\n' | '\r' | '-' | '.' => '_',
            other => other.to_ascii_lowercase(),
        })
        .collect();
    let iana = charset_normalizer_core::utils::iana_lookup(&normalized)?;
    let canonical = match iana {
        "hp_roman8" => "hp-roman8",
        "iso8859_10" => "iso8859-10",
        "iso8859_11" => "iso8859-11",
        "iso8859_13" => "iso8859-13",
        "iso8859_14" => "iso8859-14",
        "iso8859_15" => "iso8859-15",
        "iso8859_16" => "iso8859-16",
        "iso8859_2" => "iso8859-2",
        "iso8859_3" => "iso8859-3",
        "iso8859_4" => "iso8859-4",
        "iso8859_5" => "iso8859-5",
        "iso8859_6" => "iso8859-6",
        "iso8859_7" => "iso8859-7",
        "iso8859_8" => "iso8859-8",
        "iso8859_9" => "iso8859-9",
        "koi8_r" => "koi8-r",
        "koi8_t" => "koi8-t",
        "koi8_u" => "koi8-u",
        "latin_1" => "iso8859-1",
        "mac_cyrillic" => "mac-cyrillic",
        "mac_greek" => "mac-greek",
        "mac_iceland" => "mac-iceland",
        "mac_latin2" => "mac-latin2",
        "mac_roman" => "mac-roman",
        "mac_turkish" => "mac-turkish",
        "tis_620" => "tis-620",
        "utf_7" => "utf-7",
        "utf_8" => "utf-8",
        "utf_16" => "utf-16",
        "utf_16_be" => "utf-16-be",
        "utf_16_le" => "utf-16-le",
        "utf_32" => "utf-32",
        "utf_32_be" => "utf-32-be",
        "utf_32_le" => "utf-32-le",
        other => other,
    };
    Some(canonical.to_string())
}

/// Encode text strictly, returning an `EncodeError` on unencodable characters.
pub fn encode_text(text: &str, encoding: &str) -> Result<Vec<u8>, TextEncodingError> {
    let Some(canonical) = (!encoding.trim().is_empty())
        .then(|| canonical_encoding(encoding))
        .flatten()
    else {
        return Err(TextEncodingError::new(
            format!(
                "Unknown encoding {}.",
                pycompat::repr(&Value::String(encoding.to_string()))
            ),
            REASON_UNKNOWN_ENCODING,
            vec![("encoding".to_string(), json!(encoding))],
        ));
    };
    let codec = codec_for_canonical(&canonical).expect("canonical codec is supported");
    match encode_body(codec, text) {
        Ok(bytes) => Ok(bytes),
        Err(byte_index) => {
            let character = text[byte_index..].chars().next().unwrap_or('\u{FFFD}');
            let bad = character.to_string();
            Err(TextEncodingError::new(
                format!(
                    "Character {} (U+{:04X}) cannot be encoded as {encoding}; rewrite it using characters that encoding supports.",
                    pycompat::repr(&Value::String(bad.clone())),
                    character as u32
                ),
                REASON_UNENCODABLE_TEXT,
                vec![
                    ("encoding".to_string(), json!(encoding)),
                    ("character".to_string(), json!(bad)),
                ],
            ))
        }
    }
}

/// Decode command output, reporting the encoding and whether bytes were lost
/// (from `agent/tools/exec_command/containment.py::decode_capture`).
pub fn decode_capture(raw: &[u8]) -> (String, String, bool) {
    if raw.is_empty() {
        return (String::new(), "utf-8".to_string(), false);
    }
    if let Ok(decoded) = decode_file_bytes(raw, Some("utf-8")) {
        return (decoded.text, decoded.encoding, false);
    }
    for candidate in suggest_encodings(raw) {
        let Some(name) = candidate.get("encoding").and_then(Value::as_str) else {
            continue;
        };
        if name.is_empty() || name == "latin-1" {
            continue;
        }
        if let Some(text) = detector::decode(name, raw).or_else(|| {
            let codec = codec_for_canonical(name)?;
            decode_body(codec, raw).ok()
        }) {
            return (text, name.to_string(), false);
        }
    }
    (
        String::from_utf8_lossy(raw).into_owned(),
        "utf-8".to_string(),
        true,
    )
}

/// Build `read_file`'s decode error payload (`error`, `reason`, `path`, then
/// the encoding details, matching `ReadFileError.to_dict()`.
pub fn error_payload_with_path(error: &TextEncodingError, path: &str) -> Value {
    let mut map = Map::new();
    map.insert("error".to_string(), json!(error.message));
    map.insert("reason".to_string(), json!(error.reason));
    map.insert("path".to_string(), json!(path));
    for (key, value) in &error.details {
        map.insert(key.clone(), value.clone());
    }
    Value::Object(map)
}

/// `read_file`'s decode failure payload: `_decode_failure` builds the candidate
/// list from the file's 8 KiB head rather than from the whole payload, so the
/// streaming reader passes the head it already read.
pub fn decode_error_payload(encoding: &str, offset: usize, head: &[u8], display: &str) -> Value {
    let mut map = Map::new();
    map.insert(
        "error".to_string(),
        json!(format!(
            "Cannot decode the file as {encoding}; retry with the correct 'encoding'."
        )),
    );
    map.insert("reason".to_string(), json!(REASON_DECODE_FAILED));
    map.insert("path".to_string(), json!(display));
    map.insert("encoding".to_string(), json!(encoding));
    map.insert("byte_offset".to_string(), json!(offset));
    map.insert(
        "suggested_encodings".to_string(),
        Value::Array(suggest_encodings(head)),
    );
    Value::Object(map)
}
