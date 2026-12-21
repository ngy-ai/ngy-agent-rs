//! Incremental decoding support: state prefixes and incomplete tails.

use charset_normalizer_core::decoders as cn;

use super::b64_value;
use super::{codepage, escape};

/// Whether the codec needs a state prefix to decode a later chunk on its own.
pub(in crate::text_encoding) fn is_stateful(canonical: &str) -> bool {
    matches!(
        canonical,
        "hz" | "iso2022_jp"
            | "iso2022_jp_1"
            | "iso2022_jp_2"
            | "iso2022_jp_2004"
            | "iso2022_jp_3"
            | "iso2022_jp_ext"
            | "iso2022_kr"
    )
}

/// The shortest byte prefix that puts a fresh decoder back into the state
/// reached after `consumed` bytes: the last designation escape sequence for
/// ISO-2022, `~{` for HZ's DBCS mode, empty otherwise.
pub(in crate::text_encoding) fn state_prefix(canonical: &str, consumed: &[u8]) -> Vec<u8> {
    if canonical == "hz" {
        return hz_state(consumed);
    }
    if canonical == "iso2022_kr" {
        return kr_state(consumed);
    }
    if canonical.starts_with("iso2022_") {
        return iso_state(consumed);
    }
    Vec::new()
}

fn hz_state(consumed: &[u8]) -> Vec<u8> {
    let mut dbcs = false;
    let mut i = 0_usize;
    while i < consumed.len() {
        if dbcs {
            if consumed[i] == b'~' && i + 1 < consumed.len() && consumed[i + 1] == b'}' {
                dbcs = false;
                i += 2;
            } else {
                i += 2;
            }
        } else if consumed[i] == b'~' && i + 1 < consumed.len() {
            if consumed[i + 1] == b'{' {
                dbcs = true;
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    if dbcs { b"~{".to_vec() } else { Vec::new() }
}

const ISO_DESIGNATIONS: [&[u8]; 12] = [
    b"\x1b(B", b"\x1b(J", b"\x1b(I", b"\x1b$B", b"\x1b$@", b"\x1b$(D", b"\x1b$(C", b"\x1b$(A",
    b"\x1b$(Q", b"\x1b$(O", b"\x1b$(P", b"\x1b$)C",
];

fn iso_state(consumed: &[u8]) -> Vec<u8> {
    let mut prefix: &[u8] = b"";
    let mut i = 0_usize;
    while i < consumed.len() {
        if consumed[i] == 0x1B
            && let Some(seq) = ISO_DESIGNATIONS
                .iter()
                .find(|seq| *seq != b"\x1b$)C" && consumed[i..].starts_with(seq))
        {
            prefix = if *seq == b"\x1b(B" { b"" } else { seq };
            i += seq.len();
            continue;
        }
        i += 1;
    }
    prefix.to_vec()
}

fn kr_state(consumed: &[u8]) -> Vec<u8> {
    let mut g0ks = false;
    let mut g1ks = false;
    let mut g1 = false;
    let mut i = 0_usize;
    while i < consumed.len() {
        match consumed[i] {
            0x0E => {
                g1 = true;
                i += 1;
            }
            0x0F => {
                g1 = false;
                i += 1;
            }
            0x1B => {
                if consumed[i..].starts_with(b"\x1b$)C") {
                    g1ks = true;
                    i += 4;
                } else if consumed[i..].starts_with(b"\x1b$(C") {
                    g0ks = true;
                    i += 4;
                } else if consumed[i..].starts_with(b"\x1b(B") {
                    g0ks = false;
                    i += 3;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    let mut prefix = Vec::new();
    if g0ks {
        prefix.extend_from_slice(b"\x1b$(C");
    }
    if g1ks {
        prefix.extend_from_slice(b"\x1b$)C");
    }
    if g1 {
        prefix.push(0x0E);
    }
    prefix
}

/// Whether `tail` is the start of a sequence that a following chunk could
/// complete (so an incremental decoder should buffer it instead of erroring).
pub(in crate::text_encoding) fn incomplete_tail(
    canonical: &str,
    consumed: &[u8],
    tail: &[u8],
) -> bool {
    if tail.is_empty() {
        return false;
    }
    match canonical {
        "utf-7" => {
            tail == b"+"
                || (tail[0] == b'+'
                    && tail.len() > 1
                    && tail[1..].iter().all(|byte| b64_value(*byte).is_some()))
        }
        "hz" => {
            if tail == b"~" {
                return true;
            }
            hz_state(consumed) == b"~{" && tail.len() == 1
        }
        "iso2022_jp" | "iso2022_jp_1" | "iso2022_jp_2" | "iso2022_jp_2004" | "iso2022_jp_3"
        | "iso2022_jp_ext" | "iso2022_kr" => iso2022_incomplete(canonical, consumed, tail),
        "unicode-escape" => escape::unicode_escape_incomplete(tail),
        "raw-unicode-escape" => escape::raw_unicode_escape_incomplete(tail),
        "mbcs" | "oem" => codepage::can_complete(canonical, tail),
        "euc_jp" | "euc_jis_2004" | "euc_jisx0213" => match tail.len() {
            1 => tail[0] == 0x8E || tail[0] == 0x8F || (0xA1..=0xFE).contains(&tail[0]),
            2 => tail[0] == 0x8F && (0xA1..=0xFE).contains(&tail[1]),
            _ => false,
        },
        "gb18030" => match tail.len() {
            1 => (0x81..=0xFE).contains(&tail[0]),
            2 => (0x81..=0xFE).contains(&tail[0]) && (0x30..=0x39).contains(&tail[1]),
            3 => {
                (0x81..=0xFE).contains(&tail[0])
                    && (0x30..=0x39).contains(&tail[1])
                    && (0x81..=0xFE).contains(&tail[2])
            }
            _ => false,
        },
        _ if is_single_byte(canonical) => false,
        _ => {
            tail.len() == 1
                && (0..=255_u8)
                    .any(|second| cn::decode_strict(canonical, &[tail[0], second]).is_ok())
        }
    }
}

fn iso2022_incomplete(canonical: &str, consumed: &[u8], tail: &[u8]) -> bool {
    if tail[0] == 0x1B {
        return ISO_DESIGNATIONS
            .iter()
            .any(|seq| seq.len() > tail.len() && seq.starts_with(tail));
    }
    if tail.len() != 1 || !(0x20..=0x7E).contains(&tail[0]) {
        return false;
    }
    if canonical == "iso2022_kr" {
        let prefix = kr_state(consumed);
        let shifted = prefix.last() == Some(&0x0E);
        let pair = if shifted {
            prefix.windows(4).any(|window| window == b"\x1b$)C")
        } else {
            prefix.windows(4).any(|window| window == b"\x1b$(C")
        };
        return pair;
    }
    let prefix = iso_state(consumed);
    matches!(
        prefix.as_slice(),
        b"\x1b$B"
            | b"\x1b$@"
            | b"\x1b$(D"
            | b"\x1b$(C"
            | b"\x1b$(A"
            | b"\x1b$(Q"
            | b"\x1b$(O"
            | b"\x1b$(P"
    )
}

fn is_single_byte(canonical: &str) -> bool {
    matches!(
        canonical,
        "cp037"
            | "cp1006"
            | "cp1026"
            | "cp1125"
            | "cp1140"
            | "cp1250"
            | "cp1251"
            | "cp1253"
            | "cp1254"
            | "cp1255"
            | "cp1256"
            | "cp1257"
            | "cp1258"
            | "cp273"
            | "cp424"
            | "cp437"
            | "cp500"
            | "cp720"
            | "cp737"
            | "cp775"
            | "cp850"
            | "cp852"
            | "cp855"
            | "cp856"
            | "cp857"
            | "cp858"
            | "cp860"
            | "cp861"
            | "cp862"
            | "cp863"
            | "cp864"
            | "cp865"
            | "cp866"
            | "cp869"
            | "cp874"
            | "cp875"
            | "hp-roman8"
            | "iso8859-2"
            | "iso8859-3"
            | "iso8859-4"
            | "iso8859-5"
            | "iso8859-6"
            | "iso8859-7"
            | "iso8859-8"
            | "iso8859-9"
            | "iso8859-10"
            | "iso8859-11"
            | "iso8859-13"
            | "iso8859-14"
            | "iso8859-15"
            | "iso8859-16"
            | "koi8-r"
            | "koi8-t"
            | "koi8-u"
            | "kz1048"
            | "mac-cyrillic"
            | "mac-arabic"
            | "mac-croatian"
            | "mac-farsi"
            | "mac-greek"
            | "mac-iceland"
            | "mac-latin2"
            | "mac-roman"
            | "mac-romanian"
            | "mac-turkish"
            | "palmos"
            | "ptcp154"
            | "tis-620"
    )
}
