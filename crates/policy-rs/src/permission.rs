//! The "always allow" approvals the permission gate remembers: the shape and the
//! validation rules from `agent/tools/permission_rules.py`.
//!
//! A rule is one tool plus one **exact** target. Since ADR-205 the rules live in
//! the `permission_rules` table and `dao-rs` owns both reads and writes; the old
//! `data/permission_rules.json` is no longer part of the runtime (ADR-263).

use serde::Serialize;
use serde_json::Value;

use crate::str_or_empty;

/// One remembered approval, with the four fields `to_payload()` always emits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PermissionRule {
    pub tool: String,
    /// Not stripped: the target is the exact string the dialog showed, and a
    /// leading space is part of the path or command it approved.
    pub target: String,
    /// `write` / `exec` / whatever the gate recorded; empty for the rows an older
    /// version wrote.
    pub kind: String,
    pub created_at: String,
}

/// `_read()`'s payload shape: a bare list or `{"rules": [...]}`, and
/// the per-entry filter (`tool` is `str(... or "").strip()`, `target` is
/// `str(... or "")`, both must be non-empty). Kept for the fixture evidence and
/// for tests that seed the table from the old payload shape; the runtime reads
/// typed rows from SQLite.
pub fn parse(payload: &Value) -> Vec<PermissionRule> {
    let items: Option<&Vec<Value>> = match payload {
        Value::Object(map) => match map.get("rules") {
            Some(Value::Array(items)) => Some(items),
            _ => None,
        },
        Value::Array(items) => Some(items),
        _ => None,
    };
    let Some(items) = items else {
        return Vec::new();
    };

    let mut rules = Vec::with_capacity(items.len());
    for item in items {
        let Value::Object(entry) = item else {
            continue;
        };
        let tool = str_or_empty(entry.get("tool")).trim().to_string();
        let target = str_or_empty(entry.get("target"));
        // A blank tool or an empty target cannot be matched against a call, and a
        // rule that matches nothing is not an approval.
        if tool.is_empty() || target.is_empty() {
            continue;
        }
        rules.push(PermissionRule {
            tool,
            target,
            kind: str_or_empty(entry.get("kind")),
            created_at: str_or_empty(entry.get("created_at")),
        });
    }
    rules
}

/// Why an add or a remove was refused, spelled as the three layers the source has:
/// the request schema (422), the route (404), and the store's own write (500).
///
/// There is no 409: a rule that already exists is not a conflict. `add()` answers
/// "the rule is in place afterwards", and the route then returns the entry that is
/// already in the file — so a repeated approval keeps its original `created_at`
/// instead of looking freshly granted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionRuleError {
    /// `PermissionRuleRequest` has `min_length=1` on both fields. The message the
    /// framework would print is English prose about the schema; the field name is
    /// the part a page can act on.
    Invalid(&'static str),
    /// `No such permission rule.` — the remove targeted nothing.
    NotFound,
    /// The database refused the write.
    Store,
}

impl PermissionRuleError {
    /// The status the source route would answer with.
    pub fn status(&self) -> u16 {
        match self {
            PermissionRuleError::Invalid(_) => 422,
            PermissionRuleError::NotFound => 404,
            PermissionRuleError::Store => 500,
        }
    }

    /// The sentence a page shows. 400/404/500 are the route's own words; the 422
    /// names the field, because the framework's wording does not survive the port.
    pub fn detail(&self) -> String {
        match self {
            PermissionRuleError::Invalid(field) => format!("字段 {field} 不能为空（422）"),
            PermissionRuleError::NotFound => "No such permission rule.".to_string(),
            PermissionRuleError::Store => "Could not write the permission rule.".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn fixture() -> Value {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dao-rs/fixtures/policies.json");
        let text = std::fs::read_to_string(&path).expect("fixtures/policies.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// Every recorded payload case: parse the text, compare the four fields.
    #[test]
    fn payload_cases_match_python() {
        let fixture = fixture();
        let cases = fixture["permission"]["payload_cases"]
            .as_array()
            .expect("permission.payload_cases");
        for case in cases {
            let label = case["label"].as_str().unwrap_or("");
            let got = case["text"]
                .as_str()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .map(|payload| parse(&payload))
                .unwrap_or_default();
            assert_eq!(
                serde_json::to_value(&got).expect("serialises"),
                case["rules"],
                "{label}: rules"
            );
        }
    }

    /// The `or ""` fallbacks as values, not as prose: 0 / false / null drop the
    /// row, a number survives as its `str()`, and `target` keeps its spaces.
    #[test]
    fn entry_filter_matches_python_shapes() {
        let got = parse(&json!({
            "rules": [
                {"tool": 0, "target": "x"},
                {"tool": false, "target": "x"},
                {"tool": "  ", "target": "x"},
                {"tool": "t", "target": "  padded  "},
                {"tool": true, "target": "y"},
                {"tool": 123, "target": 456},
                {"tool": "t2"},
            ]
        }));
        assert_eq!(
            got,
            vec![
                PermissionRule {
                    tool: "t".into(),
                    target: "  padded  ".into(),
                    kind: String::new(),
                    created_at: String::new(),
                },
                PermissionRule {
                    tool: "True".into(),
                    target: "y".into(),
                    kind: String::new(),
                    created_at: String::new(),
                },
                PermissionRule {
                    tool: "123".into(),
                    target: "456".into(),
                    kind: String::new(),
                    created_at: String::new(),
                },
            ]
        );
    }
}
