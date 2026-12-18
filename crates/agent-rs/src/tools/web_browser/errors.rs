//! The error type `web_browser` reports to the model, from
//! `agent/tools/web_browser/errors.py` and `chromium.py`.
//!
//! A failure is a result, not an exception the loop has to handle: the model
//! reads `error` plus a machine-readable `reason`. The failure payload keeps the
//! browser-tab habit of naming HTTP failures in `title` (`HTTP 404`), while
//! still carrying the reason.

use serde_json::{Map, Value, json};

use crate::output_store::format_count;
use crate::web_http::float_g;

use super::limits::LAUNCH_ALLOWANCE_SECONDS;

/// A navigation or validation failure with a reason the model can act on.
#[derive(Debug, Clone, PartialEq)]
pub struct WebBrowserError {
    pub message: String,
    pub reason: String,
    pub details: Map<String, Value>,
}

impl WebBrowserError {
    pub fn new(message: impl Into<String>, reason: &str) -> Self {
        Self {
            message: message.into(),
            reason: reason.to_string(),
            details: Map::new(),
        }
    }

    /// Add one detail; `None`/null values are omitted, as the source's
    /// `WebBrowserError.__init__` does.
    pub fn with(mut self, key: &str, value: Value) -> Self {
        if !value.is_null() {
            self.details.insert(key.to_string(), value);
        }
        self
    }

    /// `WebBrowserError.to_dict()`: the error without the payload's title/url
    /// reshaping.
    pub fn to_dict(&self) -> Value {
        let mut out = Map::new();
        out.insert("error".to_string(), json!(self.message));
        out.insert("reason".to_string(), json!(self.reason));
        for (key, value) in &self.details {
            out.insert(key.clone(), value.clone());
        }
        Value::Object(out)
    }
}

const REDIRECT_LOOP: &str = "err_too_many_redirects";
const NAME_ERRORS: [&str; 2] = ["err_name_not_resolved", "err_name_resolution_failed"];
const TLS_ERRORS: [&str; 4] = ["err_cert", "err_ssl", "ssl protocol error", "ssl_error"];
const CONNECTION_ERRORS: [&str; 9] = [
    "err_connection_refused",
    "err_connection_closed",
    "err_connection_reset",
    "err_connection_aborted",
    "err_connection_timed_out",
    "err_timed_out",
    "err_address_unreachable",
    "err_internet_disconnected",
    "err_empty_response",
];
const CLOSED_ERRORS: [&str; 3] = ["has been closed", "target closed", "browser closed"];

/// The per-call timeout as the model reads it (`TimeoutError` in the source).
pub fn timeout_error(timeout: f64) -> WebBrowserError {
    WebBrowserError::new(
        format!(
            "The page did not finish loading within {} seconds.",
            float_g(timeout)
        ),
        "timeout",
    )
    .with("timeout_seconds", json!(timeout))
}

/// The whole-call bound (`run_in_browser`'s thread join in the source).
pub fn overall_timeout(timeout: f64) -> WebBrowserError {
    WebBrowserError::new(
        format!(
            "Chromium did not finish within {} seconds.",
            float_g(timeout + LAUNCH_ALLOWANCE_SECONDS)
        ),
        "timeout",
    )
    .with("timeout_seconds", json!(timeout))
}

