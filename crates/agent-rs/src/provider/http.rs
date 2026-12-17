//! The bounded blocking POST shared by the provider adapters.

use std::time::Duration;

use serde_json::Value;

use crate::provider::{FailureKind, LlmFailure, ProviderConfig};

/// Send one JSON POST with a global timeout and read the body as text.
///
/// HTTP status codes are returned, not raised: each adapter phrases its own
/// status error because the source's adapters phrase them differently.
pub(crate) fn send_json(
    config: &ProviderConfig,
    url: &str,
    headers: &[(&str, String)],
    body: &Value,
    timeout_secs: u64,
    timeout_type: &str,
    connection_type: &str,
) -> Result<(u16, String), LlmFailure> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build()
        .into();
    let mut request = agent.post(url);
    for (key, value) in headers {
        request = request.header(*key, value.as_str());
    }
    match request.send_json(body) {
        Ok(mut response) => {
            let status = response.status().as_u16();
            let text = response.body_mut().read_to_string().map_err(|error| {
                LlmFailure::describe(
                    config,
                    FailureKind::Connection,
                    None,
                    &error.to_string(),
                    connection_type,
                )
            })?;
            Ok((status, text))
        }
        Err(error) => Err(transport_failure(
            config,
            &error,
            timeout_type,
            connection_type,
        )),
    }
}

pub(crate) fn transport_failure(
    config: &ProviderConfig,
    error: &ureq::Error,
    timeout_type: &str,
    connection_type: &str,
) -> LlmFailure {
    let text = error.to_string();
    let lowered = text.to_lowercase();
    if matches!(error, ureq::Error::Timeout(_)) || lowered.contains("timed out") {
        LlmFailure::describe(config, FailureKind::Timeout, None, &text, timeout_type)
    } else {
        LlmFailure::describe(
            config,
            FailureKind::Connection,
            None,
            &text,
            connection_type,
        )
    }
}

/// The detail line of an HTTP error body: the JSON `error.message` when present,
/// else the trimmed body itself.
pub(crate) fn body_error_detail(text: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<Value>(text) {
        if let Some(message) = parsed
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
        {
            return message.to_string();
        }
        if let Some(message) = parsed.get("message").and_then(Value::as_str) {
            return message.to_string();
        }
    }
    text.trim().to_string()
}
