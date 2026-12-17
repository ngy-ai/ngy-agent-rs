//! Text sniffing and decoding for fetched pages and search responses, from
//! `agent/tools/text_encoding.py` and the web tools' decode layers.
//!
//! A fetched response has no write-back path, so decoding never fails a call: BOM
//! first, then the header charset, then UTF-8, then a lossless latin-1 fallback.
//! The Rust slice stops at those deterministic layers instead of invoking
//! `charset-normalizer`; the encoding actually used is reported on the receipt.

const BOMS: [(&[u8], &str); 5] = [
    (&[0xFF, 0xFE, 0x00, 0x00], "utf-32-le"),
    (&[0x00, 0x00, 0xFE, 0xFF], "utf-32-be"),
    (&[0xEF, 0xBB, 0xBF], "utf-8"),
    (&[0xFF, 0xFE], "utf-16-le"),
    (&[0xFE, 0xFF], "utf-16-be"),
];

pub fn detect_bom(raw: &[u8]) -> Option<(usize, &'static str)> {
    BOMS.iter()
        .find(|(bom, _)| raw.starts_with(bom))
        .map(|(bom, encoding)| (bom.len(), *encoding))
}

pub fn media_type_of(header: &str) -> String {
    header
        .split_once(';')
        .map(|(media, _)| media)
        .unwrap_or(header)
        .trim()
        .to_lowercase()
}

pub fn charset_of(header: &str) -> Option<String> {
    let bytes = header.as_bytes();
    let mut cursor = 0;
    while let Some(offset) = header[cursor..].find(';') {
        let mut index = cursor + offset + 1;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let rest = &header[index..];
        if rest
            .as_bytes()
            .get(..7)
            .is_some_and(|word| word.eq_ignore_ascii_case(b"charset"))
        {
            index += 7;
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            if bytes.get(index) == Some(&b'=') {
                index += 1;
                while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                    index += 1;
                }
                if bytes.get(index) == Some(&b'"') {
                    index += 1;
                }
                let value_start = index;
                while index < bytes.len() && bytes[index] != b';' && bytes[index] != b'"' {
                    index += 1;
                }
                let value = header[value_start..index].trim();
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
        cursor = cursor + offset + 1;
    }
    None
}

pub fn looks_like_binary(raw: &[u8]) -> bool {
    raw[..raw.len().min(8192)].contains(&0)
}

pub fn decode_content_type(body: &[u8], content_type: &str) -> (String, String) {
    decode_body(body, charset_of(content_type).as_deref())
}

/// `decode_body`: BOM, hint (strict), UTF-8 (strict), then latin-1 with replacement.
pub fn decode_body(body: &[u8], hint: Option<&str>) -> (String, String) {
    if let Some((length, encoding)) = detect_bom(body) {
        let decoded = decode_with(body[length..].to_vec(), encoding, true);
        return (
            decoded.unwrap_or_else(|| String::from_utf8_lossy(&body[length..]).into_owned()),
            encoding.to_string(),
        );
    }
    if let Some(hint) = hint {
        if let Some(encoding) = canonical_encoding(hint) {
            if let Some(text) = decode_with(body.to_vec(), &encoding, false) {
                return (text, encoding);
            }
        }
    }
    if let Ok(text) = String::from_utf8(body.to_vec()) {
        return (text, "utf-8".to_string());
    }
    let latin1: String = body.iter().map(|byte| char::from(*byte)).collect();
    (latin1, "latin-1".to_string())
}

fn canonical_encoding(label: &str) -> Option<String> {
    let key = label.trim().to_ascii_lowercase().replace('_', "-");
    let canonical = match key.as_str() {
        "utf-8" | "utf8" => "utf-8",
        "ascii" | "us-ascii" => "ascii",
        "iso-8859-1" | "iso8859-1" | "latin-1" | "latin1" | "l1" => "iso8859-1",
        "cp1252" | "windows-1252" => "cp1252",
        "utf-16" | "utf-16-le" => "utf-16-le",
        "utf-16-be" => "utf-16-be",
        "utf-32" | "utf-32-le" => "utf-32-le",
        "utf-32-be" => "utf-32-be",
        "gb18030" => "gb18030",
        "big5" => "big5",
        "shift-jis" => "shift_jis",
        "euc-kr" => "euc_kr",
        _ => {
            let encoding = encoding_rs::Encoding::for_label(key.as_bytes())?;
            return Some(encoding.name().to_ascii_lowercase());
        }
    };
    Some(canonical.to_string())
}

fn decode_with(bytes: Vec<u8>, encoding: &str, replace: bool) -> Option<String> {
    match encoding {
        "utf-8" => match String::from_utf8(bytes) {
            Ok(text) => Some(text),
            Err(error) if replace => Some(String::from_utf8_lossy(error.as_bytes()).into_owned()),
            Err(_) => None,
        },
        "ascii" => {
            if bytes.iter().all(|byte| *byte < 0x80) {
                Some(bytes.into_iter().map(char::from).collect())
            } else {
                None
            }
        }
        "iso8859-1" => Some(bytes.into_iter().map(char::from).collect()),
        "utf-16-le" => decode_utf16(&bytes, true, replace),
        "utf-16-be" => decode_utf16(&bytes, false, replace),
        "utf-32-le" => decode_utf32(&bytes, true, replace),
        "utf-32-be" => decode_utf32(&bytes, false, replace),
        _ => {
            let label = match encoding {
                "cp1252" => "windows-1252",
                "euc_kr" => "euc-kr",
                other => other,
            };
            let codec = encoding_rs::Encoding::for_label(label.as_bytes())?;
            if replace {
                let (text, _) = codec.decode_without_bom_handling(&bytes);
                Some(text.into_owned())
            } else {
                codec
                    .decode_without_bom_handling_and_without_replacement(&bytes)
                    .map(|text| text.into_owned())
            }
        }
    }
}

fn decode_utf16(bytes: &[u8], little_endian: bool, replace: bool) -> Option<String> {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let value = if little_endian {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        };
        units.push(value);
    }
    let mut text = if replace {
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf16(&units).ok()?
    };
    if bytes.len() % 2 == 1 {
        if replace {
            text.push('\u{FFFD}');
        } else {
            return None;
        }
    }
    Some(text)
}

fn decode_utf32(bytes: &[u8], little_endian: bool, replace: bool) -> Option<String> {
    let mut text = String::new();
    for chunk in bytes.chunks_exact(4) {
        let value = if little_endian {
            u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        } else {
            u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        };
        match char::from_u32(value) {
            Some(character) => text.push(character),
            None if replace => text.push('\u{FFFD}'),
            None => return None,
        }
    }
    if replace && bytes.len() % 4 != 0 {
        text.push('\u{FFFD}');
    } else if bytes.len() % 4 != 0 {
        return None;
    }
    Some(text)
}

pub fn looks_like_html(body: &[u8]) -> bool {
    let head = &body[..body.len().min(1024)];
    let start = head
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C))
        .unwrap_or(head.len());
    let lowered: Vec<u8> = head[start..]
        .iter()
        .map(|byte| byte.to_ascii_lowercase())
        .collect();
    lowered.starts_with(b"<!doctype html") || lowered.windows(5).any(|window| window == b"<html")
}
