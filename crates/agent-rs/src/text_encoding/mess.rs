//! `charset_normalizer.md.mess_ratio` as shipped with Python 3.4.9.
//!
//! The detector's ranking depends on this exact scoring: the crate's own
//! `mess_ratio` mirrors a newer release (a changed CJK plugin, an extra
//! half-width Katakana plugin and ligature handling), which reorders short
//! CJK candidates and changes their confidence. The character properties and
//! the plugins that did not change come from `charset-normalizer-core`; the
//! three plugins that differ and the chunk loop are ported here.

use charset_normalizer_core::api::py_round;
use charset_normalizer_core::md::{
    ArabicIsolatedFormPlugin, ArchaicUpperLowerPlugin, CharInfo, MessDetectorPlugin,
    SuspiciousDuplicateAccentPlugin, SuspiciousRange, TooManyAccentuatedPlugin,
    TooManySymbolOrPunctuationPlugin, char_info,
};

/// `md.py::CjkUncommonPlugin` in 3.4.9 (the crate carries the newer formula).
struct CjkUncommon349 {
    character_count: usize,
    uncommon_count: usize,
}

impl CjkUncommon349 {
    fn new() -> Self {
        Self {
            character_count: 0,
            uncommon_count: 0,
        }
    }

    fn feed_info(&mut self, info: &CharInfo) {
        self.character_count += 1;
        if !info.common_cjk {
            self.uncommon_count += 1;
        }
    }

    fn ratio(&self) -> f64 {
        if self.character_count < 8 {
            return 0.0;
        }
        let usage = self.uncommon_count as f64 / self.character_count as f64;
        if usage > 0.5 { usage / 10.0 } else { 0.0 }
    }
}

/// `md.py::UnprintablePlugin` in 3.4.9 (no escape shortcut yet).
struct Unprintable349 {
    unprintable_count: usize,
    character_count: usize,
}

impl Unprintable349 {
    fn new() -> Self {
        Self {
            unprintable_count: 0,
            character_count: 0,
        }
    }

    fn feed_info(&mut self, character: char, info: &CharInfo) {
        if !info.space && !info.printable && character != '\u{1a}' && character != '\u{feff}' {
            self.unprintable_count += 1;
        }
        self.character_count += 1;
    }

    fn ratio(&self) -> f64 {
        if self.character_count == 0 {
            return 0.0;
        }
        (self.unprintable_count * 8) as f64 / self.character_count as f64
    }
}

/// `md.py::SuperWeirdWordPlugin` in 3.4.9 (before the ligature/invalid-word
/// additions in the crate's newer copy).
struct SuperWeirdWord349 {
    word_count: usize,
    foreign_long_count: usize,
    is_current_word_bad: bool,
    foreign_long_watch: bool,
    character_count: usize,
    bad_character_count: usize,
    buffer_length: usize,
    buffer_last_upper: bool,
    buffer_last_accentuated: bool,
    buffer_accent_count: usize,
    buffer_glyph_count: usize,
    buffer_upper_count: usize,
    buffer_first_lower: bool,
    buffer_has_non_ascii: bool,
}

impl SuperWeirdWord349 {
    fn new() -> Self {
        Self {
            word_count: 0,
            foreign_long_count: 0,
            is_current_word_bad: false,
            foreign_long_watch: false,
            character_count: 0,
            bad_character_count: 0,
            buffer_length: 0,
            buffer_last_upper: false,
            buffer_last_accentuated: false,
            buffer_accent_count: 0,
            buffer_glyph_count: 0,
            buffer_upper_count: 0,
            buffer_first_lower: false,
            buffer_has_non_ascii: false,
        }
    }

