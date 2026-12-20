//! `vault_http` / `vault_store` replayed from the real Python source:
//! `fixtures/vault.json` pins the store, argument validation, scrubbing, full
//! request receipts and permission payloads.

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::prompts::PromptBroker;
use agent_rs::tools::vault_http::arguments::parse_call;
use agent_rs::tools::vault_http::errors::VaultHttpError;
use agent_rs::tools::vault_http::request::{USER_AGENT, VaultResponse};
use agent_rs::tools::vault_http::scrub::{scrub_headers, scrub_text, variants_of};
use agent_rs::tools::vault_http::{RunOptions, run};
use agent_rs::tools::{PermissionMode, ToolEnv, ToolRegistry};
use agent_rs::vault_store::{VaultStore, default_vault_path, vault_lookup};
use base64::Engine;
use regex::Regex;
use serde_json::{Map, Value, json};
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/vault.json");
const MCP_FIXTURE: &str = include_str!("../../mcp-probe/fixtures/mcp.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("vault.json")
}

fn path_pairs(path: &Path, label: &str) -> Vec<(String, String)> {
    let native = path.to_string_lossy().into_owned();
    let posix = native.replace('\\', "/");
    vec![(native, label.to_string()), (posix, label.to_string())]
}

fn normalize_value(value: &Value, pairs: &[(String, String)]) -> Value {
    let stem = Regex::new(r"vault-\d{8}-\d{6}-[0-9a-f]{6}\.txt").expect("stem regex");
    match value {
        Value::String(text) => {
            let mut out = text.clone();
            for (old, new) in pairs {
                if !old.is_empty() {
                    out = out.replace(old, new);
                }
            }
            Value::String(stem.replace_all(&out, "<vault-file>").into_owned())
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| normalize_value(item, pairs))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), normalize_value(item, pairs)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[test]
fn vault_store_cases_match_the_source() {
    let data = fixture();
    for case in data["store"].as_array().expect("store cases") {
        let name = case["name"].as_str().expect("name");
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("vault.json");
        if !case["initial"].is_null() {
            fs::write(&path, serde_json::to_string(&case["initial"]).unwrap()).unwrap();
        }
        let store = VaultStore::new(&path);
        let pairs = path_pairs(&path, "<vault>");
        for step in case["steps"].as_array().expect("steps") {
            if let Some(payload) = step.get("write") {
                fs::write(&path, serde_json::to_string(payload).unwrap()).unwrap();
                continue;
            }
            let op = step["op"].as_str().expect("op");
            let actual = if op == "names" {
                match store.names() {
                    Ok(names) => json!({"ok": names}),
                    Err(error) => json!({"error": error.to_dict()}),
                }
            } else {
                let key = step["key"].as_str().expect("key");
                match store.get(key) {
                    Ok(value) => json!({"ok": value}),
                    Err(error) => json!({"error": error.to_dict()}),
                }
            };
            assert_eq!(
                normalize_value(&step["expected"], &pairs),
                normalize_value(&actual, &pairs),
                "{name}: step {step}"
            );
        }
    }
}

#[test]
fn mcp_vault_header_cases_match_the_source() {
    let data: Value = serde_json::from_str(MCP_FIXTURE).expect("mcp.json");
    for case in data["vault_headers"].as_array().expect("vault headers") {
        let label = case["label"].as_str().expect("label");
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("vault.json");
        if !case["vault"].is_null() {
            fs::write(&path, serde_json::to_string(&case["vault"]).unwrap()).unwrap();
        }
        let lookup = vault_lookup(&path);
        let outcome = mcp_probe::transport::resolve_headers_with(Some(&case["raw"]), Some(&lookup));
        let expected = &case["expected"];
        let vault = path.to_string_lossy().replace('\\', "/");
        if let Some(error) = expected.get("error").and_then(Value::as_str) {
            let actual = outcome.expect_err("fixture expects a vault refusal");
            assert_eq!(actual.message, error.replace("<vault>", &vault), "{label}");
        } else {
            let pairs = outcome.unwrap_or_else(|error| panic!("{label}: {}", error.message));
            let mut map = Map::new();
            for (name, value) in pairs {
                map.insert(name, json!(value));
            }
            assert_eq!(Value::Object(map), *expected, "{label}");
        }
    }
}

fn call_view(call: &agent_rs::tools::vault_http::arguments::VaultCall) -> Value {
    json!({
        "url": call.target.url,
        "scheme": call.target.scheme,
        "host": call.target.host,
        "authority": call.target.authority,
        "method": call.method,
        "vault_auth_key": call.vault_auth_key,
        "reason": call.reason,
        "auth_scheme": call.auth_scheme,
        "auth_header_name": call.auth_header_name.clone().map(Value::String).unwrap_or(Value::Null),
        "body": call.body.clone().map(Value::String).unwrap_or(Value::Null),
        "body_content_type": call.body_content_type,
    })
}

#[test]
fn vault_argument_cases_match_the_source() {
    let data = fixture();
    for case in data["arguments"].as_array().expect("argument cases") {
        let name = case["name"].as_str().expect("name");
        let raw = case["raw"].as_object().expect("raw object");
        let actual = match parse_call(raw) {
            Ok(call) => json!({"ok": call_view(&call)}),
            Err(error) => json!({"error": error.to_dict()}),
        };
        assert_eq!(actual, case["expected"], "{name}");
    }
}

#[test]
fn vault_scrub_cases_match_the_source() {
    let data = fixture();
    let scrub = &data["scrub"];
    for case in scrub["variants"].as_array().expect("variants") {
        let secret = case["secret"].as_str().expect("secret");
        assert_eq!(
            json!(variants_of(secret)),
            case["variants"],
            "variants for {secret:?}"
        );
    }
    for case in scrub["text"].as_array().expect("text cases") {
        let secret = case["secret"].as_str().expect("secret");
        let input = case["input"].as_str().expect("input");
        assert_eq!(
            scrub_text(input, &variants_of(secret)),
            case["expected"].as_str().expect("expected"),
            "text case {}",
            case["name"]
        );
    }
    for case in scrub["headers"].as_array().expect("header cases") {
        let secret = case["secret"].as_str().expect("secret");
        let headers = case["headers"]
            .as_object()
            .expect("headers")
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_string()))
            .collect::<Vec<_>>();
        let actual = serde_json::to_value(scrub_headers(&headers, &variants_of(secret))).unwrap();
        assert_eq!(actual, case["expected"], "headers case {}", case["name"]);
    }
}

