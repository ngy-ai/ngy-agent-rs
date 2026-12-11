//! The two policy files behind the admin's whitelist and blacklist pages.
//!
//! Both are JSON files rather than tables, and both are read the way their Python
//! modules read them:
//!
//! * [`permission`] — `agent/tools/permission_rules.py`: "this tool + this exact
//!   target was approved", `data/permission_rules.json`.
//! * [`deny`] — `agent/tools/denylist.py`: "this tool with these arguments never
//!   runs", `data/tool_denylist.json`.
//!
//! A missing file means "no rules" on both sides. That direction is deliberate in
//! the source — neither store can widen access by failing — and it is why these
//! readers never fall back to a default policy.
//!
//! Writing is the other half of this crate. Both endpoints rewrite the whole file
//! (there is no row to patch), so [`permission::add`] / [`permission::remove`] and
//! [`deny::add`] / [`deny::remove`] reproduce the source's read-modify-write,
//! including the part where a rule that no longer parses is dropped from the file
//! it rewrites.

#![forbid(unsafe_code)]

pub mod deny;
pub mod permission;
pub mod write;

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