/// `translate_error`: map a browser failure message to the shared reason
/// vocabulary (`timeout` is handled by [`timeout_error`] before this call).
pub fn translate_error(message: &str, timeout: f64) -> WebBrowserError {
    let lowered = message.to_lowercase();

    if lowered.contains(REDIRECT_LOOP) {
        return WebBrowserError::new(
            "The page redirects in a loop and never settles on a URL.",
            "too_many_redirects",
        );
    }
    if NAME_ERRORS.iter().any(|code| lowered.contains(code)) {
        return WebBrowserError::new(
            format!("The host name does not resolve: {message}"),
            "connection_failed",
        );
    }
    if TLS_ERRORS.iter().any(|code| lowered.contains(code)) {
        return WebBrowserError::new(format!("The TLS handshake failed: {message}"), "tls_error");
    }
    if lowered.contains("err_invalid_url") || lowered.contains("err_unsupported_scheme") {
        return WebBrowserError::new(format!("The URL is not usable: {message}"), "invalid_url");
    }
    if CONNECTION_ERRORS.iter().any(|code| lowered.contains(code)) {
        return WebBrowserError::new(
            format!("Could not load the page from the network: {message}"),
            "connection_failed",
        );
    }
    if CLOSED_ERRORS.iter().any(|code| lowered.contains(code)) {
        return WebBrowserError::new(
            format!("Chromium closed before the page finished loading: {message}"),
            "browser_failed",
        );
    }
    let _ = timeout;
    WebBrowserError::new(
        format!("The page could not be loaded: {message}"),
        "navigation_failed",
    )
}

pub const INSTALL_HINT: &str = "Install Google Chrome or Microsoft Edge, or set \
WEB_BROWSER_CHANNEL=msedge to use an installed Edge.";

/// A launch failure because the browser is not usable on this machine.
pub fn browser_unavailable(detail: &str, selected: Option<&str>) -> WebBrowserError {
    let hint = match selected {
        Some(channel) => format!(
            "Channel '{channel}' is not installed on this machine; install it, choose \
another WEB_BROWSER_CHANNEL, or leave the variable empty to use an installed Chrome or Edge."
        ),
        None => INSTALL_HINT.to_string(),
    };
    WebBrowserError::new(
        format!("The browser engine could not be started: {detail}"),
        "browser_unavailable",
    )
    .with("hint", json!(hint))
}

/// A body the browser cannot show as text (a download or a binary document).
pub fn not_text_error(media_type: Option<&str>, size: i64, url: &str) -> WebBrowserError {
    let media_type = media_type.filter(|value| !value.is_empty());
    let described = match media_type {
        Some(media_type) => format!("{media_type}, {} bytes", format_count(size.max(0) as usize)),
        None => "the browser started a download instead of rendering it".to_string(),
    };
    let mut error = WebBrowserError::new(
        format!(
            "The URL is not a text page ({described}). web_fetch saves such a body to disk \
if its bytes are needed."
        ),
        "not_text",
    )
    .with("url", json!(url))
    .with("bytes", json!(size));
    if let Some(media_type) = media_type {
        error = error.with("media_type", json!(media_type));
    }
    error
}

/// `_failure_from`: a raised failure as the result payload, with the
/// browser-style title and the popped `url` placed before the other details.
pub fn failure_from(error: &WebBrowserError, url_fallback: &str) -> Value {
    let mut details = error.details.clone();
    let reported_url = match details.shift_remove("url") {
        Some(Value::String(text)) if !text.is_empty() => text,
        Some(value) if !is_falsy(&value) => pycompat::str_of(&value),
        _ => url_fallback.to_string(),
    };
    let title = if error.reason == "http_error" {
        match details.get("code") {
            Some(code) if !is_falsy(code) => format!("HTTP {}", pycompat::str_of(code)),
            _ => "Error".to_string(),
        }
    } else if error.reason == "not_text" {
        match details.get("media_type") {
            Some(Value::String(media_type)) if !media_type.is_empty() => media_type.clone(),
            _ => "Error".to_string(),
        }
    } else {
        "Error".to_string()
    };
    let mut out = Map::new();
    out.insert("error".to_string(), json!(error.message));
    out.insert("reason".to_string(), json!(error.reason));
    out.insert("title".to_string(), json!(title));
    out.insert("url".to_string(), json!(reported_url));
    for (key, value) in details {
        out.insert(key, value);
    }
    Value::Object(out)
}

fn is_falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(flag) => !flag,
        Value::Number(number) => number.as_f64() == Some(0.0),
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
    }
}
