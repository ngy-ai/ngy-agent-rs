//! Codec mechanics behind `text_encoding`: strict and lossy decoding plus
//! strict encoding. UTF-16/32, ASCII, latin-1 and cp1252 are implemented
//! directly so strict errors and byte offsets stay close to CPython's codecs;
//! every other codec the detector can name goes through `legacy/`
//! (CPython-compatible tables from `charset-normalizer-core`).

use super::legacy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Codec {
    Utf8,
    Utf8Sig,
    Utf16Le,
    Utf16Be,
    Utf16,
    Utf32Le,
    Utf32Be,
    Utf32,
    Cp1252,
    Latin1,
    Ascii,
    Legacy(&'static str),
}

pub(super) fn codec_for_canonical(name: &str) -> Option<Codec> {
    Some(match name {
        "utf-8" => Codec::Utf8,
        "utf-8-sig" => Codec::Utf8Sig,
        "utf-16" => Codec::Utf16,
        "utf-16-le" => Codec::Utf16Le,
        "utf-16-be" => Codec::Utf16Be,
        "utf-32" => Codec::Utf32,
        "utf-32-le" => Codec::Utf32Le,
        "utf-32-be" => Codec::Utf32Be,
        "cp1252" => Codec::Cp1252,
        "iso8859-1" => Codec::Latin1,
        // CPython's generic `charmap` codec defaults to the latin-1 mapping;
        // only its canonical name differs from `iso8859-1` (ADR-300).
        "charmap" => Codec::Latin1,
        "ascii" => Codec::Ascii,
        other => Codec::Legacy(
            legacy::LEGACY_CANONICALS
                .binary_search(&other)
                .ok()
                .map(|index| legacy::LEGACY_CANONICALS[index])?,
        ),
    })
}

/// Decode `body` strictly; `Err(byte_offset)` is the start of the first invalid
/// sequence, matching CPython's `UnicodeDecodeError.start`.
pub(super) fn decode_body(codec: Codec, body: &[u8]) -> Result<String, usize> {
    match codec {
        Codec::Utf8 | Codec::Utf8Sig => match std::str::from_utf8(body) {
            Ok(text) => Ok(text.to_string()),
            Err(error) => Err(error.valid_up_to()),
        },
        Codec::Utf16Le | Codec::Utf16 => decode_utf16(body, false),
        Codec::Utf16Be => decode_utf16(body, true),
        Codec::Utf32Le | Codec::Utf32 => decode_utf32(body, false),
        Codec::Utf32Be => decode_utf32(body, true),
        Codec::Latin1 => Ok(body.iter().map(|byte| char::from(*byte)).collect()),
        Codec::Ascii => match body.iter().position(|byte| *byte >= 0x80) {
            Some(index) => Err(index),
            None => Ok(body.iter().map(|byte| char::from(*byte)).collect()),
        },
        Codec::Cp1252 => decode_cp1252(body),
        Codec::Legacy(canonical) => legacy::decode(canonical, body),
    }
}

fn decode_utf16(body: &[u8], big_endian: bool) -> Result<String, usize> {
    let units = body.len() / 2;
    let mut out = String::with_capacity(units);
    let mut index = 0_usize;
    while index < units {
        let offset = index * 2;
        let first = if big_endian {
            u16::from_be_bytes([body[offset], body[offset + 1]])
        } else {
            u16::from_le_bytes([body[offset], body[offset + 1]])
        };
        if (0xD800..=0xDBFF).contains(&first) {
            if index + 1 >= units {
                return Err(offset);
            }
            let next_offset = offset + 2;
            let second = if big_endian {
                u16::from_be_bytes([body[next_offset], body[next_offset + 1]])
            } else {
                u16::from_le_bytes([body[next_offset], body[next_offset + 1]])
            };
            if !(0xDC00..=0xDFFF).contains(&second) {
                return Err(offset);
            }
            let scalar =
                0x10000 + ((u32::from(first) - 0xD800) << 10) + (u32::from(second) - 0xDC00);
            out.push(char::from_u32(scalar).unwrap_or('\u{FFFD}'));
            index += 2;
        } else if (0xDC00..=0xDFFF).contains(&first) {
            return Err(offset);
        } else {
            out.push(char::from_u32(u32::from(first)).unwrap_or('\u{FFFD}'));
            index += 1;
        }
    }
    if body.len() % 2 == 1 {
        return Err(body.len() - 1);
    }
    Ok(out)
}

fn decode_utf32(body: &[u8], big_endian: bool) -> Result<String, usize> {
    let mut out = String::with_capacity(body.len() / 4);
    let mut offset = 0_usize;
    while offset + 4 <= body.len() {
        let bytes = [
            body[offset],
            body[offset + 1],
            body[offset + 2],
            body[offset + 3],
        ];
        let scalar = if big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        };
        match char::from_u32(scalar) {
            Some(character) => out.push(character),
            None => return Err(offset),
        }
        offset += 4;
    }
    if offset != body.len() {
        return Err(offset);
    }
    Ok(out)
}

