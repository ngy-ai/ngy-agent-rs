//! The whitelist and blacklist writes, replayed against the SQLite tables from the
//! same 43 cases that pinned the JSON files (ADR-205).
//!
//! `crates/policy-rs/fixtures/policy_write.json` was generated from the real
//! FastAPI routes; its `seed` is the old JSON text and its `rules` / `deny_rules`
//! are what a fresh store read back after the request. The database version seeds
//! the tables through the same payload parsers, runs the same write and compares
//! the status, response, detail and read-back rules. The recorded `file_text` is
//! the one field not compared: the files are no longer written or read.

use super::*;
use policy_rs::deny;
use policy_rs::deny::{DenyRuleDraft, DenyRuleError};
use serde_json::{Value, json};
use std::path::PathBuf;

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../crates/policy-rs/fixtures/policy_write.json");
    let text = std::fs::read_to_string(&path).expect("policy_write.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(
        "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL,
                                updated_at TEXT NOT NULL);",
    )
    .expect("settings schema");
    let store = Store { conn, path: None };
    store.ensure_policy_tables().expect("policy tables");
    store
}

/// Seed the tables from the case's old JSON payload, using the same parsers the
/// one-time import used. The files themselves are never created or read.
fn seed(store: &Store, case: &Value) {
    let Some(text) = case["seed"].as_str() else {
        return;
    };
    let Ok(payload) = serde_json::from_str::<Value>(text) else {
        return;
    };
    if case["kind"] == "permission" {
        for rule in policy_rs::permission::parse(&payload) {
            store
                .conn
                .execute(
                    "INSERT OR IGNORE INTO permission_rules (tool, target, kind, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![rule.tool, rule.target, rule.kind, rule.created_at],
                )
                .expect("seed permission rule");
        }
        return;
    }
    let (rules, _) = deny::parse_rules(&payload);
    for rule in rules {
        let (tool_match, tool_value) = match &rule.tool {
            deny::MatchSpec::Fixed(value) => ("fixed", value.as_str()),
            deny::MatchSpec::Regex(pattern) => ("regex", pattern.as_str()),
        };
        let args = Value::Array(rule.args.iter().map(|arg| arg.to_value()).collect());
        store
            .conn
            .execute(
                "INSERT OR IGNORE INTO deny_rules (id, tool_match, tool_value, args, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    rule.id,
                    tool_match,
                    tool_value,
                    args.to_string(),
                    rule.reason
                ],
            )
            .expect("seed deny rule");
    }
}

/// Compare a 400/404 sentence. A broken regex is compared up to the point where the
/// two regex engines start wording the failure differently; see the generator.
fn assert_detail(got: &str, case: &Value) {
    if case["detail_exact"].as_bool().unwrap_or(true) {
        assert_eq!(got, case["detail"].as_str().unwrap_or(""), "detail");
        return;
    }
    let prefix = case["detail_prefix"].as_str().unwrap_or("");
    assert!(
        got.starts_with(prefix),
        "detail {got:?} does not start with {prefix:?}"
    );
}

#[test]
fn permission_writes_match_the_source_route() {
    let fixture = fixture();
    for case in fixture["cases"].as_array().expect("cases") {
        if case["kind"] != "permission" {
            continue;
        }
        let label = case["label"].as_str().unwrap_or("");
        let store = store();
        seed(&store, case);

        let status;
        let mut got: Option<Value> = None;
        let mut error_text = String::new();
        // A stamp this run invents cannot equal the one the fixture recorded; the
        // generator replaced its own with `<now>`, so this side does the same.
        let mut created_marker: Option<String> = None;
        match case["action"].as_str() {
            Some("add") => {
                let body = &case["body"];
                let tool = body["tool"].as_str().unwrap_or("");
                let target = body["target"].as_str().unwrap_or("");
                let existed = store
                    .list_permission_rules()
                    .expect("list")
                    .iter()
                    .any(|rule| rule.tool == tool.trim() && rule.target == target);
                match store.add_permission_rule(tool, target) {
                    Ok(rule) => {
                        status = 200;
                        if !existed {
                            created_marker = Some(rule.created_at.clone());
                        }
                        got = Some(serde_json::to_value(&rule).expect("rule serialises"));
                    }
                    Err(error) => {
                        status = error.status();
                        error_text = error.detail();
                    }
                }
            }
            Some("remove") => {
                let query = &case["query"];
                let tool = query["tool"].as_str().unwrap_or("");
                let target = query["target"].as_str().unwrap_or("");
                match store.remove_permission_rule(tool, target) {
                    Ok(()) => {
                        status = 200;
                        got = Some(json!({"removed": true, "tool": tool, "target": target}));
                    }
                    Err(error) => {
                        status = error.status();
                        error_text = error.detail();
                    }
                }
            }
            other => panic!("{label}: unknown action {other:?}"),
        }

        assert_eq!(
            status,
            case["status"].as_u64().expect("status") as u16,
            "{label}: status"
        );
        if status == 200 {
            let mut got = got.clone().expect("response");
            if created_marker.is_some() {
                got["created_at"] = json!("<now>");
            }
            assert_eq!(Some(&got), Some(&case["response"]), "{label}: response");
        } else if status == 500 {
            // ADR-205: the target is the database, so the sentence no longer says "file".
            assert_eq!(
                error_text, "Could not write the permission rule.",
                "{label}: detail"
            );
        } else if status != 422 {
            assert_detail(&error_text, case);
        }

        let rules: Vec<Value> = store
            .list_permission_rules()
            .expect("list")
            .iter()
            .map(|rule| {
                let mut value = serde_json::to_value(rule).expect("rule serialises");
                if created_marker.as_deref() == Some(&rule.created_at) {
                    value["created_at"] = json!("<now>");
                }
                value
            })
            .collect();
        assert_eq!(
            Value::Array(rules),
            case["rules"],
            "{label}: rules read back"
        );
    }
}

