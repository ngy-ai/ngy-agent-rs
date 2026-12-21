//! Windows code-page codecs `mbcs` (ANSI code page) and `oem` (OEM code
//! page), which CPython exposes as `encodings.mbcs` / `encodings.oem` on
//! Windows only (ADR-300).
//!
//! CPython delegates both to `MultiByteToWideChar` / `WideCharToMultiByte`
//! with `CP_ACP` / `CP_OEMCP`; the active code page is a machine setting
//! (936 on this machine), so calling the same Win32 functions is the only
//! faithful implementation. Probed on cp936: strict decoding matches
//! `MB_ERR_INVALID_CHARS` for all 65536 two-byte inputs, and strict encoding
//! matches `WC_NO_BEST_FIT_CHARS` plus the `used_default_char` flag (CPython
//! rejects best-fit substitutions such as `¢` -> 0xA1E9).
//!
//! CPython's mbcs/oem codecs report every failure as position 0-1, so a
//! decode error always has `byte_offset = 0`. Encoding errors have the same
//! 0-1 position in CPython (which makes the source `encode_text` raise
//! `TypeError` while slicing the empty bad character); this port reports the
//! byte offset of the first unencodable character instead so the tool can
//! name it.

pub(super) fn decode(canonical: &str, body: &[u8]) -> Result<String, usize> {
    if body.is_empty() {
        return Ok(String::new());
    }
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{MB_ERR_INVALID_CHARS, MultiByteToWideChar};

        let code_page = code_page(canonical);
        let length = unsafe { MultiByteToWideChar(code_page, MB_ERR_INVALID_CHARS, body, None) };
        if length <= 0 {
            return Err(0);
        }
        let mut wide = vec![0_u16; length as usize];
        let written = unsafe {
            MultiByteToWideChar(
                code_page,
                MB_ERR_INVALID_CHARS,
                body,
                Some(wide.as_mut_slice()),
            )
        };
        if written <= 0 {
            return Err(0);
        }
        wide.truncate(written as usize);
        String::from_utf16(&wide).map_err(|_| 0)
    }
    #[cfg(not(windows))]
    {
        let _ = canonical;
        Err(0)
    }
}

/// Best-effort decode for grep's `decode_search_text`: the non-strict API
/// replaces unmappable bytes with the system default character instead of
/// failing.
pub(super) fn decode_lossy(canonical: &str, body: &[u8]) -> String {
    if body.is_empty() {
        return String::new();
    }
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

        let code_page = code_page(canonical);
        let length =
            unsafe { MultiByteToWideChar(code_page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), body, None) };
        if length <= 0 {
            return String::from_utf8_lossy(body).into_owned();
        }
        let mut wide = vec![0_u16; length as usize];
        let written = unsafe {
            MultiByteToWideChar(
                code_page,
                MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                body,
                Some(wide.as_mut_slice()),
            )
        };
        if written <= 0 {
            return String::from_utf8_lossy(body).into_owned();
        }
        wide.truncate(written as usize);
        String::from_utf16_lossy(&wide)
    }
    #[cfg(not(windows))]
    {
        let _ = canonical;
        String::from_utf8_lossy(body).into_owned()
    }
}

pub(super) fn encode(canonical: &str, text: &str) -> Result<Vec<u8>, usize> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    #[cfg(windows)]
    {
        let code_page = code_page(canonical);
        let wide: Vec<u16> = text.encode_utf16().collect();
        if let Some(bytes) = convert(code_page, &wide) {
            return Ok(bytes);
        }
        // Find the first character Windows refuses, reporting its byte offset
        // in `text` (CPython itself reports 0-1 for every mbcs/oem failure).
        for (index, character) in text.char_indices() {
            let mut units = [0_u16; 2];
            let encoded = character.encode_utf16(&mut units);
            if convert(code_page, encoded).is_none() {
                return Err(index);
            }
        }
        Err(0)
    }
    #[cfg(not(windows))]
    {
        let _ = canonical;
        Err(0)
    }
}

/// Whether `tail` is the start of a multi-byte sequence a following chunk
/// could complete (so the incremental decoder should buffer it).
pub(super) fn can_complete(canonical: &str, tail: &[u8]) -> bool {
    match tail.len() {
        0 => false,
        1 => (0..=255_u8).any(|second| decode(canonical, &[tail[0], second]).is_ok()),
        // Longer tails only occur on the UTF-8 code page (65001): a partial
        // UTF-8 sequence is incomplete exactly when `error_len` is `None`.
        _ => {
            cfg!(windows)
                && code_page_is_utf8(canonical)
                && std::str::from_utf8(tail)
                    .err()
                    .is_some_and(|error| error.error_len().is_none())
        }
    }
}

#[cfg(windows)]
fn code_page_is_utf8(canonical: &str) -> bool {
    use windows::Win32::Globalization::{GetACP, GetOEMCP};

    let active = if canonical == "oem" {
        unsafe { GetOEMCP() }
    } else {
        unsafe { GetACP() }
    };
    active == 65001
}

#[cfg(not(windows))]
fn code_page_is_utf8(_canonical: &str) -> bool {
    false
}

#[cfg(windows)]
fn code_page(canonical: &str) -> u32 {
    use windows::Win32::Globalization::{CP_ACP, CP_OEMCP};

    if canonical == "oem" { CP_OEMCP } else { CP_ACP }
}

#[cfg(windows)]
fn convert(code_page: u32, wide: &[u16]) -> Option<Vec<u8>> {
    use windows::Win32::Globalization::{WC_NO_BEST_FIT_CHARS, WideCharToMultiByte};

    let mut used_default = windows::core::BOOL::default();
    let length = unsafe {
        WideCharToMultiByte(
            code_page,
            WC_NO_BEST_FIT_CHARS,
            wide,
            None,
            None::<&windows::core::PCSTR>,
            Some(&mut used_default),
        )
    };
    if length <= 0 || used_default.as_bool() {
        return None;
    }
    let mut bytes = vec![0_u8; length as usize];
    let mut used_default = windows::core::BOOL::default();
    let written = unsafe {
        WideCharToMultiByte(
            code_page,
            WC_NO_BEST_FIT_CHARS,
            wide,
            Some(bytes.as_mut_slice()),
            None::<&windows::core::PCSTR>,
            Some(&mut used_default),
        )
    };
    if written <= 0 || used_default.as_bool() {
        return None;
    }
    bytes.truncate(written as usize);
    Some(bytes)
}
