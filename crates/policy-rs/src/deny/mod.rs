//! The hard deny-list: tool calls that never run and never ask. The rule shape,
//! parser and validation come from `agent/tools/denylist.py`; the rules used to
//! live in `data/tool_denylist.json` (`TOOL_DENYLIST_CONFIG` moved it) and, since
//! ADR-205, live in the `deny_rules` table owned by `dao-rs`.
//!
//! A rule is a **tool matcher** plus zero or more **argument matchers**, all of
//! which must hold. Both sides are either `fixed` (the whole value equals the text)
//! or `regex` (`re.search`, so a substring pattern is enough). Non-string values
//! match their JSON form, which is how the value appears in the call the model sent.
//! [`DenyRule::matched_fields`] is the runtime form of the same rule.
//!
//! Two properties the source is careful about, and this reader keeps:
//!
//! * a missing or unreadable file means **no rules** — nothing here can widen
//!   access, only withhold it, so degradation is safe;
//! * a rule that half-parses is **dropped whole** and reported through
//!   [`DenyList::problems`], because a malformed rule that kept matching would
//!   deny calls the user never wrote down.
//!
//! This module still reads the legacy file because the first launch after the move
//! imports it once; the parsed rules are what the database receives, so a rule the
//! reader drops is not imported.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::{expand_user, posix, str_or_empty, truthy};

/// Environment variable that moves the rule file.
pub const DENYLIST_ENV: &str = "TOOL_DENYLIST_CONFIG";
/// `DEFAULT_DENYLIST_PATH` from the source, relative to the repository root.
pub const DEFAULT_DENYLIST_PATH: &str = "data/tool_denylist.json";
pub const MATCH_FIXED: &str = "fixed";
pub const MATCH_REGEX: &str = "regex";

/// One value matcher: an exact string or a regular expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchSpec {
    Fixed(String),
    Regex(String),
}

impl MatchSpec {
    /// The text the matcher compares against, as the file spells it.
    pub fn text(&self) -> &str {
        match self {
            MatchSpec::Fixed(text) | MatchSpec::Regex(text) => text,
        }
    }

    pub fn is_regex(&self) -> bool {
        matches!(self, MatchSpec::Regex(_))
    }

    /// `specLabel` from `DenyListManager.jsx`: a regex is shown between slashes, a
    /// fixed value as itself — which is also how the file distinguishes them.
    pub fn label(&self) -> String {
        match self {
            MatchSpec::Fixed(text) => text.clone(),
            MatchSpec::Regex(pattern) => format!("/{pattern}/"),
        }
    }

    /// `to_payload()`: `{"match": "fixed", "value": ...}` or
    /// `{"match": "regex", "pattern": ...}`.
    pub fn to_value(&self) -> Value {
        match self {
            MatchSpec::Fixed(text) => serde_json::json!({ "match": MATCH_FIXED, "value": text }),
            MatchSpec::Regex(pattern) => {
                serde_json::json!({ "match": MATCH_REGEX, "pattern": pattern })
            }
        }
    }

    /// `MatchSpec.matches`: fixed compares the whole string; regex uses
    /// `re.search`, so a substring pattern is enough.
    pub fn matches(&self, value: &str) -> bool {
        match self {
            MatchSpec::Fixed(text) => value == text,
            MatchSpec::Regex(pattern) => fancy_regex::Regex::new(pattern)
                .ok()
                .and_then(|regex| regex.is_match(value).ok())
                .unwrap_or(false),
        }
    }
}

/// One argument that must exist and match; a missing argument never matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgumentMatcher {
    pub field: String,
    pub spec: MatchSpec,
}

impl ArgumentMatcher {
    /// `to_payload()`: `{"field": ..., **spec}` — the field comes first, because that
    /// is the order the source's dict literal produces and the order a rewritten file
    /// therefore has.
    pub fn to_value(&self) -> Value {
        let mut payload = serde_json::Map::new();
        payload.insert("field".to_string(), Value::String(self.field.clone()));
        let spec = match self.spec.to_value() {
            Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        payload.extend(spec);
        Value::Object(payload)
    }

    /// `ArgumentMatcher.matches`: the field must exist and its text must match.
    pub fn matches(&self, arguments: &Map<String, Value>) -> bool {
        lookup_argument(arguments, &self.field)
            .is_some_and(|value| self.spec.matches(&as_text(value)))
    }
}

/// A tool matcher plus argument matchers that must **all** hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DenyRule {
    pub id: String,
    pub tool: MatchSpec,
    pub args: Vec<ArgumentMatcher>,
    pub reason: String,
}

