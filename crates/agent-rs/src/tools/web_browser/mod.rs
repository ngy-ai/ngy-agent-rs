//! `web_browser`: open one page in a real browser engine and show what it says:
//! title, final URL and the text a person would see, from
//! `agent/tools/web_browser/`.
//!
//! Order is the design: validate `action` and `url` before any browser starts,
//! then run one navigation with a host guard (cross-host redirects are reported,
//! not followed), then apply the 50,000-character cap and the output token
//! budget, then optionally save a viewport PNG that the loop attaches to the
//! next turn. Failures are results with `error` and `reason`, not exceptions.

pub mod browser;
pub mod cdp;
pub mod errors;
pub mod limits;
pub mod page;
pub mod render;
pub mod screenshot;
pub mod ws;

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::tools::{ToolEnv, ToolError, ToolOutcome};
use crate::vision::ToolImage;
use crate::web_urls::parse_url;

use errors::{WebBrowserError, failure_from};
use limits::{ACTION_SCREENSHOT, ACTIONS, DEFAULT_ACTION};
use page::RenderedPage;
use render::text_fields;
use screenshot::save_png;

pub const EMPTY_PAGE_TEXT: &str = "The page returned no readable text. It may require a login, be empty, or draw its content on a canvas; report that to the user instead of retrying.";

/// `_action_of`: validate `action`; an unknown value is a caller mistake, not a
/// default. `None` and a blank string both mean `navigate`.
pub fn action_of(raw: Option<&Value>) -> Result<String, WebBrowserError> {
    let Some(raw) = raw else {
        return Ok(DEFAULT_ACTION.to_string());
    };
    if raw.is_null() {
        return Ok(DEFAULT_ACTION.to_string());
    }
    let Some(text) = raw.as_str() else {
        return Err(WebBrowserError::new(
            "'action' must be a string; omit it to navigate.",
            "invalid_argument",
        )
        .with("argument", json!("action"))
        .with("allowed", json!(ACTIONS)));
    };
    let value = text.trim().to_lowercase();
    if value.is_empty() {
        return Ok(DEFAULT_ACTION.to_string());
    }
    if !ACTIONS.contains(&value.as_str()) {
        return Err(WebBrowserError::new(
            format!(
                "'action' must be one of {}; got {}.",
                ACTIONS.join(", "),
                pycompat::string_repr(text)
            ),
            "invalid_argument",
        )
        .with("argument", json!("action"))
        .with("allowed", json!(ACTIONS)));
    }
    Ok(value)
}

pub fn redirect_payload(rendered: &RenderedPage) -> Value {
    let target = rendered.redirect_to.clone().unwrap_or_default();
    let code_label = if rendered.status != 0 {
        rendered.status.to_string()
    } else {
        "?".to_string()
    };
    let message = format!(
        "REDIRECT DETECTED: {} answered {code_label} and points at a different host: {target}. \
That host has not been approved for this task, so the redirect was not followed. Open the new \
URL as a separate call if its content is needed.",
        rendered.url
    );
    let mut out = Map::new();
    out.insert("error".to_string(), json!(message));
    out.insert("reason".to_string(), json!("cross_host_redirect"));
    out.insert("title".to_string(), json!("Redirected to another host"));
    out.insert("url".to_string(), json!(rendered.url));
    out.insert("redirect_to".to_string(), json!(target));
    if rendered.status != 0 {
        out.insert("code".to_string(), json!(rendered.status));
    }
    Value::Object(out)
}

