//! `computer_control`: operate the host desktop through the local cua-driver,
//! from `agent/tools/computer_control/`.
//!
//! One action per call, forwarded to the driver. The tool validates only what
//! the driver would reject ambiguously - a click without a token or
//! coordinates, a launch without a target - and leaves the rest to the
//! driver's own schema.

use serde_json::{Map, Value, json};

use crate::jsonutil::{dumps, truthy};
use crate::tools::computer_driver::{
    ComputerDriverError, DEFAULT_SESSION, DEFAULT_TIMEOUT_SECONDS, DriverCall, call_tool,
    describe_error, error_from_payload, parse_int_base0,
};
use crate::tools::{ToolEnv, ToolOutcome};

pub const CONTROL_ACTIONS: [&str; 12] = [
    "launch_app",
    "click",
    "double_click",
    "right_click",
    "drag",
    "scroll",
    "press_key",
    "hotkey",
    "type_text",
    "set_window_frame",
    "invoke_menu",
    "bring_to_front",
];

const CLICK_ACTIONS: [&str; 3] = ["click", "double_click", "right_click"];
const TARGET_ACTIONS: [&str; 11] = [
    "click",
    "double_click",
    "right_click",
    "drag",
    "scroll",
    "press_key",
    "hotkey",
    "type_text",
    "set_window_frame",
    "invoke_menu",
    "bring_to_front",
];
const RESULT_PREVIEW_CHARS: usize = 1500;
const TEXT_PREVIEW_CHARS: usize = 200;
const PARAMS_PREVIEW_CHARS: usize = 300;

const SIMPLE_KEYS: [&str; 22] = [
    "pid",
    "window_id",
    "element_token",
    "x",
    "y",
    "from_x",
    "from_y",
    "to_x",
    "to_y",
    "delta_x",
    "delta_y",
    "direction",
    "amount",
    "key",
    "keys",
    "path",
    "name",
    "aumid",
    "urls",
    "width",
    "height",
    "delivery_mode",
];