const CP1252_HIGH: [Option<char>; 32] = [
    Some('\u{20AC}'),
    None,
    Some('\u{201A}'),
    Some('\u{0192}'),
    Some('\u{201E}'),
    Some('\u{2026}'),
    Some('\u{2020}'),
    Some('\u{2021}'),
    Some('\u{02C6}'),
    Some('\u{2030}'),
    Some('\u{0160}'),
    Some('\u{2039}'),
    Some('\u{0152}'),
    None,
    Some('\u{017D}'),
    None,
    None,
    Some('\u{2018}'),
    Some('\u{2019}'),
    Some('\u{201C}'),
    Some('\u{201D}'),
    Some('\u{2022}'),
    Some('\u{2013}'),
    Some('\u{2014}'),
    Some('\u{02DC}'),
    Some('\u{2122}'),
    Some('\u{0161}'),
    Some('\u{203A}'),
    Some('\u{0153}'),
    None,
    Some('\u{017E}'),
    Some('\u{0178}'),
];

fn decode_cp1252(body: &[u8]) -> Result<String, usize> {
    let mut out = String::with_capacity(body.len());
    for (index, byte) in body.iter().enumerate() {
        let character = if (0x80..=0x9F).contains(byte) {
            match CP1252_HIGH[(byte - 0x80) as usize] {
                Some(character) => character,
                None => return Err(index),
            }
        } else {
            char::from(*byte)
        };
        out.push(character);
    }
    Ok(out)
}

/// Incremental strict decoder for `read_file`'s streaming line reader.
///
/// Same codecs and error offsets as [`decode_body`], but keeps an incomplete
/// trailing sequence (and, for stateful legacy codecs, the designation prefix)
/// between chunks so a large file can be read line by line without loading it
/// whole. `Err(offset)` is the absolute byte offset of the first invalid byte.
pub struct IncrementalDecoder {
    codec: Codec,
    pending: Vec<u8>,
    legacy_prefix: Vec<u8>,
    fed: usize,
}

impl IncrementalDecoder {
    pub(super) fn new(codec: Codec) -> Self {
        Self {
            codec,
            pending: Vec::new(),
            legacy_prefix: Vec::new(),
            fed: 0,
        }
    }

