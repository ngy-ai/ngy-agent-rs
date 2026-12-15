//! Map a GUI keystroke to the bytes a terminal expects on its input pipe.

/// `key` is the platform key name (`"a"`, `"enter"`, `"up"`); `key_char` is the
/// typed character when the platform supplied one (layouts, IMEs).
pub fn input_for_key(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
) -> Option<Vec<u8>> {
    let special = match key {
        "enter" | "return" => Some(b"\r".to_vec()),
        "backspace" => Some(vec![0x7f]),
        "tab" => Some(b"\t".to_vec()),
        "escape" | "esc" => Some(vec![0x1b]),
        "up" => Some(b"\x1b[A".to_vec()),
        "down" => Some(b"\x1b[B".to_vec()),
        "right" => Some(b"\x1b[C".to_vec()),
        "left" => Some(b"\x1b[D".to_vec()),
        "home" => Some(b"\x1b[H".to_vec()),
        "end" => Some(b"\x1b[F".to_vec()),
        "delete" | "del" => Some(b"\x1b[3~".to_vec()),
        "insert" | "ins" => Some(b"\x1b[2~".to_vec()),
        "pageup" | "page_up" => Some(b"\x1b[5~".to_vec()),
        "pagedown" | "page_down" => Some(b"\x1b[6~".to_vec()),
        "f1" => Some(b"\x1bOP".to_vec()),
        "f2" => Some(b"\x1bOQ".to_vec()),
        "f3" => Some(b"\x1bOR".to_vec()),
        "f4" => Some(b"\x1bOS".to_vec()),
        "f5" => Some(b"\x1b[15~".to_vec()),
        "f6" => Some(b"\x1b[17~".to_vec()),
        "f7" => Some(b"\x1b[18~".to_vec()),
        "f8" => Some(b"\x1b[19~".to_vec()),
        "f9" => Some(b"\x1b[20~".to_vec()),
        "f10" => Some(b"\x1b[21~".to_vec()),
        "f11" => Some(b"\x1b[23~".to_vec()),
        "f12" => Some(b"\x1b[24~".to_vec()),
        _ => None,
    };
    if let Some(bytes) = special {
        return Some(bytes);
    }
    if ctrl {
        let lower = key.to_ascii_lowercase();
        let mut chars = lower.chars();
        if let (Some(letter), None) = (chars.next(), chars.next())
            && letter.is_ascii_lowercase()
        {
            return Some(vec![(letter as u8) - b'a' + 1]);
        }
        if key == "space" {
            return Some(vec![0]);
        }
        return None;
    }
    let text = key_char.filter(|text| !text.is_empty()).unwrap_or(key);
    if text.is_empty() || text.starts_with("f") && text[1..].chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut bytes = text.as_bytes().to_vec();
    if alt {
        bytes.insert(0, 0x1b);
    }
    Some(bytes)
}
