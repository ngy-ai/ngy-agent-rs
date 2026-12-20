//! `vault_http`: send one HTTPS request with a secret taken from the local
//! vault, from `agent/tools/vault_http/`.
//!
//! Order is the design: validate first, read the secret last, send one request
//! that never follows redirects, scrub every form of the secret out of the
//! body, headers and error text, then report a receipt or an error dict.

pub mod arguments;
pub mod auth;
pub mod errors;
pub mod render;
pub mod request;
pub mod scrub;

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::tools::{ToolEnv, ToolOutcome};
use crate::vault_store::{VaultStore, default_vault_path};

use crate::web_http::status_text;
use arguments::{VaultCall, parse_call};
use auth::auth_headers;
use errors::VaultHttpError;
use render::{decode_body, fit_body};
use request::{ACCEPT, TransportFn, USER_AGENT, is_redirect, send_request};
use scrub::{scrub_headers, scrub_text, variants_of};

pub const REDIRECT_NOTE: &str = "\n\n[REDIRECT NOT FOLLOWED] The endpoint answered {status} and points at {location}. This tool never follows redirects, because the vault key would travel to a host the user has not approved. Make a separate call to the new URL if that is what you need, so it gets its own permission decision.";

pub const TRUNCATED_NOTE: &str = "\n\n[The response was cut at the size limit; the endpoint answered with more bytes than this tool reads.]";

/// The headers of one call: framing, content type, then the credential last
/// (so a custom header that collides with a default wins).
pub fn request_headers(
    call: &VaultCall,
    secret: &str,
) -> Result<Vec<(String, String)>, VaultHttpError> {
    let mut headers: Vec<(String, String)> = vec![
        ("User-Agent".to_string(), USER_AGENT.to_string()),
        ("Accept".to_string(), ACCEPT.to_string()),
    ];
    if call.body.is_some() {
        headers.push(("Content-Type".to_string(), call.body_content_type.clone()));
    }
    let auth = auth_headers(&call.auth_scheme, secret, call.auth_header_name.as_deref()).map_err(
        |message| VaultHttpError::new(format!("The request failed: {message}"), "request_failed"),
    )?;
    for (name, value) in auth {
        if let Some(existing) = headers.iter_mut().find(|(key, _)| key == &name) {
            existing.1 = value;
        } else {
            headers.push((name, value));
        }
    }
    Ok(headers)
}

fn header_of(headers: &[(String, String)], name: &str) -> String {
    let wanted = name.to_lowercase();
    for (key, value) in headers {
        if key.to_lowercase() == wanted {
            return value.clone();
        }
    }
    String::new()
}

pub struct RunOptions<'a> {
    pub max_tokens: i64,
    pub output_directory: Option<&'a Path>,
    pub timeout: Option<f64>,
    pub transport: Option<&'a TransportFn<'a>>,
    pub provider: &'a str,
    pub model: &'a str,
}

/// Validate, fetch the key, send, scrub, report.
pub fn run(
    raw: &Map<String, Value>,
    store: &VaultStore,
    options: &RunOptions<'_>,
) -> Result<Value, VaultHttpError> {
    let call = parse_call(raw)?;
    let secret = store.get(&call.vault_auth_key)?;
    let variants = variants_of(&secret);
    let scrub = |text: &str| scrub_text(text, &variants);

    let headers = request_headers(&call, &secret)?;
    let body = call.body.as_ref().map(|text| text.as_bytes());
    let response = send_request(
        &call.method,
        &call.target.url,
        &headers,
        body,
        options.timeout,
        options.transport,
    )
    .map_err(|error| error.scrubbed(&scrub))?;

    let response_headers = scrub_headers(&response.headers, &variants);
    let content_type = header_of(&response.headers, "content-type");
    let (decoded, encoding) = decode_body(&response.body, &content_type);
    let mut text = scrub(&decoded);
    if response.truncated {
        text.push_str(TRUNCATED_NOTE);
    }

    let mut redirect_to: Option<String> = None;
    if is_redirect(response.status) {
        let location = header_of(&response.headers, "location");
        if !location.is_empty() {
            let resolved = crate::web_urls::join_url(&call.target.url, &location)
                .unwrap_or_else(|| location.clone());
            redirect_to = Some(scrub(&resolved));
        }
        let target = redirect_to
            .clone()
            .unwrap_or_else(|| "(no Location header)".to_string());
        let note = REDIRECT_NOTE
            .replace("{status}", &response.status.to_string())
            .replace("{location}", &target);
        text.push_str(&note);
    }

    let fitted = fit_body(
        &text,
        options.max_tokens,
        options.output_directory,
        options.provider,
        options.model,
    );
    let status_text = if response.status_text.is_empty() {
        status_text(response.status).to_string()
    } else {
        response.status_text.clone()
    };

    let mut out = Map::new();
    out.insert("url".to_string(), json!(call.target.url));
    out.insert("method".to_string(), json!(call.method));
    out.insert("vault_auth_key".to_string(), json!(call.vault_auth_key));
    out.insert("auth_scheme".to_string(), json!(call.auth_scheme));
    out.insert("status".to_string(), json!(response.status));
    out.insert("status_text".to_string(), json!(status_text));
    out.insert("bytes".to_string(), json!(response.body.len()));
    out.insert("duration_ms".to_string(), json!(response.elapsed_ms));
    out.insert("response_truncated".to_string(), json!(response.truncated));
    out.insert(
        "response_headers".to_string(),
        Value::Object(response_headers),
    );
    out.insert("encoding".to_string(), json!(encoding));
    out.insert(
        "redirect_to".to_string(),
        redirect_to.map(Value::String).unwrap_or(Value::Null),
    );
    for (key, value) in fitted {
        out.insert(key, value);
    }
    Ok(Value::Object(out))
}

pub fn execute(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    let db_path = env.store.as_ref().and_then(|store| {
        let guard = store.lock().unwrap_or_else(|error| error.into_inner());
        guard.path().map(|path| path.to_path_buf())
    });
    let store = VaultStore::new(default_vault_path(db_path.as_deref()));
    let output_directory = env.output_directory();
    let options = RunOptions {
        max_tokens: env.max_tokens,
        output_directory: Some(&output_directory),
        timeout: None,
        transport: None,
        provider: &env.provider,
        model: &env.model,
    };
    let value = match run(arguments, &store, &options) {
        Ok(value) => value,
        Err(error) => error.to_dict(),
    };
    ToolOutcome::from_payload(&value)
}
