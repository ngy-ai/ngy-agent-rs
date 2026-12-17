//! The whitelist and blacklist rule shapes, their validation, and the two legacy
//! JSON files they used to live in.
//!
//! Storage moved from those files into SQLite (ADR-205): `dao-rs/src/policies.rs`
//! reads and writes the tables, and this crate owns the types and the rules about
//! them:
//!
//! * [`permission`] — `agent/tools/permission_rules.py`: "this tool + this exact
//!   target was approved". [`permission::load`] / [`permission::parse`] read the old
//!   `data/permission_rules.json` once, during the first-launch import.
//! * [`deny`] — `agent/tools/denylist.py`: "this tool with these arguments never
//!   runs". [`deny::load`] / [`deny::parse_rules`] read `data/tool_denylist.json`
//!   the same way, and [`deny::build_rule`] turns the form draft into a rule.
//! * [`file_access`] — `agent/tools/file_access.py`: the global `deny_dirs` /
//!   `deny_files` / `allow_dirs` policy that used to live in
//!   `data/file_access.json`. It is imported into the `settings` table once
//!   (`file_access_config`) and enforced by the file tools.
//!
//! A missing or unparsable legacy file means "no rules" on both sides. That
//! direction is deliberate in the source — neither store can widen access by
//! failing — and it is why the import never falls back to a default policy.

#![forbid(unsafe_code)]

pub mod deny;
pub mod file_access;
pub mod permission;

use std::path::PathBuf;

use serde_json::Value;

/// Python's truthiness for the shapes a JSON row can hold: `null`, `0`, `""`,
/// `[]` and `{}` are falsy. The source leans on `value or ""` often enough that a
/// port has to keep the whole rule, not just "not null".
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `str(value or "")`: `str()` when Python would call the value truthy, `""` when
/// it would not.
pub fn str_or_empty(value: Option<&Value>) -> String {
    match value {
        Some(value) if truthy(value) => pycompat::str_of(value),
        _ => String::new(),
    }
}

/// `Path(text).expanduser()`: only the `~` form can be expanded from here, and
/// only when the home directory is known. Anything else is the path as written.
pub fn expand_user(text: &str) -> PathBuf {
    if let Some(rest) = text.strip_prefix('~') {
        if rest.is_empty() || rest.starts_with(['/', '\\']) {
            let home = std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .unwrap_or_default();
            if !home.is_empty() {
                let rest = rest.trim_start_matches(['/', '\\']);
                return if rest.is_empty() {
                    PathBuf::from(home)
                } else {
                    PathBuf::from(home).join(rest)
                };
            }
        }
    }
    PathBuf::from(text)
}

/// `Path.as_posix()`: the source's routes report the rule file with forward
/// slashes on every platform, and the page shows that string.
pub fn posix(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// `datetime.now(timezone.utc).isoformat()`: microseconds are printed only when
/// they are not zero, which is when Python omits the `.000000` entirely.
pub fn now_utc_iso() -> String {
    let now = chrono::Utc::now();
    let base = now.format("%Y-%m-%dT%H:%M:%S").to_string();
    let micros = now.timestamp_subsec_micros();
    if micros == 0 {
        format!("{base}+00:00")
    } else {
        format!("{base}.{micros:06}+00:00")
    }
}

/// `uuid4().hex[:8]`, the id the admin route gives a rule posted without one.
pub fn rule_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}
