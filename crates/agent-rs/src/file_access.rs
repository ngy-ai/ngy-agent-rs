//! Workspace confinement and path resolution, from `agent/tools/file_access.py`.
//!
//! Every file tool routes its paths through `resolve_read_path` / `resolve_write_path`.
//! The rules kept here are the ones the window shares with the source:
//!
//! * a relative path resolves against the run's workspace (`base_dir`), or the
//!   default workspace folder when the run has none;
//! * a path outside that root is refused with a structured payload (`error`,
//!   `path`, `reason`) the model can read and correct;
//! * display paths are relative to the workspace using forward slashes.
//!
//! The global policy (`data/file_access.json` in the source, now the
//! `file_access_config` row in SQLite) is applied on top of the workspace boundary:
//! `deny_dirs` / `deny_files` are hard refusals, and a non-empty `allow_dirs`
//! restricts access to those trees. Deny rules always win over allow rules, and the
//! policy also applies to additional read roots.

use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

use dao_rs::FileAccessConfig;
use serde_json::{Value, json};

pub const DEFAULT_WORKSPACE_DIRNAME: &str = "data/default_workspace";
pub const DEFAULT_WORKSPACE_ENV: &str = "DEFAULT_WORKSPACE_DIR";

/// The refusal payload read/write/edit/delete return to the model verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessDenied {
    pub message: String,
    pub path: String,
    pub reason: &'static str,
}

impl AccessDenied {
    pub fn to_json(&self) -> Value {
        json!({
            "error": self.message,
            "path": self.path,
            "reason": self.reason,
        })
    }
}

/// Where a run's files live: its workspace root (when bound) and the default root.
#[derive(Debug, Clone, Default)]
pub struct FileAccess {
    pub workspace: Option<PathBuf>,
    pub extra_read_roots: Vec<PathBuf>,
    pub policy: FileAccessPolicy,
}

/// The normalized form of [`FileAccessConfig`]. Paths are resolved once when the
/// run starts, so `glob`/`grep` can check thousands of entries without touching the
/// filesystem for every comparison.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileAccessPolicy {
    pub deny_dirs: Vec<PathBuf>,
    pub deny_files: Vec<PathBuf>,
    pub allow_dirs: Vec<PathBuf>,
}

impl FileAccessPolicy {
    pub fn from_config(config: FileAccessConfig) -> Self {
        Self {
            deny_dirs: normalize_policy_paths(config.deny_dirs),
            deny_files: normalize_policy_paths(config.deny_files),
            allow_dirs: normalize_policy_paths(config.allow_dirs),
        }
    }
}

fn normalize_policy_paths(paths: Vec<String>) -> Vec<PathBuf> {
    paths
        .into_iter()
        .map(|text| normalize(&expand_user(&text)))
        .collect()
}

impl FileAccess {
    pub fn new(base_dir: Option<&str>) -> Self {
        Self::with_policy(base_dir, FileAccessConfig::default())
    }

    pub fn with_policy(base_dir: Option<&str>, policy: FileAccessConfig) -> Self {
        let root = base_dir
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(|text| normalize(&expand_user(text)));
        let root = root.filter(|path| path.is_dir());
        Self {
            workspace: root,
            extra_read_roots: Vec::new(),
            policy: FileAccessPolicy::from_config(policy),
        }
    }

    pub fn set_policy(&mut self, policy: FileAccessConfig) {
        self.policy = FileAccessPolicy::from_config(policy);
    }

    fn active_root(&self, create: bool) -> PathBuf {
        match &self.workspace {
            Some(root) => root.clone(),
            None => default_workspace_root(create),
        }
    }

    fn resolve_candidate(&self, raw: &str, create_default: bool) -> PathBuf {
        let expanded = expand_user(raw.trim());
        let candidate = if expanded.is_absolute() {
            expanded
        } else {
            self.active_root(create_default).join(expanded)
        };
        normalize(&candidate)
    }

