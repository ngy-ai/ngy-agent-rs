//! Shared plumbing for the `cua-driver` computer-use tools, from
//! `agent/tools/computer_driver.py`.
//!
//! Both computer tools talk to the same local desktop driver, so process
//! handling, the error vocabulary and the session label live here. Tools are
//! invoked as `cua-driver <snake_case_tool>` with a JSON object on stdin; the
//! driver answers with JSON on stdout, and a non-zero exit code or an
//! `ok: false` payload is a failure.

use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::file_access::expand_user;
use crate::jsonutil::{dumps, truthy};

pub const DRIVER_BINARY_ENV: &str = "CUA_DRIVER_BIN";
pub const DRIVER_BINARY_NAME: &str = "cua-driver";
pub const DEFAULT_TIMEOUT_SECONDS: f64 = 45.0;
pub const DEFAULT_SESSION: &str = "ngy-default";

pub const INSTALL_HINT: &str = "Install cua-driver and make sure it is on PATH \
(Windows: irm https://cua.ai/driver/install.ps1 | iex). The driver must run in an \
interactive desktop session: Session 0 has no usable UI automation.";

/// Driver error codes worth turning into an instruction the model can act on.
fn hint_for(code: &str) -> &'static str {
    match code {
        "background_unavailable" => {
            "Retry this single action with delivery_mode='foreground'. Do not switch every action to foreground."
        }
        "stale_element_token" => {
            "The element token belongs to an older snapshot. Call computer_observe with get_window_state again and act on a token from that result."
        }
        "window_not_found" => {
            "The window handle is stale. Call computer_observe with list_windows for this pid and use a window_id from that result."
        }
        "not_interactive" => {
            "The driver is not running in an interactive desktop session. Start it from the logged-in desktop (Windows: schtasks /Run /TN cua-driver-serve)."
        }
        "session0" => {
            "The driver is running in Session 0, which cannot drive the desktop. Start it from the logged-in desktop session."
        }
        _ => "",
    }
}

/// A driver call that did not produce a usable result, or an input error the
/// tool rejected before reaching the driver.
#[derive(Debug, Clone, PartialEq)]
pub struct ComputerDriverError {
    pub code: String,
    pub message: String,
    pub hint: String,
    pub details: Map<String, Value>,
}

impl ComputerDriverError {
    pub fn new(
        code: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
        details: Map<String, Value>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            hint: hint.into(),
            details,
        }
    }

    pub fn input(message: impl Into<String>) -> Self {
        Self::new("invalid_arguments", message, "", Map::new())
    }

    pub fn to_dict(&self) -> Value {
        let mut payload = Map::new();
        payload.insert("code".to_string(), json!(self.code));
        payload.insert("message".to_string(), json!(self.message));
        payload.insert("hint".to_string(), json!(self.hint));
        if !self.details.is_empty() {
            payload.insert("details".to_string(), Value::Object(self.details.clone()));
        }
        Value::Object(payload)
    }
}

impl std::fmt::Display for ComputerDriverError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ComputerDriverError {}

/// The seam a test can replace: one driver tool call with its effective timeout.
pub type DriverCall<'a> =
    dyn Fn(&str, &Map<String, Value>, &str, f64) -> Result<Value, ComputerDriverError> + 'a;

fn default_windows_binary() -> Option<PathBuf> {
    let local = env::var("LOCALAPPDATA").unwrap_or_default();
    let local = local.trim();
    if local.is_empty() {
        return None;
    }
    let candidate = PathBuf::from(local)
        .join("Programs")
        .join("trycua")
        .join("cua-driver-rs")
        .join("bin")
        .join("cua-driver.exe");
    candidate.is_file().then_some(candidate)
}