fn build_payload(arguments: &Map<String, Value>) -> Map<String, Value> {
    let mut payload = Map::new();
    for (key, value) in arguments {
        if key == "action" || key == "params" || key == "session" {
            continue;
        }
        if value.is_null() || value == &Value::String(String::new()) {
            continue;
        }
        if let Value::String(text) = value {
            if text.trim().is_empty() {
                continue;
            }
        }
        payload.insert(key.clone(), value.clone());
    }
    if let Some(Value::Object(params)) = arguments.get("params") {
        for (key, value) in params {
            if key == "session" || value.is_null() {
                continue;
            }
            payload.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
    payload
}

fn normalize(payload: &mut Map<String, Value>) -> Result<(), ComputerDriverError> {
    if let Some(Value::String(text)) = payload.get("window_id").cloned() {
        let trimmed = text.trim();
        let value = parse_int_base0(trimmed).unwrap_or_else(|| json!(trimmed));
        payload.insert("window_id".to_string(), value);
    }

    if let Some(mode) = payload.get("delivery_mode").cloned() {
        if !mode.is_null() {
            let text = pycompat::str_of(&mode).trim().to_lowercase();
            if text != "background" && text != "foreground" {
                return Err(ComputerDriverError::input(format!(
                    "'delivery_mode' must be 'background' or 'foreground', got '{}'.",
                    pycompat::str_of(&mode)
                )));
            }
            payload.insert("delivery_mode".to_string(), json!(text));
        }
    }

    if let Some(Value::String(text)) = payload.get("keys").cloned() {
        let cleaned = text.replace(' ', "");
        let keys: Vec<Value> = cleaned
            .split('+')
            .filter(|part| !part.is_empty())
            .map(|part| json!(part))
            .collect();
        payload.insert("keys".to_string(), Value::Array(keys));
    }

    if let Some(Value::String(text)) = payload.get("urls").cloned() {
        payload.insert("urls".to_string(), json!([text]));
    }
    Ok(())
}

fn require(
    payload: &Map<String, Value>,
    key: &str,
    action: &str,
) -> Result<Value, ComputerDriverError> {
    match payload.get(key) {
        None | Some(Value::Null) => Err(ComputerDriverError::input(format!(
            "'{key}' is required for {action}."
        ))),
        Some(Value::String(text)) if text.is_empty() => Err(ComputerDriverError::input(format!(
            "'{key}' is required for {action}."
        ))),
        Some(value) => Ok(value.clone()),
    }
}

fn require_pid(payload: &mut Map<String, Value>, action: &str) -> Result<(), ComputerDriverError> {
    let pid = require(payload, "pid", action)?;
    match &pid {
        Value::Bool(_) => Err(ComputerDriverError::input(format!(
            "'pid' must be an integer for {action}."
        ))),
        Value::String(text) => match parse_int_base0(text.trim()) {
            Some(number) => {
                payload.insert("pid".to_string(), number);
                Ok(())
            }
            None => Err(ComputerDriverError::input(format!(
                "'pid' must be an integer, got '{text}'."
            ))),
        },
        _ => Ok(()),
    }
}

fn validate(action: &str, payload: &mut Map<String, Value>) -> Result<(), ComputerDriverError> {
    if action == "launch_app" {
        let has_target = ["path", "name", "aumid", "urls"]
            .iter()
            .any(|key| payload.get(*key).is_some_and(truthy));
        if !has_target {
            return Err(ComputerDriverError::input(
                "launch_app needs one of 'path', 'name', 'aumid' or 'urls'.",
            ));
        }
        return Ok(());
    }

    if TARGET_ACTIONS.contains(&action) {
        require_pid(payload, action)?;
    }

    if CLICK_ACTIONS.contains(&action) {
        let has_token = payload
            .get("element_token")
            .map(|value| {
                let text = if truthy(value) {
                    pycompat::str_of(value)
                } else {
                    String::new()
                };
                !text.trim().is_empty()
            })
            .unwrap_or(false);
        let has_point = payload.get("x").is_some_and(|value| !value.is_null())
            && payload.get("y").is_some_and(|value| !value.is_null());
        if !has_token && !has_point {
            return Err(ComputerDriverError::input(format!(
                "{action} needs either 'element_token' (preferred) or both 'x' and 'y'."
            )));
        }
    }

    if action == "drag" {
        for key in ["from_x", "from_y", "to_x", "to_y"] {
            require(payload, key, action)?;
        }
    }

    if action == "scroll" {
        let has_scroll = ["delta_x", "delta_y", "direction", "amount"]
            .iter()
            .any(|key| payload.get(*key).is_some_and(|value| !value.is_null()));
        if !has_scroll {
            return Err(ComputerDriverError::input(
                "scroll needs 'delta_y'/'delta_x', or 'direction' with 'amount'.",
            ));
        }
    }

    if action == "type_text" {
        require(payload, "text", action)?;
    }

    if action == "press_key" {
        require(payload, "key", action)?;
    }

    if action == "hotkey" {
        let has_keys = payload.get("keys").is_some_and(truthy);
        let has_key = payload.get("key").is_some_and(truthy);
        if !has_keys && !has_key {
            return Err(ComputerDriverError::input(
                "hotkey needs 'keys', e.g. ['ctrl', 'c'].",
            ));
        }
    }

    if action == "set_window_frame" {
        let has_width = payload.get("width").is_some_and(|value| !value.is_null());
        let has_height = payload.get("height").is_some_and(|value| !value.is_null());
        if !has_width || !has_height {
            return Err(ComputerDriverError::input(
                "set_window_frame needs 'width' and 'height'.",
            ));
        }
    }

    if action == "bring_to_front" && payload.get("window_id").is_none_or(Value::is_null) {
        return Err(ComputerDriverError::input(
            "bring_to_front needs 'window_id'.",
        ));
    }

    Ok(())
}

fn timeout_for(action: &str) -> f64 {
    if action == "launch_app" {
        60.0
    } else {
        DEFAULT_TIMEOUT_SECONDS
    }
}

fn first_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn render_result(action: &str, result: &Value) -> String {
    let body = dumps(result);
    let body = if body.chars().count() > RESULT_PREVIEW_CHARS {
        format!("{}...", first_chars(&body, RESULT_PREVIEW_CHARS))
    } else {
        body
    };
    let mut text = format!("{action} executed. Driver result: {body}");
    let mut notes: Vec<&str> = Vec::new();
    if let Value::Object(map) = result {
        if map.get("effect").and_then(Value::as_str) == Some("unverifiable") {
            notes.push(
                "the driver could not verify the effect (UWP apps can ignore synthetic input). Take a new snapshot before retrying, or you may act twice.",
            );
        }
        if map.get("route").and_then(Value::as_str) == Some("synthetic_events") {
            notes.push("input was delivered as synthetic events; confirm with a new snapshot.");
        }
        if map.get("ok") == Some(&Value::Bool(true))
            && map.get("changed") == Some(&Value::Bool(false))
        {
            notes.push("the driver reported no observable change.");
        }
    }
    notes.push("take a new computer_observe snapshot before the next decision.");
    text.push('\n');
    text.push_str(
        &notes
            .iter()
            .map(|note| format!("Note: {note}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    text
}

fn failure(action: &str, error: &ComputerDriverError) -> ToolOutcome {
    let mut details = Map::new();
    details.insert("success".to_string(), json!(false));
    details.insert("action".to_string(), json!(action));
    details.insert("code".to_string(), json!(error.code));
    details.insert("hint".to_string(), json!(error.hint));
    if !error.details.is_empty() {
        details.insert(
            "error_details".to_string(),
            Value::Object(error.details.clone()),
        );
    }
    let label = if action.is_empty() {
        "(missing action)"
    } else {
        action
    };
    ToolOutcome::with_event(
        describe_error(error),
        "computer",
        format!("Computer action failed: {label}"),
        Value::Object(details),
    )
}

pub fn execute(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    execute_with(env, arguments, &|name, payload, session, timeout| {
        call_tool(name, payload, session, timeout)
    })
}

/// [`execute`] with an injectable driver seam (tests replay scripted answers).
pub fn execute_with(
    env: &ToolEnv,
    arguments: &Map<String, Value>,
    driver: &DriverCall<'_>,
) -> ToolOutcome {
    let raw_action = arguments
        .get("action")
        .map(pycompat::str_of)
        .unwrap_or_default();
    let name = raw_action.trim().to_lowercase();
    if !CONTROL_ACTIONS.contains(&name.as_str()) {
        return failure(
            &name,
            &ComputerDriverError::input(format!(
                "Unknown action '{raw_action}'. Use one of: {}.",
                CONTROL_ACTIONS.join(", ")
            )),
        );
    }

    let mut payload = build_payload(arguments);
    if let Err(error) = normalize(&mut payload).and_then(|_| validate(&name, &mut payload)) {
        return failure(&name, &error);
    }

    let session = if env.task_id.is_empty() {
        DEFAULT_SESSION
    } else {
        env.task_id.as_str()
    };
    let result = match driver(&name, &payload, session, timeout_for(&name)) {
        Ok(result) => result,
        Err(error) => return failure(&name, &error),
    };
    if let Some(error) = error_from_payload(&result) {
        return failure(&name, &error);
    }

    let mut details = Map::new();
    details.insert("success".to_string(), json!(true));
    details.insert("action".to_string(), json!(name));
    details.insert("request".to_string(), Value::Object(payload));
    details.insert("result".to_string(), result.clone());

    ToolOutcome {
        model_text: render_result(&name, &result),
        event_category: Some("computer".to_string()),
        event_title: format!("Computer: {name}"),
        details: Value::Object(details),
        images: Vec::new(),
    }
}

fn truncate(text: &str, limit: usize) -> String {
    let total = text.chars().count();
    if total <= limit {
        return text.to_string();
    }
    format!(
        "{}\n... [truncated, {total} characters total]",
        first_chars(text, limit)
    )
}

/// The confirmation-dialog summary for `computer_control`; side-effect free.
pub fn build_preview(arguments: &Map<String, Value>) -> Map<String, Value> {
    let raw = arguments
        .get("action")
        .filter(|value| truthy(value))
        .map(pycompat::str_of)
        .unwrap_or_default();
    let action = raw.trim().to_lowercase();
    let action = if action.is_empty() {
        "computer action".to_string()
    } else {
        action
    };
    let mut details = Map::new();
    details.insert("action".to_string(), json!(action));

    for key in SIMPLE_KEYS {
        let Some(value) = arguments.get(key) else {
            continue;
        };
        if value.is_null() || value == &Value::String(String::new()) {
            continue;
        }
        details.insert(key.to_string(), value.clone());
    }

    if let Some(Value::String(text)) = arguments.get("text") {
        if !text.is_empty() {
            details.insert(
                "text".to_string(),
                json!(truncate(text, TEXT_PREVIEW_CHARS)),
            );
        }
    }

    if let Some(Value::Object(params)) = arguments.get("params") {
        if !params.is_empty() {
            let compact = dumps(&Value::Object(params.clone()));
            details.insert(
                "params".to_string(),
                json!(truncate(&compact, PARAMS_PREVIEW_CHARS)),
            );
        }
    }
    details
}
