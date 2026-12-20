//! `computer_observe`: inspect the host desktop through the local cua-driver,
//! from `agent/tools/computer_observe/`.
//!
//! The tool is a thin adapter: it validates the action's required arguments,
//! asks the driver, and renders the answer. Snapshot and listing rendering live
//! in `computer_state` so the control tool can reuse them.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::jsonutil::truthy;
use crate::tools::computer_driver::{
    ComputerDriverError, DEFAULT_SESSION, DEFAULT_TIMEOUT_SECONDS, DriverCall, call_tool,
    describe_error, error_from_payload, parse_int_base0,
};
use crate::tools::computer_state::{render_listing, render_state, screenshot_path};
use crate::tools::{ToolEnv, ToolOutcome};
use crate::vision::ToolImage;

pub const OBSERVE_ACTIONS: [&str; 5] = [
    "list_apps",
    "list_windows",
    "get_window_state",
    "get_desktop_state",
    "get_browser_state",
];

fn as_bool(value: Option<&Value>, default: bool) -> Result<bool, ComputerDriverError> {
    match value {
        None | Some(Value::Null) => Ok(default),
        Some(Value::String(text)) if text.is_empty() => Ok(default),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(other) => {
            let text = pycompat::str_of(other).trim().to_lowercase();
            match text.as_str() {
                "1" | "true" | "yes" | "on" => Ok(true),
                "0" | "false" | "no" | "off" => Ok(false),
                _ => Err(ComputerDriverError::input(format!(
                    "'screenshot' must be a boolean, got '{}'.",
                    pycompat::str_of(other)
                ))),
            }
        }
    }
}

fn as_int(value: Option<&Value>, field: &str) -> Result<Value, ComputerDriverError> {
    match value {
        Some(Value::Bool(_)) => Err(ComputerDriverError::input(format!(
            "'{field}' must be an integer."
        ))),
        Some(Value::Number(number)) if number.is_i64() || number.is_u64() => {
            Ok(Value::Number(number.clone()))
        }
        other => {
            let raw = match other {
                Some(value) if truthy(value) => pycompat::str_of(value),
                _ => String::new(),
            };
            let text = raw.trim();
            if text.is_empty() {
                return Err(ComputerDriverError::input(format!(
                    "'{field}' is required for this action."
                )));
            }
            if let Some(number) = parse_int_base0(text) {
                return Ok(number);
            }
            Err(ComputerDriverError::input(format!(
                "'{field}' must be an integer, got '{}'.",
                pycompat::str_of(other.unwrap_or(&Value::Null))
            )))
        }
    }
}

fn as_window_id(value: Option<&Value>) -> Result<Value, ComputerDriverError> {
    match value {
        Some(Value::Bool(_)) => Err(ComputerDriverError::input(
            "'window_id' must be a window handle.",
        )),
        Some(Value::Number(number)) if number.is_i64() || number.is_u64() => {
            Ok(Value::Number(number.clone()))
        }
        other => {
            let raw = match other {
                Some(value) if truthy(value) => pycompat::str_of(value),
                _ => String::new(),
            };
            let text = raw.trim();
            if text.is_empty() {
                return Err(ComputerDriverError::input(
                    "'window_id' is required for this action.",
                ));
            }
            if let Some(number) = parse_int_base0(text) {
                Ok(number)
            } else {
                Ok(json!(text))
            }
        }
    }
}

fn is_blank(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) if text.is_empty() => true,
        _ => false,
    }
}

