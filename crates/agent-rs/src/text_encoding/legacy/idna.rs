//! CPython's `idna` codec (IDNA 2003: RFC 3490 + Nameprep RFC 3491), ported
//! from `Lib/encodings/idna.py` with the Unicode 3.2 tables in `idna_tables/`
//! (ADR-300).
//!
//! CPython raises a plain `UnicodeError` (not `UnicodeDecodeError` /
//! `UnicodeEncodeError`) for invalid labels, so `decode_file_bytes` lets it
//! escape and `encode_text` never formats an `EncodeError`. This port reports
//! them as ordinary decode/encode failures: the offset of a non-ASCII byte in
//! a label (matching CPython's `UnicodeDecodeError.start`, which is relative
//! to the label) or 0 for label-level failures.

use super::idna_tables;
use super::punycode;

const ACE_PREFIX: &[u8] = b"xn--";
const DOTS: [char; 4] = ['.', '\u{3002}', '\u{FF0E}', '\u{FF61}'];

fn is_b1(code: u32) -> bool {
    matches!(
        code,
        173 | 847 | 6150 | 6155 | 6156 | 6157 | 8203 | 8204 | 8205 | 8288 | 65279
    ) || (65024..65040).contains(&code)
}

fn decompose(code: u32, out: &mut Vec<u32>) {
    if (0xAC00..=0xD7A3).contains(&code) {
        let syllable = code - 0xAC00;
        out.push(0x1100 + syllable / 588);
        out.push(0x1161 + (syllable % 588) / 28);
        if !syllable.is_multiple_of(28) {
            out.push(0x11A7 + syllable % 28);
        }
        return;
    }
    if let Some(text) = idna_tables::nfkd(code) {
        out.extend(text.chars().map(|character| character as u32));
        return;
    }
    out.push(code);
}

fn reorder(chars: &mut [u32]) {
    for index in 1..chars.len() {
        let class = idna_tables::ccc(chars[index]);
        if class == 0 {
            continue;
        }
        let mut cursor = index;
        while cursor > 0 && idna_tables::ccc(chars[cursor - 1]) > class {
            chars.swap(cursor - 1, cursor);
            cursor -= 1;
        }
    }
}

fn compose_pair(first: u32, second: u32) -> Option<u32> {
    if (0x1100..=0x1112).contains(&first) && (0x1161..=0x1175).contains(&second) {
        return Some(0xAC00 + ((first - 0x1100) * 21 + (second - 0x1161)) * 28);
    }
    if (0xAC00..=0xD7A3).contains(&first)
        && (first - 0xAC00).is_multiple_of(28)
        && (0x11A8..=0x11C2).contains(&second)
    {
        return Some(first + (second - 0x11A7));
    }
    idna_tables::compose(first, second)
}

fn compose(chars: &[u32]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::with_capacity(chars.len());
    let mut starter: Option<usize> = None;
    let mut last_class = 0_u8;
    for &code in chars {
        let class = idna_tables::ccc(code);
        if let Some(index) = starter
            && (last_class == 0 || last_class < class)
            && let Some(composed) = compose_pair(out[index], code)
        {
            out[index] = composed;
            continue;
        }
        if class == 0 {
            starter = Some(out.len());
            last_class = 0;
        } else {
            last_class = class;
        }
        out.push(code);
    }
    out
}

/// Unicode 3.2 NFKC, the normalization `nameprep` applies.
pub(super) fn nfkc(text: &str) -> String {
    let mut chars: Vec<u32> = Vec::with_capacity(text.len());
    for character in text.chars() {
        decompose(character as u32, &mut chars);
    }
    reorder(&mut chars);
    compose(&chars)
        .into_iter()
        .filter_map(char::from_u32)
        .collect()
}

/// `encodings.idna.nameprep`: map (B.1 / B.2), NFKC, prohibit, bidi checks.
pub(super) fn nameprep(label: &str) -> Result<String, ()> {
    let mut mapped = String::with_capacity(label.len());
    for character in label.chars() {
        let code = character as u32;
        if is_b1(code) {
            continue;
        }
        match idna_tables::b2(code) {
            Some(text) => mapped.push_str(text),
            None => mapped.push(character),
        }
    }
    let normalized = nfkc(&mapped);
    let mut randal = Vec::with_capacity(normalized.len());
    for character in normalized.chars() {
        let code = character as u32;
        if idna_tables::prohibited(code) {
            return Err(());
        }
        randal.push(idna_tables::randal(code));
    }
    if randal.iter().any(|&value| value) {
        if normalized
            .chars()
            .any(|character| idna_tables::lcat(character as u32))
        {
            return Err(());
        }
        if !randal.first().copied().unwrap_or(false) || !randal.last().copied().unwrap_or(false) {
            return Err(());
        }
    }
    Ok(normalized)
}