impl DenyRule {
    /// `to_payload()`: `args` only when there are any, `reason` only when set.
    pub fn to_value(&self) -> Value {
        let mut payload = serde_json::Map::new();
        payload.insert("id".to_string(), Value::String(self.id.clone()));
        payload.insert("tool".to_string(), self.tool.to_value());
        if !self.args.is_empty() {
            payload.insert(
                "args".to_string(),
                Value::Array(self.args.iter().map(ArgumentMatcher::to_value).collect()),
            );
        }
        if !self.reason.is_empty() {
            payload.insert("reason".to_string(), Value::String(self.reason.clone()));
        }
        Value::Object(payload)
    }

    /// `ToolDenyRule.matched_fields`: `None` when any part of the rule does not
    /// match; otherwise the argument fields that matched, in rule order.
    pub fn matched_fields(
        &self,
        tool: &str,
        arguments: &Map<String, Value>,
    ) -> Option<Vec<String>> {
        if !self.tool.matches(tool) {
            return None;
        }
        let mut fields = Vec::with_capacity(self.args.len());
        for matcher in &self.args {
            if !matcher.matches(arguments) {
                return None;
            }
            fields.push(matcher.field.clone());
        }
        Some(fields)
    }
}

/// Python `_lookup`: `a.b` follows objects, and numeric segments index lists
/// (including negative indexes, as Python does). A missing path is `None`.
fn lookup_argument<'a>(arguments: &'a Map<String, Value>, field: &str) -> Option<&'a Value> {
    let mut parts = field.split('.');
    let first = parts.next()?;
    let mut current = arguments.get(first)?;
    for part in parts {
        current = match current {
            Value::Object(map) => map.get(part)?,
            Value::Array(items) => {
                let index: isize = part.parse().ok()?;
                let len = items.len() as isize;
                let resolved = if index < 0 { len + index } else { index };
                if resolved < 0 || resolved >= len {
                    return None;
                }
                items.get(resolved as usize)?
            }
            _ => return None,
        };
    }
    Some(current)
}

/// The file plus what was in it. `problems` are the rules that were dropped and
/// why — the page shows them, because a rule the user thinks is enforced but which
/// the task silently ignores is worse than no rule.
#[derive(Debug, Clone)]
pub struct DenyList {
    pub path: PathBuf,
    pub rules: Vec<DenyRule>,
    pub problems: Vec<String>,
    pub present: bool,
}

impl DenyList {
    pub fn posix_path(&self) -> String {
        posix(&self.path)
    }
}

/// Where the deny-list lives: `TOOL_DENYLIST_CONFIG` when set, else
/// `<root>/data/tool_denylist.json`.
pub fn resolve_path(root: &Path) -> PathBuf {
    if let Ok(text) = std::env::var(DENYLIST_ENV) {
        let text = text.trim();
        if !text.is_empty() {
            return expand_user(text);
        }
    }
    root.join(DEFAULT_DENYLIST_PATH)
}

/// Read a deny-list file. A file that is not there yields no rules and no
/// problems, exactly as `_load()` treats a failed `stat`.
pub fn load(path: impl Into<PathBuf>) -> DenyList {
    let path = path.into();
    let present = path.is_file();
    let mut rules = Vec::new();
    let mut problems = Vec::new();
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(payload) => {
                let (parsed, found) = parse_rules(&payload);
                rules = parsed;
                problems = found;
            }
            // Python reports `JSONDecodeError` here; the message differs, the fact
            // does not. See ADR-023.
            Err(error) => problems.push(format!("{}: {error}", posix(&path))),
        },
        Err(error) => {
            if present {
                problems.push(format!("{}: {error}", posix(&path)));
            }
        }
    }
    DenyList {
        path,
        rules,
        problems,
        present,
    }
}

