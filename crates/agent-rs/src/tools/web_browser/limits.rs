//! Bounds for one `web_browser` call, from `agent/tools/web_browser/limits.py`
//! and `media.py`.
//!
//! The character and token caps are unchanged from the HTTP implementation; the
//! browser-specific parts are the per-call timeout, the viewport and the channel
//! override. A malformed viewport is ignored rather than refused: it is an
//! operator's typo, and failing every browse over it would be a worse answer.

pub const DEFAULT_TIMEOUT_SECONDS: f64 = 20.0;
pub const MAX_TIMEOUT_SECONDS: f64 = 120.0;
pub const TIMEOUT_ENV: &str = "WEB_BROWSER_TIMEOUT_SECONDS";

/// Launching and closing the browser is this machine's cost, not the site's.
pub const LAUNCH_ALLOWANCE_SECONDS: f64 = 25.0;

pub const VIEWPORT_WIDTH: u32 = 1280;
pub const VIEWPORT_HEIGHT: u32 = 800;
pub const VIEWPORT_ENV: &str = "WEB_BROWSER_VIEWPORT";

pub const CHANNEL_ENV: &str = "WEB_BROWSER_CHANNEL";

/// What the page is told about its reader.
pub const LOCALE: &str = "en-US";
pub const TIMEZONE: &str = "UTC";

/// `wait_for_load_state("networkidle")` after the load event, capped.
pub const NETWORK_IDLE_MILLIS: u64 = 3_000;

pub const MAX_CONTENT_CHARS: usize = 50_000;
pub const TRUNCATION_MARKER: &str = "[truncated]";

pub const PREVIEW_CHARS: usize = 2_000;
pub const MIN_PREVIEW_CHARS: usize = 200;
pub const PERSIST_PREFIX: &str = "browse-";

pub const SCREENSHOT_PREFIX: &str = "browse-";
pub const SCREENSHOT_SUFFIX: &str = ".png";

pub const ACTION_NAVIGATE: &str = "navigate";
pub const ACTION_SCREENSHOT: &str = "screenshot";
pub const ACTIONS: [&str; 2] = [ACTION_NAVIGATE, ACTION_SCREENSHOT];
pub const DEFAULT_ACTION: &str = ACTION_NAVIGATE;

/// Non-`text/*` media types a browser still shows as text.
pub const TEXT_APPLICATION_TYPES: [&str; 7] = [
    "application/json",
    "application/xml",
    "application/javascript",
    "application/x-javascript",
    "application/yaml",
    "application/x-yaml",
    "application/sql",
];

/// `"text/html; charset=utf-8"` -> `"text/html"`.
pub fn media_type_of(header: &str) -> String {
    header
        .split_once(';')
        .map(|(head, _)| head)
        .unwrap_or(header)
        .trim()
        .to_lowercase()
}

/// Whether a browser would show this type instead of downloading it.
pub fn is_textual(media_type: &str) -> bool {
    if media_type.is_empty() {
        return true;
    }
    media_type.starts_with("text/")
        || media_type.ends_with("+json")
        || media_type.ends_with("+xml")
        || TEXT_APPLICATION_TYPES.contains(&media_type)
}

/// Python `float(raw)`: whitespace around the value is accepted.
pub fn parse_env_float(raw: Option<&str>) -> Option<f64> {
    let text = raw?.trim();
    if text.is_empty() {
        return None;
    }
    let value = text.parse::<f64>().ok()?;
    (value > 0.0).then_some(value)
}

/// `timeout_seconds()` with the raw environment value supplied by the caller.
pub fn timeout_seconds_from(raw: Option<&str>) -> f64 {
    match parse_env_float(raw) {
        Some(value) => value.min(MAX_TIMEOUT_SECONDS),
        None => DEFAULT_TIMEOUT_SECONDS,
    }
}

pub fn timeout_seconds() -> f64 {
    let raw = std::env::var(TIMEOUT_ENV).ok();
    timeout_seconds_from(raw.as_deref())
}

/// What the protocol wants: milliseconds, never zero (zero means "no timeout").
pub fn timeout_millis(timeout: f64) -> u64 {
    ((timeout * 1000.0) as u64).max(1)
}

/// Python `int(text)` for the viewport parser: trims, accepts a sign and single
/// underscores between digits.
pub fn parse_python_int(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    let (sign, digits) = match trimmed.as_bytes().first()? {
        b'+' => (1_i64, &trimmed[1..]),
        b'-' => (-1_i64, &trimmed[1..]),
        _ => (1_i64, trimmed),
    };
    if digits.is_empty() {
        return None;
    }
    let mut value: i64 = 0;
    let mut previous_underscore = true;
    for character in digits.chars() {
        if character == '_' {
            if previous_underscore {
                return None;
            }
            previous_underscore = true;
            continue;
        }
        let digit = character.to_digit(10)?;
        previous_underscore = false;
        value = value.checked_mul(10)?.checked_add(i64::from(digit))?;
    }
    if previous_underscore {
        return None;
    }
    Some(sign * value)
}

/// `viewport()` with the raw environment value supplied by the caller.
pub fn viewport_from(raw: Option<&str>) -> (u32, u32) {
    let text = raw.unwrap_or("").trim().to_lowercase();
    if let Some((width, height)) = text.split_once('x')
        && let (Some(width), Some(height)) = (parse_python_int(width), parse_python_int(height))
        && width > 0
        && height > 0
    {
        return (width as u32, height as u32);
    }
    (VIEWPORT_WIDTH, VIEWPORT_HEIGHT)
}

pub fn viewport() -> (u32, u32) {
    let raw = std::env::var(VIEWPORT_ENV).ok();
    viewport_from(raw.as_deref())
}

pub fn channel_from(raw: Option<&str>) -> Option<String> {
    let text = raw?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

pub fn channel() -> Option<String> {
    let raw = std::env::var(CHANNEL_ENV).ok();
    channel_from(raw.as_deref())
}