    pub fn resolve_read_path(&self, raw: &str) -> Result<(PathBuf, Option<PathBuf>), AccessDenied> {
        let resolved = self.resolve_candidate(raw, false);
        if self
            .extra_read_roots
            .iter()
            .any(|allowed| is_within(&resolved, allowed))
        {
            self.enforce_policy(&resolved, "read")?;
            return Ok((resolved, self.workspace.clone()));
        }
        if let Some(root) = &self.workspace {
            if !is_within(&resolved, root) {
                return Err(self.escape_error("read", raw, &resolved, root));
            }
        }
        self.enforce_policy(&resolved, "read")?;
        Ok((resolved, self.workspace.clone()))
    }

    pub fn resolve_write_path(
        &self,
        raw: &str,
    ) -> Result<(PathBuf, Option<PathBuf>), AccessDenied> {
        let resolved = self.resolve_candidate(raw, true);
        if self
            .extra_read_roots
            .iter()
            .any(|allowed| is_within(&resolved, allowed))
        {
            return Err(AccessDenied {
                message: "This area holds tool output that was moved out of the conversation; it is read-only, so read it but do not modify it. Write the file somewhere else."
                    .to_string(),
                path: display_absolute(&resolved),
                reason: "read_only_root",
            });
        }
        if let Some(root) = &self.workspace {
            if !is_within(&resolved, root) {
                return Err(self.escape_error("modified", raw, &resolved, root));
            }
        }
        self.enforce_policy(&resolved, "modified")?;
        Ok((resolved, self.workspace.clone()))
    }

    /// Whether the global policy allows `path` for `action` (`read` or `modified`).
    /// Enumeration tools (`glob`, `grep`) use this to drop entries the model must
    /// not see.
    pub fn is_permitted(&self, path: &Path, action: &str) -> bool {
        self.enforce_policy(path, action).is_ok()
    }

    fn enforce_policy(&self, path: &Path, action: &str) -> Result<(), AccessDenied> {
        let display = display_absolute(path);
        for denied in &self.policy.deny_files {
            if same_file(path, denied) {
                return Err(AccessDenied {
                    message: "This file is blocked by the global deny list.".to_string(),
                    path: display,
                    reason: "deny_file",
                });
            }
        }
        for denied in &self.policy.deny_dirs {
            if is_within(path, denied) {
                return Err(AccessDenied {
                    message: "This directory is blocked by the global deny list.".to_string(),
                    path: display,
                    reason: "deny_dir",
                });
            }
        }
        if !self.policy.allow_dirs.is_empty()
            && !self
                .policy
                .allow_dirs
                .iter()
                .any(|allowed| is_within(path, allowed))
        {
            return Err(AccessDenied {
                message: format!("Only files inside the global allow list can be {action}."),
                path: display,
                reason: "outside_allow_dirs",
            });
        }
        Ok(())
    }

    fn escape_error(
        &self,
        action: &str,
        _raw: &str,
        resolved: &Path,
        _root: &Path,
    ) -> AccessDenied {
        let resolved_display = display_absolute(resolved);
        AccessDenied {
            message: format!(
                "Path escapes the workspace root; only files inside the workspace can be {action}."
            ),
            path: resolved_display,
            reason: "outside_workspace",
        }
    }
}

/// `default_workspace_root`: env override, else `<cwd>/data/default_workspace`.
pub fn default_workspace_root(create: bool) -> PathBuf {
    let override_dir = env::var(DEFAULT_WORKSPACE_ENV)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let root = match override_dir {
        Some(value) => expand_user(&value),
        None => env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(DEFAULT_WORKSPACE_DIRNAME),
    };
    let root = normalize(&root);
    if create {
        let _ = fs::create_dir_all(&root);
    }
    root
}

