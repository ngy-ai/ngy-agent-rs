//! Encode tables and the stateless encoders.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use charset_normalizer_core::decoders as cn;
use charset_normalizer_core::tables_codecs::decode_1b;

use super::super::overrides;
use super::extra_tables;
use super::stateful::planes;
use super::{lookup, push_code};

/// Reverse of the decode tables, cached per codec.
pub(super) fn encode_table(canonical: &str) -> &'static [(u32, u32)] {
    type TableCache = HashMap<String, &'static [(u32, u32)]>;
    static CACHE: OnceLock<Mutex<TableCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(table) = cache.lock().expect("encode table cache").get(canonical) {
        return table;
    }
    let built: &'static [(u32, u32)] = Box::leak(build_encode_table(canonical).into_boxed_slice());
    cache
        .lock()
        .expect("encode table cache")
        .insert(canonical.to_string(), built);
    built
}

fn build_encode_table(canonical: &str) -> Vec<(u32, u32)> {
    let mut map: HashMap<u32, u32> = HashMap::new();
    let first_wins = matches!(
        canonical,
        "cp932"
            | "cp949"
            | "cp950"
            | "euc_kr"
            | "gb2312"
            | "gbk"
            | "shift_jis"
            | "euc_jp"
            | "euc_jis_2004"
            | "euc_jisx0213"
            | "shift_jis_2004"
            | "shift_jisx0213"
    );
    {
        let mut insert = |character: char, code: u32| {
            if first_wins {
                map.entry(character as u32).or_insert(code);
            } else {
                map.insert(character as u32, code);
            }
        };
        match canonical {
            "big5" => {
                ascii_singles(&mut insert);
                pair_table(&mut insert, cn::T_BIG5_D);
            }
            "big5hkscs" => {
                ascii_singles(&mut insert);
                pair_table(&mut insert, cn::T_HKS_D);
            }
            "cp950" => {
                ascii_singles(&mut insert);
                merged_pair_tables(&mut insert, cn::T_BIG5_D, cn::T_CP950_X);
            }
            "cp932" => {
                cp932_singles(&mut insert);
                merged_pair_tables(&mut insert, cn::T_SJ_D, cn::T_CP932_X);
            }
            "shift_jis" => {
                shift_singles(&mut insert);
                pair_table(&mut insert, cn::T_SJ_D);
            }
            "shift_jis_2004" => {
                shift2004_singles(&mut insert);
                merged_pair_tables(&mut insert, cn::T_XS21_D, cn::T_XS04_X);
            }
            "shift_jisx0213" => {
                shift2004_singles(&mut insert);
                pair_table(&mut insert, cn::T_XS21_D);
            }
            "cp949" => {
                ascii_singles(&mut insert);
                merged_pair_tables(&mut insert, cn::T_EK_D, cn::T_CP949_X);
            }
            "euc_kr" => {
                // KS X 1001 pairs plus U+3164 (HANGUL FILLER); the other UHC
                // syllables CPython decomposes into jamo in `encode_euc_kr`.
                ascii_singles(&mut insert);
                pair_table(&mut insert, cn::T_EK_D);
                insert('\u{3164}', 0xA4D4);
            }
            "gb2312" => {
                ascii_singles(&mut insert);
                pair_table(&mut insert, cn::T_GB2312_D);
            }
            "gbk" => {
                ascii_singles(&mut insert);
                pair_table(&mut insert, cn::T_GBK_D);
            }
            "gb18030" => {
                ascii_singles(&mut insert);
                merged_pair_tables(&mut insert, cn::T_GBK_D, cn::T_GB18030_X);
            }
            "johab" => {
                ascii_singles(&mut insert);
                pair_table(&mut insert, cn::T_JOHAB_D);
            }
            "euc_jp" => {
                ascii_singles(&mut insert);
                pair_table(&mut insert, cn::T_EJ_D);
                triple_table(&mut insert, cn::T_EJ_T);
            }
            "euc_jis_2004" => {
                ascii_singles(&mut insert);
                merged_pair_tables(&mut insert, cn::T_E3_D, cn::T_E4_X);
                triple_table(&mut insert, cn::T_E34_T);
            }
            "euc_jisx0213" => {
                ascii_singles(&mut insert);
                pair_table(&mut insert, cn::T_E3_D);
                merged_triple_tables(&mut insert, cn::T_E34_T, cn::T_E3_O1);
            }
            _ if extra_tables::table(canonical).is_some() => {
                // mac-arabic / mac-croatian / mac-farsi / mac-romanian / palmos:
                // reverse the decode table with the later byte winning (the
                // generator proves this equals CPython's encode map).
                let table = extra_tables::table(canonical).expect("extra table");
                for (byte, codepoint) in table.iter().enumerate() {
                    if let Some(character) = char::from_u32(u32::from(*codepoint)) {
                        insert(character, byte as u32);
                    }
                }
            }
            _ => single_byte_table(canonical, &mut insert),
        }
    }
    overrides::apply(canonical, &mut map);
    let mut table: Vec<(u32, u32)> = map.into_iter().collect();
    table.sort_unstable_by_key(|(character, _)| *character);
    table
}