/// `parse_rules(payload)`: `{"rules": [...]}` or a bare list, into the rules that
/// parsed plus the problems of those that did not.
pub fn parse_rules(payload: &Value) -> (Vec<DenyRule>, Vec<String>) {
    let (items, place) = match payload {
        Value::Object(map) => (map.get("rules"), "rules"),
        other => (Some(other), "the deny-list"),
    };
    let Some(Value::Array(items)) = items else {
        return (Vec::new(), vec![format!("{place}: expected a list of rules")]);
    };

    let mut rules = Vec::new();
    let mut problems = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let (rule, found) = parse_rule(item, index);
        problems.extend(found);
        if let Some(rule) = rule {
            rules.push(rule);
        }
    }
    (rules, problems)
}

fn parse_rule(raw: &Value, index: usize) -> (Option<DenyRule>, Vec<String>) {
    let place = format!("rules[{index}]");
    let Value::Object(entry) = raw else {
        return (None, vec![format!("{place}: expected an object")]);
    };

    let missing = Value::Null;
    let tool = match parse_spec(entry.get("tool").unwrap_or(&missing), &format!("{place}.tool")) {
        Ok(spec) => spec,
        Err(problem) => return (None, vec![problem]),
    };

    // Partial rules are not kept: a rule whose arguments half-parsed would match a
    // different set of calls than the one that was written down.
    let (args, problems) = parse_arguments(entry.get("args"), &format!("{place}.args"));
    if !problems.is_empty() {
        return (None, problems);
    }

    let id = {
        let text = str_or_empty(entry.get("id")).trim().to_string();
        if text.is_empty() {
            format!("rule[{index}]")
        } else {
            text
        }
    };
    let reason = str_or_empty(entry.get("reason")).trim().to_string();
    (
        Some(DenyRule {
            id,
            tool,
            args,
            reason,
        }),
        Vec::new(),
    )
}

/// One matcher: a literal (fixed) or `{"match": ..., "value"/"pattern": ...}`.
///
/// A literal is written as the value it compares against, so a scalar or a list is
/// allowed and compared in its JSON form. An object is always a matcher, which is
/// why a *dict* argument value has to spell out `{"match": "fixed", "value": {...}}`.
fn parse_spec(raw: &Value, place: &str) -> Result<MatchSpec, String> {
    match raw {
        Value::Object(_) => parse_spec_object(raw, place),
        Value::String(_) | Value::Number(_) | Value::Bool(_) | Value::Array(_) => {
            let text = as_text(raw);
            if text.is_empty() {
                Err(format!("{place}: empty fixed value"))
            } else {
                Ok(MatchSpec::Fixed(text))
            }
        }
        _ => Err(format!(
            "{place}: expected a literal or an object with match/value/pattern"
        )),
    }
}

fn parse_spec_object(raw: &Value, place: &str) -> Result<MatchSpec, String> {
    let kind = match raw.get("match") {
        Some(value) if truthy(value) => pycompat::str_of(value).trim().to_lowercase(),
        _ => MATCH_FIXED.to_string(),
    };

    if kind == MATCH_FIXED {
        // A dict value cannot be a fixed target: an object in that position is
        // always the matcher form, so `{"value": {...}}` is a mistake, not a dict
        // to compare against.
        let text = raw
            .get("value")
            .filter(|value| !value.is_null() && !value.is_object());
        let Some(text) = text else {
            return Err(format!("{place}: a fixed match needs a value"));
        };
        let body = as_text(text);
        if body.is_empty() {
            return Err(format!("{place}: a fixed match needs a non-empty value"));
        }
        return Ok(MatchSpec::Fixed(body));
    }

    if kind == MATCH_REGEX {
        let Some(Value::String(pattern)) = raw.get("pattern") else {
            return Err(format!("{place}: a regex match needs a non-empty pattern"));
        };
        if pattern.is_empty() {
            return Err(format!("{place}: a regex match needs a non-empty pattern"));
        }
        // Python compiles the pattern here, so a broken one is dropped instead of
        // never matching. Same check, different engine — see ADR-023.
        if let Err(error) = fancy_regex::Regex::new(pattern) {
            return Err(format!(
                "{place}: invalid regex {}: {error}",
                pycompat::string_repr(pattern)
            ));
        }
        return Ok(MatchSpec::Regex(pattern.clone()));
    }

    Err(format!(
        "{place}: unsupported match kind {}",
        pycompat::string_repr(&kind)
    ))
}

