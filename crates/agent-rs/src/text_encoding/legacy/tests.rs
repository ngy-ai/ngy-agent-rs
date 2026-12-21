//! CPython parity tests for the encode tables and ISO-2022 planes.

use super::encode::encode_table;
use super::stateful::planes;
use super::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

const HASHES: &str = include_str!("../../../fixtures/codec_hashes.json");
const CASES: &str = include_str!("../../../fixtures/codec_cases.json");

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hash_rows(mut rows: Vec<(u32, Vec<u8>)>) -> String {
    rows.sort_by_key(|(character, _)| *character);
    let mut hasher = Sha256::new();
    for (character, raw) in rows {
        hasher.update(character.to_be_bytes());
        hasher.update((raw.len() as u32).to_be_bytes());
        hasher.update(&raw);
    }
    hex(&hasher.finalize())
}

fn hash_outcomes(rows: &[(u32, Option<Vec<u8>>)]) -> String {
    let mut hasher = Sha256::new();
    for (character, raw) in rows {
        hasher.update(character.to_be_bytes());
        hasher.update((if raw.is_some() { 1_u32 } else { 0 }).to_be_bytes());
        hasher.update((raw.as_ref().map_or(0, Vec::len) as u32).to_be_bytes());
        if let Some(bytes) = raw {
            hasher.update(bytes);
        }
    }
    hex(&hasher.finalize())
}

fn encode_outcomes(canonical: &str) -> Vec<(u32, Option<Vec<u8>>)> {
    let mut rows = Vec::with_capacity(0x10F800);
    for cp in 0..0x110000_u32 {
        if (0xD800..=0xDFFF).contains(&cp) {
            continue;
        }
        let Some(character) = char::from_u32(cp) else {
            continue;
        };
        let text = character.to_string();
        let raw = super::encode(canonical, &text).ok();
        rows.push((cp, raw));
    }
    rows
}

fn code_bytes(code: u32) -> Vec<u8> {
    if code <= 0xFF {
        vec![code as u8]
    } else if code <= 0xFFFF {
        vec![(code >> 8) as u8, code as u8]
    } else if code <= 0xFF_FFFF {
        vec![(code >> 16) as u8, (code >> 8) as u8, code as u8]
    } else {
        code.to_be_bytes().to_vec()
    }
}

fn table_rows(canonical: &str) -> Vec<(u32, Vec<u8>)> {
    let mut rows: Vec<(u32, Vec<u8>)> = encode_table(canonical)
        .iter()
        .map(|&(character, code)| (character, code_bytes(code)))
        .collect();
    if canonical == "euc_kr" {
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
        let present: std::collections::HashSet<u32> =
            rows.iter().map(|(character, _)| *character).collect();
        for code in 0xAC00..=0xD7A3_u32 {
            if present.contains(&code) {
                continue;
            }
            let syllable = code - 0xAC00;
            let mut raw = vec![0xA4, 0xD4];
            raw.extend_from_slice(&LEADING[(syllable / 588) as usize].to_be_bytes());
            raw.extend_from_slice(&VOWEL[((syllable % 588) / 28) as usize].to_be_bytes());
            let trailing = (syllable % 28) as usize;
            if trailing == 0 {
                raw.extend_from_slice(&[0xA4, 0xD4]);
            } else {
                raw.extend_from_slice(&TRAILING[trailing - 1].to_be_bytes());
            }
            rows.push((code, raw));
        }
    }
    rows
}

fn quad_rows() -> Vec<(u32, Vec<u8>)> {
    let mut rows = Vec::new();
    for &(lo, hi, base) in cn::GB4_SEGS {
        for pointer in lo..=hi {
            let scalar = base + (pointer - lo);
            let b1 = pointer / 12600 + 0x81;
            let rem = pointer % 12600;
            let b2 = rem / 1260 + 0x30;
            let rem = rem % 1260;
            let b3 = rem / 10 + 0x81;
            let b4 = rem % 10 + 0x30;
            rows.push((scalar, vec![b1 as u8, b2 as u8, b3 as u8, b4 as u8]));
        }
    }
    rows
}

