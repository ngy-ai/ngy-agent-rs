//! Stateful encoders (HZ, ISO-2022) and the ISO-2022 plane tables.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use charset_normalizer_core::decoders as cn;

use super::lookup;

/// State designation for the ISO-2022 encoders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IsoState {
    Ascii,
    Roman,
    Kata,
    Jis0208,
    Jis0212,
    Ksc,
    Gb,
    Plane1,
    Plane2,
}

fn iso_designation(state: IsoState, plane1_2004: bool) -> &'static [u8] {
    match state {
        IsoState::Ascii => b"\x1b(B",
        IsoState::Roman => b"\x1b(J",
        IsoState::Kata => b"\x1b(I",
        IsoState::Jis0208 => b"\x1b$B",
        IsoState::Jis0212 => b"\x1b$(D",
        IsoState::Ksc => b"\x1b$(C",
        IsoState::Gb => b"\x1b$(A",
        IsoState::Plane1 => {
            if plane1_2004 {
                b"\x1b$(Q"
            } else {
                b"\x1b$(O"
            }
        }
        IsoState::Plane2 => b"\x1b$(P",
    }
}

pub(super) fn encode_iso2022(canonical: &str, text: &str) -> Result<Vec<u8>, usize> {
    if canonical == "iso2022_kr" {
        return encode_iso2022_kr(text);
    }
    let tables = planes();
    let (order, roman, plane1_2004): (&[IsoState], bool, bool) = match canonical {
        "iso2022_jp" => (&[IsoState::Jis0208], true, false),
        "iso2022_jp_1" => (&[IsoState::Jis0208, IsoState::Jis0212], true, false),
        "iso2022_jp_2" => (
            &[
                IsoState::Jis0208,
                IsoState::Jis0212,
                IsoState::Ksc,
                IsoState::Gb,
            ],
            true,
            false,
        ),
        "iso2022_jp_2004" => (
            &[IsoState::Jis0208, IsoState::Plane1, IsoState::Plane2],
            false,
            true,
        ),
        "iso2022_jp_3" => (
            &[IsoState::Jis0208, IsoState::Plane1, IsoState::Plane2],
            false,
            false,
        ),
        "iso2022_jp_ext" => (
            &[IsoState::Jis0208, IsoState::Jis0212, IsoState::Kata],
            true,
            false,
        ),
        _ => unreachable!("iso2022 variant"),
    };
    let mut out = Vec::with_capacity(text.len());
    let mut state = IsoState::Ascii;
    for (index, character) in text.char_indices() {
        let code = character as u32;
        if code < 0x80 {
            if state != IsoState::Ascii {
                out.extend_from_slice(iso_designation(IsoState::Ascii, plane1_2004));
                state = IsoState::Ascii;
            }
            out.push(code as u8);
            continue;
        }
        if roman && let Some(byte) = roman_byte(code) {
            if state != IsoState::Roman {
                out.extend_from_slice(iso_designation(IsoState::Roman, plane1_2004));
                state = IsoState::Roman;
            }
            out.push(byte);
            continue;
        }
        let mut encoded = None;
        for &candidate in order {
            if let Some(value) = tables.lookup(candidate, code, plane1_2004) {
                encoded = Some((candidate, value));
                break;
            }
        }
        let Some((target, value)) = encoded else {
            return Err(index);
        };
        if state != target {
            out.extend_from_slice(iso_designation(target, plane1_2004));
            state = target;
        }
        if target == IsoState::Kata {
            out.push(value as u8);
        } else {
            out.push((value >> 8) as u8);
            out.push(value as u8);
        }
    }
    if state != IsoState::Ascii {
        out.extend_from_slice(iso_designation(IsoState::Ascii, plane1_2004));
    }
    Ok(out)
}

fn roman_byte(code: u32) -> Option<u8> {
    match code {
        0xA5 => Some(0x5C),
        0x203E => Some(0x7E),
        _ => None,
    }
}

pub(super) fn encode_iso2022_kr(text: &str) -> Result<Vec<u8>, usize> {
    let ksc = planes().ksc();
    let mut out = Vec::with_capacity(text.len());
    let mut designated = false;
    let mut shifted = false;
    for (index, character) in text.char_indices() {
        let code = character as u32;
        if code < 0x80 {
            if shifted {
                out.push(0x0F);
                shifted = false;
            }
            out.push(code as u8);
            continue;
        }
        match lookup(ksc, code) {
            Some(value) => {
                if !designated {
                    out.extend_from_slice(b"\x1b$)C");
                    designated = true;
                }
                if !shifted {
                    out.push(0x0E);
                    shifted = true;
                }
                out.push((value >> 8) as u8);
                out.push(value as u8);
            }
            None => return Err(index),
        }
    }
    if shifted {
        out.push(0x0F);
    }
    Ok(out)
}

