//! The coding-mode terminal: one real interactive shell on a pseudo terminal.
//!
//! Port of `agent/tools/shell_platform.py`, `agent/tools/pty_session.py` and the
//! terminal parts of `routes/code_terminal.py`: pick the machine's shell, attach
//! it to a ConPTY on Windows, decode output incrementally and keep a small VT
//! screen so the GUI can draw what a terminal actually shows.

pub mod decode;
pub mod input;
pub mod screen;
pub mod shell;
pub mod terminal;

pub use decode::Utf8Decoder;
pub use input::input_for_key;
pub use screen::{AnsiColor, CellStyle, StyledLine, StyledSpan, TerminalScreen};
pub use shell::{FAMILY_CMD, FAMILY_POSIX, FAMILY_POWERSHELL, Shell, detect_shell};
pub use terminal::{PtyEvent, Terminal, TerminalError};

use std::collections::HashMap;

pub const DEFAULT_ROWS: u16 = 30;
pub const DEFAULT_COLS: u16 = 100;
pub const MIN_SIZE: u16 = 2;
pub const MAX_SIZE: u16 = 400;

/// A usable character-cell count, or `default` when the client sent none.
pub fn clamp_size(value: Option<i64>, default: u16) -> u16 {
    let Some(number) = value else {
        return default;
    };
    let clamped = number.clamp(MIN_SIZE as i64, MAX_SIZE as i64);
    clamped as u16
}

/// Turn line feeds into the carriage return ConPTY treats as Enter.
///
/// Typing `\n` under ConPTY is not Enter: the console echoes the character but
/// never submits the line, so `\n` is translated on the way in.
pub fn normalize_windows_input(data: &[u8]) -> Vec<u8> {
    let mut first = Vec::with_capacity(data.len());
    let mut index = 0;
    while index < data.len() {
        if data[index] == b'\r' && index + 1 < data.len() && data[index + 1] == b'\n' {
            first.push(b'\r');
            index += 2;
        } else {
            first.push(data[index]);
            index += 1;
        }
    }
    first
        .into_iter()
        .map(|byte| if byte == b'\n' { b'\r' } else { byte })
        .collect()
}

/// The process environment plus the few variables a terminal program expects.
pub fn terminal_env(base: HashMap<String, String>, windows: bool) -> HashMap<String, String> {
    let mut env = base;
    if !windows {
        env.entry("TERM".to_string())
            .or_insert_with(|| "xterm-256color".to_string());
        env.entry("COLORTERM".to_string())
            .or_insert_with(|| "truecolor".to_string());
        if env
            .get("LANG")
            .map(String::as_str)
            .unwrap_or("")
            .is_empty()
            && env
                .get("LC_ALL")
                .map(String::as_str)
                .unwrap_or("")
                .is_empty()
        {
            env.insert("LANG".to_string(), "C.UTF-8".to_string());
        }
    }
    env.entry("TERM_PROGRAM".to_string())
        .or_insert_with(|| "ngy-agent".to_string());
    env
}