/// `DenyRuleItem` from `commons/schemas/permissions.py`: unlike the file payload, it
/// always carries `args` and `reason`.
fn response_value(rule: &policy_rs::deny::DenyRule) -> Value {
    let mut value = rule.to_value();
    let object = value.as_object_mut().expect("a rule is an object");
    object.entry("args").or_insert(json!([]));
    object.entry("reason").or_insert(json!(""));
    value
}

/// The flat form the page posts, rebuilt from the request body the fixture recorded.
fn draft_of(case: &Value) -> DenyRuleDraft {
    let body = &case["body"];
    DenyRuleDraft {
        id: body["id"].as_str().unwrap_or("").to_string(),
        tool: body["tool"].as_str().unwrap_or("").to_string(),
        tool_match: body["tool_match"].as_str().unwrap_or("").to_string(),
        args: body["args"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| policy_rs::deny::DenyArgumentDraft {
                        field: item["field"].as_str().unwrap_or("").to_string(),
                        match_kind: item["match"].as_str().unwrap_or("").to_string(),
                        value: item["value"].as_str().unwrap_or("").to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        reason: body["reason"].as_str().unwrap_or("").to_string(),
    }
}

#[test]
fn deny_writes_match_the_source_route() {
    let fixture = fixture();
    for case in fixture["cases"].as_array().expect("cases") {
        if case["kind"] != "deny" {
            continue;
        }
        let label = case["label"].as_str().unwrap_or("");
        let store = store();
        seed(&store, case);

        let status;
        let mut got: Option<Value> = None;
        let mut error_text = String::new();
        // An invented id is random on both sides, so only its shape is compared.
        let mut generated_id: Option<String> = None;
        match case["action"].as_str() {
            Some("add") => match deny::build_rule(&draft_of(case)) {
                Ok(rule) => {
                    if case["id_generated"].as_bool().unwrap_or(false) {
                        let id = rule.id.clone();
                        assert!(
                            id.len() == 11
                                && id.starts_with("ui-")
                                && id[3..].chars().all(|c| c.is_ascii_hexdigit()),
                            "{label}: generated id {id:?} is not ui-<8 hex>"
                        );
                        generated_id = Some(id);
                    }
                    match store.add_deny_rule(&rule) {
                        Ok(()) => {
                            status = 200;
                            got = Some(response_value(&rule));
                        }
                        Err(error) => {
                            status = error.status();
                            error_text = error.detail();
                        }
                    }
                }
                Err(error) => {
                    status = error.status();
                    error_text = error.detail();
                }
            },
            Some("remove") => {
                // A missing query parameter never reaches the store, so the schema's
                // 422 is reproduced here instead of inside `remove_deny_rule`.
                match case["query"].get("id").and_then(Value::as_str) {
                    Some(id) => match store.remove_deny_rule(id) {
                        Ok(()) => {
                            status = 200;
                            got = Some(json!({"removed": true, "id": id}));
                        }
                        Err(error) => {
                            status = error.status();
                            error_text = error.detail();
                        }
                    },
                    None => {
                        status = 422;
                    }
                }
            }
            other => panic!("{label}: unknown action {other:?}"),
        }

        assert_eq!(
            status,
            case["status"].as_u64().expect("status") as u16,
            "{label}: status"
        );
        if status == 200 {
            let mut got = got.clone().expect("response");
            if case["id_generated"].as_bool().unwrap_or(false) {
                got["id"] = json!("<generated>");
            }
            assert_eq!(Some(&got), Some(&case["response"]), "{label}: response");
        } else if status == 500 {
            // ADR-205: the target is the database, so the sentence no longer says "file".
            assert_eq!(
                error_text, "Could not write the deny-list rule.",
                "{label}: detail"
            );
        } else if status != 422 {
            assert_detail(&error_text, case);
        }

        let (loaded, _problems) = store.list_deny_rules().expect("list");
        let rules: Vec<Value> = loaded
            .iter()
            .map(|rule| {
                let mut value = rule.to_value();
                if generated_id.as_deref() == Some(&rule.id) {
                    value["id"] = json!("<generated>");
                }
                value
            })
            .collect();
        assert_eq!(
            Value::Array(rules),
            case["deny_rules"],
            "{label}: rules read back"
        );
    }
}

/// The 400 text is the parser's own words, so the page and the task agree about why
/// a rule was refused. Spot-checked outside the fixture because it is the sentence an
/// operator reads back, not a recorded answer.
#[test]
fn rejections_speak_the_routes_language() {
    let draft = DenyRuleDraft {
        tool: "exec_command".to_string(),
        tool_match: "glob".to_string(),
        ..DenyRuleDraft::default()
    };
    let error = deny::build_rule(&draft).expect_err("glob is not a match kind");
    assert_eq!(
        error.detail(),
        "tool: unknown match kind 'glob'. Use one of: fixed, regex."
    );

    let empty = DenyRuleDraft::default();
    assert_eq!(deny::build_rule(&empty).unwrap_err().status(), 422);

    // A rule that only half-parses must not reach the store.
    let mut broken = DenyRuleDraft {
        tool: "exec_command".to_string(),
        ..DenyRuleDraft::default()
    };
    broken.args.push(policy_rs::deny::DenyArgumentDraft {
        field: "command".to_string(),
        match_kind: "regex".to_string(),
        value: "((".to_string(),
    });
    let error = deny::build_rule(&broken).unwrap_err();
    assert_eq!(error.status(), 400);
    assert!(matches!(error, DenyRuleError::Rejected(_)));
}