fn single_byte_table(canonical: &str, insert: &mut impl FnMut(char, u32)) {
    // `decode_1b` dispatches on the IANA spelling (`iso8859_2`, `koi8_r`, ...).
    let iana = canonical.replace('-', "_");
    for byte in 0_u8..=255 {
        if let Some(character) = decode_1b(&iana, byte)
            && character != '\u{FFFE}'
        {
            insert(character, u32::from(byte));
        }
    }
}

fn ascii_singles(insert: &mut impl FnMut(char, u32)) {
    for byte in 0_u8..0x80 {
        insert(char::from(byte), u32::from(byte));
    }
}

fn shift_singles(insert: &mut impl FnMut(char, u32)) {
    ascii_singles(insert);
    for byte in 0xA1_u8..=0xDF {
        if let Some(character) = char::from_u32(0xFF61 + u32::from(byte - 0xA1)) {
            insert(character, u32::from(byte));
        }
    }
}

fn shift2004_singles(insert: &mut impl FnMut(char, u32)) {
    for byte in 0_u8..0x80 {
        let character = match byte {
            0x5C => '\u{A5}',
            0x7E => '\u{203E}',
            other => char::from(other),
        };
        insert(character, u32::from(byte));
    }
    for byte in 0xA1_u8..=0xDF {
        if let Some(character) = char::from_u32(0xFF61 + u32::from(byte - 0xA1)) {
            insert(character, u32::from(byte));
        }
    }
}

fn cp932_singles(insert: &mut impl FnMut(char, u32)) {
    for byte in 0_u8..0x80 {
        insert(char::from(byte), u32::from(byte));
    }
    insert('\u{80}', 0x80);
    insert('\u{F8F0}', 0xA0);
    for byte in 0xA1_u8..=0xDF {
        if let Some(character) = char::from_u32(0xFF61 + u32::from(byte - 0xA1)) {
            insert(character, u32::from(byte));
        }
    }
    for byte in 0xFD_u8..=0xFF {
        if let Some(character) = char::from_u32(0xF8F1 + u32::from(byte - 0xFD)) {
            insert(character, u32::from(byte));
        }
    }
}

fn pair_table(insert: &mut impl FnMut(char, u32), table: &[(u16, char)]) {
    for &(key, character) in table {
        insert(character, u32::from(key));
    }
}

/// Merge two same-length tables by key (the extra table wins on overlap, as
/// the decoders do) and insert in ascending key order.
fn merged_pair_tables(
    insert: &mut impl FnMut(char, u32),
    base: &[(u16, char)],
    extra: &[(u16, char)],
) {
    let mut merged: BTreeMap<u16, char> = base.iter().copied().collect();
    merged.extend(extra.iter().copied());
    for (key, character) in merged {
        insert(character, u32::from(key));
    }
}

