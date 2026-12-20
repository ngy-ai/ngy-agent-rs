//! Display-only text tools for the event log:
//! `web-admin/src/utils/textTransforms.js` ported.
//!
//! Every transform is a view, not an edit: the stored event is never touched,
//! and a function returns its input unchanged when the operation does not
//! apply (format/minify on non-JSON, say).

use serde_json::{Map, Value};

/// One chip of the toolbar, in the order the UI shows it.
#[derive(Clone, Copy)]
pub(crate) struct TextTransform {
    pub(crate) label: &'static str,
    pub(crate) json_only: bool,
}

pub(crate) const TEXT_TRANSFORMS: [TextTransform; 6] = [
    TextTransform {
        label: "eventTextFormat",
        json_only: true,
    },
    TextTransform {
        label: "eventTextMinify",
        json_only: true,
    },
    TextTransform {
        label: "eventTextToUnicode",
        json_only: false,
    },
    TextTransform {
        label: "eventTextToChinese",
        json_only: false,
    },
    TextTransform {
        label: "eventTextEscape",
        json_only: false,
    },
    TextTransform {
        label: "eventTextUnescape",
        json_only: false,
    },
];

/// One top-level field of a JSON object, rendered as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JsonFieldEntry {
    pub(crate) name: String,
    pub(crate) value: String,
}

/// True when `text` is a JSON object or array; format/minify are JSON-only.
pub(crate) fn is_json_text(text: &str) -> bool {
    let trimmed = text.trim();
    if !trimmed.starts_with('{') && !trimmed.starts_with('[') {
        return false;
    }
    serde_json::from_str::<Value>(trimmed).is_ok()
}

/// Pretty-print JSON with two-space indentation; anything else is returned as is.
pub(crate) fn format_json_text(text: &str) -> String {
    if !is_json_text(text) {
        return text.to_string();
    }
    let Ok(value) = serde_json::from_str::<Value>(text.trim()) else {
        return text.to_string();
    };
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_string())
}

/// The same JSON on a single line; anything else is returned as is.
pub(crate) fn minify_json_text(text: &str) -> String {
    if !is_json_text(text) {
        return text.to_string();
    }
    let Ok(value) = serde_json::from_str::<Value>(text.trim()) else {
        return text.to_string();
    };
    serde_json::to_string(&value).unwrap_or_else(|_| text.to_string())
}

/// Every non-ASCII character as `\uXXXX`; astral characters become a surrogate
/// pair, so the output is the escaping JSON itself would use and the inverse
/// reads it back.
pub(crate) fn to_unicode_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        let code = character as u32;
        if code < 0x80 {
            out.push(character);
        } else if code <= 0xffff {
            out.push_str(&format!("\\u{code:04x}"));
        } else {
            let offset = code - 0x10000;
            let high = 0xd800 + (offset >> 10);
            let low = 0xdc00 + (offset & 0x3ff);
            out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
        }
    }
    out
}

/// `\uXXXX` (and `\u{XXXX}`) escapes back to characters. Surrogate pairs from
/// consecutive `\uXXXX` escapes are combined into one scalar.
pub(crate) fn from_unicode_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_utf16: Vec<u16> = Vec::new();
    let flush = |pending: &mut Vec<u16>, out: &mut String| {
        if pending.is_empty() {
            return;
        }
        for decoded in char::decode_utf16(pending.drain(..)) {
            match decoded {
                Ok(character) => out.push(character),
                Err(_) => out.push('\u{FFFD}'),
            }
        }
    };
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character != '\\' {
            flush(&mut pending_utf16, &mut out);
            out.push(character);
            continue;
        }
        match chars.peek().copied() {
            Some('u') => {
                chars.next();
                if chars.peek() == Some(&'{') {
                    chars.next();
                    let mut digits = String::new();
                    let mut closed = false;
                    while let Some(next) = chars.peek().copied() {
                        if next == '}' {
                            chars.next();
                            closed = true;
                            break;
                        }
                        if next.is_ascii_hexdigit() && digits.len() < 6 {
                            digits.push(next);
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    if closed && !digits.is_empty() {
                        if let Ok(code) = u32::from_str_radix(&digits, 16)
                            && let Some(decoded) = char::from_u32(code)
                        {
                            flush(&mut pending_utf16, &mut out);
                            out.push(decoded);
                            continue;
                        }
                    }
                    flush(&mut pending_utf16, &mut out);
                    out.push_str("\\u{");
                    out.push_str(&digits);
                    if closed {
                        out.push('}');
                    }
                } else {
                    let mut digits = String::new();
                    while digits.len() < 4 {
                        match chars.peek().copied() {
                            Some(next) if next.is_ascii_hexdigit() => {
                                digits.push(next);
                                chars.next();
                            }
                            _ => break,
                        }
                    }
                    if digits.len() == 4 {
                        let code = u32::from_str_radix(&digits, 16).unwrap_or(0) as u16;
                        pending_utf16.push(code);
                        continue;
                    }
                    flush(&mut pending_utf16, &mut out);
                    out.push_str("\\u");
                    out.push_str(&digits);
                }
            }
            Some(next) => {
                chars.next();
                flush(&mut pending_utf16, &mut out);
                out.push('\\');
                out.push(next);
            }
            None => {
                flush(&mut pending_utf16, &mut out);
                out.push('\\');
            }
        }
    }
    flush(&mut pending_utf16, &mut out);
    out
}

/// Escape a payload for use inside a JSON/JS string literal (one line).
pub(crate) fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

/// Undo the escapes `escape_text` adds; anything unrecognised is kept verbatim.
pub(crate) fn unescape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match chars.next() {
            Some('b') => out.push('\u{08}'),
            Some('f') => out.push('\u{0c}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Top-level fields of a JSON object, each with its value rendered as text: a
/// string stays as it is, anything else becomes pretty JSON. `None` for
/// everything that is not a JSON object.
pub(crate) fn json_field_entries(text: &str) -> Option<Vec<JsonFieldEntry>> {
    let trimmed = text.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let parsed: Value = serde_json::from_str(trimmed).ok()?;
    let Value::Object(map) = parsed else {
        return None;
    };
    Some(
        map.into_iter()
            .map(|(name, value)| {
                let rendered = match value {
                    Value::String(text) => text,
                    other => serde_json::to_string_pretty(&other).unwrap_or_default(),
                };
                JsonFieldEntry {
                    name,
                    value: rendered,
                }
            })
            .collect(),
    )
}

/// The given `{ name, value }` pairs as a JSON document, for copying a cleaned
/// payload out of the dialog. Values are written as strings.
pub(crate) fn fields_to_json_text(fields: &[JsonFieldEntry]) -> String {
    let mut map = Map::new();
    for field in fields {
        map.insert(field.name.clone(), Value::String(field.value.clone()));
    }
    serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_else(|_| "{}".to_string())
}