pub fn expand_user(text: &str) -> PathBuf {
    let trimmed = text.trim();
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        if let Some(home) = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")) {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// Resolve a path the way Python's `Path.resolve()` does for paths that may not
/// exist yet: canonicalize the longest existing prefix, then normalize the rest.
pub fn normalize(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let cleaned = lexical_clean(&absolute);
    if let Ok(canonical) = fs::canonicalize(&cleaned) {
        return strip_verbatim(canonical);
    }
    let mut existing = cleaned.clone();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Some(name) = existing.file_name() {
            tail.push(name.to_os_string());
        } else {
            break;
        }
        if !existing.pop() {
            break;
        }
        if let Ok(canonical) = fs::canonicalize(&existing) {
            let mut result = strip_verbatim(canonical);
            for component in tail.iter().rev() {
                result.push(component);
            }
            return result;
        }
    }
    cleaned
}

/// Remove `.` and collapse `..` without touching the filesystem.
fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        if !rest.starts_with("UNC\\") && !rest.starts_with("unc\\") {
            return PathBuf::from(rest);
        }
    }
    path
}

fn fold(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let trimmed = text.trim_end_matches('/').to_string();
    if cfg!(windows) {
        trimmed.to_lowercase()
    } else {
        trimmed
    }
}

fn same_file(path: &Path, other: &Path) -> bool {
    fold(path) == fold(other)
}

/// Whether `path` is `root` itself or lies below it (case-insensitive on Windows).
pub fn is_within(path: &Path, root: &Path) -> bool {
    let candidate = fold(path);
    let base = fold(root);
    if candidate == base {
        return true;
    }
    let prefix = if base.ends_with('/') {
        base
    } else {
        format!("{base}/")
    };
    candidate.starts_with(&prefix)
}

/// `display_path`: relative to the workspace when inside it, else as-is, posix-slashed.
pub fn display_path(path: &Path, root: Option<&Path>) -> String {
    if let Some(root) = root {
        if is_within(path, root) {
            if let Ok(relative) = path.strip_prefix(root) {
                return relative.to_string_lossy().replace('\\', "/");
            }
            let base = fold(root);
            let candidate = fold(path);
            if let Some(rest) = candidate.strip_prefix(&base) {
                return rest.trim_start_matches('/').to_string();
            }
        }
    }
    path.to_string_lossy().replace('\\', "/")
}

/// The absolute path used in permission events.
pub fn display_absolute(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// `is_sensitive_path`: whether a read looks like a credential store or key
/// material. Reads of these paths are confirmable even inside the workspace.
pub fn is_sensitive_path(path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    let Some(name) = parts.last().map(String::as_str) else {
        return false;
    };
    if parts[..parts.len().saturating_sub(1)]
        .iter()
        .any(|part| matches!(part.as_str(), ".ssh" | ".aws" | ".gnupg" | ".docker"))
    {
        return true;
    }
    if matches!(name, ".netrc" | ".npmrc" | ".pypirc" | ".git-credentials")
        || has_dot_suffix(name, ".env")
        || has_dot_suffix(name, "vault")
        || has_dot_suffix(name, "secret")
        || has_dot_suffix(name, "secrets")
        || has_dot_suffix(name, "credential")
        || has_dot_suffix(name, "credentials")
    {
        return true;
    }
    if ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
    {
        return true;
    }
    [".pem", ".key", ".pfx", ".p12", ".keystore", ".jks", ".kdbx"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

/// Python's `name(\..+)?`: the bare name or the name with a non-empty extension.
fn has_dot_suffix(name: &str, base: &str) -> bool {
    name == base
        || name
            .strip_prefix(base)
            .is_some_and(|rest| rest.starts_with('.') && rest.len() > 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_names_and_directories_match_the_source() {
        for path in [
            "/ws/.env",
            "/ws/.env.local",
            "/ws/vault.json",
            "/ws/.ssh/config",
            "/ws/.aws/credentials",
            "/ws/id_rsa.pub",
            "/ws/server.pem",
            "/ws/credentials.bak",
        ] {
            assert!(is_sensitive_path(Path::new(path)), "{path}");
        }
        for path in ["/ws/readme.md", "/ws/.gitignore", "/ws/env.txt"] {
            assert!(!is_sensitive_path(Path::new(path)), "{path}");
        }
    }
}
