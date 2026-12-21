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
//! package installed. Explicit file decoding covers every codec the detector
//! can name: UTF-16/32, ASCII, latin-1 and cp1252 are implemented directly in
//! `codec.rs`, and the rest use CPython's own codec tables via
//! `charset-normalizer-core` (`legacy/`).

mod codec;
mod detector;
mod legacy;
mod mess;
mod overrides;

use charset_normalizer_core::utils::iana_lookup;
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
///
/// CPython normalizes the name (`encodings.normalize_encoding`, lowercased),
/// resolves it through the alias table (`charset-normalizer-core` carries the
/// CPython 3.12 alias snapshot), then imports `encodings.<name>`; a dotted
/// name only survives when the underscored form is an alias (not a module),
/// which is why `windows.1252` works but `utf.8` does not.
pub fn canonical_encoding(name: &str) -> Option<String> {
    let trimmed = name.trim();
    let cleaned = if trimmed.is_empty() {
        DEFAULT_ENCODING
    } else {
        trimmed
    };
    let normalized = normalize_codec_name(cleaned);
    if normalized == "utf_8_sig" {
        return canonical_from_iana("utf_8_sig");
    }
    if normalized.contains('.') {
        let underscored = normalized.replace('.', "_");
        let iana = iana_lookup(&underscored).filter(|iana| *iana != underscored)?;
        return canonical_from_iana(iana);
    }
    if let Some(iana) = iana_lookup(&normalized) {
        return canonical_from_iana(iana);
    }
    module_codec(&normalized)
}

/// CPython codec modules outside the detector's 99 IANA names (ADR-300):
/// `encodings.<module>` exists but the alias table has no row for it. Keys
/// are `encodings.normalize_encoding` spellings; values are the canonical
/// names `getregentry().name` reports. Kept sorted for binary search.
const MODULE_CODECS: [(&str, &str); 11] = [
    ("charmap", "charmap"),
    ("idna", "idna"),
    ("mac_arabic", "mac-arabic"),
    ("mac_croatian", "mac-croatian"),
    ("mac_farsi", "mac-farsi"),
    ("mac_romanian", "mac-romanian"),
    ("oem", "oem"),
    ("palmos", "palmos"),
    ("punycode", "punycode"),
    ("raw_unicode_escape", "raw-unicode-escape"),
    ("unicode_escape", "unicode-escape"),
];

fn module_codec(normalized: &str) -> Option<String> {
    let index = MODULE_CODECS
        .binary_search_by_key(&normalized, |(module, _)| *module)
        .ok()?;
    let canonical = MODULE_CODECS[index].1;
    codec_for_canonical(canonical).map(|_| canonical.to_string())
}

/// `encodings.normalize_encoding` (ASCII alphanumerics and `.` survive, other
/// runs collapse to one `_`) with CPython's lowercase lookup.
fn normalize_codec_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut punct = false;
    for character in name.chars() {
        if character.is_alphanumeric() || character == '.' {
            if punct && !out.is_empty() {
                out.push('_');
            }
            if character.is_ascii() {
                out.push(character.to_ascii_lowercase());
            }
            punct = false;
        } else {
            punct = true;
        }
    }
    out
}

/// Map an IANA codec name (as `charset-normalizer-core` spells it) to CPython's
/// `codecs.lookup().name` spelling, when the codec is one this port supports.
fn canonical_from_iana(iana: &str) -> Option<String> {
    let canonical = if let Some(suffix) = iana.strip_prefix("iso8859_") {
        format!("iso8859-{suffix}")
    } else {
        match iana {
            "latin_1" => "iso8859-1".to_string(),
            "utf_8" => "utf-8".to_string(),
            "utf_8_sig" => "utf-8-sig".to_string(),
            "utf_16" => "utf-16".to_string(),
            "utf_16_le" => "utf-16-le".to_string(),
            "utf_16_be" => "utf-16-be".to_string(),
            "utf_32" => "utf-32".to_string(),
            "utf_32_le" => "utf-32-le".to_string(),
            "utf_32_be" => "utf-32-be".to_string(),
            "utf_7" => "utf-7".to_string(),
            "hp_roman8" => "hp-roman8".to_string(),
            "koi8_r" => "koi8-r".to_string(),
            "koi8_t" => "koi8-t".to_string(),
            "koi8_u" => "koi8-u".to_string(),
            "mac_cyrillic" => "mac-cyrillic".to_string(),
            "mac_greek" => "mac-greek".to_string(),
            "mac_iceland" => "mac-iceland".to_string(),
            "mac_latin2" => "mac-latin2".to_string(),
            "mac_roman" => "mac-roman".to_string(),
            "mac_turkish" => "mac-turkish".to_string(),
            "tis_620" => "tis-620".to_string(),
            other => other.to_string(),
        }
    };
    codec_for_canonical(&canonical).map(|_| canonical)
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
fn canonical_hint_encoding(name: &str) -> Option<String> {
    canonical_encoding(name)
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
