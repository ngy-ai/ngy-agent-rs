//! Where a workspace's checkpoint repository lives and how its refs are named,
//! from `agent/checkpoints/layout.py`.

use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

use sha1::{Digest, Sha1};

pub const STORE_ROOT_ENV: &str = "CHECKPOINT_ROOT";
pub const ENABLED_ENV: &str = "CHECKPOINT_ENABLED";
pub const DEFAULT_STORE_DIRNAME: &str = "data/checkpoints";
const DEFAULT_WORKSPACE_ENV: &str = "DEFAULT_WORKSPACE_DIR";
const DEFAULT_WORKSPACE_DIRNAME: &str = "data/default_workspace";

pub const BRANCH_PREFIX: &str = "cp";
pub const BASE_SUFFIX: &str = "-base";

fn env_trimmed(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Whether checkpointing is switched on at all. Off means "behave as before".
pub fn enabled() -> bool {
    enabled_from(env::var(ENABLED_ENV).ok().as_deref())
}

/// The env parser split out so the off spellings can be pinned without touching
/// the process environment.
pub fn enabled_from(raw: Option<&str>) -> bool {
    let raw = raw.unwrap_or("1").trim().to_lowercase();
    !matches!(raw.as_str(), "0" | "false" | "no" | "off")
}

/// The directory holding every workspace's repository.
pub fn store_root() -> PathBuf {
    match env_trimmed(STORE_ROOT_ENV) {
        Some(value) => expand_user(&value),
        None => env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(DEFAULT_STORE_DIRNAME),
    }
}

fn sha1_hex(text: &str) -> String {
    let digest = Sha1::digest(text.as_bytes());
    let mut out = String::with_capacity(40);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// A stable, filesystem-safe name for one workspace. Case-folded on Windows so
/// the same directory reached through two spellings shares one repository.
pub fn workspace_key(workspace: &Path) -> String {
    let mut identity = workspace.to_string_lossy().into_owned();
    if cfg!(windows) {
        identity = identity.to_lowercase();
    }
    sha1_hex(&identity).chars().take(16).collect()
}

/// A task id that is legal inside a git ref name. Anything unusual is escaped
/// and disambiguated with a short hash so two ids never collapse onto one branch.
pub fn ref_component(task_id: &str) -> String {
    let safe: String = task_id
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if safe != task_id {
        let prefix: String = safe.chars().take(24).collect();
        let hash: String = sha1_hex(task_id).chars().take(8).collect();
        format!("{prefix}-{hash}")
    } else {
        safe
    }
}

/// The branch a task's own commits land on.
pub fn branch(task_id: &str) -> String {
    format!("{BRANCH_PREFIX}/{}", ref_component(task_id))
}

/// The branch holding the tree the task started from.
pub fn base_branch(task_id: &str) -> String {
    format!("{}{BASE_SUFFIX}", branch(task_id))
}

/// The full ref name of [`branch`]; what git commands take.
pub fn branch_ref(task_id: &str) -> String {
    format!("refs/heads/{}", branch(task_id))
}

/// The full ref name of [`base_branch`].
pub fn base_branch_ref(task_id: &str) -> String {
    format!("refs/heads/{}", base_branch(task_id))
}

/// Resolve a path the way Python's `Path.resolve()` does for paths that may not
/// exist yet: canonicalize the longest existing prefix, then normalize the rest.
pub fn normalized(path: &Path) -> PathBuf {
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

pub fn expand_user(text: &str) -> PathBuf {
    let trimmed = text.trim();
    if trimmed == "~" {
        if let Some(home) = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")) {
            return PathBuf::from(home);
        }
    }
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

fn default_workspace_root() -> PathBuf {
    match env_trimmed(DEFAULT_WORKSPACE_ENV) {
        Some(value) => expand_user(&value),
        None => env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(DEFAULT_WORKSPACE_DIRNAME),
    }
}

/// The directory a run writes into, or `None` when there is not one yet. Mirrors
/// how the file tools resolve a relative path: the bound base dir, otherwise the
/// session default workspace.
pub fn workspace_path(base_dir: Option<&str>) -> Option<PathBuf> {
    let text = base_dir.unwrap_or("").trim();
    let candidate = if !text.is_empty() {
        normalized(&expand_user(text))
    } else {
        normalized(&default_workspace_root())
    };
    candidate.is_dir().then_some(candidate)
}
