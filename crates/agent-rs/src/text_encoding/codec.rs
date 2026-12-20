//! Codec mechanics behind `text_encoding`: strict and lossy decoding plus
//! strict encoding. UTF-16/32, ASCII, latin-1 and cp1252 are implemented
//! directly so strict errors and byte offsets stay close to CPython's codecs;
//! the legacy East-Asian and Windows codecs use `encoding_rs`.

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
    Gb18030,
    Gbk,
    Big5,
    ShiftJis,
    Cp932,
    EucKr,
    Cp1252,
    Latin1,
    Ascii,
}

impl Codec {
    fn encoding_rs(self) -> Option<&'static encoding_rs::Encoding> {
        Some(match self {
            Codec::Utf8 | Codec::Utf8Sig => encoding_rs::UTF_8,
            Codec::Utf16Le | Codec::Utf16 => encoding_rs::UTF_16LE,
            Codec::Utf16Be => encoding_rs::UTF_16BE,
            Codec::Gb18030 => encoding_rs::GB18030,
            Codec::Gbk => encoding_rs::GBK,
            Codec::Big5 => encoding_rs::BIG5,
            Codec::ShiftJis | Codec::Cp932 => encoding_rs::SHIFT_JIS,
            Codec::EucKr => encoding_rs::EUC_KR,
            _ => return None,
        })
    }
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
        "gb18030" => Codec::Gb18030,
        "gbk" => Codec::Gbk,
        "big5" => Codec::Big5,
        "shift_jis" => Codec::ShiftJis,
        "cp932" => Codec::Cp932,
        "euc_kr" => Codec::EucKr,
        "cp1252" => Codec::Cp1252,
        "iso8859-1" => Codec::Latin1,
        "ascii" => Codec::Ascii,
        _ => return None,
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
        _ => decode_legacy(codec, body),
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

fn decode_legacy(codec: Codec, body: &[u8]) -> Result<String, usize> {
    let encoding = codec.encoding_rs().expect("legacy codec");
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let capacity = decoder
        .max_utf8_buffer_length_without_replacement(body.len())
        .unwrap_or_else(|| body.len().saturating_mul(3).saturating_add(16));
    let mut out = String::with_capacity(capacity);
    let (result, read) = decoder.decode_to_string_without_replacement(body, &mut out, true);
    match result {
        encoding_rs::DecoderResult::InputEmpty => Ok(out),
        encoding_rs::DecoderResult::Malformed(malformed, consumed_after) => {
            let malformed = usize::from(malformed);
            let consumed_after = usize::from(consumed_after);
            let offset = read
                .saturating_sub(malformed)
                .saturating_sub(consumed_after);
            Err(offset)
        }
        encoding_rs::DecoderResult::OutputFull => Err(0),
    }
}

/// Incremental strict decoder for `read_file`'s streaming line reader.
///
/// Same codecs and error offsets as [`decode_body`], but keeps an incomplete
/// trailing sequence (and, for legacy codecs, `encoding_rs`'s decoder state)
/// between chunks so a large file can be read line by line without loading it
/// whole. `Err(offset)` is the absolute byte offset of the first invalid byte.
pub struct IncrementalDecoder {
    codec: Codec,
    pending: Vec<u8>,
    legacy: Option<encoding_rs::Decoder>,
    fed: usize,
}

impl IncrementalDecoder {
    pub(super) fn new(codec: Codec) -> Self {
        Self {
            codec,
            pending: Vec::new(),
            legacy: codec
                .encoding_rs()
                .map(|encoding| encoding.new_decoder_without_bom_handling()),
            fed: 0,
        }
    }

    /// Decode `chunk` and append the text to `out`.
    pub(super) fn decode(&mut self, chunk: &[u8], out: &mut String) -> Result<(), usize> {
        let base = self.fed - self.pending.len();
        self.fed += chunk.len();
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
            _ => {
                let decoder = self.legacy.as_mut().expect("legacy decoder");
                decode_legacy_chunk(decoder, chunk, base, out, false)?;
            }
        }
        Ok(())
    }

    /// Flush at end of file; an incomplete trailing sequence is an error.
    pub(super) fn finish(&mut self, out: &mut String) -> Result<(), usize> {
        let base = self.fed - self.pending.len();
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
            _ => {
                let decoder = self.legacy.as_mut().expect("legacy decoder");
                decode_legacy_chunk(decoder, &[], self.fed, out, true)
            }
        }
    }
}

fn decode_legacy_chunk(
    decoder: &mut encoding_rs::Decoder,
    chunk: &[u8],
    chunk_offset: usize,
    out: &mut String,
    last: bool,
) -> Result<(), usize> {
    let mut read = 0_usize;
    loop {
        out.reserve(
            chunk
                .len()
                .saturating_sub(read)
                .saturating_mul(3)
                .saturating_add(16),
        );
        let (result, consumed) =
            decoder.decode_to_string_without_replacement(&chunk[read..], out, last);
        read += consumed;
        match result {
            encoding_rs::DecoderResult::InputEmpty => return Ok(()),
            encoding_rs::DecoderResult::OutputFull => continue,
            encoding_rs::DecoderResult::Malformed(malformed, consumed_after) => {
                let malformed = usize::from(malformed);
                let consumed_after = usize::from(consumed_after);
                return Err((chunk_offset + read)
                    .saturating_sub(malformed)
                    .saturating_sub(consumed_after));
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
        _ => {
            let encoding = codec.encoding_rs().expect("legacy codec");
            encoding.decode_without_bom_handling(body).0.into_owned()
        }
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
        _ => {
            let encoding = codec.encoding_rs().expect("legacy codec");
            let (bytes, _, had_errors) = encoding.encode(text);
            if !had_errors {
                return Ok(bytes.into_owned());
            }
            for (index, character) in text.char_indices() {
                let mut buffer = [0_u8; 4];
                let single = character.encode_utf8(&mut buffer);
                let (_, _, failed) = encoding.encode(single);
                if failed {
                    return Err(index);
                }
            }
            Ok(bytes.into_owned())
        }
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