/// `{"field": matcher}` or `[{"field": ..., ...matcher}]`.
///
/// The list form aborts on the first item without a field name, dropping the
/// values already collected — the same all-or-nothing the source has.
fn parse_arguments(raw: Option<&Value>, place: &str) -> (Vec<ArgumentMatcher>, Vec<String>) {
    let Some(raw) = raw.filter(|value| !value.is_null()) else {
        return (Vec::new(), Vec::new());
    };

    let pairs: Vec<(String, Value)> = match raw {
        Value::Object(map) => map
            .iter()
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect(),
        Value::Array(items) => {
            let mut pairs = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                let Value::Object(entry) = item else {
                    return (
                        Vec::new(),
                        vec![format!(
                            "{place}[{index}]: expected an object with a field name"
                        )],
                    );
                };
                let field = str_or_empty(entry.get("field")).trim().to_string();
                if field.is_empty() {
                    return (
                        Vec::new(),
                        vec![format!(
                            "{place}[{index}]: expected an object with a field name"
                        )],
                    );
                }
                let rest: serde_json::Map<String, Value> = entry
                    .iter()
                    .filter(|(key, _)| key.as_str() != "field")
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect();
                pairs.push((field, Value::Object(rest)));
            }
            pairs
        }
        _ => {
            return (
                Vec::new(),
                vec![format!("{place}: expected an object of argument matchers")],
            );
        }
    };

    let mut matchers = Vec::with_capacity(pairs.len());
    let mut problems = Vec::new();
    for (field, value) in pairs {
        let name = field.trim().to_string();
        if name.is_empty() {
            problems.push(format!("{place}: empty argument field name"));
            continue;
        }
        match parse_spec(&value, &format!("{place}.{name}")) {
            Ok(spec) => matchers.push(ArgumentMatcher { field: name, spec }),
            Err(problem) => problems.push(problem),
        }
    }
    (matchers, problems)
}

/// The text a matcher is applied to: a string as itself, everything else as its
/// JSON form (`json.dumps(..., ensure_ascii=False, sort_keys=True)`), which is how
/// the value also appears in the call the model sent.
fn as_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => pycompat::json_dumps_sorted(other),
    }
}

/// The flat form the management page posts: one tool matcher, zero or more argument
/// matchers, and a reason. Kept apart from [`DenyRule`] because a draft is what the
/// user typed and a rule is what the file can be trusted to enforce — the round trip
/// through [`parse_rules`] is what turns one into the other.
#[derive(Debug, Clone, Default)]
pub struct DenyRuleDraft {
    /// Empty means "invent one": the route names it `ui-<8 hex>`.
    pub id: String,
    pub tool: String,
    /// `fixed` or `regex`; empty reads as `fixed`, like the schema's default.
    pub tool_match: String,
    pub args: Vec<DenyArgumentDraft>,
    pub reason: String,
}

/// One argument condition as the page submits it: the field name, the matcher kind,
/// and the value or pattern in the same box (the form has one input for both).
#[derive(Debug, Clone, Default)]
pub struct DenyArgumentDraft {
    pub field: String,
    pub match_kind: String,
    pub value: String,
}

/// Why a deny-list add or remove was refused.
///
/// Four layers, four answers: the request schema (422, `min_length=1` on `tool` and
/// on every argument's `field`), the route's own validation (400 with a sentence the
/// page prints verbatim), the remove that found nothing (404), and the file refusing
/// the write (500). The 400 text is the interesting one: it is built by the same
/// `parse_rules` the running tasks read through, so a rule the page could write but
/// the task would ignore never gets in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DenyRuleError {
    Invalid(&'static str),
    Rejected(String),
    NotFound,
    Store,
}

impl DenyRuleError {
    pub fn status(&self) -> u16 {
        match self {
            DenyRuleError::Invalid(_) => 422,
            DenyRuleError::Rejected(_) => 400,
            DenyRuleError::NotFound => 404,
            DenyRuleError::Store => 500,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            DenyRuleError::Invalid(field) => format!("字段 {field} 不能为空（422）"),
            DenyRuleError::Rejected(text) => text.clone(),
            DenyRuleError::NotFound => "No such deny rule.".to_string(),
            DenyRuleError::Store => "Could not write the deny-list rule.".to_string(),
        }
    }
}

