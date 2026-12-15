//! Incremental UTF-8 decoding with replacement, like Python's
//! `codecs.getincrementaldecoder("utf-8")("replace")`.

/// Decodes chunks that may split a multi-byte character, holding an incomplete
/// tail until the next chunk arrives and replacing invalid bytes with U+FFFD.
#[derive(Debug, Default, Clone)]
pub struct Utf8Decoder {
    pending: Vec<u8>,
}

impl Utf8Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn decode(&mut self, chunk: &[u8]) -> String {
        self.pending.extend_from_slice(chunk);
        let mut output = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(text) => {
                    output.push_str(text);
                    self.pending.clear();
                    break;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    if valid > 0 {
                        output.push_str(
                            std::str::from_utf8(&self.pending[..valid]).unwrap_or(""),
                        );
                    }
                    match error.error_len() {
                        Some(invalid) => {
                            output.push('\u{fffd}');
                            self.pending.drain(..valid + invalid);
                            if self.pending.is_empty() {
                                break;
                            }
                        }
                        None => {
                            self.pending.drain(..valid);
                            break;
                        }
                    }
                }
            }
        }
        output
    }

    /// Flush an incomplete trailing sequence as a replacement character.
    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let text = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        text
    }
}