fn response_from(case: &Value) -> Option<VaultResponse> {
    let response = case.get("response")?;
    if response.is_null() {
        return None;
    }
    let headers = response["headers"]
        .as_array()
        .expect("headers")
        .iter()
        .map(|pair| {
            (
                pair[0].as_str().unwrap().to_string(),
                pair[1].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let body = base64::engine::general_purpose::STANDARD
        .decode(response["body_b64"].as_str().expect("body_b64"))
        .expect("body base64");
    Some(VaultResponse {
        status: response["status"].as_u64().unwrap() as u16,
        status_text: response["status_text"].as_str().unwrap().to_string(),
        headers,
        body,
        truncated: response["truncated"].as_bool().unwrap(),
        elapsed_ms: response["elapsed_ms"].as_i64().unwrap(),
    })
}

fn error_from(case: &Value) -> Option<VaultHttpError> {
    let error = case.get("error")?;
    if error.is_null() {
        return None;
    }
    let details = error["details"].as_object().cloned().unwrap_or_default();
    Some(VaultHttpError {
        message: error["message"].as_str().unwrap().to_string(),
        reason: error["reason"].as_str().unwrap().to_string(),
        details,
    })
}

#[test]
fn vault_tool_cases_match_the_source() {
    let data = fixture();
    for case in data["tool"].as_array().expect("tool cases") {
        let name = case["name"].as_str().expect("name");
        let directory = TempDir::new().unwrap();
        let vault_path = directory.path().join("vault.json");
        if let Some(secrets) = case["vault_secrets"].as_object() {
            let payload = json!({"secrets": Value::Object(secrets.clone())});
            fs::write(&vault_path, serde_json::to_string(&payload).unwrap()).unwrap();
        }
        let output_directory = directory.path().join("output");
        let make_output = case["output_dir"].as_bool().unwrap_or(false);
        let scripted_response = response_from(case);
        let scripted_error = error_from(case);
        let include_timeout = case["timeout"].is_number();
        let recorded: RefCell<Vec<Value>> = RefCell::new(Vec::new());
        let transport = |method: &str,
                         url: &str,
                         headers: &[(String, String)],
                         body: Option<&[u8]>,
                         timeout: f64|
         -> Result<VaultResponse, VaultHttpError> {
            let header_map: Map<String, Value> = headers
                .iter()
                .map(|(key, value)| {
                    let value = if value == USER_AGENT {
                        "<ua>".to_string()
                    } else {
                        value.clone()
                    };
                    (key.clone(), json!(value))
                })
                .collect();
            let mut entry = Map::new();
            entry.insert("method".to_string(), json!(method));
            entry.insert("url".to_string(), json!(url));
            entry.insert("headers".to_string(), Value::Object(header_map));
            entry.insert(
                "body".to_string(),
                match body {
                    Some(bytes) => json!(String::from_utf8_lossy(bytes)),
                    None => Value::Null,
                },
            );
            if include_timeout {
                entry.insert("timeout".to_string(), json!(timeout));
            }
            recorded.borrow_mut().push(Value::Object(entry));
            if let Some(error) = &scripted_error {
                return Err(error.clone());
            }
            Ok(scripted_response.clone().expect("scripted response"))
        };
        let options = RunOptions {
            max_tokens: case["max_tokens"].as_i64().unwrap_or(0),
            output_directory: make_output.then_some(output_directory.as_path()),
            timeout: case["timeout"].as_f64(),
            transport: Some(&transport),
            provider: "",
            model: "",
        };
        let arguments = case["arguments"].as_object().expect("arguments");
        let store = VaultStore::new(&vault_path);
        let result = match run(arguments, &store, &options) {
            Ok(value) => value,
            Err(error) => error.to_dict(),
        };

        let mut pairs = path_pairs(&vault_path, "<vault>");
        if make_output {
            pairs.extend(path_pairs(&output_directory, "<output>"));
        }
        if let Some(persisted) = result.get("persisted_path").and_then(Value::as_str) {
            let text = fs::read_to_string(persisted).expect("persisted body file");
            assert_eq!(
                case["persisted_text"].as_str().expect("persisted_text"),
                text,
                "{name}: persisted text"
            );
        } else {
            assert!(
                case.get("persisted_text").is_none(),
                "{name}: expected a persisted file"
            );
        }

        // No secret value may appear anywhere in the reported outcome.
        let serialized = serde_json::to_string(&result).unwrap();
        if let Some(secrets) = case["vault_secrets"].as_object() {
            for value in secrets.values().filter_map(Value::as_str) {
                assert!(
                    !serialized.contains(value),
                    "{name}: secret leaked into outcome"
                );
            }
        }

        assert_eq!(
            normalize_value(&case["outcome"], &pairs),
            normalize_value(&result, &pairs),
            "{name}: outcome"
        );
        assert_eq!(
            json!(recorded.into_inner()),
            case["sent"],
            "{name}: sent requests"
        );
    }
}

fn wait_for_pending(broker: &PromptBroker) {
    for _ in 0..3000 {
        if broker.pending_permission().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(1));
    }
    panic!("permission request was never pending");
}

fn payload_of(outcome: &agent_rs::tools::ToolOutcome) -> Value {
    serde_json::from_str(&outcome.model_text).expect("tool payload JSON")
}

fn emitter_with_sink(sink: Arc<VecSink>) -> EventEmitter {
    EventEmitter::new(Some("task-1".to_string()), Some(sink as Arc<dyn EventSink>))
}

#[test]
fn vault_permission_payloads_match_the_source() {
    let data = fixture();
    for case in data["permission"]["cases"]
        .as_array()
        .expect("permission cases")
    {
        let args = case["arguments"].as_object().expect("arguments");
        let broker = Arc::new(PromptBroker::with_timeout(Duration::from_secs(3)));
        let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
        env.task_id = "task-1".to_string();
        env.prompts = Some(broker.clone());
        let registry = Arc::new(ToolRegistry::new(
            Arc::new(env),
            vec!["vault_http".to_string()],
        ));
        let sink = Arc::new(VecSink::new());
        let emitter = emitter_with_sink(sink.clone());

        if case["target"].is_null() {
            let outcome = registry
                .execute_tool("vault_http", args, &emitter)
                .expect("tool call");
            let payload = payload_of(&outcome);
            assert!(
                payload["reason"].as_str() != Some("timeout"),
                "a call without a vault target must never ask"
            );
            assert!(
                sink.snapshot()
                    .iter()
                    .all(|event| event.category != "permission_request"),
                "unexpected permission request"
            );
            continue;
        }

        let worker_registry = registry.clone();
        let worker_emitter = emitter.clone();
        let worker_args = args.clone();
        let worker = thread::spawn(move || {
            worker_registry
                .execute_tool("vault_http", &worker_args, &worker_emitter)
                .expect("tool call")
        });
        wait_for_pending(&broker);
        let pending = broker.pending_permission().expect("pending request");
        let expected = &case["expected"];
        assert_eq!(pending.tool, "vault_http");
        assert_eq!(pending.kind, "vault");
        assert_eq!(pending.target, case["target"].as_str().unwrap());
        assert_eq!(pending.summary, expected["summary"].as_str().unwrap());
        assert_eq!(pending.details, expected["details"]);
        assert_eq!(json!(pending.scopes), expected["scopes"]);
        assert!(broker.resolve_permission(&pending.request_id, false, "once"));
        let outcome = worker.join().expect("worker thread");
        assert_eq!(outcome.details["reason"], json!("user_denied"));
        assert_eq!(outcome.details["kind"], json!("vault"));
        assert_eq!(outcome.details["target"], case["target"]);
    }
}

#[test]
fn auto_approve_still_asks_while_deny_all_refuses() {
    let args: Map<String, Value> = serde_json::from_value(json!({
        "url": "https://api.example.com/v1/users",
        "vault_auth_key": "gh-token",
        "reason": "list users",
    }))
    .unwrap();

    // auto_approve + always_confirm: still asks, and a denial is returned without
    // the tool touching the network or the vault.
    let broker = Arc::new(PromptBroker::with_timeout(Duration::from_secs(3)));
    let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
    env.task_id = "task-1".to_string();
    env.prompts = Some(broker.clone());
    let registry = Arc::new(ToolRegistry::new(
        Arc::new(env),
        vec!["vault_http".to_string()],
    ));
    let sink = Arc::new(VecSink::new());
    let worker_registry = registry.clone();
    let worker_emitter = emitter_with_sink(sink);
    let worker_args = args.clone();
    let worker = thread::spawn(move || {
        worker_registry
            .execute_tool("vault_http", &worker_args, &worker_emitter)
            .expect("tool call")
    });
    wait_for_pending(&broker);
    let pending = broker.pending_permission().expect("pending request");
    assert!(broker.resolve_permission(&pending.request_id, false, "once"));
    let outcome = worker.join().expect("worker thread");
    assert_eq!(outcome.details["reason"], json!("user_denied"));

    // deny_all refuses before asking.
    let mut env = ToolEnv::new(None, PermissionMode::DenyAll);
    env.task_id = "task-1".to_string();
    let registry = ToolRegistry::new(Arc::new(env), vec!["vault_http".to_string()]);
    let sink = Arc::new(VecSink::new());
    let outcome = registry
        .execute_tool("vault_http", &args, &emitter_with_sink(sink.clone()))
        .expect("tool call");
    assert_eq!(outcome.details["reason"], json!("deny_all"));
    assert_eq!(outcome.details["kind"], json!("vault"));
    assert_eq!(outcome.details["target"], json!("gh-token@api.example.com"));
    assert!(
        sink.snapshot()
            .iter()
            .all(|event| event.category != "permission_request")
    );
}

#[test]
fn session_and_persistent_rules_cover_key_on_host_only() {
    let make_args = |host: &str| -> Map<String, Value> {
        serde_json::from_value(json!({
            "url": format!("https://{host}/v1"),
            "vault_auth_key": "gh-token",
            "reason": "list users",
        }))
        .unwrap()
    };

    // Session rule for the exact key@host: the gate lets the call through and the
    // tool answers `vault_unavailable` (no vault file in this temp environment).
    let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
    env.task_id = "task-1".to_string();
    env.add_session_rule("vault_http", "gh-token@api.example.com");
    let registry = ToolRegistry::new(Arc::new(env), vec!["vault_http".to_string()]);
    let emitter = EventEmitter::disabled();
    let allowed = registry
        .execute_tool("vault_http", &make_args("api.example.com"), &emitter)
        .expect("tool call");
    assert_eq!(payload_of(&allowed)["reason"], json!("vault_unavailable"));

    // A different host still asks; with nobody answering it is refused as timeout.
    let refused = registry
        .execute_tool("vault_http", &make_args("other.example.com"), &emitter)
        .expect("tool call");
    assert_eq!(refused.details["reason"], json!("timeout"));
    assert_eq!(refused.details["kind"], json!("vault"));

    // A standing database rule behaves the same for its exact key@host.
    let store = dao_rs::Store::from_dump(
        "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at TEXT NOT NULL);",
    )
    .unwrap();
    store.ensure_policy_tables().expect("policy tables");
    store
        .add_permission_rule_with_kind("vault_http", "gh-token@api.example.com", "vault")
        .unwrap();
    let mut env = ToolEnv::new(None, PermissionMode::Ask);
    env.task_id = "task-1".to_string();
    env.store = Some(Arc::new(std::sync::Mutex::new(store)));
    let registry = ToolRegistry::new(Arc::new(env), vec!["vault_http".to_string()]);
    let outcome = registry
        .execute_tool("vault_http", &make_args("api.example.com"), &emitter)
        .expect("tool call");
    assert_eq!(payload_of(&outcome)["reason"], json!("vault_unavailable"));
}

#[test]
fn plain_http_is_refused_without_asking() {
    let args: Map<String, Value> = serde_json::from_value(json!({
        "url": "http://api.example.com/v1",
        "vault_auth_key": "gh-token",
        "reason": "list users",
    }))
    .unwrap();
    let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
    env.task_id = "task-1".to_string();
    let registry = ToolRegistry::new(Arc::new(env), vec!["vault_http".to_string()]);
    let sink = Arc::new(VecSink::new());
    let outcome = registry
        .execute_tool("vault_http", &args, &emitter_with_sink(sink.clone()))
        .expect("tool call");
    assert_eq!(payload_of(&outcome)["reason"], json!("https_required"));
    assert!(
        sink.snapshot()
            .iter()
            .all(|event| event.category != "permission_request")
    );
}

#[test]
fn live_transport_reports_connection_failure_without_leaking_the_secret() {
    let directory = TempDir::new().unwrap();
    let vault_path = directory.path().join("vault.json");
    fs::write(
        &vault_path,
        r#"{"secrets":{"gh-token":"ghp_live_secret_value"}}"#,
    )
    .unwrap();
    let mut arguments = Map::new();
    arguments.insert("url".to_string(), json!("https://127.0.0.1:1/v1/users"));
    arguments.insert("vault_auth_key".to_string(), json!("gh-token"));
    arguments.insert("reason".to_string(), json!("live failure path"));
    let options = RunOptions {
        max_tokens: 0,
        output_directory: None,
        timeout: Some(3.0),
        transport: None,
        provider: "",
        model: "",
    };
    let error = run(&arguments, &VaultStore::new(&vault_path), &options)
        .expect_err("connection to port 1 must fail");
    assert!(
        error.reason == "connection_failed" || error.reason == "timeout",
        "unexpected reason: {}",
        error.to_dict()
    );
    let serialized = serde_json::to_string(&error.to_dict()).unwrap();
    assert!(!serialized.contains("ghp_live_secret_value"));
}

#[test]
fn default_vault_path_sits_beside_the_database() {
    let db = Path::new("C:/work/app/monitor_tasks.db");
    assert_eq!(
        default_vault_path(Some(db)),
        Path::new("C:/work/app").join("data").join("vault.json")
    );
    let fallback = default_vault_path(None);
    let expected = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join("ngy-py-agent")
        .join("data")
        .join("vault.json");
    assert_eq!(fallback, expected);
}