    /// Decode `chunk` and append the text to `out`.
    pub(super) fn decode(&mut self, chunk: &[u8], out: &mut String) -> Result<(), usize> {
        let base = self.fed - self.pending.len();
        self.fed += chunk.len();
        if let Codec::Legacy(canonical) = self.codec {
            self.pending.extend_from_slice(chunk);
            return self.decode_legacy_chunk(canonical, base, out);
        }
        match self.codec {
            Codec::Utf8 | Codec::Utf8Sig => {
                let mut combined = std::mem::take(&mut self.pending);
                combined.extend_from_slice(chunk);
                match std::str::from_utf8(&combined) {
                    Ok(text) => out.push_str(text),
                    Err(error) => {
                        let valid = error.valid_up_to();
                        out.push_str(
                            std::str::from_utf8(&combined[..valid]).expect("valid UTF-8 prefix"),
                        );
                        if error.error_len().is_some() {
                            return Err(base + valid);
                        }
                        self.pending = combined[valid..].to_vec();
                    }
                }
            }
            Codec::Utf16Le | Codec::Utf16 | Codec::Utf16Be => {
                let big_endian = self.codec == Codec::Utf16Be;
                let mut combined = std::mem::take(&mut self.pending);
                combined.extend_from_slice(chunk);
                match decode_utf16(&combined, big_endian) {
                    Ok(text) => out.push_str(&text),
                    Err(offset) => {
                        if offset > 0
                            && let Ok(prefix) = decode_utf16(&combined[..offset], big_endian)
                        {
                            out.push_str(&prefix);
                        }
                        let remainder = &combined[offset..];
                        let high_surrogate = remainder.len() >= 2 && {
                            let unit = if big_endian {
                                u16::from_be_bytes([remainder[0], remainder[1]])
                            } else {
                                u16::from_le_bytes([remainder[0], remainder[1]])
                            };
                            (0xD800..=0xDBFF).contains(&unit)
                        };
                        let incomplete =
                            remainder.len() == 1 || (remainder.len() <= 3 && high_surrogate);
                        if incomplete {
                            self.pending = remainder.to_vec();
                        } else {
                            return Err(base + offset);
                        }
                    }
                }
            }
            Codec::Utf32Le | Codec::Utf32 | Codec::Utf32Be => {
                let big_endian = self.codec == Codec::Utf32Be;
                let mut combined = std::mem::take(&mut self.pending);
                combined.extend_from_slice(chunk);
                let full = combined.len() / 4 * 4;
                match decode_utf32(&combined[..full], big_endian) {
                    Ok(text) => {
                        out.push_str(&text);
                        self.pending = combined[full..].to_vec();
                    }
                    Err(offset) => return Err(base + offset),
                }
            }
            Codec::Latin1 => out.extend(chunk.iter().map(|byte| char::from(*byte))),
            Codec::Ascii => {
                if let Some(index) = chunk.iter().position(|byte| *byte >= 0x80) {
                    return Err(base + index);
                }
                out.extend(chunk.iter().map(|byte| char::from(*byte)));
            }
            Codec::Cp1252 => match decode_cp1252(chunk) {
                Ok(text) => out.push_str(&text),
                Err(index) => return Err(base + index),
            },
            Codec::Legacy(_) => unreachable!("handled above"),
        }
        Ok(())
    }

    /// Flush at end of file; an incomplete trailing sequence is an error.
    pub(super) fn finish(&mut self, out: &mut String) -> Result<(), usize> {
        let base = self.fed - self.pending.len();
        if let Codec::Legacy(canonical) = self.codec {
            let mut combined = std::mem::take(&mut self.legacy_prefix);
            combined.extend_from_slice(&self.pending);
            return match legacy::decode(canonical, &combined) {
                Ok(text) => {
                    out.push_str(&text);
                    self.pending.clear();
                    Ok(())
                }
                Err(offset) => {
                    Err(base + offset.saturating_sub(combined.len() - self.pending.len()))
                }
            };
        }
        match self.codec {
            Codec::Utf8 | Codec::Utf8Sig | Codec::Utf32Le | Codec::Utf32 | Codec::Utf32Be => {
                if self.pending.is_empty() {
                    Ok(())
                } else {
                    Err(base)
                }
            }
            Codec::Utf16Le | Codec::Utf16 | Codec::Utf16Be => {
                if self.pending.is_empty() {
                    return Ok(());
                }
                let big_endian = self.codec == Codec::Utf16Be;
                match decode_utf16(&self.pending, big_endian) {
                    Ok(text) => {
                        out.push_str(&text);
                        self.pending.clear();
                        Ok(())
                    }
                    Err(_) => Err(base),
                }
            }
            Codec::Latin1 | Codec::Ascii | Codec::Cp1252 => Ok(()),
            Codec::Legacy(_) => unreachable!("handled above"),
        }
    }

