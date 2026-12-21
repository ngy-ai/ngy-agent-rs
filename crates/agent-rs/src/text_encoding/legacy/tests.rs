//! CPython parity tests for the encode tables and ISO-2022 planes.

use super::encode::encode_table;
use super::stateful::planes;
use super::*;
use sha2::{Digest, Sha256};

const HASHES: &str = include_str!("../../../fixtures/codec_hashes.json");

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
