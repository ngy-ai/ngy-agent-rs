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
//! The global policy file (`data/file_access.json`) is not read in this slice:
//! without it the workspace root is the only writable area and there are no extra
//! read roots.

use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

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
}

impl FileAccess {
    pub fn new(base_dir: Option<&str>) -> Self {
        let root = base_dir
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(|text| normalize(&expand_user(text)));
        let root = root.filter(|path| path.is_dir());
        Self {
            workspace: root,
            extra_read_roots: Vec::new(),
        }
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
        if let Some(root) = &self.workspace {
            if !is_within(&resolved, root) {
                if self
                    .extra_read_roots
                    .iter()
                    .any(|allowed| is_within(&resolved, allowed))
                {
                    return Ok((resolved, None));
                }
                return Err(self.escape_error("read", raw, &resolved, root));
            }
        }
        Ok((resolved, self.workspace.clone()))
    }

    pub fn resolve_write_path(
        &self,
        raw: &str,
    ) -> Result<(PathBuf, Option<PathBuf>), AccessDenied> {
        let resolved = self.resolve_candidate(raw, true);
        if let Some(root) = &self.workspace {
            if !is_within(&resolved, root) {
                return Err(self.escape_error("modified", raw, &resolved, root));
            }
        }
        Ok((resolved, self.workspace.clone()))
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