/// ISO-2022 plane tables, built once from the decode tables.
pub(super) struct Planes {
    pub(super) jis0208: Vec<(u32, u32)>,
    pub(super) jis0212: Vec<(u32, u32)>,
    pub(super) ksc: Vec<(u32, u32)>,
    pub(super) gb: Vec<(u32, u32)>,
    pub(super) plane1_2004: Vec<(u32, u32)>,
    pub(super) plane1_2000: Vec<(u32, u32)>,
    pub(super) plane2: Vec<(u32, u32)>,
    pub(super) plane2_2000: Vec<(u32, u32)>,
    pub(super) kata: Vec<(u32, u32)>,
}

pub(super) fn planes() -> &'static Planes {
    static PLANES: OnceLock<Planes> = OnceLock::new();
    PLANES.get_or_init(build_planes)
}

fn euc_pairs(table: &[(u16, char)]) -> Vec<(u32, char)> {
    table
        .iter()
        .filter(|(key, _)| (key >> 8) != 0x8E)
        .map(|&(key, character)| (u32::from(key), character))
        .collect()
}

fn iso_table(entries: Vec<(u32, char)>) -> Vec<(u32, u32)> {
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    for (key, character) in entries {
        // first key wins for duplicate characters (ascending key order)
        map.entry(character as u32).or_insert_with(|| {
            if key >= 0x8080 {
                ((key >> 8) - 0x80) << 8 | ((key & 0xFF) - 0x80)
            } else {
                key
            }
        });
    }
    let mut table: Vec<(u32, u32)> = map.into_iter().collect();
    table.sort_unstable_by_key(|(character, _)| *character);
    table
}

fn build_planes() -> Planes {
    let jis0208 = iso_table(euc_pairs(cn::T_EJ_D));
    let jis0212 = iso_table(euc_pairs(cn::T_EJ_T));
    let mut ksc_entries: Vec<(u32, char)> = euc_pairs(cn::T_EK_D);
    ksc_entries.extend(
        cn::T_ISO_C_X
            .iter()
            .map(|&(key, character)| (u32::from(key), character)),
    );
    let ksc = iso_table(ksc_entries);
    let gb = iso_table(euc_pairs(cn::T_GB2312_D));
    let mut p1_2004: BTreeMap<u16, char> = cn::T_E3_D.iter().copied().collect();
    p1_2004.extend(cn::T_E4_X.iter().copied());
    let plane1_2004 = iso_table(
        p1_2004
            .into_iter()
            // CPython's ISO-2022 plane 1 leaves out U+FF5E (～); euc_jis_2004
            // has it at 0xA2B2, but iso2022_jp_2004 / iso2022_jp_3 reject it.
            .filter(|(key, character)| (key >> 8) != 0x8E && *character != '\u{FF5E}')
            .map(|(key, character)| (u32::from(key), character))
            .collect(),
    );
    let plane1_2000 = iso_table(
        euc_pairs(cn::T_E3_D)
            .into_iter()
            .filter(|(_, character)| *character != '\u{FF5E}')
            .collect(),
    );
    let plane2 = iso_table(
        cn::T_ISO_P
            .iter()
            .map(|&(key, character)| (u32::from(key), character))
            .collect(),
    );
    // iso2022_jp_3 (JIS X 0213:2000) maps 0x7D3B to U+9B1D, while the shared
    // table carries the 2004 value U+9B1C.
    let mut plane2_2000_map: BTreeMap<u32, u32> = BTreeMap::new();
    for &(character, code) in &plane2 {
        plane2_2000_map.insert(character, code);
    }
    plane2_2000_map.remove(&0x9B1C);
    plane2_2000_map.insert(0x9B1D, 0x7D3B);
    let mut plane2_2000: Vec<(u32, u32)> = plane2_2000_map.into_iter().collect();
    plane2_2000.sort_unstable_by_key(|(character, _)| *character);
    let kata = (0x21_u32..=0x5F)
        .map(|byte| (0xFF61 + (byte - 0x21), byte))
        .collect();
    Planes {
        jis0208,
        jis0212,
        ksc,
        gb,
        plane1_2004,
        plane1_2000,
        plane2,
        plane2_2000,
        kata,
    }
}

impl Planes {
    fn lookup(&self, state: IsoState, code: u32, plane1_2004: bool) -> Option<u32> {
        let table: &[(u32, u32)] = match state {
            IsoState::Jis0208 => &self.jis0208,
            IsoState::Jis0212 => &self.jis0212,
            IsoState::Ksc => &self.ksc,
            IsoState::Gb => &self.gb,
            IsoState::Plane1 => {
                if plane1_2004 {
                    &self.plane1_2004
                } else {
                    &self.plane1_2000
                }
            }
            IsoState::Plane2 => {
                if plane1_2004 {
                    &self.plane2
                } else {
                    &self.plane2_2000
                }
            }
            IsoState::Kata => &self.kata,
            IsoState::Ascii | IsoState::Roman => return None,
        };
        lookup(table, code)
    }

    pub(super) fn gb(&self) -> &[(u32, u32)] {
        &self.gb
    }

    pub(super) fn ksc(&self) -> &[(u32, u32)] {
        &self.ksc
    }
}
