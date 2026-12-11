//! The "always allow" approvals the permission gate remembers, read the way
//! `agent/tools/permission_rules.py` reads them.
//!
//! A rule is one tool plus one **exact** target, and the file is the whole state:
//! `data/permission_rules.json` (`PERMISSION_RULES_CONFIG` moves it). A missing or
//! unparseable file means "no rules" — the gate asks again rather than allowing —
//! so this reader degrades to an empty list on purpose, not by accident.
//!
//! Only two endpoints write this file, and both rewrite it whole: no rule is ever
//! edited in place, because the pair `(tool, target)` is the identity. Adding a pair
//! that is already there is not an error — it answers with the entry that is already
//! in the file, timestamp included.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::{expand_user, str_or_empty};

/// Environment variable that moves the rule file, spelled as the source spells it.
pub const RULE_FILE_ENV: &str = "PERMISSION_RULES_CONFIG";
/// `DEFAULT_RULE_PATH` from the source, relative to the repository root.
pub const DEFAULT_RULE_PATH: &str = "data/permission_rules.json";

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

/// The file plus what was in it. `present` separates the two reasons the list can
/// be empty — "no approvals yet" and "no file at all" — which the page says out
/// loud because the second one is not the same promise.
#[derive(Debug, Clone)]
pub struct PermissionRules {
    pub path: PathBuf,
    pub rules: Vec<PermissionRule>,
    pub present: bool,
}

impl PermissionRules {
    pub fn posix_path(&self) -> String {
        crate::posix(&self.path)
    }
}

/// Where the rule file lives: `PERMISSION_RULES_CONFIG` when it is set, else
/// `<root>/data/permission_rules.json`. `root` is the directory the source app
/// calls `ROOT_DIR` — the one holding `monitor_tasks.db`.
pub fn resolve_path(root: &Path) -> PathBuf {
    if let Ok(text) = std::env::var(RULE_FILE_ENV) {
        let text = text.trim();
        if !text.is_empty() {
            return expand_user(text);
        }
    }
    root.join(DEFAULT_RULE_PATH)
}

/// Read a rule file. `io::Error` and a parse error both land on "no rules", the
/// same way `_read()` swallows `OSError` and `ValueError`.
pub fn load(path: impl Into<PathBuf>) -> PermissionRules {
    let path = path.into();
    let present = path.is_file();
    let rules = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|payload| parse(&payload))
        .unwrap_or_default();
    PermissionRules {
        path,
        rules,
        present,
    }
}

/// `_read()` over an already-parsed payload: a bare list or `{"rules": [...]}`, and
/// the per-entry filter (`tool` is `str(... or "").strip()`, `target` is
/// `str(... or "")`, both must be non-empty).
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
    /// `Could not write the permission rule file.` — the file refused the write.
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
            PermissionRuleError::Store => "Could not write the permission rule file.".to_string(),
        }
    }
}

/// `POST /api/admin/permission-rules`: one tool plus one exact target.
///
/// `tool` is stripped by the store, `target` is not — the target is the string the
/// dialog showed, and a leading space is part of it. A `tool` of spaces passes the
/// schema (`min_length=1`) and then fails `add()`, which is why that case is a 500
/// and not a 422; the fixture records it.
pub fn add(
    path: impl AsRef<Path>,
    tool: &str,
    target: &str,
) -> Result<PermissionRule, PermissionRuleError> {
    if tool.is_empty() {
        return Err(PermissionRuleError::Invalid("tool"));
    }
    if target.is_empty() {
        return Err(PermissionRuleError::Invalid("target"));
    }

    let path = path.as_ref();
    let tool = tool.trim();
    if tool.is_empty() || target.is_empty() {
        return Err(PermissionRuleError::Store);
    }

    let mut rules = load(path).rules;
    if let Some(existing) = rules
        .iter()
        .find(|rule| rule.tool == tool && rule.target == target)
    {
        // Already remembered: no write, and the entry keeps its first timestamp.
        return Ok(existing.clone());
    }
    let rule = PermissionRule {
        tool: tool.to_string(),
        target: target.to_string(),
        kind: String::new(),
        created_at: crate::write::now_utc_iso(),
    };
    rules.push(rule.clone());
    write_rules(path, &rules)?;
    Ok(rule)
}

/// `DELETE /api/admin/permission-rules?tool=…&target=…`.
///
/// The query parameters are `min_length=1` and are **not** stripped, so a rule is
/// removed only by the exact pair it was stored under.
pub fn remove(path: impl AsRef<Path>, tool: &str, target: &str) -> Result<(), PermissionRuleError> {
    if tool.is_empty() {
        return Err(PermissionRuleError::Invalid("tool"));
    }
    if target.is_empty() {
        return Err(PermissionRuleError::Invalid("target"));
    }

    let path = path.as_ref();
    let rules = load(path).rules;
    let kept: Vec<PermissionRule> = rules
        .iter()
        .filter(|rule| !(rule.tool == tool && rule.target == target))
        .cloned()
        .collect();
    if kept.len() == rules.len() {
        return Err(PermissionRuleError::NotFound);
    }
    write_rules(path, &kept)
}

/// Rewrite the whole file from the rules in hand. Losing the write is a 500 and not
/// a silent success: the page asked for a standing approval it would not get.
fn write_rules(path: &Path, rules: &[PermissionRule]) -> Result<(), PermissionRuleError> {
    let payload: Vec<serde_json::Value> = rules
        .iter()
        .map(|rule| serde_json::to_value(rule).expect("a permission rule serialises"))
        .collect();
    crate::write::replace_file(path, &crate::write::rules_body(&payload))
        .map_err(|_| PermissionRuleError::Store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../dao-rs/fixtures/policies.json");
        let text = std::fs::read_to_string(&path).expect("fixtures/policies.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// Every recorded file case: write the text, read it, compare the four fields.
    #[test]
    fn file_cases_match_python() {
        let fixture = fixture();
        let cases = fixture["permission"]["file_cases"]
            .as_array()
            .expect("permission.file_cases");
        for case in cases {
            let label = case["label"].as_str().unwrap_or("");
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("permission_rules.json");
            if let Some(text) = case["text"].as_str() {
                std::fs::write(&path, text).expect("write case file");
            }
            let got = load(&path);
            assert_eq!(
                got.present,
                case["present"].as_bool().unwrap_or(false),
                "{label}: present"
            );
            assert_eq!(
                serde_json::to_value(&got.rules).expect("serialises"),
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
