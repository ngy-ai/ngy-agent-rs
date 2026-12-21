//! CPython's `punycode` codec (RFC 3492), ported from
//! `Lib/encodings/punycode.py` (ADR-300).
//!
//! The encoder never fails for a Rust string; the decoder rejects non-ASCII
//! bytes at their position (CPython raises `UnicodeDecodeError` there) and
//! reports every other malformed input at offset 0, because CPython raises a
//! plain `UnicodeError` without positions for them. Decoded code points above
//! U+10FFFF or lone surrogates are errors too (CPython raises for the former
//! and keeps a lone surrogate in its `str` for the latter, which Rust cannot
//! represent).

const DIGITS: &[u8; 36] = b"abcdefghijklmnopqrstuvwxyz0123456789";

fn t(j: u128, bias: u128) -> u128 {
    let res = 36 * (j + 1);
    if res <= bias { 1 } else { (res - bias).min(26) }
}

fn adapt(mut delta: u128, first: bool, numchars: u128) -> u128 {
    delta = if first { delta / 700 } else { delta / 2 };
    delta += delta / numchars;
    let mut divisions = 0_u128;
    while delta > 455 {
        delta /= 35;
        divisions += 36;
    }
    divisions + (36 * delta) / (delta + 38)
}

fn generalized_integer(mut n: u128, bias: u128) -> Vec<u8> {
    let mut out = Vec::new();
    let mut j = 0_u128;
    loop {
        let threshold = t(j, bias);
        if n < threshold {
            out.push(DIGITS[n as usize]);
            return out;
        }
        out.push(DIGITS[(threshold + (n - threshold) % (36 - threshold)) as usize]);
        n = (n - threshold) / (36 - threshold);
        j += 1;
    }
}

fn selective_len(text: &[char], max: u32) -> u128 {
    text.iter().filter(|c| (**c as u32) < max).count() as u128
}

fn selective_find(text: &[char], target: char, mut index: i128, mut pos: i128) -> (i128, i128) {
    let len = text.len() as i128;
    loop {
        pos += 1;
        if pos == len {
            return (-1, -1);
        }
        let c = text[pos as usize];
        if c == target {
            return (index + 1, pos);
        } else if c < target {
            index += 1;
        }
    }
}

fn insertion_unsort(text: &[char], extended: &[char]) -> Vec<u128> {
    let mut oldchar = 0x80_u32;
    let mut result = Vec::new();
    let mut oldindex = -1_i128;
    for &c in extended {
        let mut index = -1_i128;
        let mut pos = -1_i128;
        let character = c as u32;
        let curlen = selective_len(text, character);
        let mut delta = ((curlen + 1) * u128::from(character - oldchar)) as i128;
        loop {
            let (next_index, next_pos) = selective_find(text, c, index, pos);
            if next_index == -1 {
                break;
            }
            index = next_index;
            pos = next_pos;
            // `index - oldindex` may be negative for a later code point that
            // occurs earlier in the string; CPython's unbounded int keeps the
            // running delta positive overall.
            delta += index - oldindex;
            result.push((delta - 1) as u128);
            oldindex = index;
            delta = 0;
        }
        oldchar = character;
    }
    result
}

pub(super) fn encode(text: &str) -> Vec<u8> {
    let chars: Vec<char> = text.chars().collect();
    let mut base = Vec::new();
    let mut extended: Vec<char> = Vec::new();
    for &c in &chars {
        if (c as u32) < 128 {
            base.push(c as u8);
        } else if !extended.contains(&c) {
            extended.push(c);
        }
    }
    extended.sort_unstable();
    let deltas = insertion_unsort(&chars, &extended);
    let mut result = Vec::new();
    let mut bias = 72_u128;
    for (points, delta) in deltas.into_iter().enumerate() {
        result.extend_from_slice(&generalized_integer(delta, bias));
        bias = adapt(delta, points == 0, base.len() as u128 + points as u128 + 1);
    }
    if base.is_empty() {
        result
    } else {
        base.push(b'-');
        base.extend_from_slice(&result);
        base
    }
}

/// `(next_extpos, delta)`; `None` when the digits are malformed.
fn generalized_number(extended: &[u8], extpos: usize, bias: u128) -> Option<(usize, u128)> {
    let mut result = 0_u128;
    let mut w = 1_u128;
    let mut j = 0_u128;
    let mut pos = extpos;
    loop {
        if pos >= extended.len() {
            return None;
        }
        let byte = extended[pos];
        pos += 1;
        let digit = match byte {
            b'A'..=b'Z' => u128::from(byte - b'A'),
            b'0'..=b'9' => u128::from(byte - b'0') + 26,
            _ => return None,
        };
        let threshold = t(j, bias);
        result = result.checked_add(digit.checked_mul(w)?)?;
        if digit < threshold {
            return Some((pos, result));
        }
        w = w.checked_mul(36 - threshold)?;
        j += 1;
    }
}

pub(super) fn decode(data: &[u8]) -> Result<String, usize> {
    let (base_bytes, extended_bytes) = match data.iter().rposition(|byte| *byte == b'-') {
        Some(position) => (&data[..position], &data[position + 1..]),
        None => (&data[..0], data),
    };
    // CPython decodes the base and extended parts separately (`str(..., "ascii")`
    // before and after the last `-`), so a non-ASCII byte reports its position
    // within that part, not within the whole input.
    if let Some(index) = base_bytes.iter().position(|byte| *byte >= 0x80) {
        return Err(index);
    }
    if let Some(index) = extended_bytes.iter().position(|byte| *byte >= 0x80) {
        return Err(index);
    }
    let mut base: Vec<char> = base_bytes.iter().map(|byte| char::from(*byte)).collect();
    let extended: Vec<u8> = extended_bytes
        .iter()
        .map(|byte| byte.to_ascii_uppercase())
        .collect();
    let mut character = 0x80_u128;
    let mut position = -1_i128;
    let mut bias = 72_u128;
    let mut extpos = 0_usize;
    while extpos < extended.len() {
        let (next, delta) = generalized_number(&extended, extpos, bias).ok_or(0_usize)?;
        position += delta as i128 + 1;
        let length = base.len() as i128 + 1;
        character += (position / length) as u128;
        if character > 0x10FFFF {
            return Err(0);
        }
        let Some(decoded) = char::from_u32(character as u32) else {
            // Lone surrogate: CPython keeps it in `str`, Rust cannot.
            return Err(0);
        };
        position %= length;
        base.insert(position as usize, decoded);
        bias = adapt(delta, extpos == 0, base.len() as u128);
        extpos = next;
    }
    Ok(base.into_iter().collect())
}
