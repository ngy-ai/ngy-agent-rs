//! The global file-access policy, from `agent/tools/file_access.py`.
//!
//! The source kept three path lists in `data/file_access.json` (`FILE_ACCESS_CONFIG`
//! relocated it): `deny_dirs`, `deny_files` and `allow_dirs`. Deny rules always win
//! over allow rules, and a non-empty `allow_dirs` means only paths below one of
//! those directories may be touched. A missing, unreadable or non-object file means
//! "no policy", the safe direction the source chose because this layer can only
//! restrict access.
//!
//! Since the Rust window replaces the Python service, the policy is imported once
//! into the `settings` table (`file_access_config`) by `dao-rs`; this module owns
//! the shape and the legacy JSON reader used during that import.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{expand_user, str_or_empty};

/// Environment variable that relocates the legacy rule file.
pub const CONFIG_ENV: &str = "FILE_ACCESS_CONFIG";
/// `DEFAULT_CONFIG_PATH` from the source, relative to the repository root.
pub const DEFAULT_CONFIG_PATH: &str = "data/file_access.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileAccessConfig {
    pub deny_dirs: Vec<String>,
    pub deny_files: Vec<String>,
    pub allow_dirs: Vec<String>,
}

impl FileAccessConfig {
    /// `FileAccessConfig.from_dict`: a non-object payload is an empty policy.
    ///
    /// Each list follows `_to_paths`: anything that is not an array is empty, an
    /// entry is `str(value or "").strip()`, and empty entries are dropped. Paths
    /// are expanded here (`expanduser`); normalization against the working
    /// directory is left to the file-tool layer at use time.
    pub fn parse(payload: &Value) -> Self {
        let Some(object) = payload.as_object() else {
            return Self::default();
        };
        Self {
            deny_dirs: paths(object.get("deny_dirs")),
            deny_files: paths(object.get("deny_files")),
            allow_dirs: paths(object.get("allow_dirs")),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.deny_dirs.is_empty() && self.deny_files.is_empty() && self.allow_dirs.is_empty()
    }

    /// Serialize in the source's key order for the `settings` row.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("file access config serialises")
    }

    pub fn from_json(text: &str) -> Self {
        serde_json::from_str::<Value>(text)
            .map(|payload| Self::parse(&payload))
            .unwrap_or_default()
    }
}

fn paths(value: Option<&Value>) -> Vec<String> {
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let text = str_or_empty(Some(item));
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        out.push(expand_user(trimmed).to_string_lossy().into_owned());
    }
    out
}

/// Where the legacy policy lives: `FILE_ACCESS_CONFIG` when set, else
/// `<root>/data/file_access.json`.
pub fn resolve_path(root: &Path) -> PathBuf {
    if let Ok(text) = std::env::var(CONFIG_ENV) {
        let text = text.trim();
        if !text.is_empty() {
            return expand_user(text);
        }
    }
    root.join(DEFAULT_CONFIG_PATH)
}

/// Read the legacy policy. A missing or unparseable file means "no policy".
pub fn load(path: impl Into<PathBuf>) -> FileAccessConfig {
    let path = path.into();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|payload| FileAccessConfig::parse(&payload))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_keeps_only_non_empty_array_entries() {
        let config = FileAccessConfig::parse(&json!({
            "deny_dirs": [" /blocked ", "", null, false, 0],
            "deny_files": "not-a-list",
            "allow_dirs": ["~/allowed"]
        }));
        assert_eq!(config.deny_dirs.len(), 1);
        assert_eq!(config.deny_dirs[0], "/blocked");
        assert!(config.deny_files.is_empty());
        assert_eq!(config.allow_dirs.len(), 1);
        assert!(config.allow_dirs[0].ends_with("allowed"));
    }

    #[test]
    fn a_missing_or_non_object_file_means_no_policy() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            load(dir.path().join("missing.json")),
            FileAccessConfig::default()
        );
        let path = dir.path().join("file_access.json");
        std::fs::write(&path, "[]").expect("write array");
        assert_eq!(load(&path), FileAccessConfig::default());
        std::fs::write(&path, "{broken").expect("write broken");
        assert_eq!(load(&path), FileAccessConfig::default());
    }

    #[test]
    fn db_round_trip_keeps_the_three_lists_in_source_order() {
        let config = FileAccessConfig {
            deny_dirs: vec!["/deny-dir".into()],
            deny_files: vec!["/deny-file".into()],
            allow_dirs: vec!["/allow-dir".into()],
        };
        let text = config.to_json();
        assert_eq!(
            text,
            r#"{"deny_dirs":["/deny-dir"],"deny_files":["/deny-file"],"allow_dirs":["/allow-dir"]}"#
        );
        assert_eq!(FileAccessConfig::from_json(&text), config);
    }
}
