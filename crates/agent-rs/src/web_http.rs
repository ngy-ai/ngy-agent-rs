//! HTTP helpers shared by the two web tools.
//!
//! `ureq` is bounded by a connect/global timeout at the call site; this module adds
//! the two pieces both tools must agree on: a canonical status phrase (Python's
//! `HTTPStatus.phrase`) and a body reader that stops at a byte cap while telling
//! the caller whether more bytes were waiting.

use std::io::Read;

pub const READ_CHUNK_BYTES: usize = 64 * 1024;

pub fn status_text(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        101 => "Switching Protocols",
        102 => "Processing",
        103 => "Early Hints",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        207 => "Multi-Status",
        208 => "Already Reported",
        226 => "IM Used",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        305 => "Use Proxy",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Request Entity Too Large",
        414 => "Request-URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Requested Range Not Satisfiable",
        417 => "Expectation Failed",
        418 => "I'm a Teapot",
        421 => "Misdirected Request",
        422 => "Unprocessable Entity",
        423 => "Locked",
        424 => "Failed Dependency",
        425 => "Too Early",
        426 => "Upgrade Required",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        506 => "Variant Also Negotiates",
        507 => "Insufficient Storage",
        508 => "Loop Detected",
        510 => "Not Extended",
        511 => "Network Authentication Required",
        _ => "",
    }
}

/// Read at most `max_bytes`, returning `(body, truncated)`.
pub fn read_body_capped(
    body: &mut ureq::Body,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), ureq::Error> {
    let mut reader = body.as_reader();
    let mut output = Vec::new();
    let mut buffer = [0_u8; READ_CHUNK_BYTES];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            return Ok((output, false));
        }
        let room = max_bytes.saturating_sub(output.len());
        if count > room {
            output.extend_from_slice(&buffer[..room]);
            return Ok((output, true));
        }
        output.extend_from_slice(&buffer[..count]);
    }
}

pub fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `clean_error_body`: a short single-line quote of an error page.
pub fn clean_error_body(text: &str, max_chars: usize) -> String {
    let collapsed = collapse_whitespace(text);
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let keep = max_chars.saturating_sub(1);
    let mut clipped: String = collapsed.chars().take(keep).collect();
    clipped.push('…');
    clipped
}

/// Python's `f"{value:g}"`: no trailing zeros and no decimal point for ints.
pub fn float_g(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        let mut text = format!("{value:.6}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

/// Append query parameters with `application/x-www-form-urlencoded` encoding.
pub fn url_with_params(base: &str, params: &[(&str, String)]) -> Result<String, url::ParseError> {
    let mut parsed = url::Url::parse(base)?;
    parsed.set_fragment(None);
    {
        let mut query = parsed.query_pairs_mut();
        for (key, value) in params {
            query.append_pair(key, value);
        }
    }
    Ok(parsed.to_string())
}
