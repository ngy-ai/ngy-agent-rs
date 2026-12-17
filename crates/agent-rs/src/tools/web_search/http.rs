//! One bounded search-provider request, from `agent/tools/web_search/http.py`.

use std::time::Duration;

use serde_json::Value;

use crate::tools::web_search::limits;
use crate::web_encoding::decode_content_type;
use crate::web_error::WebError;
use crate::web_http::{clean_error_body, float_g, read_body_capped, status_text, url_with_params};

const ACCEPT: &str = "application/json, text/html;q=0.9, */*;q=0.5";
const ERROR_BODY_CHARS: usize = 400;

pub fn get_text(
    url: &str,
    params: Option<&[(&str, String)]>,
    headers: &[(&str, String)],
    timeout: f64,
) -> Result<String, WebError> {
    request("GET", url, params, None, headers, timeout)
}

pub fn get_json(
    url: &str,
    params: Option<&[(&str, String)]>,
    headers: &[(&str, String)],
    timeout: f64,
) -> Result<Value, WebError> {
    let text = get_text(url, params, headers, timeout)?;
    parse_json(&text, url)
}

pub fn post_json(
    url: &str,
    payload: &Value,
    headers: &[(&str, String)],
    timeout: f64,
) -> Result<Value, WebError> {
    let text = request("POST", url, None, Some(payload), headers, timeout)?;
    parse_json(&text, url)
}

fn parse_json(text: &str, url: &str) -> Result<Value, WebError> {
    serde_json::from_str(text).map_err(|_| {
        WebError::new(
            format!(
                "The search provider did not answer with JSON; check the configured endpoint ({url})."
            ),
            "bad_response",
        )
        .with("url", serde_json::json!(url))
        .with("body", serde_json::json!(clean_error_body(text, ERROR_BODY_CHARS)))
    })
}

fn request(
    method: &str,
    url: &str,
    params: Option<&[(&str, String)]>,
    json_body: Option<&Value>,
    headers: &[(&str, String)],
    timeout: f64,
) -> Result<String, WebError> {
    let full_url = match params {
        Some(params) if !params.is_empty() => url_with_params(url, params).map_err(|error| {
            WebError::new(
                format!("The configured search endpoint is not a usable URL: {error}"),
                "invalid_endpoint",
            )
            .with("url", serde_json::json!(url))
        })?,
        _ => {
            url::Url::parse(url).map_err(|error| {
                WebError::new(
                    format!("The configured search endpoint is not a usable URL: {error}"),
                    "invalid_endpoint",
                )
                .with("url", serde_json::json!(url))
            })?;
            url.to_string()
        }
    };
    let connect = limits::CONNECT_TIMEOUT_SECONDS.min(timeout);
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs_f64(connect.max(0.001))))
        .timeout_global(Some(Duration::from_secs_f64(timeout.max(0.001))))
        .max_redirects(30)
        .build();
    let agent: ureq::Agent = config.into();
    let response = if method == "POST" {
        let mut builder = agent
            .post(&full_url)
            .header("User-Agent", limits::USER_AGENT)
            .header("Accept", ACCEPT)
            .header("Accept-Language", "en-US,en;q=0.9");
        for (key, value) in headers {
            builder = builder.header(*key, value.as_str());
        }
        match json_body {
            Some(payload) => builder.send_json(payload),
            None => builder.send_empty(),
        }
    } else {
        let mut builder = agent
            .get(&full_url)
            .header("User-Agent", limits::USER_AGENT)
            .header("Accept", ACCEPT)
            .header("Accept-Language", "en-US,en;q=0.9");
        for (key, value) in headers {
            builder = builder.header(*key, value.as_str());
        }
        builder.call()
    };
    let mut response = match response {
        Ok(response) => response,
        Err(error) => return Err(transport_failure(error, url, timeout)),
    };
    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let (body, truncated) = read_body_capped(response.body_mut(), limits::MAX_RESPONSE_BYTES)
        .map_err(|error| {
            WebError::new(
                format!("The search request failed: {error}"),
                "request_failed",
            )
            .with("url", serde_json::json!(url))
        })?;
    let (text, _) = decode_content_type(&body, &content_type);
    if status >= 400 {
        let code_text = status_text(status);
        return Err(WebError::new(
            format!("The search provider answered {status} {code_text}."),
            "http_error",
        )
        .with("url", serde_json::json!(url))
        .with("code", serde_json::json!(status))
        .with("code_text", serde_json::json!(code_text))
        .with(
            "body",
            serde_json::json!(clean_error_body(&text, ERROR_BODY_CHARS)),
        ));
    }
    if truncated {
        return Err(
            WebError::new(
                format!(
                    "The search provider's answer exceeded {} bytes and was cut; check the configured endpoint.",
                    limits::MAX_RESPONSE_BYTES
                ),
                "response_too_large",
            )
            .with("url", serde_json::json!(url))
            .with("max_bytes", serde_json::json!(limits::MAX_RESPONSE_BYTES)),
        );
    }
    Ok(text)
}

fn transport_failure(error: ureq::Error, url: &str, timeout: f64) -> WebError {
    match error {
        ureq::Error::Timeout(_) => WebError::new(
            format!(
                "The search request timed out after {} seconds; the provider may be slow or unreachable.",
                float_g(timeout)
            ),
            "timeout",
        )
        .with("url", serde_json::json!(url))
        .with("timeout_seconds", serde_json::json!(timeout)),
        ureq::Error::Tls(detail) => WebError::new(
            format!("The TLS certificate of the search endpoint could not be verified: {detail}"),
            "tls_error",
        )
        .with("url", serde_json::json!(url)),
        ureq::Error::BadUri(detail) => WebError::new(
            format!("The configured search endpoint is not a usable URL: {detail}"),
            "invalid_endpoint",
        )
        .with("url", serde_json::json!(url)),
        other => WebError::new(
            format!("Could not reach the search endpoint {url}: {other}"),
            "connection_failed",
        )
        .with("url", serde_json::json!(url)),
    }
}
