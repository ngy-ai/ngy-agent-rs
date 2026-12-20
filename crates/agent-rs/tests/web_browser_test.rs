//! `web_browser` replayed from the real Python source: `fixtures/web_browser.json`
//! pins action validation, pre-browser failures, argument errors, bounds, error
//! translation, environment parsing, text persistence and failure/redirect
//! payloads. Live CDP navigation is covered by `web_browser_live_test`.

use std::fs;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use agent_rs::events::EventEmitter;
use agent_rs::jsonutil;
use agent_rs::tools::web_browser::errors::{self, WebBrowserError};
use agent_rs::tools::web_browser::page::RenderedPage;
use agent_rs::tools::web_browser::render;
use agent_rs::tools::web_browser::screenshot;
use agent_rs::tools::web_browser::{self, action_of, execute_with, redirect_payload};
use agent_rs::tools::web_browser::{EMPTY_PAGE_TEXT, limits};
use agent_rs::tools::{IMPLEMENTED_TOOLS, PermissionMode, ToolEnv, ToolRegistry};
use regex::Regex;
use serde_json::{Map, Value, json};
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/web_browser.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("web_browser.json")
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("arguments object")
}

fn normalize_string(text: &str, root: &Path) -> String {
    static STEM: OnceLock<Regex> = OnceLock::new();
    let stem = STEM.get_or_init(|| Regex::new(r"browse-[A-Za-z0-9-]+(\.(?:txt|png))").unwrap());
    let mut normalized = text.to_string();
    normalized = normalized.replace(&agent_rs::output_store::path_text(root), "<out>");
    normalized = normalized.replace(&root.to_string_lossy().to_string(), "<out>");
    stem.replace_all(&normalized, "browse-<stem>$1")
        .into_owned()
}