    fn decode_legacy_chunk(
        &mut self,
        canonical: &str,
        base: usize,
        out: &mut String,
    ) -> Result<(), usize> {
        if canonical == "utf-7" {
            // A trailing `+base64` shift has no terminator yet; CPython would
            // accept it at EOF (zero padding) or reject it, but the next chunk
            // may still extend it, so hold it back until it is closed.
            if let Some(open) = legacy::utf7_open_shift(&self.pending) {
                if open > 0 {
                    match legacy::decode(canonical, &self.pending[..open]) {
                        Ok(text) => out.push_str(&text),
                        Err(offset) => return Err(base + offset),
                    }
                    self.pending = self.pending[open..].to_vec();
                }
                return Ok(());
            }
        }
        if canonical == "idna" {
            // CPython's buffered incremental idna decoder holds the last
            // label until a '.' (or EOF) so a split label is never decoded
            // on its own.
            if let Some(last_dot) = self.pending.iter().rposition(|byte| *byte == b'.') {
                let split = last_dot + 1;
                match legacy::decode(canonical, &self.pending[..split]) {
                    Ok(text) => {
                        out.push_str(&text);
                        self.pending.drain(..split);
                    }
                    Err(offset) => return Err(base + offset),
                }
            }
            return Ok(());
        }
        if canonical == "mbcs" || canonical == "oem" {
            // CPython reports every mbcs/oem decode failure at offset 0, so
            // the generic error-offset path cannot tell where the trailing
            // incomplete sequence begins. Decode the longest valid prefix
            // (at most 4 bytes short) and buffer the tail when a following
            // chunk could complete it.
            match legacy::decode(canonical, &self.pending) {
                Ok(text) => {
                    out.push_str(&text);
                    self.pending.clear();
                    return Ok(());
                }
                Err(_) => {
                    let length = self.pending.len();
                    for cut in (length.saturating_sub(4)..length).rev() {
                        if let Ok(text) = legacy::decode(canonical, &self.pending[..cut]) {
                            let tail = &self.pending[cut..];
                            if legacy::incomplete_tail(canonical, &self.pending[..cut], tail) {
                                out.push_str(&text);
                                self.pending = tail.to_vec();
                                return Ok(());
                            }
                            break;
                        }
                    }
                    return Err(base);
                }
            }
        }
        if canonical == "raw-unicode-escape" {
            let ready = legacy::raw_unicode_escape_ready(&self.pending);
            if ready < self.pending.len() {
                if ready > 0 {
                    match legacy::decode(canonical, &self.pending[..ready]) {
                        Ok(text) => out.push_str(&text),
                        Err(offset) => return Err(base + offset),
                    }
                }
                self.pending = self.pending[ready..].to_vec();
                return Ok(());
            }
        }
        let prefix = self.legacy_prefix.clone();
        let mut combined = prefix.clone();
        combined.extend_from_slice(&self.pending);
        match legacy::decode(canonical, &combined) {
            Ok(text) => {
                out.push_str(&text);
                if legacy::is_stateful(canonical) {
                    self.legacy_prefix = legacy::state_prefix(canonical, &combined);
                }
                self.pending.clear();
                Ok(())
            }
            Err(offset) => {
                let index = offset.saturating_sub(prefix.len());
                if index < self.pending.len() {
                    let mut consumed = prefix;
                    consumed.extend_from_slice(&self.pending[..index]);
                    if legacy::incomplete_tail(canonical, &consumed, &self.pending[index..]) {
                        if let Ok(text) = legacy::decode(canonical, &consumed) {
                            out.push_str(&text);
                        }
                        if legacy::is_stateful(canonical) {
                            self.legacy_prefix = legacy::state_prefix(canonical, &consumed);
                        }
                        self.pending = self.pending[index..].to_vec();
                        return Ok(());
                    }
                }
                Err(base + index)
            }
        }
    }
}