fn build_request(
    action: &str,
    pid: Option<&Value>,
    window_id: Option<&Value>,
    screenshot: Option<&Value>,
    output_directory: Option<&Path>,
) -> Result<(Map<String, Value>, Option<String>), ComputerDriverError> {
    let wants_shot = as_bool(screenshot, true)?;

    match action {
        "list_apps" => Ok((Map::new(), None)),
        "list_windows" => {
            let mut payload = Map::new();
            payload.insert("pid".to_string(), as_int(pid, "pid")?);
            Ok((payload, None))
        }
        "get_window_state" => {
            let mut payload = Map::new();
            payload.insert("pid".to_string(), as_int(pid, "pid")?);
            payload.insert("window_id".to_string(), as_window_id(window_id)?);
            let shot = if wants_shot {
                screenshot_path(output_directory, "computer-shot-")
            } else {
                None
            };
            if let Some(shot) = &shot {
                payload.insert("screenshot_out_file".to_string(), json!(shot));
            }
            Ok((payload, shot))
        }
        "get_desktop_state" => {
            let mut payload = Map::new();
            let shot = if wants_shot {
                screenshot_path(output_directory, "computer-desktop-")
            } else {
                None
            };
            if let Some(shot) = &shot {
                payload.insert("screenshot_out_file".to_string(), json!(shot));
            }
            Ok((payload, shot))
        }
        _ => {
            let mut payload = Map::new();
            if !is_blank(pid) {
                payload.insert("pid".to_string(), as_int(pid, "pid")?);
            }
            if !is_blank(window_id) {
                payload.insert("window_id".to_string(), as_window_id(window_id)?);
            }
            Ok((payload, None))
        }
    }
}

fn header_for(action: &str, payload: &Map<String, Value>) -> String {
    let pid = pycompat::str_of(payload.get("pid").unwrap_or(&Value::Null));
    let window_id = pycompat::str_of(payload.get("window_id").unwrap_or(&Value::Null));
    match action {
        "get_window_state" => {
            format!("Window state (pid={pid}, window_id={window_id}).")
        }
        "get_desktop_state" => "Desktop state.".to_string(),
        "list_apps" => "Apps on this host.".to_string(),
        "list_windows" => format!("Windows of pid {pid}."),
        "get_browser_state" => {
            format!("Browser state (pid={pid}, window_id={window_id}).")
        }
        _ => "Host state.".to_string(),
    }
}

fn is_state_action(action: &str) -> bool {
    matches!(action, "get_window_state" | "get_desktop_state")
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
        format!("Computer observe failed: {label}"),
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
    if !OBSERVE_ACTIONS.contains(&name.as_str()) {
        return failure(
            &name,
            &ComputerDriverError::input(format!(
                "Unknown action '{raw_action}'. Use one of: {}.",
                OBSERVE_ACTIONS.join(", ")
            )),
        );
    }

    let output_directory = env.output_directory();
    let directory = Some(output_directory.as_path());
    let (request, shot) = match build_request(
        &name,
        arguments.get("pid"),
        arguments.get("window_id"),
        arguments.get("screenshot"),
        directory,
    ) {
        Ok(built) => built,
        Err(error) => return failure(&name, &error),
    };

    let session = if env.task_id.is_empty() {
        DEFAULT_SESSION
    } else {
        env.task_id.as_str()
    };
    let result = match driver(&name, &request, session, DEFAULT_TIMEOUT_SECONDS) {
        Ok(result) => result,
        Err(error) => return failure(&name, &error),
    };
    if let Some(error) = error_from_payload(&result) {
        return failure(&name, &error);
    }

    let header = header_for(&name, &request);
    let (mut text, rendered) = if is_state_action(&name) {
        render_state(
            &result,
            &header,
            env.max_tokens,
            directory,
            &env.provider,
            &env.model,
        )
    } else {
        render_listing(&result, &header, env.max_tokens, &env.provider, &env.model)
    };

    if let Some(shot) = &shot {
        text.push_str(&format!("\nScreenshot: {shot}"));
    }

    let mut details = Map::new();
    details.insert("success".to_string(), json!(true));
    details.insert("action".to_string(), json!(name));
    details.insert("request".to_string(), Value::Object(request));
    for (key, value) in rendered {
        details.insert(key, value);
    }

    let mut images = Vec::new();
    if let Some(shot) = &shot {
        details.insert("screenshot".to_string(), json!(shot));
        if Path::new(shot).is_file() {
            images.push(ToolImage::new(shot.clone(), "image/png"));
        }
    }

    ToolOutcome {
        model_text: text,
        event_category: Some("computer".to_string()),
        event_title: format!("Computer: {name}"),
        details: Value::Object(details),
        images,
    }
}
