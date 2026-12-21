//! CPython-compatible codecs outside the hand-written set (`codec.rs`).
//!
//! Decoding uses `charset-normalizer-core`'s strict decoders, which are
//! generated from CPython's own codec tables (all 98 codecs the detector can
//! suggest). Encoding reverses the same public decode tables, with the
//! per-codec overrides generated from CPython in `overrides/`; the stateful
//! codecs (`hz`, `iso2022_*`, `utf-7`) get explicit encoders because their
//! output is a byte stream with designations, not a per-character table.
//!
//! CPython's remaining text codecs live here too (ADR-300): five single-byte
//! tables outside the detector's 99 names (`extra_tables.rs`), the Windows
//! code pages `mbcs` / `oem`, `unicode-escape` / `raw-unicode-escape`,
//! `punycode` and `idna`.

use charset_normalizer_core::decoders as cn;

/// Canonical names handled here (everything `codec.rs` does not implement by
/// hand). Kept sorted so `codec_for_canonical` can binary-search it.
pub(super) const LEGACY_CANONICALS: &[&str] = &[
    "big5",
    "big5hkscs",
    "cp037",
    "cp1006",
    "cp1026",
    "cp1125",
    "cp1140",
    "cp1250",
    "cp1251",
    "cp1253",
    "cp1254",
    "cp1255",
    "cp1256",
    "cp1257",
    "cp1258",
    "cp273",
    "cp424",
    "cp437",
    "cp500",
    "cp720",
    "cp737",
    "cp775",
    "cp850",
    "cp852",
    "cp855",
    "cp856",
    "cp857",
    "cp858",
    "cp860",
    "cp861",
    "cp862",
    "cp863",
    "cp864",
    "cp865",
    "cp866",
    "cp869",
    "cp874",
    "cp875",
    "cp932",
    "cp949",
    "cp950",
    "euc_jis_2004",
    "euc_jisx0213",
    "euc_jp",
    "euc_kr",
    "gb18030",
    "gb2312",
    "gbk",
    "hp-roman8",
    "hz",
    "idna",
    "iso2022_jp",
    "iso2022_jp_1",
    "iso2022_jp_2",
    "iso2022_jp_2004",
    "iso2022_jp_3",
    "iso2022_jp_ext",
    "iso2022_kr",
    "iso8859-10",
    "iso8859-11",
    "iso8859-13",
    "iso8859-14",
    "iso8859-15",
    "iso8859-16",
    "iso8859-2",
    "iso8859-3",
    "iso8859-4",
    "iso8859-5",
    "iso8859-6",
    "iso8859-7",
    "iso8859-8",
    "iso8859-9",
    "johab",
    "koi8-r",
    "koi8-t",
    "koi8-u",
    "kz1048",
    "mac-arabic",
    "mac-croatian",
    "mac-cyrillic",
    "mac-farsi",
    "mac-greek",
    "mac-iceland",
    "mac-latin2",
    "mac-roman",
    "mac-romanian",
    "mac-turkish",
    "mbcs",
    "oem",
    "palmos",
    "ptcp154",
    "punycode",
    "raw-unicode-escape",
    "shift_jis",
    "shift_jis_2004",
    "shift_jisx0213",
    "tis-620",
    "unicode-escape",
    "utf-7",
];

/// Strict decode; `Err(offset)` is the start of the first invalid sequence,
/// matching CPython's `UnicodeDecodeError.start`.
pub(super) fn decode(canonical: &str, body: &[u8]) -> Result<String, usize> {
    if extra_tables::table(canonical).is_some() {
        return extra::decode(canonical, body);
    }
    match canonical {
        "mbcs" | "oem" => return codepage::decode(canonical, body),
        "unicode-escape" => return escape::decode_unicode_escape(body),
        "raw-unicode-escape" => return escape::decode_raw_unicode_escape(body),
        "punycode" => return punycode::decode(body),
        "idna" => return idna::decode(body),
        _ => {}
    }
    match cn::decode_strict(canonical, body) {
        Ok(text) => Ok(text),
        Err(()) => Err(error_offset(canonical, body)),
    }
}

/// Decode replacing malformed sequences (grep's `decode_search_text` path).
pub(super) fn decode_lossy(canonical: &str, body: &[u8]) -> String {
    if extra_tables::table(canonical).is_some() {
        return extra::decode_lossy(canonical, body);
    }
    match canonical {
        "mbcs" | "oem" => return codepage::decode_lossy(canonical, body),
        "unicode-escape" => return escape::decode_unicode_escape(body).unwrap_or_default(),
        "raw-unicode-escape" => {
            return escape::decode_raw_unicode_escape(body).unwrap_or_default();
        }
        "punycode" => return punycode::decode(body).unwrap_or_default(),
        "idna" => return idna::decode(body).unwrap_or_default(),
        _ => {}
    }
    cn::decode_ignore(canonical, body)
}

