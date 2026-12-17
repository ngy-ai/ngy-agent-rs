//! DeepSeek's server-side Fetch API, from `agent/tools/web_fetch/deepseek.py`.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::tools::web_fetch::fetch::FetchedPage;
use crate::tools::web_fetch::limits;
use crate::web_error::WebError;
use crate::web_http::{collapse_whitespace, float_g, read_body_capped, status_text};
use crate::web_urls::FetchUrl;

pub const NAME: &str = "deepseek";
pub const ALIAS: &str = "deepsearch";
pub const ENDPOINT: &str = "https://api.deepseek.com/v1/tools/fetch";
const ERROR_BODY_BYTES: usize = 4096;
const MAX_ERROR_CHARS: usize = 400;

fn transport_failure(error: ureq::Error, url: &str, timeout: f64) -> WebError {
    match error {
        ureq::Error::Timeout(_) => WebError::new(
            format!(
                "DeepSeek did not answer within {} seconds.",
                float_g(timeout)
            ),
            "timeout",
        )
        .with("url", json!(url))
        .with("timeout_seconds", json!(timeout))
        .with("provider", json!(NAME)),
        ureq::Error::Tls(detail) => WebError::new(
            format!("The TLS certificate of the DeepSeek endpoint could not be verified: {detail}"),
            "tls_error",
        )
        .with("url", json!(url))
        .with("provider", json!(NAME)),
        ureq::Error::BadUri(detail) => WebError::new(
            format!("The DeepSeek endpoint is not usable: {detail}"),
            "invalid_url",
        )
        .with("url", json!(url))
        .with("provider", json!(NAME)),
        other => WebError::new(
            format!("Could not reach the DeepSeek endpoint: {other}"),
            "connection_failed",
        )
        .with("url", json!(url))
        .with("provider", json!(NAME)),
    }
}

fn error_message(body: &[u8]) -> String {
    let mut text = String::from_utf8_lossy(body).into_owned();
    if let Ok(Value::Object(payload)) = serde_json::from_str::<Value>(&text) {
        if let Some(error) = payload.get("error") {
            match error {
                Value::Object(detail) => {
                    if let Some(message) = detail.get("message").and_then(Value::as_str)
                        && !message.trim().is_empty()
                    {
                        text = message.to_string();
                    }
                }
                Value::String(message) if !message.trim().is_empty() => {
                    text = message.clone();
                }
                _ => {}
            }
        }
    }
    collapse_whitespace(&text)
        .chars()
        .take(MAX_ERROR_CHARS)
        .collect()
}

fn parse_content(body: &[u8], url: &str) -> Result<(String, String), WebError> {
    let text = std::str::from_utf8(body).map_err(|error| {
        WebError::new(
            format!("DeepSeek returned a response that is not JSON: {error}"),
            "invalid_response",
        )
        .with("url", json!(url))
        .with("provider", json!(NAME))
    })?;
    let payload: Value = serde_json::from_str(text).map_err(|error| {
        WebError::new(
            format!("DeepSeek returned a response that is not JSON: {error}"),
            "invalid_response",
        )
        .with("url", json!(url))
        .with("provider", json!(NAME))
    })?;
    let Value::Object(payload) = payload else {
        return Err(WebError::new(
            "DeepSeek returned JSON that is not an object.",
            "invalid_response",
        )
        .with("url", json!(url))
        .with("provider", json!(NAME)));
    };
    let Some(Value::String(content)) = payload.get("content") else {
        return Err(
            WebError::new("DeepSeek returned no 'content' field.", "invalid_response")
                .with("url", json!(url))
                .with("provider", json!(NAME)),
        );
    };
    let title = payload
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok((content.clone(), title))
}

pub fn fetch_page(
    target: &FetchUrl,
    endpoint: &str,
    api_key: &str,
    timeout: f64,
) -> Result<FetchedPage, WebError> {
    let started = Instant::now();
    let connect = limits::CONNECT_TIMEOUT_SECONDS.min(timeout);
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs_f64(connect.max(0.001))))
        .timeout_global(Some(Duration::from_secs_f64(timeout.max(0.001))))
        .max_redirects(30)
        .build();
    let agent: ureq::Agent = config.into();
    let response = agent
        .post(endpoint)
        .header("Authorization", &format!("Bearer {api_key}"))
        .header("Accept", "application/json")
        .header("User-Agent", limits::USER_AGENT)
        .send_json(json!({"url": target.url}));
    let mut response = match response {
        Ok(response) => response,
        Err(error) => return Err(transport_failure(error, &target.url, timeout)),
    };
    let status = response.status().as_u16();
    let reason = status_text(status).to_string();
    if status >= 400 {
        let (body, _) = read_body_capped(response.body_mut(), ERROR_BODY_BYTES).unwrap_or_default();
        let detail = error_message(&body);
        let mut message = format!("DeepSeek fetch answered {status} {reason}.");
        if !detail.is_empty() {
            message.push(' ');
            message.push_str(&detail);
        }
        return Err(WebError::new(message, "http_error")
            .with("url", json!(target.url))
            .with("code", json!(status))
            .with("code_text", json!(reason))
            .with("provider", json!(NAME)));
    }
    let (body, truncated) = read_body_capped(response.body_mut(), limits::MAX_RESPONSE_BYTES)
        .map_err(|error| {
            WebError::new(
                format!("The request to DeepSeek failed: {error}"),
                "request_failed",
            )
            .with("url", json!(target.url))
            .with("provider", json!(NAME))
        })?;
    if truncated {
        return Err(WebError::new(
            format!(
                "The DeepSeek response exceeded the {} MiB cap.",
                limits::MAX_RESPONSE_BYTES / (1024 * 1024)
            ),
            "response_too_large",
        )
        .with("url", json!(target.url))
        .with("provider", json!(NAME)));
    }
    let elapsed_ms = started.elapsed().as_millis() as i64;
    let (content, title) = parse_content(&body, &target.url)?;
    Ok(FetchedPage {
        requested_url: target.url.clone(),
        url: target.url.clone(),
        status,
        reason,
        content_type: "text/markdown; charset=utf-8".to_string(),
        body: content.into_bytes(),
        body_truncated: false,
        elapsed_ms,
        redirects: 0,
        redirect_to: None,
        title,
        provider: NAME.to_string(),
    })
}