fn triple_table(insert: &mut impl FnMut(char, u32), table: &[(u16, char)]) {
    for &(key, character) in table {
        insert(character, 0x8F_0000 | u32::from(key));
    }
}

fn merged_triple_tables(
    insert: &mut impl FnMut(char, u32),
    base: &[(u16, char)],
    extra: &[(u16, char)],
) {
    let mut merged: BTreeMap<u16, char> = base.iter().copied().collect();
    merged.extend(extra.iter().copied());
    for (key, character) in merged {
        insert(character, 0x8F_0000 | u32::from(key));
    }
}

/// `gb18030` 4-byte form: every Unicode scalar has a quad, so this only fails
/// for surrogates (which Rust strings cannot contain).
pub(super) fn encode_gb18030(text: &str) -> Result<Vec<u8>, usize> {
    let table = encode_table("gb18030");
    let mut out = Vec::with_capacity(text.len());
    for (index, character) in text.char_indices() {
        if let Some(code) = lookup(table, character as u32) {
            push_code(&mut out, code);
            continue;
        }
        match gb4_bytes(character as u32) {
            Some(bytes) => out.extend_from_slice(&bytes),
            None => return Err(index),
        }
    }
    Ok(out)
}

/// CPython's `euc_kr` encoder falls back to a jamo decomposition for Hangul
/// syllables outside KS X 1001: `ㅤ` (U+3164) + leading jamo + vowel jamo +
/// trailing jamo (or another `ㅤ` when the syllable has no final consonant).
/// The result is 8 bytes that `euc_kr` itself cannot decode, but that is what
/// `str.encode("euc_kr")` produces.
pub(super) fn encode_euc_kr(text: &str) -> Result<Vec<u8>, usize> {
    const LEADING: [u16; 19] = [
        0xA4A1, 0xA4A2, 0xA4A4, 0xA4A7, 0xA4A8, 0xA4A9, 0xA4B1, 0xA4B2, 0xA4B3, 0xA4B5, 0xA4B6,
        0xA4B7, 0xA4B8, 0xA4B9, 0xA4BA, 0xA4BB, 0xA4BC, 0xA4BD, 0xA4BE,
    ];
    const VOWEL: [u16; 21] = [
        0xA4BF, 0xA4C0, 0xA4C1, 0xA4C2, 0xA4C3, 0xA4C4, 0xA4C5, 0xA4C6, 0xA4C7, 0xA4C8, 0xA4C9,
        0xA4CA, 0xA4CB, 0xA4CC, 0xA4CD, 0xA4CE, 0xA4CF, 0xA4D0, 0xA4D1, 0xA4D2, 0xA4D3,
    ];
    const TRAILING: [u16; 27] = [
        0xA4A1, 0xA4A2, 0xA4A3, 0xA4A4, 0xA4A5, 0xA4A6, 0xA4A7, 0xA4A9, 0xA4AA, 0xA4AB, 0xA4AC,
        0xA4AD, 0xA4AE, 0xA4AF, 0xA4B0, 0xA4B1, 0xA4B2, 0xA4B4, 0xA4B5, 0xA4B6, 0xA4B7, 0xA4B8,
        0xA4BA, 0xA4BB, 0xA4BC, 0xA4BD, 0xA4BE,
    ];
    let table = encode_table("euc_kr");
    let mut out = Vec::with_capacity(text.len());
    for (index, character) in text.char_indices() {
        let code = character as u32;
        if let Some(value) = lookup(table, code) {
            push_code(&mut out, value);
            continue;
        }
        if (0xAC00..=0xD7A3).contains(&code) {
            let syllable = code - 0xAC00;
            let leading = (syllable / 588) as usize;
            let vowel = ((syllable % 588) / 28) as usize;
            let trailing = (syllable % 28) as usize;
            out.extend_from_slice(&[0xA4, 0xD4]);
            out.extend_from_slice(&LEADING[leading].to_be_bytes());
            out.extend_from_slice(&VOWEL[vowel].to_be_bytes());
            if trailing == 0 {
                out.extend_from_slice(&[0xA4, 0xD4]);
            } else {
                out.extend_from_slice(&TRAILING[trailing - 1].to_be_bytes());
            }
            continue;
        }
        return Err(index);
    }
    Ok(out)
}