/// Decode `body` replacing malformed sequences with U+FFFD (used by grep, where
/// one odd byte must not make a file unsearchable).
pub(super) fn decode_lossy_body(codec: Codec, body: &[u8]) -> String {
    match codec {
        Codec::Utf8 | Codec::Utf8Sig => String::from_utf8_lossy(body).into_owned(),
        Codec::Utf16Le | Codec::Utf16 => encoding_rs::UTF_16LE
            .decode_without_bom_handling(body)
            .0
            .into_owned(),
        Codec::Utf16Be => encoding_rs::UTF_16BE
            .decode_without_bom_handling(body)
            .0
            .into_owned(),
        Codec::Utf32Le | Codec::Utf32 => decode_utf32_lossy(body, false),
        Codec::Utf32Be => decode_utf32_lossy(body, true),
        Codec::Latin1 => body.iter().map(|byte| char::from(*byte)).collect(),
        Codec::Ascii => body
            .iter()
            .map(|byte| {
                if *byte < 0x80 {
                    char::from(*byte)
                } else {
                    '\u{FFFD}'
                }
            })
            .collect(),
        Codec::Cp1252 => body
            .iter()
            .map(|byte| {
                if (0x80..=0x9F).contains(byte) {
                    CP1252_HIGH[(byte - 0x80) as usize].unwrap_or('\u{FFFD}')
                } else {
                    char::from(*byte)
                }
            })
            .collect(),
        Codec::Legacy(canonical) => legacy::decode_lossy(canonical, body),
    }
}

fn decode_utf32_lossy(body: &[u8], big_endian: bool) -> String {
    let mut out = String::new();
    let mut offset = 0_usize;
    while offset + 4 <= body.len() {
        let bytes = [
            body[offset],
            body[offset + 1],
            body[offset + 2],
            body[offset + 3],
        ];
        let scalar = if big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        };
        out.push(char::from_u32(scalar).unwrap_or('\u{FFFD}'));
        offset += 4;
    }
    if offset != body.len() {
        out.push('\u{FFFD}');
    }
    out
}

pub(super) fn encode_body(codec: Codec, text: &str) -> Result<Vec<u8>, usize> {
    match codec {
        Codec::Utf8 => Ok(text.as_bytes().to_vec()),
        Codec::Utf8Sig => {
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(text.as_bytes());
            Ok(bytes)
        }
        Codec::Utf16Le | Codec::Utf16 => {
            let mut bytes = Vec::with_capacity(2 + text.len() * 2);
            if codec == Codec::Utf16 {
                bytes.extend_from_slice(&[0xFF, 0xFE]);
            }
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            Ok(bytes)
        }
        Codec::Utf16Be => {
            let mut bytes = Vec::with_capacity(text.len() * 2);
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_be_bytes());
            }
            Ok(bytes)
        }
        Codec::Utf32Le | Codec::Utf32 => {
            let mut bytes = Vec::with_capacity(4 + text.chars().count() * 4);
            if codec == Codec::Utf32 {
                bytes.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x00]);
            }
            for character in text.chars() {
                bytes.extend_from_slice(&(character as u32).to_le_bytes());
            }
            Ok(bytes)
        }
        Codec::Utf32Be => {
            let mut bytes = Vec::with_capacity(text.chars().count() * 4);
            for character in text.chars() {
                bytes.extend_from_slice(&(character as u32).to_be_bytes());
            }
            Ok(bytes)
        }
        Codec::Latin1 => {
            let mut bytes = Vec::with_capacity(text.len());
            for (index, character) in text.char_indices() {
                let code = character as u32;
                if code > 0xFF {
                    return Err(index);
                }
                bytes.push(code as u8);
            }
            Ok(bytes)
        }
        Codec::Ascii => {
            let mut bytes = Vec::with_capacity(text.len());
            for (index, character) in text.char_indices() {
                let code = character as u32;
                if code > 0x7F {
                    return Err(index);
                }
                bytes.push(code as u8);
            }
            Ok(bytes)
        }
        Codec::Cp1252 => {
            let mut bytes = Vec::with_capacity(text.len());
            for (index, character) in text.char_indices() {
                if let Some(byte) = encode_cp1252_char(character) {
                    bytes.push(byte);
                } else {
                    return Err(index);
                }
            }
            Ok(bytes)
        }
        Codec::Legacy(canonical) => legacy::encode(canonical, text),
    }
}

fn encode_cp1252_char(character: char) -> Option<u8> {
    let code = character as u32;
    if code <= 0x7F || (0xA0..=0xFF).contains(&code) {
        return Some(code as u8);
    }
    for (index, candidate) in CP1252_HIGH.iter().enumerate() {
        if *candidate == Some(character) {
            return Some(0x80 + index as u8);
        }
    }
    None
}
