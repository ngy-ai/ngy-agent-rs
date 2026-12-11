//! The write half of both policy files, against what the Python routes left behind.
//!
//! One case is one request. The fixture records the status, the response (or the
//! 400 sentence), the file **as bytes**, and the rules a fresh store reads back. The
//! file bytes are the interesting assertion: `ToolDenyList._write` and
//! `PermissionRuleStore._write` both spell `json.dumps(..., indent=2,
//! ensure_ascii=False)`, so a formatting difference is a real difference — a rule
//! rewritten by this port would otherwise show up as a diff in the user's own
//! `data/*.json` the first time they touch the page.

use std::path::{Path, PathBuf};

use policy_rs::deny::{DenyRuleDraft, DenyRuleError};
use policy_rs::{deny, permission};
use serde_json::{json, Value};

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/policy_write.json");
    let text = std::fs::read_to_string(&path).expect("fixtures/policy_write.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// Seed the file the case asked for, or leave the directory empty ("no file").
fn seed(dir: &Path, name: &str, case: &Value) -> PathBuf {
    let path = dir.join(name);
    if let Some(text) = case["seed"].as_str() {
        std::fs::write(&path, text).expect("write seed");
    }
    path
}

fn file_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Compare a 400/404/500 sentence. A broken regex is compared up to the point where
/// the two engines start wording the failure differently; see the generator.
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

/// `problems` can name a path and can quote the JSON engine; both differ here.
fn assert_problems(got: &[String], case: &Value, path: &Path) {
    let expected: Vec<String> = case["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|item| item.as_str().unwrap_or("").replace("<path>", &policy_rs::posix(path)))
        .collect();
    assert_eq!(got.len(), expected.len(), "problem count");
    for (problem, want) in got.iter().zip(expected.iter()) {
        let prefix = match want.find("Expecting value") {
            Some(index) => &want[..index],
            None => want.as_str(),
        };
        assert!(
            problem.starts_with(prefix),
            "problem {problem:?} does not start with {prefix:?}"
        );
    }
}

#[test]
fn permission_writes_match_python() {
    let fixture = fixture();
    for case in fixture["cases"].as_array().expect("cases") {
        if case["kind"] != "permission" {
            continue;
        }
        let label = case["label"].as_str().unwrap_or("");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = seed(dir.path(), "permission_rules.json", case);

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
                let existed = permission::load(&path)
                    .rules
                    .iter()
                    .any(|rule| rule.tool == tool.trim() && rule.target == target);
                match permission::add(&path, tool, target) {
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
                match permission::remove(&path, tool, target) {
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

        assert_eq!(status, case["status"].as_u64().expect("status") as u16, "{label}: status");
        if status == 200 {
            let mut got = got.clone().expect("response");
            if created_marker.is_some() {
                got["created_at"] = json!("<now>");
            }
            assert_eq!(Some(&got), Some(&case["response"]), "{label}: response");
        } else if status != 422 {
            assert_detail(&error_text, case);
        }

        // Compare the file with the timestamps the same way the response was.
        let mut text = file_text(&path);
        if let (Some(marker), Some(text_now)) = (&created_marker, text.as_mut()) {
            *text_now = text_now.replace(marker, "<now>");
        }
        assert_eq!(
            text,
            case["file_text"].as_str().map(str::to_string),
            "{label}: file text"
        );
        let rules: Vec<Value> = permission::load(&path)
            .rules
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

/// `DenyRuleItem` from `commons/schemas/permissions.py`, which is what the route
/// answers with: unlike the file payload, it always carries `args` and `reason`.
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
fn deny_writes_match_python() {
    let fixture = fixture();
    for case in fixture["cases"].as_array().expect("cases") {
        if case["kind"] != "deny" {
            continue;
        }
        let label = case["label"].as_str().unwrap_or("");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = seed(dir.path(), "tool_denylist.json", case);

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
                    match deny::add(&path, &rule) {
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
                // 422 is reproduced here instead of inside `remove`.
                match case["query"].get("id").and_then(Value::as_str) {
                    Some(id) => match deny::remove(&path, id) {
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

        assert_eq!(status, case["status"].as_u64().expect("status") as u16, "{label}: status");
        if status == 200 {
            let mut got = got.clone().expect("response");
            if case["id_generated"].as_bool().unwrap_or(false) {
                got["id"] = json!("<generated>");
            }
            assert_eq!(Some(&got), Some(&case["response"]), "{label}: response");
        } else if status != 422 {
            assert_detail(&error_text, case);
        }

        let mut text = file_text(&path);
        if let (Some(id), Some(text_now)) = (&generated_id, text.as_mut()) {
            *text_now = text_now.replace(id, "<generated>");
        }
        assert_eq!(
            text,
            case["file_text"].as_str().map(str::to_string),
            "{label}: file text"
        );
        let loaded = deny::load(&path);
        let rules: Vec<Value> = loaded
            .rules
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
        match case["problems"].as_array() {
            Some(problems) if problems.is_empty() => {
                assert!(loaded.problems.is_empty(), "{label}: problems");
            }
            Some(_) => assert_problems(&loaded.problems, case, &path),
            None => {}
        }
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

    // A rule that only half-parses must not land in the file.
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