/// `_build_deny_rule`: validate a posted rule through the parser the file itself
/// goes through, and return the rule both of them agree on.
///
/// The id is stripped, `reason` is stripped, an argument's `field` is stripped, but
/// the **value is not** — a fixed value is compared against the call's argument as
/// the model sent it, so a leading space there is meaningful. `tool` is not stripped
/// either for the same reason: `_deny_spec` only checks that it is not all whitespace.
pub fn build_rule(draft: &DenyRuleDraft) -> Result<DenyRule, DenyRuleError> {
    // The schema runs before the route, so these two never reach `_deny_spec`.
    if draft.tool.is_empty() {
        return Err(DenyRuleError::Invalid("tool"));
    }
    if draft.args.iter().any(|arg| arg.field.is_empty()) {
        return Err(DenyRuleError::Invalid("args[].field"));
    }

    let id = {
        let text = draft.id.trim();
        if text.is_empty() {
            format!("ui-{}", crate::rule_token())
        } else {
            text.to_string()
        }
    };
    let tool = build_spec(&draft.tool_match, &draft.tool, "tool")?;

    let mut draft_args: Vec<Value> = Vec::with_capacity(draft.args.len());
    for (index, arg) in draft.args.iter().enumerate() {
        // The `where` uses the field **as typed**, spaces and all: that is what the
        // source interpolates, and it is how the message points at the row.
        let place = format!("args[{index}].{}", arg.field);
        let spec = build_spec(&arg.match_kind, &arg.value, &place)?;
        let mut payload = serde_json::Map::new();
        payload.insert(
            "field".to_string(),
            Value::String(arg.field.trim().to_string()),
        );
        match spec {
            MatchSpec::Fixed(text) => {
                payload.insert("match".to_string(), Value::String(MATCH_FIXED.to_string()));
                payload.insert("value".to_string(), Value::String(text));
            }
            MatchSpec::Regex(pattern) => {
                payload.insert("match".to_string(), Value::String(MATCH_REGEX.to_string()));
                payload.insert("pattern".to_string(), Value::String(pattern));
            }
        }
        draft_args.push(Value::Object(payload));
    }

    // Key order matters only for `problems`: a mapping of argument matchers reports
    // its bad entries in document order, which is the order the page listed them.
    let mut posted = serde_json::Map::new();
    posted.insert("id".to_string(), Value::String(id));
    posted.insert("tool".to_string(), tool.to_value());
    posted.insert(
        "reason".to_string(),
        Value::String(draft.reason.trim().to_string()),
    );    if !draft_args.is_empty() {
        posted.insert("args".to_string(), Value::Array(draft_args));
    }

    let (rules, problems) = parse_rules(&Value::Object(serde_json::Map::from_iter([(
        "rules".to_string(),
        Value::Array(vec![Value::Object(posted)]),
    )])));
    if !problems.is_empty() {
        return Err(DenyRuleError::Rejected(problems.join("; ")));
    }
    match rules.into_iter().next() {
        Some(rule) => Ok(rule),
        None => Err(DenyRuleError::Rejected("Invalid deny rule.".to_string())),
    }
}

/// `_deny_spec`: one matcher from the flat `(kind, value)` pair the page posts.
///
/// An unknown kind is a 400 naming the kind **as typed** (not stripped, not lowered),
/// and an all-whitespace value is a 400 too — a rule with an empty pattern would match
/// every call, which is the one direction this list must never widen.
fn build_spec(kind: &str, text: &str, place: &str) -> Result<MatchSpec, DenyRuleError> {
    let kind = if kind.is_empty() { MATCH_FIXED } else { kind };
    let normalised = kind.trim().to_lowercase();
    if normalised != MATCH_FIXED && normalised != MATCH_REGEX {
        return Err(DenyRuleError::Rejected(format!(
            "{place}: unknown match kind '{kind}'. Use one of: {MATCH_FIXED}, {MATCH_REGEX}."
        )));
    }
    if text.trim().is_empty() {
        return Err(DenyRuleError::Rejected(format!(
            "{place}: value must not be empty."
        )));
    }
    // The pattern is compiled by `parse_rules`, not here, so a broken regex is
    // reported by the same code that decides whether the file's rules are usable.
    Ok(if normalised == MATCH_REGEX {
        MatchSpec::Regex(text.to_string())
    } else {
        MatchSpec::Fixed(text.to_string())
    })
}

#[cfg(test)]
mod tests;