fn which(name: &str) -> Option<String> {
    let path = env::var_os("PATH")?;
    let mut extensions: Vec<String> = Vec::new();
    #[cfg(windows)]
    {
        let pathext = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
        for extension in pathext.split(';') {
            let trimmed = extension.trim();
            if !trimmed.is_empty() {
                extensions.push(trimmed.to_string());
            }
        }
    }
    for directory in env::split_paths(&path) {
        if directory.as_os_str().is_empty() {
            continue;
        }
        #[cfg(windows)]
        {
            for extension in &extensions {
                let candidate = directory.join(format!("{name}{extension}"));
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
        let candidate = directory.join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

/// Resolve the driver executable, or explain why it cannot be found.
pub fn driver_binary() -> Result<String, ComputerDriverError> {
    if let Ok(raw) = env::var(DRIVER_BINARY_ENV) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let path = expand_user(trimmed);
            if path.is_file() {
                return Ok(path.to_string_lossy().into_owned());
            }
            return Err(ComputerDriverError::new(
                "not_installed",
                format!("{DRIVER_BINARY_ENV} points to '{trimmed}', which is not a file."),
                INSTALL_HINT,
                Map::new(),
            ));
        }
    }
    if let Some(found) = which(DRIVER_BINARY_NAME) {
        return Ok(found);
    }
    #[cfg(windows)]
    if let Some(fallback) = default_windows_binary() {
        return Ok(fallback.to_string_lossy().into_owned());
    }
    Err(ComputerDriverError::new(
        "not_installed",
        "cua-driver was not found on PATH.",
        INSTALL_HINT,
        Map::new(),
    ))
}

fn first_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn format_g(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        let text = format!("{value}");
        text
    }
}

/// Parse the driver's answer, tolerating a log line before the payload.
pub fn parse_stdout(text: &str) -> Value {
    let body = text.trim();
    if body.is_empty() {
        return json!({});
    }
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        return value;
    }
    for line in body.lines().rev() {
        let candidate = line.trim();
        if !candidate.starts_with('{') && !candidate.starts_with('[') {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(candidate) {
            return value;
        }
    }
    json!({"output": body})
}

/// Python's `int(text, 0)` for the decimal/hex/octal/binary forms the tools
/// accept (`0x2`, `-16`, `0b101`), including single underscores between digits.
pub fn parse_int_base0(text: &str) -> Option<Value> {
    let mut body = text;
    let mut negative = false;
    if let Some(rest) = body.strip_prefix('+') {
        body = rest;
    } else if let Some(rest) = body.strip_prefix('-') {
        negative = true;
        body = rest;
    }
    if body.is_empty() {
        return None;
    }
    let (radix, digits, prefixed) =
        if let Some(rest) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
            (16_u32, rest, true)
        } else if let Some(rest) = body.strip_prefix("0o").or_else(|| body.strip_prefix("0O")) {
            (8_u32, rest, true)
        } else if let Some(rest) = body.strip_prefix("0b").or_else(|| body.strip_prefix("0B")) {
            (2_u32, rest, true)
        } else {
            if body.len() > 1 && body.starts_with('0') {
                return None;
            }
            (10_u32, body, false)
        };
    if digits.is_empty() || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    if !prefixed && digits.starts_with('_') {
        return None;
    }
    let mut value: u128 = 0;
    let mut any = false;
    for character in digits.chars() {
        if character == '_' {
            continue;
        }
        let digit = character.to_digit(radix)?;
        any = true;
        value = value
            .checked_mul(radix as u128)?
            .checked_add(digit as u128)?;
    }
    if !any {
        return None;
    }
    if negative {
        if value > (i64::MAX as u128) + 1 {
            return None;
        }
        if value == (i64::MAX as u128) + 1 {
            return Some(Value::Number(serde_json::Number::from(i64::MIN)));
        }
        Some(Value::Number(serde_json::Number::from(-(value as i64))))
    } else if value <= i64::MAX as u128 {
        Some(Value::Number(serde_json::Number::from(value as i64)))
    } else if value <= u64::MAX as u128 {
        Some(Value::Number(serde_json::Number::from(value as u64)))
    } else {
        None
    }
}

/// Turn an `ok: false` driver payload into an exception-shaped error.
pub fn error_from_payload(payload: &Value) -> Option<ComputerDriverError> {
    let Value::Object(map) = payload else {
        return None;
    };
    let mut code = "driver_error".to_string();
    let mut message = String::new();

    if let Some(error) = map.get("error") {
        match error {
            Value::Object(error_map) => {
                if let Some(value) = error_map.get("code").filter(|value| truthy(value)) {
                    code = pycompat::str_of(value);
                }
                let raw = error_map
                    .get("message")
                    .filter(|value| truthy(value))
                    .or_else(|| error_map.get("detail").filter(|value| truthy(value)));
                if let Some(value) = raw {
                    message = pycompat::str_of(value).trim().to_string();
                }
            }
            Value::String(text) => {
                message = text.trim().to_string();
            }
            _ => {}
        }
    }

    if message.is_empty() && map.get("ok") == Some(&Value::Bool(false)) {
        message = map
            .get("message")
            .filter(|value| truthy(value))
            .map(pycompat::str_of)
            .unwrap_or_else(|| "The driver reported failure.".to_string());
    }
    if message.is_empty() && map.get("success") == Some(&Value::Bool(false)) {
        message = map
            .get("message")
            .filter(|value| truthy(value))
            .map(pycompat::str_of)
            .unwrap_or_else(|| "The driver reported failure.".to_string());
    }
    if message.is_empty() {
        return None;
    }

    let mut details = Map::new();
    details.insert("payload".to_string(), payload.clone());
    Some(ComputerDriverError::new(
        code.clone(),
        message,
        hint_for(&code),
        details,
    ))
}

fn error_from_stdout(text: &str) -> Option<ComputerDriverError> {
    let payload = parse_stdout(text);
    error_from_payload(&payload)
}

