//! The HTTP half of `web_fetch`, from `agent/tools/web_fetch/fetch.py`.
//!
//! Redirects are followed by hand: same-host hops are silent, a different host is
//! returned as `redirect_to` so the model asks for it separately and the new site
//! gets its own permission decision.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::tools::web_fetch::limits;
use crate::web_error::WebError;
use crate::web_http::{float_g, read_body_capped, status_text};
use crate::web_urls::{FetchUrl, join_url, parse_url, same_host};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedPage {
    pub requested_url: String,
    pub url: String,
    pub status: u16,
    pub reason: String,
    pub content_type: String,
    pub body: Vec<u8>,
    pub body_truncated: bool,
    pub elapsed_ms: i64,
    pub redirects: usize,
    pub redirect_to: Option<String>,
    pub title: String,
    pub provider: String,
}

fn transport_failure(error: ureq::Error, url: &str, timeout: f64) -> WebError {
    match error {
        ureq::Error::Timeout(_) => WebError::new(
            format!(
                "The request timed out after {} seconds; the site may be slow or blocking automated requests.",
                float_g(timeout)
            ),
            "timeout",
        )
        .with("url", serde_json::json!(url))
        .with("timeout_seconds", serde_json::json!(timeout)),
        ureq::Error::Tls(detail) => WebError::new(
            format!("The TLS certificate could not be verified: {detail}"),
            "tls_error",
        )
        .with("url", serde_json::json!(url)),
        ureq::Error::BadUri(detail) => WebError::new(
            format!("The URL is not usable: {detail}"),
            "invalid_url",
        )
        .with("url", serde_json::json!(url)),
        other => WebError::new(
            format!("Could not connect to {url}: {other}"),
            "connection_failed",
        )
        .with("url", serde_json::json!(url)),
    }
}

pub fn fetch_page(target: &FetchUrl, timeout: f64) -> Result<FetchedPage, WebError> {
    let connect = limits::CONNECT_TIMEOUT_SECONDS.min(timeout);
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs_f64(connect.max(0.001))))
        .timeout_global(Some(Duration::from_secs_f64(timeout.max(0.001))))
        .build();
    let agent: ureq::Agent = config.into();
    let started = Instant::now();
    let mut current = target.clone();

    for hop in 0..=limits::MAX_REDIRECTS {
        if started.elapsed().as_secs_f64() > timeout {
            return Err(WebError::new(
                format!(
                    "The fetch did not finish within {} seconds.",
                    float_g(timeout)
                ),
                "timeout",
            )
            .with("url", serde_json::json!(current.url))
            .with("timeout_seconds", serde_json::json!(timeout)));
        }
        let response = agent
            .get(&current.url)
            .header("User-Agent", limits::USER_AGENT)
            .header("Accept", limits::ACCEPT)
            .header("Accept-Language", limits::ACCEPT_LANGUAGE)
            .call();
        let mut response = match response {
            Ok(response) => response,
            Err(error) => return Err(transport_failure(error, &current.url, timeout)),
        };
        let status = response.status().as_u16();
        let reason = status_text(status).to_string();
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        let location = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let is_redirect = matches!(status, 301 | 302 | 303 | 307 | 308);

        if is_redirect && location.is_some() {
            let raw = location.unwrap_or_default().trim().to_string();
            if raw.is_empty() {
                return Err(WebError::new(
                    format!("The server answered {status} without a Location header."),
                    "bad_redirect",
                )
                .with("url", serde_json::json!(current.url))
                .with("code", serde_json::json!(status)));
            }
            let joined = join_url(&current.url, &raw).unwrap_or(raw);
            let next_target = match parse_url(&Value::String(joined.clone())) {
                Ok(target) => target,
                Err(error) => {
                    return Err(WebError::new(
                        format!(
                            "The redirect points at a URL this tool cannot fetch: {}",
                            error.message
                        ),
                        "bad_redirect",
                    )
                    .with("url", serde_json::json!(current.url))
                    .with("location", serde_json::json!(joined))
                    .with("code", serde_json::json!(status)));
                }
            };
            if !same_host(&current, &next_target) {
                return Ok(FetchedPage {
                    requested_url: target.url.clone(),
                    url: current.url.clone(),
                    status,
                    reason,
                    content_type,
                    body: Vec::new(),
                    body_truncated: false,
                    elapsed_ms: started.elapsed().as_millis() as i64,
                    redirects: hop + 1,
                    redirect_to: Some(next_target.url),
                    title: String::new(),
                    provider: "builtin".to_string(),
                });
            }
            current = next_target;
            continue;
        }

        if status >= 400 {
            return Err(WebError::new(
                format!("The server answered {status} {reason}."),
                "http_error",
            )
            .with("url", serde_json::json!(current.url))
            .with("code", serde_json::json!(status))
            .with("code_text", serde_json::json!(reason))
            .with("content_type", serde_json::json!(content_type)));
        }
        let (body, body_truncated) =
            read_body_capped(response.body_mut(), limits::MAX_RESPONSE_BYTES).map_err(|error| {
                WebError::new(
                    format!(
                        "The connection dropped while reading the response from {}: {error}",
                        current.url
                    ),
                    "connection_failed",
                )
                .with("url", serde_json::json!(current.url))
                .with("code", serde_json::json!(status))
            })?;
        return Ok(FetchedPage {
            requested_url: target.url.clone(),
            url: current.url.clone(),
            status,
            reason,
            content_type,
            body,
            body_truncated,
            elapsed_ms: started.elapsed().as_millis() as i64,
            redirects: hop,
            redirect_to: None,
            title: String::new(),
            provider: "builtin".to_string(),
        });
    }
    Err(WebError::new(
        format!(
            "More than {} redirects; the page never settles on a URL.",
            limits::MAX_REDIRECTS
        ),
        "too_many_redirects",
    )
    .with("url", serde_json::json!(current.url))
    .with("max_redirects", serde_json::json!(limits::MAX_REDIRECTS)))
}
