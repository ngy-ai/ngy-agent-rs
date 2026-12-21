//! Single-byte CPython codecs outside the detector's 99 IANA names (ADR-300):
//! `mac-arabic`, `mac-croatian`, `mac-farsi`, `mac-romanian` and `palmos`.
//!
//! `charset-normalizer-core` does not carry these tables, so they are
//! generated from CPython in `extra_tables.rs`. Every byte maps to a code
//! point (no undefined slots); the encoder is the reverse table with the later
//! byte winning, which the generator proves equals CPython's encode map.

use super::extra_tables;

pub(super) fn decode(canonical: &str, body: &[u8]) -> Result<String, usize> {
    let Some(table) = extra_tables::table(canonical) else {
        return Err(0);
    };
    Ok(body
        .iter()
        .map(|byte| char::from_u32(u32::from(table[usize::from(*byte)])).unwrap_or('\u{FFFD}'))
        .collect())
}

pub(super) fn decode_lossy(canonical: &str, body: &[u8]) -> String {
    decode(canonical, body).unwrap_or_default()
}
