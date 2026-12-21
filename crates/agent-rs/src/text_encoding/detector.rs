//! The `charset-normalizer` detection layer used by `suggest_encodings`.
//!
//! The Python source calls the optional `charset-normalizer` package
//! (`from_bytes(raw[:64 KiB])`), keeps its first three matches and reports
//! `confidence = round(max(0, 1 - chaos), 3)`. The Rust port keeps the same
//! contract: this module reproduces the 3.4.9 `from_bytes` loop and its
//! `mess_ratio` (see `mess.rs`), using `charset-normalizer-core` for the
//! CPython-compatible decoders, language tables and unchanged noise plugins.
//!
//! `charset-normalizer-core` itself targets a newer release whose scoring
//! reorders short CJK candidates, so calling its `from_bytes` directly would
//! not match the source venv's suggestions. Everything below is the 3.4.9
//! algorithm; the sample is capped at 64 KiB, so the large-payload lazy path
//! is intentionally omitted.

use std::collections::HashSet;

use charset_normalizer_core::api::py_round;
use charset_normalizer_core::cd::{
    coherence_ratio, encoding_languages, mb_encoding_languages, merge_coherence_ratios,
};
use charset_normalizer_core::decoders::decode_strict;
use charset_normalizer_core::models::{CharsetMatch, CharsetMatches};
use charset_normalizer_core::tables_constant::{IANA_MB_FIRST, similar_encodings};
use charset_normalizer_core::utils::{
    any_specified_encoding, cut_sequence_chunks, identify_sig_or_bom, is_multi_byte_encoding,
    should_strip_sig_or_bom,
};

use super::mess::mess_ratio;

const DETECTION_SAMPLE_BYTES: usize = 64 * 1024;
const STEPS: usize = 5;
const CHUNK_SIZE: usize = 512;
const THRESHOLD: f64 = 0.2;
const LANGUAGE_THRESHOLD: f64 = 0.1;

/// Ranked `(encoding, confidence)` pairs, best first, at most three.
pub(super) fn candidates(raw: &[u8]) -> Vec<(String, Option<f64>)> {
    let sample = &raw[..raw.len().min(DETECTION_SAMPLE_BYTES)];
    let matches = detect(sample);
    matches
        .iter()
        .take(3)
        .map(|item| {
            let confidence = py_round((1.0 - item.chaos).max(0.0), 3);
            (item.encoding.clone(), Some(confidence))
        })
        .collect()
}

/// Strict decode through the CPython-compatible codec tables.
pub(super) fn decode(name: &str, raw: &[u8]) -> Option<String> {
    decode_strict(name, raw).ok()
}

fn single(matches: CharsetMatch) -> CharsetMatches {
    CharsetMatches::new(Some(vec![matches]))
}

