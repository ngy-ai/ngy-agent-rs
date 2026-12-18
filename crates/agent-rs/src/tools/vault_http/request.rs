//! The HTTP half of `vault_http`: one request that never leaves the approved
//! host, from `agent/tools/vault_http/request.py`.
//!
//! Redirects are not followed, the body is capped while it is read, and every
//! failure is a `VaultHttpError` with a machine-readable reason.

use std::time::{Duration, Instant};

use serde_json::json;

use super::errors::VaultHttpError;
use crate::web_http::{float_g, read_body_capped, status_text};

pub const DEFAULT_TIMEOUT_SECONDS: f64 = 20.0;
pub const MAX_TIMEOUT_SECONDS: f64 = 120.0;
pub const TIMEOUT_ENV: &str = "VAULT_HTTP_TIMEOUT_SECONDS";
pub const CONNECT_TIMEOUT_SECONDS: f64 = 10.0;

pub const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
pub const READ_CHUNK_BYTES: usize = 64 * 1024;

pub const USER_AGENT: &str = "ngy-rust-agent-vault-http/0.1";
pub const ACCEPT: &str = "application/json, text/plain;q=0.9, */*;q=0.5";

/// What one request produced, before scrubbing and formatting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub truncated: bool,
    pub elapsed_ms: i64,
}

pub type TransportFn<'a> = dyn Fn(&str, &str, &[(String, String)], Option<&[u8]>, f64) -> Result<VaultResponse, VaultHttpError>
    + 'a;

/// The per-call timeout, overridable by `VAULT_HTTP_TIMEOUT_SECONDS`.
pub fn timeout_seconds() -> f64 {
    let Some(raw) = std::env::var(TIMEOUT_ENV).ok() else {
        return DEFAULT_TIMEOUT_SECONDS;
    };
    let raw = raw.trim();
    if raw.is_empty() {
        return DEFAULT_TIMEOUT_SECONDS;
    }
    let Ok(value) = raw.parse::<f64>() else {
        return DEFAULT_TIMEOUT_SECONDS;
    };
    if !value.is_finite() || value <= 0.0 {
        return DEFAULT_TIMEOUT_SECONDS;
    }
    value.min(MAX_TIMEOUT_SECONDS)
}

pub fn canonical_status_text(status: u16) -> String {
    status_text(status).to_string()
}

pub fn is_redirect(status: u16) -> bool {
    (300..400).contains(&status)
}

fn transport_failure(error: ureq::Error, url: &str, timeout: f64) -> VaultHttpError {
    match error {
        ureq::Error::Timeout(_) => VaultHttpError::new(
            format!(
                "The request timed out after {} seconds; the endpoint may be slow or blocking automated requests.",
                float_g(timeout)
            ),
            "timeout",
        )
        .with("url", json!(url))
        .with("timeout_seconds", json!(timeout)),
        ureq::Error::Tls(detail) => VaultHttpError::new(
            format!("The TLS certificate could not be verified: {detail}"),
            "tls_error",
        )
        .with("url", json!(url)),
        ureq::Error::BadUri(detail) => VaultHttpError::new(
            format!("The URL is not usable: {detail}"),
            "invalid_url",
        )
        .with("url", json!(url)),
        other => VaultHttpError::new(
            format!("Could not connect to {url}: {other}"),
            "connection_failed",
        )
        .with("url", json!(url)),
    }
}

fn request_error(error: impl std::fmt::Display, url: &str) -> VaultHttpError {
    VaultHttpError::new(format!("The request failed: {error}"), "request_failed")
        .with("url", json!(url))
}

fn response_headers(response: &ureq::http::Response<ureq::Body>) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = Vec::new();
    for name in response.headers().keys() {
        let values: Vec<String> = response
            .headers()
            .get_all(name)
            .iter()
            .map(|value| value.to_str().unwrap_or("").to_string())
            .collect();
        headers.push((name.as_str().to_string(), values.join(", ")));
    }
    headers
}

fn send_with_ureq(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeout: f64,
) -> Result<VaultResponse, VaultHttpError> {
    let connect = CONNECT_TIMEOUT_SECONDS.min(timeout);
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs_f64(connect.max(0.001))))
        .timeout_global(Some(Duration::from_secs_f64(timeout.max(0.001))))
        .build();
    let agent: ureq::Agent = config.into();
    let started = Instant::now();
    let mut builder = ureq::http::Request::builder().method(method).uri(url);
    for (name, value) in headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let response = if let Some(payload) = body {
        let request = builder
            .body(payload.to_vec())
            .map_err(|error| request_error(error, url))?;
        agent.run(request)
    } else {
        let request = builder
            .body(())
            .map_err(|error| request_error(error, url))?;
        agent.run(request)
    };
    let mut response = match response {
        Ok(response) => response,
        Err(error) => return Err(transport_failure(error, url, timeout)),
    };
    let status = response.status().as_u16();
    let headers = response_headers(&response);
    let (payload, truncated) =
        read_body_capped(response.body_mut(), MAX_RESPONSE_BYTES).map_err(|error| {
            VaultHttpError::new(
                format!("The connection dropped while reading the response from {url}: {error}"),
                "connection_failed",
            )
            .with("url", json!(url))
            .with("status", json!(status))
        })?;
    Ok(VaultResponse {
        status,
        status_text: canonical_status_text(status),
        headers,
        body: payload,
        truncated,
        elapsed_ms: started.elapsed().as_millis() as i64,
    })
}

/// Send one request through `transport` (default: ureq).
pub fn send_request(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeout: Option<f64>,
    transport: Option<&TransportFn<'_>>,
) -> Result<VaultResponse, VaultHttpError> {
    let limit = timeout
        .filter(|value| value.is_finite() && *value > 0.0)
        .unwrap_or_else(timeout_seconds);
    match transport {
        Some(send) => send(method, url, headers, body, limit),
        None => send_with_ureq(method, url, headers, body, limit),
    }
}