fn gb4_bytes(scalar: u32) -> Option<[u8; 4]> {
    for &(lo, hi, base) in cn::GB4_SEGS {
        if scalar >= base && scalar <= base + (hi - lo) {
            let ptr = lo + (scalar - base);
            let b1 = ptr / 12600 + 0x81;
            let rem = ptr % 12600;
            let b2 = rem / 1260 + 0x30;
            let rem = rem % 1260;
            let b3 = rem / 10 + 0x81;
            let b4 = rem % 10 + 0x30;
            return Some([b1 as u8, b2 as u8, b3 as u8, b4 as u8]);
        }
    }
    None
}

pub(super) fn encode_utf7(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut acc: u64 = 0;
    let mut bits: u32 = 0;
    let mut in_shift = false;
    let flush = |out: &mut Vec<u8>, acc: &mut u64, bits: &mut u32| {
        while *bits >= 6 {
            *bits -= 6;
            let value = ((*acc >> *bits) & 0x3F) as u8;
            out.push(b64_char(value));
        }
    };
    for character in text.chars() {
        let code = character as u32;
        if code < 0x80 && character != '+' {
            if in_shift {
                if bits > 0 {
                    out.push(b64_char((acc << (6 - bits)) as u8 & 0x3F));
                    acc = 0;
                    bits = 0;
                }
                // CPython only closes the shift with `-` when the next
                // character could continue it (base64 alphabet or `-`);
                // any other ASCII character terminates it implicitly.
                if character.is_ascii_alphanumeric() || character == '/' || character == '-' {
                    out.push(b'-');
                }
                in_shift = false;
            }
            out.push(code as u8);
            continue;
        }
        if character == '+' && !in_shift {
            out.extend_from_slice(b"+-");
            continue;
        }
        if !in_shift {
            out.push(b'+');
            in_shift = true;
        }
        let mut buffer = [0_u16; 2];
        for unit in character.encode_utf16(&mut buffer) {
            acc = (acc << 16) | u64::from(*unit);
            bits += 16;
            flush(&mut out, &mut acc, &mut bits);
        }
    }
    if in_shift {
        if bits > 0 {
            out.push(b64_char((acc << (6 - bits)) as u8 & 0x3F));
        }
        out.push(b'-');
    }
    out
}

fn b64_char(value: u8) -> u8 {
    match value {
        0..=25 => b'A' + value,
        26..=51 => b'a' + (value - 26),
        52..=61 => b'0' + (value - 52),
        62 => b'+',
        _ => b'/',
    }
}

pub(super) fn encode_hz(text: &str) -> Result<Vec<u8>, usize> {
    let gb = planes().gb();
    let mut out = Vec::with_capacity(text.len());
    let mut dbcs = false;
    for (index, character) in text.char_indices() {
        let code = character as u32;
        if code < 0x80 {
            if dbcs {
                out.extend_from_slice(b"~}");
                dbcs = false;
            }
            if character == '~' {
                out.extend_from_slice(b"~~");
            } else {
                out.push(code as u8);
            }
            continue;
        }
        match lookup(gb, code) {
            Some(value) => {
                if !dbcs {
                    out.extend_from_slice(b"~{");
                    dbcs = true;
                }
                out.push((value >> 8) as u8);
                out.push(value as u8);
            }
            None => return Err(index),
        }
    }
    if dbcs {
        out.extend_from_slice(b"~}");
    }
    Ok(out)
}