    fn feed_info(&mut self, character: char, info: &CharInfo) {
        if info.alpha {
            if self.buffer_length == 0 {
                self.buffer_first_lower = info.lower;
            }
            self.buffer_length += 1;
            self.buffer_last_upper = info.upper;
            if info.upper {
                self.buffer_upper_count += 1;
            }
            if !info.is_ascii {
                self.buffer_has_non_ascii = true;
            }
            self.buffer_last_accentuated = info.accentuated;
            if info.accentuated {
                self.buffer_accent_count += 1;
            }
            if !self.foreign_long_watch && (!info.latin || info.accentuated) && !info.is_glyph {
                self.foreign_long_watch = true;
            }
            if info.is_glyph {
                self.buffer_glyph_count += 1;
            }
            return;
        }
        if self.buffer_length == 0 {
            return;
        }
        if info.space || info.punct || info.sep {
            self.word_count += 1;
            let buffer_length = self.buffer_length;
            self.character_count += buffer_length;

            if buffer_length >= 4 {
                if self.buffer_accent_count as f64 / buffer_length as f64 >= 0.5 {
                    self.is_current_word_bad = true;
                } else if self.buffer_last_accentuated
                    && self.buffer_last_upper
                    && self.buffer_upper_count != buffer_length
                {
                    self.foreign_long_count += 1;
                    self.is_current_word_bad = true;
                } else if self.buffer_glyph_count == 1 {
                    self.is_current_word_bad = true;
                    self.foreign_long_count += 1;
                } else if self.buffer_has_non_ascii
                    && self.buffer_first_lower
                    && self.buffer_upper_count == buffer_length - 1
                {
                    self.foreign_long_count += 1;
                    self.is_current_word_bad = true;
                }
            }
            if buffer_length >= 24 && self.foreign_long_watch {
                let probable_camel_cased = self.buffer_upper_count > 0
                    && self.buffer_upper_count as f64 / buffer_length as f64 <= 0.3;
                if !probable_camel_cased {
                    self.foreign_long_count += 1;
                    self.is_current_word_bad = true;
                }
            }
            if self.is_current_word_bad {
                self.bad_character_count += buffer_length;
                self.is_current_word_bad = false;
            }
            self.foreign_long_watch = false;
            self.buffer_length = 0;
            self.buffer_last_upper = false;
            self.buffer_last_accentuated = false;
            self.buffer_accent_count = 0;
            self.buffer_glyph_count = 0;
            self.buffer_upper_count = 0;
            self.buffer_first_lower = false;
            self.buffer_has_non_ascii = false;
        } else if !matches!(character, '<' | '>' | '-' | '=' | '~' | '|' | '_')
            && !info.digit
            && info.sym
        {
            self.is_current_word_bad = true;
            self.buffer_length += 1;
            self.buffer_last_upper = false;
            self.buffer_last_accentuated = false;
        }
    }

    fn ratio(&self) -> f64 {
        if self.word_count <= 10 && self.foreign_long_count == 0 {
            return 0.0;
        }
        self.bad_character_count as f64 / self.character_count as f64
    }
}

/// `md.py::mess_ratio` for charset-normalizer 3.4.9.
pub(super) fn mess_ratio(decoded_sequence: &str, maximum_threshold: f64) -> f64 {
    let seq_len = decoded_sequence.chars().count();
    let step = if seq_len < 511 {
        32
    } else if seq_len < 1024 {
        64
    } else {
        128
    };
    let is_pure_ascii = decoded_sequence.is_ascii();

    let mut d_sp = TooManySymbolOrPunctuationPlugin::new();
    let mut d_ta = TooManyAccentuatedPlugin::new();
    let mut d_up = Unprintable349::new();
    let mut d_sda = SuspiciousDuplicateAccentPlugin::new();
    let mut d_sr = SuspiciousRange::new();
    let mut d_sw = SuperWeirdWord349::new();
    let mut d_cu = CjkUncommon349::new();
    let mut d_au = ArchaicUpperLowerPlugin::new();
    let mut d_ai = ArabicIsolatedFormPlugin::new();

    let mut mean_mess_ratio = 0.0f64;
    let mut completed = true;
    let mut fed_in_block = 0usize;
    let mut fed_total = 0usize;

    for character in decoded_sequence.chars() {
        let info = char_info(character);
        d_up.feed_info(character, &info);
        d_sw.feed_info(character, &info);
        if is_pure_ascii {
            if info.printable {
                d_sp.feed_info(character, &info);
            }
        } else {
            d_au.feed_info(character, &info);
            if info.printable {
                d_sp.feed_info(character, &info);
                d_sr.feed_info(character, &info);
            }
            if info.alpha {
                d_ta.feed_info(character, &info);
                if info.latin {
                    d_sda.feed_info(character, &info);
                }
                if info.is_cjk {
                    d_cu.feed_info(&info);
                }
                if info.is_arabic {
                    d_ai.feed_info(character, &info);
                }
            }
        }
        fed_in_block += 1;
        fed_total += 1;
        if fed_in_block == step || fed_total == seq_len {
            mean_mess_ratio = d_sp.ratio()
                + d_ta.ratio()
                + d_up.ratio()
                + d_sda.ratio()
                + d_sr.ratio()
                + d_sw.ratio()
                + d_cu.ratio()
                + d_au.ratio()
                + d_ai.ratio();
            if mean_mess_ratio >= maximum_threshold {
                completed = false;
                break;
            }
            fed_in_block = 0;
        }
    }
    if completed {
        let nl_info = char_info('\n');
        d_sw.feed_info('\n', &nl_info);
        if !is_pure_ascii {
            d_au.feed_info('\n', &nl_info);
        }
        d_up.feed_info('\n', &nl_info);
        mean_mess_ratio = d_sp.ratio()
            + d_ta.ratio()
            + d_up.ratio()
            + d_sda.ratio()
            + d_sr.ratio()
            + d_sw.ratio()
            + d_cu.ratio()
            + d_au.ratio()
            + d_ai.ratio();
    }
    py_round(mean_mess_ratio, 3)
}