#[test]
fn encode_tables_match_cpython() {
    let fixture: serde_json::Value = serde_json::from_str(HASHES).expect("codec_hashes.json");
    for (iana, expected) in fixture["encode_tables"].as_object().expect("tables") {
        let canonical = crate::text_encoding::canonical_encoding(iana).expect("known codec name");
        let rows = table_rows(&canonical);
        assert_eq!(
            hash_rows(rows),
            expected.as_str().expect("hash"),
            "encode table {canonical}"
        );
    }
    assert_eq!(
        hash_rows(quad_rows()),
        fixture["gb18030_quads"].as_str().expect("quads"),
        "gb18030 quads"
    );
}

#[test]
fn decode_tables_match_cpython() {
    let fixture: serde_json::Value = serde_json::from_str(HASHES).expect("codec_hashes.json");
    for (codec, expected) in fixture["decode_tables"].as_object().expect("decode tables") {
        let canonical = crate::text_encoding::canonical_encoding(codec).expect("known codec name");
        let mut rows = Vec::new();
        for byte in 0..=255_u8 {
            let text = super::decode(&canonical, &[byte]).expect("single byte decodes");
            rows.push((u32::from(byte), text.into_bytes()));
        }
        assert_eq!(
            hash_rows(rows),
            expected.as_str().expect("hash"),
            "decode table {canonical}"
        );
    }
}

#[test]
fn decode_cases_match_cpython() {
    let fixture: serde_json::Value = serde_json::from_str(CASES).expect("codec_cases.json");
    for (key, canonical) in [
        ("unicode_escape", "unicode-escape"),
        ("raw_unicode_escape", "raw-unicode-escape"),
        ("punycode", "punycode"),
        ("idna", "idna"),
    ] {
        for case in fixture[key].as_array().expect("cases") {
            let raw = STANDARD
                .decode(case["raw"].as_str().expect("raw"))
                .expect("valid base64");
            let actual = super::decode(canonical, &raw);
            if let Some(text) = case.get("text") {
                assert_eq!(
                    actual,
                    Ok(text.as_str().expect("text").to_string()),
                    "{canonical} {:?}",
                    case["raw"]
                );
            } else if let Some(start) = case.get("start") {
                assert_eq!(
                    actual,
                    Err(start.as_u64().expect("start") as usize),
                    "{canonical} {:?}",
                    case["raw"]
                );
            } else if case.get("plain_error").is_some() {
                assert_eq!(actual, Err(0), "{canonical} {:?}", case["raw"]);
            } else if case.get("surrogate").is_some() {
                assert!(actual.is_err(), "{canonical} {:?}", case["raw"]);
            } else {
                panic!("unexpected case shape: {case:?}");
            }
        }
    }
}

#[test]
fn special_encoders_match_cpython() {
    let fixture: serde_json::Value = serde_json::from_str(HASHES).expect("codec_hashes.json");
    let special = &fixture["special"];
    for (name, canonical) in [
        ("unicode_escape", "unicode-escape"),
        ("raw_unicode_escape", "raw-unicode-escape"),
        ("punycode", "punycode"),
        ("idna", "idna"),
    ] {
        let rows = encode_outcomes(canonical);
        assert_eq!(
            hash_outcomes(&rows),
            special[name].as_str().expect("special hash"),
            "{canonical} encode"
        );
    }
    let mut nfkc_rows = Vec::new();
    let mut nameprep_rows = Vec::new();
    for cp in 0..0x110000_u32 {
        if (0xD800..=0xDFFF).contains(&cp) {
            continue;
        }
        let Some(character) = char::from_u32(cp) else {
            continue;
        };
        let text = character.to_string();
        nfkc_rows.push((cp, Some(super::idna::nfkc(&text).into_bytes())));
        nameprep_rows.push((
            cp,
            super::idna::nameprep(&text).ok().map(String::into_bytes),
        ));
    }
    assert_eq!(
        hash_outcomes(&nfkc_rows),
        special["idna_nfkc"].as_str().expect("nfkc hash"),
        "idna nfkc"
    );
    assert_eq!(
        hash_outcomes(&nameprep_rows),
        special["idna_nameprep"].as_str().expect("nameprep hash"),
        "idna nameprep"
    );
}

