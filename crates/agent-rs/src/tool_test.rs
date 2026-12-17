//! One-shot tool testing, from `routes/tool_api.py`'s `/api/tools/{name}/test`.
//!
//! The route's contract is narrow on purpose:
//!
//! * no task, no event stream, no permission broker: a gated tool runs directly;
//!   the window asks the operator before calling this for a non-`none` tool;
//! * a handler failure is the test answer, not an error that hides the result;
//! * model text and structured details are both capped at
//!   [`MAX_RESULT_CHARS`], with the source's exact `... (N more characters)`
//!   suffix and one `truncated` flag covering either half.
//!
//! Only the core tools ported by this crate have executors. Unknown names return
//! `Err` from [`run_tool_test`] so the UI can tell "not ported" apart from a tool
//! that ran and failed.

use std::time::Instant;

use serde_json::{Map, Value, json};

use crate::tools::{self, PermissionMode, ToolEnv, ToolError, ToolOutcome};

/// Display cap from `routes/tool_api.py`: one cap for result and details.
pub const MAX_RESULT_CHARS: usize = 20_000;

/// What `/api/tools/{name}/test` returns, minus the echoed tool name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolTestResult {
    pub ok: bool,
    pub result: String,
    pub details: String,
    pub error: String,
    pub truncated: bool,
    pub duration_ms: u64,
}

impl ToolTestResult {
    /// A test that failed before producing a tool outcome (for example the
    /// background dispatch could not find an executor). Mirrors the route's
    /// exception branch: only `ok`, `error` and `duration_ms` carry values.
    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            ok: false,
            result: String::new(),
            details: String::new(),
            error: error.into(),
            truncated: false,
            duration_ms: 0,
        }
    }
}

/// Run one implemented tool with the default workspace, bypassing permissions.
/// `Err` is the route's 404 equivalent: this port has no executor for that name.
pub fn run_tool_test(name: &str, arguments: &Map<String, Value>) -> Result<ToolTestResult, String> {
    if !tools::is_implemented(name) {
        return Err(format!("Tool not found: {name}"));
    }
    let env = ToolEnv::new(None, PermissionMode::AutoApprove);
    run_tool_test_with_env(&env, name, arguments)
}

/// Same as [`run_tool_test`] against a caller-provided environment (tests use a
/// temporary workspace; the window uses [`run_tool_test`]).
pub fn run_tool_test_with_env(
    env: &ToolEnv,
    name: &str,
    arguments: &Map<String, Value>,
) -> Result<ToolTestResult, String> {
    let started = Instant::now();
    let Some(executed) = tools::run_implemented(env, name, arguments) else {
        return Err(format!("Tool not found: {name}"));
    };
    let duration_ms = duration_ms(started);
    Ok(match executed {
        Ok(outcome) => from_outcome(outcome, duration_ms),
        Err(error) => from_error(error, duration_ms),
    })
}