pub fn page_payload(
    rendered: &RenderedPage,
    action: &str,
    max_tokens: i64,
    directory: Option<&Path>,
    provider: &str,
    model: &str,
) -> Map<String, Value> {
    let mut payload = Map::new();
    payload.insert("title".to_string(), json!(rendered.title));
    payload.insert("url".to_string(), json!(rendered.url));
    payload.insert("action".to_string(), json!(action));
    for (key, value) in text_fields(&rendered.text, max_tokens, directory, provider, model) {
        payload.insert(key, value);
    }
    if action == ACTION_SCREENSHOT {
        let (path, error) = save_png(rendered.screenshot.as_deref(), directory);
        payload.insert(
            "screenshot_path".to_string(),
            path.clone().map(Value::String).unwrap_or(Value::Null),
        );
        if path.is_none() {
            payload.insert(
                "screenshot_error".to_string(),
                json!(error.unwrap_or_else(|| "the page could not be painted".to_string())),
            );
        }
    }
    payload
}

/// Python's call-time keyword check for the source closure
/// `make_web_browser_tool.<locals>.web_browser(url, action=...)`: unexpected
/// keywords win over the missing required argument, in argument order.
fn call_type_error(arguments: &Map<String, Value>) -> Option<String> {
    for key in arguments.keys() {
        if key != "url" && key != "action" {
            return Some(format!(
                "make_web_browser_tool.<locals>.web_browser() got an unexpected keyword argument {}",
                pycompat::string_repr(key)
            ));
        }
    }
    if !arguments.contains_key("url") {
        return Some(
            "make_web_browser_tool.<locals>.web_browser() missing 1 required positional argument: 'url'"
                .to_string(),
        );
    }
    None
}

fn outcome(payload: Value, image: Option<String>) -> ToolOutcome {
    let images = match image {
        Some(path) => vec![ToolImage::new(path, "image/png")],
        None => Vec::new(),
    };
    ToolOutcome {
        model_text: crate::jsonutil::dumps_ascii(&payload),
        event_category: None,
        event_title: String::new(),
        details: payload,
        images,
    }
}

fn browse(
    env: &ToolEnv,
    raw_url: &Value,
    raw_action: Option<&Value>,
    timeout: Option<f64>,
) -> Result<(Value, Option<String>), WebBrowserError> {
    let chosen = action_of(raw_action)?;
    let target = parse_url(raw_url).map_err(|error| {
        let mut mapped = WebBrowserError::new(error.message, &error.reason);
        for (key, value) in error.details {
            if !value.is_null() {
                mapped.details.insert(key, value);
            }
        }
        mapped
    })?;
    let budget = match timeout {
        Some(value) if value != 0.0 => value,
        _ => limits::timeout_seconds(),
    };
    let rendered = page::browse_page(&target, chosen == ACTION_SCREENSHOT, budget)?;
    if rendered.redirect_to.is_some() {
        return Ok((redirect_payload(&rendered), None));
    }
    let directory = env.output_directory();
    let payload = page_payload(
        &rendered,
        &chosen,
        env.max_tokens,
        Some(directory.as_path()),
        &env.provider,
        &env.model,
    );
    let image = payload
        .get("screenshot_path")
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok((Value::Object(payload), image))
}

pub fn execute(env: &ToolEnv, arguments: &Map<String, Value>) -> Result<ToolOutcome, ToolError> {
    execute_with(env, arguments, None)
}

/// `timeout` overrides `WEB_BROWSER_TIMEOUT_SECONDS` (the source factory's
/// `timeout` parameter, used by the tool tester and tests).
pub fn execute_with(
    env: &ToolEnv,
    arguments: &Map<String, Value>,
    timeout: Option<f64>,
) -> Result<ToolOutcome, ToolError> {
    if let Some(message) = call_type_error(arguments) {
        return Err(ToolError::new(message));
    }
    let raw_url = arguments.get("url").cloned().unwrap_or(Value::Null);
    let raw_action = arguments.get("action");
    let raw_url_text = raw_url.as_str().unwrap_or("").to_string();
    match browse(env, &raw_url, raw_action, timeout) {
        Ok((payload, image)) => Ok(outcome(payload, image)),
        Err(error) => Ok(outcome(failure_from(&error, &raw_url_text), None)),
    }
}