fn to_ascii(label: &str) -> Result<Vec<u8>, usize> {
    if label.is_ascii() {
        let bytes = label.as_bytes();
        if !bytes.is_empty() && bytes.len() < 64 {
            return Ok(bytes.to_vec());
        }
        return Err(0);
    }
    let prepped = nameprep(label).map_err(|_| 0_usize)?;
    if prepped.is_ascii() {
        let bytes = prepped.as_bytes();
        if !bytes.is_empty() && bytes.len() < 64 {
            return Ok(bytes.to_vec());
        }
        return Err(0);
    }
    if prepped.starts_with("xn--") {
        return Err(0);
    }
    let mut bytes = ACE_PREFIX.to_vec();
    bytes.extend_from_slice(&punycode::encode(&prepped));
    if !bytes.is_empty() && bytes.len() < 64 {
        Ok(bytes)
    } else {
        Err(0)
    }
}

fn to_unicode(label: &[u8]) -> Result<String, usize> {
    if label.len() > 1024 {
        return Err(0);
    }
    if !label.starts_with(ACE_PREFIX) {
        if let Some(index) = label.iter().position(|byte| *byte >= 0x80) {
            return Err(index);
        }
        return Ok(label.iter().map(|byte| char::from(*byte)).collect());
    }
    let rest = &label[ACE_PREFIX.len()..];
    let result = punycode::decode(rest)?;
    let label2 = to_ascii(&result).map_err(|_| 0_usize)?;
    if label.to_ascii_lowercase() != label2 {
        return Err(0);
    }
    Ok(result)
}

pub(super) fn decode(data: &[u8]) -> Result<String, usize> {
    if data.is_empty() {
        return Ok(String::new());
    }
    if !data
        .windows(ACE_PREFIX.len())
        .any(|window| window == ACE_PREFIX)
        && data.iter().all(|byte| *byte < 0x80)
    {
        return Ok(data.iter().map(|byte| char::from(*byte)).collect());
    }
    let mut labels: Vec<&[u8]> = data.split(|byte| *byte == b'.').collect();
    let trailing_dot = if labels.last().is_some_and(|label| label.is_empty()) {
        labels.pop();
        "."
    } else {
        ""
    };
    let mut out = String::new();
    for (index, label) in labels.iter().enumerate() {
        if index > 0 {
            out.push('.');
        }
        out.push_str(&to_unicode(label)?);
    }
    out.push_str(trailing_dot);
    Ok(out)
}

fn segments(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0_usize;
    for (index, character) in text.char_indices() {
        if DOTS.contains(&character) {
            out.push((start, &text[start..index]));
            start = index + character.len_utf8();
        }
    }
    out.push((start, &text[start..]));
    out
}

pub(super) fn encode(text: &str) -> Result<Vec<u8>, usize> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.is_ascii() {
        let bytes = text.as_bytes();
        let mut offset = 0_usize;
        let labels: Vec<&[u8]> = bytes.split(|byte| *byte == b'.').collect();
        for (index, label) in labels.iter().enumerate() {
            if index + 1 == labels.len() {
                if label.len() >= 64 {
                    return Err(offset);
                }
            } else if label.is_empty() || label.len() >= 64 {
                return Err(offset);
            }
            offset += label.len() + 1;
        }
        return Ok(bytes.to_vec());
    }
    let mut parts = segments(text);
    let trailing_dot = if parts.last().is_some_and(|(_, label)| label.is_empty()) {
        parts.pop();
        true
    } else {
        false
    };
    let mut out = Vec::new();
    for (index, (offset, label)) in parts.iter().enumerate() {
        if index > 0 {
            out.push(b'.');
        }
        out.extend_from_slice(&to_ascii(label).map_err(|_| *offset)?);
    }
    if trailing_dot {
        out.push(b'.');
    }
    Ok(out)
}