/// Model-facing text for a failed call, including the driver's own stderr.
pub fn describe_error(error: &ComputerDriverError) -> String {
    let mut text = format!("Error: {}", error.message);
    if !error.hint.is_empty() {
        text.push_str(&format!("\nHint: {}", error.hint));
    }
    if let Some(stderr) = error.details.get("stderr") {
        let raw = if truthy(stderr) {
            pycompat::str_of(stderr)
        } else {
            String::new()
        };
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            text.push_str(&format!("\nDriver stderr: {}", first_chars(trimmed, 500)));
        }
    }
    text
}

/// Run one driver tool and return its parsed JSON answer.
pub fn call_tool(
    name: &str,
    payload: &Map<String, Value>,
    session: &str,
    timeout_seconds: f64,
) -> Result<Value, ComputerDriverError> {
    let binary = driver_binary()?;
    call_tool_with_binary(&binary, name, payload, session, timeout_seconds)
}

/// The process boundary with an explicit binary; tests use it to avoid PATH.
pub fn call_tool_with_binary(
    binary: &str,
    name: &str,
    payload: &Map<String, Value>,
    session: &str,
    timeout_seconds: f64,
) -> Result<Value, ComputerDriverError> {
    let tool = name.trim().to_string();
    if tool.is_empty() {
        return Err(ComputerDriverError::input(
            "A driver tool name is required.",
        ));
    }

    let mut request = Map::new();
    request.insert(
        "session".to_string(),
        json!(if session.is_empty() {
            DEFAULT_SESSION
        } else {
            session
        }),
    );
    for (key, value) in payload {
        if key == "session" || value.is_null() {
            continue;
        }
        request.insert(key.clone(), value.clone());
    }
    let stdin_text = dumps(&Value::Object(request));

    let mut command = Command::new(binary);
    command
        .arg(&tool)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ComputerDriverError::new(
                "not_installed",
                format!("cua-driver could not be started: {error}"),
                INSTALL_HINT,
                Map::new(),
            ));
        }
        Err(error) => {
            return Err(ComputerDriverError::new(
                "driver_unavailable",
                format!("cua-driver {tool} could not be started: {error}"),
                INSTALL_HINT,
                Map::new(),
            ));
        }
    };

    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            let _ = stdin.write_all(stdin_text.as_bytes());
            let _ = stdin.flush();
        });
    }
    let mut stdout_pipe = child.stdout.take();
    let stdout_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = stdout_pipe.as_mut() {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let mut stderr_pipe = child.stderr.take();
    let stderr_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = stderr_pipe.as_mut() {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });

    let deadline = Instant::now() + Duration::from_secs_f64(timeout_seconds.max(0.0));
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let mut details = Map::new();
                    details.insert("tool".to_string(), json!(tool));
                    details.insert("timeout_seconds".to_string(), json!(timeout_seconds));
                    return Err(ComputerDriverError::new(
                        "timeout",
                        format!(
                            "cua-driver {tool} did not finish within {} seconds.",
                            format_g(timeout_seconds)
                        ),
                        "Check the desktop session and the driver daemon, then retry.",
                        details,
                    ));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                let _ = child.kill();
                return Err(ComputerDriverError::new(
                    "driver_unavailable",
                    format!("cua-driver {tool} could not be started: {error}"),
                    INSTALL_HINT,
                    Map::new(),
                ));
            }
        }
    };

    let stdout_bytes = stdout_reader.join().unwrap_or_default();
    let stderr_bytes = stderr_reader.join().unwrap_or_default();
    let stdout = String::from_utf8_lossy(&stdout_bytes).into_owned();
    let stderr = String::from_utf8_lossy(&stderr_bytes).trim().to_string();

    if !status.success() {
        let exit_code = status.code().unwrap_or(-1);
        if let Some(mut error) = error_from_stdout(&stdout) {
            error
                .details
                .entry("tool".to_string())
                .or_insert_with(|| json!(tool));
            error
                .details
                .entry("exit_code".to_string())
                .or_insert_with(|| json!(exit_code));
            return Err(error);
        }
        let mut details = Map::new();
        details.insert("tool".to_string(), json!(tool));
        details.insert("exit_code".to_string(), json!(exit_code));
        details.insert("stderr".to_string(), json!(first_chars(&stderr, 2000)));
        details.insert(
            "stdout".to_string(),
            json!(first_chars(stdout.trim(), 2000)),
        );
        return Err(ComputerDriverError::new(
            "driver_failed",
            format!("cua-driver {tool} exited with code {exit_code}."),
            "",
            details,
        ));
    }

    Ok(parse_stdout(&stdout))
}

/// `Path.is_file()` convenience used by the observe screenshot check.
pub fn is_file(path: &str) -> bool {
    Path::new(path).is_file()
}
