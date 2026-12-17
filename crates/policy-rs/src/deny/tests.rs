//! The rule file's tests: parsing, adding, removing, and the exact bytes written.
//!
//! Split out of deny.rs by the size rule; the module itself is unchanged.

use super::*;
use serde_json::json;

fn fixture() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dao-rs/fixtures/policies.json");
    let text = std::fs::read_to_string(&path).expect("fixtures/policies.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn compare_problems(got: &[String], case: &Value, label: &str, path: Option<&str>) {
    let expected: Vec<String> = case["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|problem| problem.as_str().unwrap_or("").to_string())
        .map(|problem| match path {
            Some(path) => problem.replace("<path>", path),
            None => problem,
        })
        .collect();
    if case["exact"].as_bool().unwrap_or(true) {
        assert_eq!(got, expected.as_slice(), "{label}: problems");
        return;
    }
    let prefixes: Vec<String> = case["problem_prefixes"]
        .as_array()
        .expect("problem_prefixes")
        .iter()
        .map(|prefix| {
            let prefix = prefix.as_str().unwrap_or("").to_string();
            match path {
                Some(path) => prefix.replace("<path>", path),
                None => prefix,
            }
        })
        .collect();
    assert_eq!(got.len(), prefixes.len(), "{label}: problem count");
    for (index, (problem, prefix)) in got.iter().zip(prefixes.iter()).enumerate() {
        assert!(
            problem.starts_with(prefix),
            "{label}: problem {index} — {problem:?} does not start with {prefix:?}"
        );
    }
}

#[test]
fn file_cases_match_python() {
    let fixture = fixture();
    for case in fixture["deny"]["file_cases"].as_array().expect("file_cases") {
        let label = case["label"].as_str().unwrap_or("");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("tool_denylist.json");
        if let Some(text) = case["text"].as_str() {
            std::fs::write(&path, text).expect("write case file");
        }
        let got = load(&path);
        assert_eq!(
            got.present,
            case["present"].as_bool().unwrap_or(false),
            "{label}: present"
        );
        let rules: Vec<Value> = got.rules.iter().map(DenyRule::to_value).collect();
        assert_eq!(Value::Array(rules), case["rules"], "{label}: rules");
        compare_problems(
            &got.problems,
            case,
            label,
            Some(&posix(&path)),
        );
    }
}

#[test]
fn parse_cases_match_python() {
    let fixture = fixture();
    for case in fixture["deny"]["parse_cases"].as_array().expect("parse_cases") {
        let label = case["label"].as_str().unwrap_or("");
        let (rules, problems) = parse_rules(&case["payload"]);
        let rules: Vec<Value> = rules.iter().map(DenyRule::to_value).collect();
        assert_eq!(Value::Array(rules), case["rules"], "{label}: rules");
        compare_problems(&problems, case, label, None);
    }
}

/// `specLabel`: a regex is shown between slashes, a fixed value as itself.
#[test]
fn labels_read_like_the_page() {
    assert_eq!(MatchSpec::Fixed("rm -rf /".into()).label(), "rm -rf /");
    assert_eq!(MatchSpec::Regex("git\\s+push".into()).label(), "/git\\s+push/");
    assert!(MatchSpec::Regex("x".into()).is_regex());
    assert!(!MatchSpec::Fixed("x".into()).is_regex());
}

/// A rule written as a literal list or number keeps its JSON spelling, so the
/// page shows the same text the call would have carried.
#[test]
fn literals_keep_their_json_form() {
    let (rules, problems) = parse_rules(&json!([{
        "id": "r",
        "tool": "x",
        "args": {"numbers": [1, 2], "flag": true}
    }]));
    assert!(problems.is_empty(), "{problems:?}");
    let args: Vec<(String, String)> = rules[0]
        .args
        .iter()
        .map(|arg| (arg.field.clone(), arg.spec.text().to_string()))
        .collect();
    assert_eq!(
        args,
        vec![
            ("numbers".to_string(), "[1, 2]".to_string()),
            ("flag".to_string(), "true".to_string()),
        ]
    );
}

/// `null` is not one of the accepted literal types, so it is a mistake even
/// though "an empty value" would look close enough.
#[test]
fn a_null_literal_is_not_a_value() {
    let (rules, problems) = parse_rules(&json!([{"tool": "x", "args": {"nothing": null}}]));
    assert!(rules.is_empty());
    assert_eq!(
        problems,
        vec![
            "rules[0].args.nothing: expected a literal or an object with match/value/pattern"
                .to_string()
        ]
    );
}

/// `ToolDenyRule.matched_fields`: fixed and regex tool matchers, every argument
/// matcher must hold, and non-strings are compared in their Python JSON spelling.
#[test]
fn matching_follows_the_runtime_rule() {
    let (rules, problems) = parse_rules(&json!([
        {
            "id": "rm",
            "tool": "exec_command",
            "args": [
                {"field": "command", "match": "regex", "pattern": "rm\\s+-rf"},
                {"field": "timeout", "match": "fixed", "value": "30"}
            ]
        },
        {
            "id": "nested",
            "tool": {"match": "regex", "pattern": "^write_"},
            "args": [
                {"field": "meta.tags.-1", "match": "fixed", "value": "secret"},
                {"field": "flag", "match": "fixed", "value": "true"}
            ]
        }
    ]));
    assert!(problems.is_empty(), "{problems:?}");

    let hit: serde_json::Map<String, Value> = json!({
        "command": "sudo rm -rf /tmp/x",
        "timeout": 30
    })
    .as_object()
    .cloned()
    .expect("object");
    assert_eq!(
        rules[0].matched_fields("exec_command", &hit),
        Some(vec!["command".to_string(), "timeout".to_string()])
    );

    let wrong_tool: serde_json::Map<String, Value> = json!({"command": "rm -rf /"})
        .as_object()
        .cloned()
        .expect("object");
    assert_eq!(rules[0].matched_fields("write_file", &wrong_tool), None);

    let nested: serde_json::Map<String, Value> = json!({
        "meta": {"tags": ["a", "secret"]},
        "flag": true
    })
    .as_object()
    .cloned()
    .expect("object");
    assert_eq!(
        rules[1].matched_fields("write_file", &nested),
        Some(vec!["meta.tags.-1".to_string(), "flag".to_string()])
    );

    let missing: serde_json::Map<String, Value> = json!({"command": "rm -rf /"})
        .as_object()
        .cloned()
        .expect("object");
    assert_eq!(rules[0].matched_fields("exec_command", &missing), None);
}

/// A malformed regex can be present in a hand-edited database; it must fail
/// closed as "does not match" rather than panicking.
#[test]
fn a_broken_regex_does_not_match() {
    let spec = MatchSpec::Regex("(".to_string());
    assert!(!spec.matches("anything"));
}