/// `charset_normalizer.api.from_bytes` as shipped with 3.4.9, with the
/// defaults used by `text_encoding._charset_normalizer_candidates`.
fn detect(data: &[u8]) -> CharsetMatches {
    if data.is_empty() {
        let mut results = CharsetMatches::new(None);
        let _ = results.append(CharsetMatch::new(
            Vec::new(),
            "utf_8".to_string(),
            0.0,
            false,
            Vec::new(),
            None,
            None,
        ));
        return results;
    }

    let length = data.len();
    let mut steps = STEPS;
    let mut chunk_size = CHUNK_SIZE;
    if length <= chunk_size * steps {
        steps = 1;
        chunk_size = length;
    }
    if steps > 1 && length / steps < chunk_size {
        chunk_size = length / steps;
    }

    let specified_encoding = any_specified_encoding(data, 8192).map(str::to_string);
    let mut prioritized: Vec<String> = Vec::new();
    if let Some(specified) = &specified_encoding {
        prioritized.push(specified.clone());
    }
    let (sig_encoding, sig_payload) = identify_sig_or_bom(data);
    if let Some(signature) = sig_encoding {
        prioritized.push(signature.to_string());
    }
    prioritized.push("ascii".to_string());
    if !prioritized.iter().any(|name| name == "utf_8") {
        prioritized.push("utf_8".to_string());
    }

    let mut tested: HashSet<String> = HashSet::new();
    let mut soft_failure_skip: HashSet<String> = HashSet::new();
    let mut definitive_match_found = false;
    let mut definitive_target_languages: HashSet<String> = HashSet::new();
    let mut mb_definitive_match_found = false;

    let mut fallback_ascii: Option<CharsetMatch> = None;
    let mut fallback_u8: Option<CharsetMatch> = None;
    let mut fallback_specified: Option<CharsetMatch> = None;

    let mut results = CharsetMatches::new(None);
    let mut early_stop_results = CharsetMatches::new(None);

    let mut candidates = prioritized;
    candidates.extend(IANA_MB_FIRST.iter().map(|name| (*name).to_string()));

    for encoding in candidates {
        if !tested.insert(encoding.clone()) {
            continue;
        }
        let bom_or_sig_available = sig_encoding == Some(encoding.as_str());
        let strip_sig_or_bom = bom_or_sig_available && should_strip_sig_or_bom(&encoding);

        if (encoding == "utf_16" || encoding == "utf_32") && !bom_or_sig_available {
            continue;
        }
        if encoding == "utf_7" && !bom_or_sig_available {
            continue;
        }
        if soft_failure_skip.contains(&encoding) {
            continue;
        }

        let multi_byte = is_multi_byte_encoding(&encoding);
        if definitive_match_found {
            let languages: HashSet<String> = if multi_byte {
                mb_encoding_languages(&encoding).into_iter().collect()
            } else {
                encoding_languages(&encoding).into_iter().collect()
            };
            if languages
                .intersection(&definitive_target_languages)
                .next()
                .is_none()
            {
                continue;
            }
        }
        if mb_definitive_match_found && !multi_byte {
            continue;
        }

        let payload: &[u8] = if encoding == "utf_7" && bom_or_sig_available {
            data
        } else if strip_sig_or_bom {
            &data[sig_payload.len().min(data.len())..]
        } else {
            data
        };
        let decoded_payload = match decode_strict(&encoding, payload) {
            Ok(mut text) => {
                if encoding == "utf_7" && bom_or_sig_available && text.starts_with('\u{feff}') {
                    text.remove(0);
                }
                text
            }
            Err(()) => continue,
        };

        let step = (length / steps).max(1);
        let start = if bom_or_sig_available {
            sig_payload.len()
        } else {
            0
        };
        let offsets: Vec<usize> = (start..length).step_by(step).collect();
        let multi_byte_bonus = multi_byte && decoded_payload.chars().count() < length;
        let max_chunk_gave_up = (offsets.len() / 4).max(2);
        let mut early_stop_count = 0usize;
        let mut md_chunks: Vec<String> = Vec::new();
        let mut md_ratios: Vec<f64> = Vec::new();

        let chunks = cut_sequence_chunks(
            data,
            &encoding,
            offsets.iter().copied(),
            chunk_size,
            bom_or_sig_available,
            strip_sig_or_bom,
            sig_payload,
            multi_byte,
            Some(&decoded_payload),
            false,
        );
        let chunks = match chunks {
            Ok(chunks) => chunks,
            Err(()) => {
                early_stop_count = max_chunk_gave_up;
                Vec::new()
            }
        };
        for chunk in chunks {
            md_chunks.push(chunk.clone());
            let ratio = mess_ratio(&chunk, THRESHOLD);
            md_ratios.push(ratio);
            if ratio >= THRESHOLD {
                early_stop_count += 1;
            }
            if early_stop_count >= max_chunk_gave_up || (bom_or_sig_available && !strip_sig_or_bom)
            {
                break;
            }
        }
        let mean_mess_ratio = if md_ratios.is_empty() {
            0.0
        } else {
            md_ratios.iter().sum::<f64>() / md_ratios.len() as f64
        };

        if mean_mess_ratio >= THRESHOLD || early_stop_count >= max_chunk_gave_up {
            for similar in similar_encodings(&encoding) {
                soft_failure_skip.insert((*similar).to_string());
            }
            let is_fallback_candidate = encoding == "ascii"
                || encoding == "utf_8"
                || specified_encoding.as_deref() == Some(encoding.as_str())
                || encoding == "utf_16"
                || encoding == "utf_32";
            if is_fallback_candidate {
                let entry = CharsetMatch::new(
                    data.to_vec(),
                    encoding.clone(),
                    THRESHOLD,
                    bom_or_sig_available,
                    Vec::new(),
                    Some(decoded_payload.clone()),
                    specified_encoding.clone(),
                );
                if specified_encoding.as_deref() == Some(encoding.as_str()) {
                    fallback_specified = Some(entry);
                } else if encoding == "ascii" {
                    fallback_ascii = Some(entry);
                } else {
                    fallback_u8 = Some(entry);
                }
            }
            continue;
        }

        let target_languages = if multi_byte {
            mb_encoding_languages(&encoding)
        } else {
            encoding_languages(&encoding)
        };
        let mut cd_ratios = Vec::new();
        if encoding != "ascii" {
            let inclusion = if target_languages.is_empty() {
                None
            } else {
                Some(target_languages.join(","))
            };
            for chunk in &md_chunks {
                cd_ratios.push(coherence_ratio(
                    chunk,
                    LANGUAGE_THRESHOLD,
                    inclusion.as_deref(),
                ));
            }
        }
        let cd_ratios_merged = merge_coherence_ratios(&cd_ratios);

        let current_match = CharsetMatch::new(
            data.to_vec(),
            encoding.clone(),
            mean_mess_ratio,
            bom_or_sig_available,
            cd_ratios_merged.clone(),
            Some(decoded_payload.clone()),
            specified_encoding.clone(),
        );
        let _ = results.append(current_match.clone());

        let prioritized_match = specified_encoding.as_deref() == Some(encoding.as_str())
            || encoding == "ascii"
            || encoding == "utf_8";
        if prioritized_match && mean_mess_ratio < 0.1 {
            if mean_mess_ratio == 0.0 {
                return single(current_match);
            }
            let _ = early_stop_results.append(current_match.clone());
        }
        if !early_stop_results.is_empty()
            && (specified_encoding.is_none()
                || specified_encoding
                    .as_ref()
                    .is_some_and(|name| tested.contains(name)))
            && tested.contains("ascii")
            && tested.contains("utf_8")
            && let Some(probable) = early_stop_results.best().cloned()
        {
            return single(probable);
        }

        if !definitive_match_found && !multi_byte {
            let best_coherence = cd_ratios_merged
                .iter()
                .map(|(_, ratio)| *ratio)
                .fold(0.0f64, f64::max);
            if best_coherence >= 0.5 && tested.contains("ascii") && tested.contains("utf_8") {
                definitive_match_found = true;
                definitive_target_languages.extend(target_languages.iter().cloned());
            }
        }
        if !mb_definitive_match_found
            && multi_byte
            && multi_byte_bonus
            && (decoded_payload.chars().count() as f64) < length as f64 * 0.98
            && !matches!(
                encoding.as_str(),
                "utf_8"
                    | "utf_8_sig"
                    | "utf_16"
                    | "utf_16_be"
                    | "utf_16_le"
                    | "utf_32"
                    | "utf_32_be"
                    | "utf_32_le"
                    | "utf_7"
            )
            && tested.contains("ascii")
            && tested.contains("utf_8")
        {
            mb_definitive_match_found = true;
        }
        if sig_encoding == Some(encoding.as_str())
            && let Some(signature_match) = results.get_by_encoding(&encoding).cloned()
        {
            return single(signature_match);
        }
    }

    if results.is_empty() {
        if let Some(entry) = fallback_specified {
            let _ = results.append(entry);
        } else if let Some(entry) = fallback_u8 {
            let _ = results.append(entry);
        } else if let Some(entry) = fallback_ascii {
            let _ = results.append(entry);
        }
    }
    results
}