fn normalize_value(value: &Value, root: &Path) -> Value {
    match value {
        Value::String(text) => Value::String(normalize_string(text, root)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| normalize_value(item, root))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), normalize_value(item, root)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn test_env() -> ToolEnv {
    let mut env = ToolEnv::new(None, PermissionMode::DenyAll);
    env.max_tokens = 25_000;
    env
}

#[test]
fn action_validation_matches_the_source() {
    let data = fixture();
    assert_eq!(data["empty_page_text"].as_str().unwrap(), EMPTY_PAGE_TEXT);
    for case in data["actions"].as_array().expect("actions") {
        let raw = &case["raw"];
        match action_of(Some(raw)) {
            Ok(action) => assert_eq!(json!(action), case["action"], "raw {raw}"),
            Err(error) => assert_eq!(error.to_dict(), case["error"], "raw {raw}"),
        }
    }
    assert_eq!(action_of(None).unwrap(), "navigate");
}

#[test]
fn invalid_calls_match_the_source() {
    let data = fixture();
    let env = test_env();
    for case in data["invalid_calls"].as_array().expect("invalid_calls") {
        let name = case["name"].as_str().unwrap();
        let arguments = args(case["arguments"].clone());
        let outcome = execute_with(&env, &arguments, Some(1.0))
            .unwrap_or_else(|error| panic!("{name}: unexpected error {}", error.message));
        assert_eq!(
            outcome.model_text,
            case["model_text"].as_str().unwrap(),
            "{name}: model_text"
        );
        assert_eq!(outcome.details, case["details"], "{name}: details");
        assert!(outcome.images.is_empty(), "{name}: images");
        assert!(outcome.event_category.is_none(), "{name}: event");
    }
}

#[test]
fn argument_errors_match_the_source() {
    let data = fixture();
    let env = test_env();
    for case in data["argument_errors"].as_array().expect("argument_errors") {
        let name = case["name"].as_str().unwrap();
        let arguments = args(case["arguments"].clone());
        let error = match execute_with(&env, &arguments, Some(1.0)) {
            Ok(outcome) => panic!("{name}: expected an error, got {}", outcome.model_text),
            Err(error) => error,
        };
        assert_eq!(error.message, case["error"].as_str().unwrap(), "{name}");
    }
}

#[test]
fn clamp_and_media_rules_match_the_source() {
    let data = fixture();
    for case in data["clamp"].as_array().expect("clamp") {
        let text = case["text"].as_str().unwrap();
        let (clamped, capped) = render::clamp(text);
        assert_eq!(
            text.chars().count() as u64,
            case["length"].as_u64().unwrap()
        );
        assert_eq!(capped, case["capped"].as_bool().unwrap());
        assert_eq!(clamped, case["clamped"].as_str().unwrap());
    }
    for case in data["media"].as_array().expect("media") {
        let header = case["header"].as_str().unwrap();
        let media = limits::media_type_of(header);
        assert_eq!(media, case["media_type"].as_str().unwrap(), "{header:?}");
        assert_eq!(
            limits::is_textual(&media),
            case["textual"].as_bool().unwrap(),
            "{header:?}"
        );
    }
}

#[test]
fn translated_errors_match_the_source() {
    let data = fixture();
    for case in data["translate"].as_array().expect("translate") {
        let name = case["name"].as_str().unwrap();
        let timeout = case["timeout"].as_f64().unwrap();
        let actual = if case["kind"] == "timeout" {
            errors::timeout_error(timeout).to_dict()
        } else {
            errors::translate_error(case["message"].as_str().unwrap(), timeout).to_dict()
        };
        assert_eq!(actual, case["expected"], "{name}");
    }
}

#[test]
fn environment_limits_match_the_source() {
    let data = fixture();
    let limits_value = &data["limits"];
    for case in limits_value["timeouts"].as_array().unwrap() {
        let raw = case["raw"].as_str();
        assert_eq!(
            limits::timeout_seconds_from(raw),
            case["expected"].as_f64().unwrap(),
            "timeout {raw:?}"
        );
    }
    for case in limits_value["viewports"].as_array().unwrap() {
        let (width, height) = limits::viewport_from(case["raw"].as_str());
        assert_eq!(
            json!([width, height]),
            case["expected"],
            "viewport {:?}",
            case["raw"]
        );
    }
    for case in limits_value["channels"].as_array().unwrap() {
        assert_eq!(
            limits::channel_from(case["raw"].as_str()),
            case["expected"].as_str().map(str::to_string),
            "channel {:?}",
            case["raw"]
        );
    }
    for case in limits_value["millis"].as_array().unwrap() {
        assert_eq!(
            limits::timeout_millis(case["seconds"].as_f64().unwrap()),
            case["millis"].as_u64().unwrap()
        );
    }
}

#[test]
fn text_fields_and_persistence_match_the_source() {
    let data = fixture();
    for case in data["text_fields"].as_array().expect("text_fields") {
        let name = case["name"].as_str().unwrap();
        let directory = TempDir::new().unwrap();
        let target =
            (case["directory"].as_str() == Some("out")).then(|| directory.path().to_path_buf());
        let text = case["text"].as_str().unwrap();
        let max_tokens = case["max_tokens"].as_i64().unwrap();
        let fields = render::text_fields(text, max_tokens, target.as_deref(), "", "");
        let actual = normalize_value(&Value::Object(fields.clone()), directory.path());
        assert_eq!(actual, case["fields"], "{name}: fields");
        assert_eq!(
            fields.keys().collect::<Vec<_>>(),
            case["fields"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            "{name}: key order"
        );
        if let Some(saved) = case.get("saved_content").and_then(Value::as_str) {
            let persisted = fields["persisted_path"].as_str().expect("persisted path");
            let content = fs::read_to_string(persisted).unwrap();
            assert_eq!(content, saved, "{name}: saved content");
        }
    }
}

#[test]
fn screenshot_saving_matches_the_source() {
    let data = fixture();
    let png: &[u8] = b"\x89PNG\r\n\x1a\nfake screenshot bytes";
    let cases = data["screenshots"].as_array().expect("screenshots");
    let directory = TempDir::new().unwrap();
    let none = cases.iter().find(|case| case["name"] == "none").unwrap();
    assert_eq!(
        screenshot::save_png(None, Some(directory.path())),
        (None, None)
    );
    assert_eq!(none["path"], Value::Null);
    assert_eq!(none["error"], Value::Null);
    let empty = cases.iter().find(|case| case["name"] == "empty").unwrap();
    assert_eq!(
        screenshot::save_png(Some(b""), Some(directory.path())),
        (None, None)
    );
    assert_eq!(empty["path"], Value::Null);
    let missing = cases
        .iter()
        .find(|case| case["name"] == "no_directory")
        .unwrap();
    let (path, error) = screenshot::save_png(Some(png), None);
    assert_eq!(path, None);
    assert_eq!(
        error.as_deref(),
        missing["error"].as_str(),
        "no_directory error"
    );
    let saved = cases.iter().find(|case| case["name"] == "saved").unwrap();
    let (path, error) = screenshot::save_png(Some(png), Some(directory.path()));
    assert_eq!(error, None);
    let path = path.expect("saved path");
    let normalized = normalize_string(&path, directory.path());
    assert_eq!(normalized, saved["path"].as_str().unwrap());
    let bytes = fs::read(&path).unwrap();
    assert_eq!(bytes, png);
    let latin1: String = bytes.iter().map(|byte| *byte as char).collect();
    assert_eq!(latin1, saved["saved_text"].as_str().unwrap());
}

#[test]
fn failure_and_redirect_payloads_match_the_source() {
    let data = fixture();
    for case in data["failures"].as_array().expect("failures") {
        let name = case["name"].as_str().unwrap();
        let payload = if case["kind"] == "error" {
            let stored = case["error"].as_object().unwrap();
            let mut details = Map::new();
            for (key, value) in stored {
                if key != "error" && key != "reason" {
                    details.insert(key.clone(), value.clone());
                }
            }
            let error = WebBrowserError {
                message: stored["error"].as_str().unwrap().to_string(),
                reason: stored["reason"].as_str().unwrap().to_string(),
                details,
            };
            errors::failure_from(&error, case["url_fallback"].as_str().unwrap())
        } else {
            let rendered = &case["rendered"];
            let page = RenderedPage {
                requested_url: rendered["url"].as_str().unwrap().to_string(),
                url: rendered["url"].as_str().unwrap().to_string(),
                status: rendered["status"].as_u64().unwrap() as u16,
                title: String::new(),
                text: String::new(),
                content_type: String::new(),
                screenshot: None,
                redirect_to: Some(rendered["redirect_to"].as_str().unwrap().to_string()),
            };
            redirect_payload(&page)
        };
        assert_eq!(payload, case["payload"], "{name}: payload");
        assert_eq!(
            jsonutil::dumps_ascii(&payload),
            case["model_text"].as_str().unwrap(),
            "{name}: model_text"
        );
    }
}

#[test]
fn web_browser_is_gated_as_a_network_read_of_the_host() {
    assert!(IMPLEMENTED_TOOLS.contains(&"web_browser"));
    let env = Arc::new(ToolEnv::new(None, PermissionMode::DenyAll));
    let registry = ToolRegistry::new(env, vec!["web_browser".to_string()]);
    let emitter = EventEmitter::disabled();

    let denied = registry
        .execute_tool(
            "web_browser",
            &args(json!({"url": "https://example.com/page?x=1"})),
            &emitter,
        )
        .expect("tool call");
    assert_eq!(denied.details["reason"], json!("deny_all"));
    assert_eq!(denied.details["kind"], json!("read"));
    assert_eq!(denied.details["target"], json!("example.com"));

    let (summary, details) = agent_rs::prompts::permission_request_details(
        "web_browser",
        "read",
        "example.com",
        &args(json!({"url": "https://example.com/page?x=1"})),
    );
    assert_eq!(summary, "Browse example.com");
    assert_eq!(
        details,
        json!({
            "kind": "read",
            "url": "https://example.com/page?x=1",
            "reason": "network_browse",
        })
    );

    // An unusable URL has no permission target: the gate does not ask and the
    // tool itself refuses it before any browser could launch.
    let invalid = registry
        .execute_tool("web_browser", &args(json!({"url": "not a url"})), &emitter)
        .expect("tool call");
    assert_eq!(invalid.details["reason"], json!("invalid_url"));
    assert_eq!(invalid.details["title"], json!("Error"));
}

#[test]
fn browser_discovery_accepts_only_known_channels() {
    assert!(web_browser::browser::executable_for(Some("netscape")).is_err());
    // Chrome or Edge may or may not be installed on the machine running the
    // suite; an explicit channel must either resolve to a real file or fail.
    for channel in ["chrome", "msedge"] {
        if let Ok(path) = web_browser::browser::executable_for(Some(channel)) {
            assert!(path.is_file(), "{channel}: {path:?}");
        }
    }
}