/// Find CPython's `UnicodeDecodeError.start` using only the strict decoder.
///
/// A prefix is decodable exactly at sequence boundaries up to the first bad
/// offset `p` (and never beyond it); shorter prefixes inside a valid
/// multi-byte sequence fail only because they are truncated. So
/// `near(k) = exists j in [k, k + LOOKAHEAD] with decode(body[..j]) is Ok`
/// is true exactly when `k <= p`, and binary searching the largest such `k`
/// yields `p`. `LOOKAHEAD` covers every codec's longest sequence (4-byte
/// UTF-32/gb18030, 6-byte ISO-2022 escapes); `utf-7` shifts can be
/// arbitrarily long, so it gets its own scanner.
fn error_offset(canonical: &str, body: &[u8]) -> usize {
    if canonical == "utf-7" {
        return utf7_error_offset(body);
    }
    const LOOKAHEAD: usize = 8;
    let len = body.len();
    let near = |k: usize| -> bool {
        let end = (k + LOOKAHEAD).min(len);
        (k..=end).any(|j| cn::decode_strict(canonical, &body[..j]).is_ok())
    };
    let mut lo = 0_usize;
    let mut hi = len;
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if near(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

fn b64_value(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// CPython's utf-7 errors start at the offending non-ASCII byte or at the `+`
/// that opens an invalid shift; mirror that scan (surrogate units are errors
/// here because Rust strings cannot hold lone surrogates).
fn utf7_error_offset(data: &[u8]) -> usize {
    let len = data.len();
    let mut i = 0_usize;
    while i < len {
        let byte = data[i];
        if byte >= 0x80 {
            return i;
        }
        if byte != b'+' {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i + 1;
        if j < len && data[j] == b'-' {
            i = j + 1;
            continue;
        }
        let mut acc: u64 = 0;
        let mut bits: u32 = 0;
        let mut units: Vec<u16> = Vec::new();
        while j < len {
            let Some(value) = b64_value(data[j]) else {
                break;
            };
            acc = (acc << 6) | u64::from(value);
            bits += 6;
            while bits >= 16 {
                bits -= 16;
                units.push(((acc >> bits) & 0xFFFF) as u16);
            }
            if bits == 0 {
                acc = 0;
            } else {
                acc &= (1_u64 << bits) - 1;
            }
            j += 1;
        }
        let terminated = j < len && data[j] == b'-';
        if j == i + 1 && j < len && !terminated {
            return start;
        }
        if bits != 0 && !((bits == 2 || bits == 4) && acc == 0) {
            return start;
        }
        let mut k = 0_usize;
        while k < units.len() {
            let unit = units[k];
            if (0xD800..=0xDBFF).contains(&unit) {
                if k + 1 < units.len() && (0xDC00..=0xDFFF).contains(&units[k + 1]) {
                    k += 2;
                } else {
                    return start;
                }
            } else if (0xDC00..=0xDFFF).contains(&unit) {
                return start;
            } else {
                k += 1;
            }
        }
        i = if terminated { j + 1 } else { j };
    }
    len
}

/// Index of a trailing `+`-shift that has not been terminated yet (its
/// base64 run reaches the end of `data`), for the streaming decoder.
pub(super) fn utf7_open_shift(data: &[u8]) -> Option<usize> {
    let mut i = 0_usize;
    while i < data.len() {
        if data[i] != b'+' {
            i += 1;
            continue;
        }
        if i + 1 < data.len() && data[i + 1] == b'-' {
            i += 2;
            continue;
        }
        let mut j = i + 1;
        while j < data.len() && b64_value(data[j]).is_some() {
            j += 1;
        }
        if j == data.len() {
            return Some(i);
        }
        i = if data[j] == b'-' { j + 1 } else { j };
    }
    None
}

/// Strict encode; `Err(byte_index)` is the byte offset in `text` of the first
/// character CPython's encoder rejects.
pub(super) fn encode(canonical: &str, text: &str) -> Result<Vec<u8>, usize> {
    match canonical {
        "mbcs" | "oem" => codepage::encode(canonical, text),
        "unicode-escape" => Ok(escape::encode_unicode_escape(text)),
        "raw-unicode-escape" => Ok(escape::encode_raw_unicode_escape(text)),
        "punycode" => Ok(punycode::encode(text)),
        "idna" => idna::encode(text),
        "utf-7" => Ok(encode_utf7(text)),
        "hz" => encode_hz(text),
        "iso2022_jp" | "iso2022_jp_1" | "iso2022_jp_2" | "iso2022_jp_2004" | "iso2022_jp_3"
        | "iso2022_jp_ext" | "iso2022_kr" => encode_iso2022(canonical, text),
        "gb18030" => encode_gb18030(text),
        "euc_kr" => encode_euc_kr(text),
        _ => {
            let table = encode_table(canonical);
            let mut out = Vec::with_capacity(text.len());
            for (index, character) in text.char_indices() {
                match lookup(table, character as u32) {
                    Some(code) => push_code(&mut out, code),
                    None => return Err(index),
                }
            }
            Ok(out)
        }
    }
}

fn lookup(table: &[(u32, u32)], code: u32) -> Option<u32> {
    table
        .binary_search_by_key(&code, |(character, _)| *character)
        .ok()
        .map(|index| table[index].1)
}

fn push_code(out: &mut Vec<u8>, code: u32) {
    if code <= 0xFF {
        out.push(code as u8);
    } else if code <= 0xFFFF {
        out.push((code >> 8) as u8);
        out.push(code as u8);
    } else if code <= 0xFF_FFFF {
        out.push((code >> 16) as u8);
        out.push((code >> 8) as u8);
        out.push(code as u8);
    } else {
        out.extend_from_slice(&code.to_be_bytes());
    }
}

mod codepage;
mod encode;
mod escape;
mod extra;
mod extra_tables;
mod idna;
mod idna_tables;
mod incremental;
mod punycode;
mod stateful;
#[cfg(test)]
mod tests;

use encode::{encode_euc_kr, encode_gb18030, encode_hz, encode_table, encode_utf7};
pub(crate) use escape::raw_unicode_escape_ready;
pub(super) use incremental::{incomplete_tail, is_stateful, state_prefix};
use stateful::encode_iso2022;