/// `_elapsed_ms`: whole milliseconds from a monotonic clock.
fn duration_ms(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

/// `_run_tool`'s success branch: split, clip both halves, OR the clipped flags.
fn from_outcome(outcome: ToolOutcome, duration_ms: u64) -> ToolTestResult {
    let (result, result_clipped) = clip(&outcome.model_text);
    let raw_details = if outcome.details.is_null() {
        json!({})
    } else {
        outcome.details
    };
    let details_text =
        serde_json::to_string_pretty(&raw_details).unwrap_or_else(|_| "{}".to_string());
    let (details, details_clipped) = clip(&details_text);
    ToolTestResult {
        ok: true,
        result,
        details,
        error: String::new(),
        truncated: result_clipped || details_clipped,
        duration_ms,
    }
}

/// `_run_tool`'s exception branch: `ExceptionClass: message`, clipped, and no
/// success fields. The Rust executor has one error class, `ToolError`.
fn from_error(error: ToolError, duration_ms: u64) -> ToolTestResult {
    let (error, _) = clip(&format!("ToolError: {}", error.message));
    ToolTestResult {
        ok: false,
        result: String::new(),
        details: String::new(),
        error,
        truncated: false,
        duration_ms,
    }
}

/// `_clip`: count Unicode code points like Python's `len`, keeping the first
/// [`MAX_RESULT_CHARS`] and naming exactly how many were omitted.
pub fn clip(text: &str) -> (String, bool) {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(MAX_RESULT_CHARS).collect();
    if chars.next().is_none() {
        return (text.to_string(), false);
    }
    let total = text.chars().count();
    let omitted = total - MAX_RESULT_CHARS;
    (format!("{head}\n... ({omitted} more characters)"), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{ToolError, ToolOutcome};

    const FIXTURE: &str = include_str!("../fixtures/tool_test.json");

    fn fixture() -> serde_json::Value {
        serde_json::from_str(FIXTURE).expect("tool_test.json is valid JSON")
    }

    fn outcome_fixture(text: &str, details: Value) -> ToolOutcome {
        ToolOutcome {
            model_text: text.to_string(),
            event_category: None,
            event_title: String::new(),
            details,
            images: Vec::new(),
        }
    }

    #[test]
    fn clip_matches_the_python_route() {
        let fixture = fixture();
        assert_eq!(
            fixture["max_result_chars"].as_u64().expect("cap") as usize,
            MAX_RESULT_CHARS
        );
        for case in fixture["clip_cases"].as_array().expect("clip cases") {
            let text = case["text"].as_str().expect("text");
            let expected = (
                case["clipped"].as_str().expect("clipped").to_string(),
                case["truncated"].as_bool().expect("truncated"),
            );
            assert_eq!(
                clip(text),
                expected,
                "clip case {} chars",
                text.chars().count()
            );
        }
    }

    #[test]
    fn successful_outcomes_match_the_python_route() {
        let fixture = fixture();
        let cases = fixture["run_cases"].as_array().expect("run cases");
        let Some(case) = cases.iter().find(|case| case["label"] == "plain outcome") else {
            panic!("plain outcome case missing");
        };
        let got = from_outcome(outcome_fixture("done", json!({})), 0);
        assert_eq!(got.ok, case["expected"]["ok"].as_bool().unwrap());
        assert_eq!(got.result, case["expected"]["result"].as_str().unwrap());
        assert_eq!(got.details, case["expected"]["details"].as_str().unwrap());
        assert_eq!(got.error, case["expected"]["error"].as_str().unwrap());
        assert_eq!(
            got.truncated,
            case["expected"]["truncated"].as_bool().unwrap()
        );

        let unicode = cases
            .iter()
            .find(|case| case["label"] == "unicode details pretty printed")
            .expect("unicode case");
        let outcome = outcome_fixture(
            "first\nsecond",
            json!({"nested": {"items": [1, 2], "ok": true}, "中文": "值"}),
        );
        let got = from_outcome(outcome, 0);
        assert_eq!(got.result, unicode["expected"]["result"].as_str().unwrap());
        assert_eq!(
            got.details,
            unicode["expected"]["details"].as_str().unwrap()
        );
        assert_eq!(got.ok, true);

        let quiet = cases
            .iter()
            .find(|case| case["label"] == "quiet success")
            .expect("quiet case");
        let got = from_outcome(outcome_fixture("", json!({})), 0);
        assert_eq!(got.result, quiet["expected"]["result"].as_str().unwrap());
        assert_eq!(got.details, quiet["expected"]["details"].as_str().unwrap());
        assert_eq!(got.ok, true);
        assert!(!got.truncated);

        let long_result = cases
            .iter()
            .find(|case| case["label"] == "result clipped at cap")
            .expect("result clip case");
        let got = from_outcome(
            outcome_fixture(&"x".repeat(MAX_RESULT_CHARS + 7), json!({})),
            0,
        );
        assert_eq!(
            got.result,
            long_result["expected"]["result"].as_str().unwrap()
        );
        assert_eq!(got.truncated, true);
        assert_eq!(got.details, "{}");

        let long_details = cases
            .iter()
            .find(|case| case["label"] == "details clipped at cap")
            .expect("details clip case");
        let got = from_outcome(
            outcome_fixture("ok", json!({"data": "y".repeat(MAX_RESULT_CHARS + 3)})),
            0,
        );
        assert_eq!(
            got.result,
            long_details["expected"]["result"].as_str().unwrap()
        );
        assert_eq!(
            got.details,
            long_details["expected"]["details"].as_str().unwrap()
        );
        assert_eq!(got.truncated, true);
    }

    #[test]
    fn error_outcomes_match_the_route_shape() {
        let fixture = fixture();
        let cases = fixture["run_cases"].as_array().expect("run cases");
        let short = cases
            .iter()
            .find(|case| case["label"] == "exception becomes failure")
            .expect("short error case");
        let got = from_error(ToolError::new("kaput"), 12);
        let want_short = short["expected"]["error"].as_str().unwrap();
        assert_eq!(got.error, want_short);
        assert!(!got.ok);
        assert!(got.result.is_empty());
        assert!(got.details.is_empty());
        assert!(!got.truncated);
        assert_eq!(got.duration_ms, 12);

        let long = cases
            .iter()
            .find(|case| case["label"] == "long exception clipped")
            .expect("long error case");
        let got = from_error(ToolError::new("v".repeat(MAX_RESULT_CHARS + 4)), 0);
        let want_long = long["expected"]["error"].as_str().unwrap();
        assert_eq!(got.error, want_long);
        assert!(
            !got.truncated,
            "an error is clipped but not marked truncated"
        );
        assert!(!got.ok);
    }
}
