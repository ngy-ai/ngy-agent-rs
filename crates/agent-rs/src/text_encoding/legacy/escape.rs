//! CPython's `unicode_escape` and `raw_unicode_escape` codecs (ADR-300).
//!
//! `unicode_escape` decodes `\n`, `\t`, octal, `\xNN`, `\uNNNN`, `\UNNNNNNNN`
//! and `\N{name}` (Unicode names through `unicode_names2`), and encodes
//! non-printable / non-latin-1 characters back to those escapes. The raw
//! variant only recognises `\u` / `\U` and leaves every other byte alone.
//!
//! Deviations (documented in ADR-300): CPython can keep lone surrogates
//! (`\ud800`, `\ud83d\ude00`), which Rust `String` cannot represent, so those
//! inputs report a decode error at the backslash. `\N{name}` uses
//! `unicode_names2` (Unicode 17 names, loose matching) instead of CPython's
//! `unicodedata.lookup` (Unicode 15, exact spacing/hyphens).

pub(super) fn decode_unicode_escape(data: &[u8]) -> Result<String, usize> {
    let mut out = String::with_capacity(data.len());
    let mut index = 0_usize;
    while index < data.len() {
        let byte = data[index];
        if byte != b'\\' {
            out.push(char::from(byte));
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        if index >= data.len() {
            return Err(start);
        }
        let escape = data[index];
        index += 1;
        match escape {
            b'\\' => out.push('\\'),
            b'\'' => out.push('\''),
            b'"' => out.push('"'),
            b'a' => out.push('\u{07}'),
            b'b' => out.push('\u{08}'),
            b'f' => out.push('\u{0C}'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'v' => out.push('\u{0B}'),
            b'\n' => {}
            b'0'..=b'7' => {
                let mut value = u32::from(escape - b'0');
                let mut digits = 1;
                while digits < 3 && index < data.len() && (b'0'..=b'7').contains(&data[index]) {
                    value = value * 8 + u32::from(data[index] - b'0');
                    index += 1;
                    digits += 1;
                }
                out.push(char::from_u32(value).unwrap_or('\u{FFFD}'));
            }
            b'x' => {
                let value = parse_hex(data, &mut index, 2).ok_or(start)?;
                out.push(char::from_u32(value).ok_or(start)?);
            }
            b'u' => {
                let value = parse_hex(data, &mut index, 4).ok_or(start)?;
                out.push(char::from_u32(value).ok_or(start)?);
            }
            b'U' => {
                let value = parse_hex(data, &mut index, 8).ok_or(start)?;
                out.push(char::from_u32(value).ok_or(start)?);
            }
            b'N' => {
                if index >= data.len() || data[index] != b'{' {
                    return Err(start);
                }
                index += 1;
                let name_start = index;
                while index < data.len() && data[index] != b'}' {
                    index += 1;
                }
                if index >= data.len() {
                    return Err(start);
                }
                let name = std::str::from_utf8(&data[name_start..index]).map_err(|_| start)?;
                index += 1;
                let character = unicode_names2::character(name).ok_or(start)?;
                out.push(character);
            }
            other => {
                out.push('\\');
                out.push(char::from(other));
            }
        }
    }
    Ok(out)
}

pub(super) fn decode_raw_unicode_escape(data: &[u8]) -> Result<String, usize> {
    let mut out = String::with_capacity(data.len());
    let mut index = 0_usize;
    while index < data.len() {
        let byte = data[index];
        if byte != b'\\' {
            out.push(char::from(byte));
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        if index >= data.len() {
            out.push('\\');
            break;
        }
        let escape = data[index];
        index += 1;
        match escape {
            b'u' => {
                let value = parse_hex(data, &mut index, 4).ok_or(start)?;
                out.push(char::from_u32(value).ok_or(start)?);
            }
            b'U' => {
                let value = parse_hex(data, &mut index, 8).ok_or(start)?;
                out.push(char::from_u32(value).ok_or(start)?);
            }
            other => {
                out.push('\\');
                out.push(char::from(other));
            }
        }
    }
    Ok(out)
}

fn parse_hex(data: &[u8], index: &mut usize, digits: usize) -> Option<u32> {
    if *index + digits > data.len() {
        return None;
    }
    let mut value = 0_u32;
    for byte in &data[*index..*index + digits] {
        let digit = (*byte as char).to_digit(16)?;
        value = value * 16 + digit;
    }
    *index += digits;
    Some(value)
}

pub(super) fn encode_unicode_escape(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for character in text.chars() {
        let code = character as u32;
        match character {
            '\\' => out.extend_from_slice(b"\\\\"),
            '\t' => out.extend_from_slice(b"\\t"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            _ if code < 0x20 || (0x7F..0x100).contains(&code) => {
                out.extend_from_slice(format!("\\x{code:02x}").as_bytes());
            }
            _ if code < 0x100 => out.push(code as u8),
            _ if code < 0x10000 => out.extend_from_slice(format!("\\u{code:04x}").as_bytes()),
            _ => out.extend_from_slice(format!("\\U{code:08x}").as_bytes()),
        }
    }
    out
}

pub(super) fn encode_raw_unicode_escape(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for character in text.chars() {
        let code = character as u32;
        if code < 0x100 {
            out.push(code as u8);
        } else if code < 0x10000 {
            out.extend_from_slice(format!("\\u{code:04x}").as_bytes());
        } else {
            out.extend_from_slice(format!("\\U{code:08x}").as_bytes());
        }
    }
    out
}

/// Whether `tail` (which starts at the failing backslash) is an escape the
/// next chunk could still complete.
pub(super) fn unicode_escape_incomplete(tail: &[u8]) -> bool {
    if tail.first() != Some(&b'\\') {
        return false;
    }
    if tail.len() == 1 {
        return true;
    }
    let rest = &tail[2..];
    match tail[1] {
        b'x' => tail.len() <= 3 && rest.iter().all(u8::is_ascii_hexdigit),
        b'u' => tail.len() <= 5 && rest.iter().all(u8::is_ascii_hexdigit),
        b'U' => tail.len() <= 9 && rest.iter().all(u8::is_ascii_hexdigit),
        b'N' => {
            if tail.len() == 2 {
                return true;
            }
            tail[2] == b'{' && !tail[3..].contains(&b'}')
        }
        _ => false,
    }
}

pub(super) fn raw_unicode_escape_incomplete(tail: &[u8]) -> bool {
    if tail.first() != Some(&b'\\') {
        return false;
    }
    if tail.len() == 1 {
        return true;
    }
    let rest = &tail[2..];
    match tail[1] {
        b'u' => tail.len() <= 5 && rest.iter().all(u8::is_ascii_hexdigit),
        b'U' => tail.len() <= 9 && rest.iter().all(u8::is_ascii_hexdigit),
        _ => false,
    }
}

/// Length of `data` that can be decoded now. Unlike `unicode_escape`, a lone
/// trailing backslash decodes to a literal backslash, so the incremental
/// decoder cannot rely on a decode error to find the hold-back point; this
/// scan mirrors CPython's `final=False` pass and stops at an unfinished
/// `\u` / `\U` escape (or a trailing backslash).
pub(crate) fn raw_unicode_escape_ready(data: &[u8]) -> usize {
    let mut index = 0_usize;
    while index < data.len() {
        if data[index] != b'\\' {
            index += 1;
            continue;
        }
        if index + 1 >= data.len() {
            return index;
        }
        let escape = data[index + 1];
        if escape == b'u' || escape == b'U' {
            let digits = if escape == b'u' { 4 } else { 8 };
            let start = index + 2;
            let available = (data.len() - start).min(digits);
            if !data[start..start + available]
                .iter()
                .all(u8::is_ascii_hexdigit)
            {
                // Malformed: let the strict decoder report the backslash.
                return data.len();
            }
            if available < digits {
                return index;
            }
            index = start + digits;
        } else {
            index += 2;
        }
    }
    data.len()
}