#[cfg(windows)]
#[test]
fn codepage_encoders_match_cpython_on_this_machine() {
    use windows::Win32::Globalization::{GetACP, GetOEMCP};

    let fixture: serde_json::Value = serde_json::from_str(HASHES).expect("codec_hashes.json");
    let codepages = &fixture["codepages"];
    let acp = unsafe { GetACP() };
    let oemcp = unsafe { GetOEMCP() };
    if acp == codepages["acp"].as_u64().unwrap() as u32 {
        let rows = encode_outcomes("mbcs");
        assert_eq!(
            hash_outcomes(&rows),
            codepages["mbcs"].as_str().expect("mbcs hash"),
            "mbcs encode"
        );
        assert_eq!(
            codepage_decode_hash("mbcs"),
            codepages["decode_mbcs"].as_str().expect("mbcs decode hash"),
            "mbcs decode"
        );
    }
    if oemcp == codepages["oemcp"].as_u64().unwrap() as u32 {
        let rows = encode_outcomes("oem");
        assert_eq!(
            hash_outcomes(&rows),
            codepages["oem"].as_str().expect("oem hash"),
            "oem encode"
        );
        assert_eq!(
            codepage_decode_hash("oem"),
            codepages["decode_oem"].as_str().expect("oem decode hash"),
            "oem decode"
        );
    }
}

#[cfg(windows)]
fn codepage_decode_hash(canonical: &str) -> String {
    let mut rows = Vec::with_capacity(65536);
    for first in 0..=255_u8 {
        for second in 0..=255_u8 {
            let value = super::decode(canonical, &[first, second])
                .ok()
                .map(String::into_bytes);
            rows.push((u32::from(first) * 256 + u32::from(second), value));
        }
    }
    hash_outcomes(&rows)
}

#[test]
fn iso2022_planes_match_cpython() {
    let fixture: serde_json::Value = serde_json::from_str(HASHES).expect("codec_hashes.json");
    let planes = planes();
    let chars = |table: &[(u32, u32)]| -> std::collections::HashSet<u32> {
        table.iter().map(|(character, _)| *character).collect()
    };
    let jis0208 = chars(&planes.jis0208);
    let jis0212: std::collections::HashSet<u32> = planes
        .jis0212
        .iter()
        .map(|(character, _)| *character)
        .filter(|character| *character >= 0x80)
        .collect();
    let ksc = chars(&planes.ksc);
    let plane1_2004 = chars(&planes.plane1_2004);
    let plane1_2000 = chars(&planes.plane1_2000);
    // The CPython classification only sees the first plane that encodes a
    // character, so each expected hash excludes characters shadowed by an
    // earlier plane (plus ASCII and JIS X 0201 Roman where the variant has
    // them).
    let effective = |table: &[(u32, u32)], shadows: &[&std::collections::HashSet<u32>]| {
        table
            .iter()
            .filter(|(character, _)| {
                *character >= 0x80
                    && *character != 0xA5
                    && *character != 0x203E
                    && !shadows.iter().any(|shadow| shadow.contains(character))
            })
            .map(|&(character, code)| (character, code_bytes(code)))
            .collect::<Vec<_>>()
    };
    let raw = |table: &[(u32, u32)]| -> Vec<(u32, Vec<u8>)> {
        table
            .iter()
            .map(|&(character, code)| (character, code_bytes(code)))
            .collect()
    };
    type Rows = Vec<(u32, Vec<u8>)>;
    let checks: [(&str, Rows); 9] = [
        ("jis0208", raw(&planes.jis0208)),
        ("jis0212", effective(&planes.jis0212, &[])),
        ("ksc", raw(&planes.ksc)),
        ("gb", effective(&planes.gb, &[&jis0208, &jis0212, &ksc])),
        ("plane1_2004", effective(&planes.plane1_2004, &[&jis0208])),
        ("plane1_2000", effective(&planes.plane1_2000, &[&jis0208])),
        (
            "plane2",
            effective(&planes.plane2, &[&jis0208, &plane1_2004]),
        ),
        (
            "plane2_2000",
            effective(&planes.plane2_2000, &[&jis0208, &plane1_2000]),
        ),
        ("kata", effective(&planes.kata, &[&jis0208, &jis0212])),
    ];
    for (name, table) in checks {
        assert_eq!(
            hash_rows(table),
            fixture["planes"][name].as_str().expect("plane hash"),
            "plane {name}"
        );
    }
}
