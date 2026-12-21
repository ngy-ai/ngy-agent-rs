//! Where a coding-mode request may look: one workspace root, and nothing above it.
//!
//! Both the file endpoints and the terminal need the same answer (port of
//! `routes/code_paths.py`): a path is resolved against the workspace root and
//! refused when it lands outside it.

use std::env;
use std::path::{Component, Path, PathBuf};

use crate::CodeError;

/// The workspace root folder, expanded and resolved.
pub fn workspace_root(raw_root: &str, base_dir: &Path) -> Result<PathBuf, CodeError> {
    let raw = raw_root.trim();
    if raw.is_empty() {
        return Err(CodeError::not_found("Workspace has no root folder."));
    }
    let expanded = expand_user(&expand_vars(raw));
    let joined = if Path::new(&expanded).is_absolute() {
        PathBuf::from(expanded)
    } else {
        base_dir.join(expanded)
    };
    let root = resolve_path(&joined);
    if !root.is_dir() {
        return Err(CodeError::not_found(
            "Workspace root folder does not exist.",
        ));
    }
    Ok(root)
}

/// `relative` inside `root`, or 403 when it points outside.
pub fn resolve_in_workspace(root: &Path, relative: &str) -> Result<PathBuf, CodeError> {
    let cleaned = relative.trim().replace('\\', "/");
    let cleaned = cleaned.trim_matches('/');
    let candidate = if cleaned.is_empty() {
        root.to_path_buf()
    } else {
        resolve_path(&root.join(cleaned))
    };
    if candidate.strip_prefix(root).is_err() {
        return Err(CodeError::forbidden());
    }
    Ok(candidate)
}

/// `target` as a slash-separated path the UI can hand back.
pub fn relative_to_root(root: &Path, target: &Path) -> Result<String, CodeError> {
    let rest = target
        .strip_prefix(root)
        .map_err(|_| CodeError::forbidden())?;
    let parts: Vec<String> = rest
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            Component::ParentDir => Some("..".to_string()),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        Ok(".".to_string())
    } else {
        Ok(parts.join("/"))
    }
}

/// The workspace-relative path of a file dragged in from the operating system
/// (ADR-179). Both sides pass through `resolve_path` first, so `..`, symlinks
/// and Windows path casing cannot make a file inside the workspace look like
/// it is outside it; the root itself and anything outside it answer `None`.
pub fn relative_from_absolute(root: &Path, target: &Path) -> Option<String> {
    let root = resolve_path(root);
    let target = resolve_path(target);
    let relative = relative_to_root(&root, &target).ok()?;
    if relative == "." {
        None
    } else {
        Some(relative)
    }
}

/// Absolute path of a file outside the workspace, as a tab path (ADR-181):
/// resolved through `resolve_path` (same `..` / symlink / casing rules as
/// `relative_from_absolute`) and written with forward slashes so the window's
/// `/`-split label and extension helpers keep working.
pub fn absolute_code_path(target: &Path) -> Option<String> {
    if !target.is_absolute() {
        return None;
    }
    let resolved = resolve_path(target);
    if !resolved.is_absolute() {
        return None;
    }
    Some(resolved.to_string_lossy().replace('\\', "/"))
}

/// Whether a tab path names a file outside the workspace (ADR-181): workspace
/// paths are relative, outside ones are absolute. Empty and relative strings
/// answer false.
pub fn is_absolute_code_path(path: &str) -> bool {
    !path.is_empty() && Path::new(path).is_absolute()
}

/// Resolve an absolute path the window hands in after the user confirmed
/// opening a file outside the workspace (ADR-181). Relative strings stay
/// refused: only the drop / confirmation flow produces absolute paths.
pub(crate) fn resolve_absolute_path(path: &str) -> Result<PathBuf, CodeError> {
    if !is_absolute_code_path(path) {
        return Err(CodeError::forbidden());
    }
    Ok(resolve_path(Path::new(path)))
}

/// `Path.resolve()` on a path that may not exist yet: resolve the existing
/// ancestor (following symlinks) and normalise the rest lexically.
pub fn resolve_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => {
                let candidate = out.join(part);
                if candidate.exists() {
                    match dunce::canonicalize(&candidate) {
                        Ok(resolved) => out = resolved,
                        Err(_) => out = candidate,
                    }
                } else {
                    out = candidate;
                }
            }
        }
    }
    out
}

fn expand_user(input: &str) -> String {
    let bytes = input.as_bytes();
    if bytes.first() != Some(&b'~') {
        return input.to_string();
    }
    let rest = &input[1..];
    let separator = rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\');
    if !separator {
        return input.to_string();
    }
    let home = home_dir();
    let Some(home) = home else {
        return input.to_string();
    };
    let tail = rest.trim_start_matches(['/', '\\']);
    if tail.is_empty() {
        home
    } else {
        PathBuf::from(home)
            .join(tail)
            .to_string_lossy()
            .into_owned()
    }
}

fn home_dir() -> Option<String> {
    for key in ["HOME", "USERPROFILE"] {
        if let Ok(value) = env::var(key)
            && !value.is_empty()
        {
            return Some(value);
        }
    }
    let drive = env::var("HOMEDRIVE").unwrap_or_default();
    let path = env::var("HOMEPATH").unwrap_or_default();
    if !drive.is_empty() || !path.is_empty() {
        return Some(format!("{drive}{path}"));
    }
    None
}

/// `os.path.expandvars`: `%NAME%` (Windows form) and `$NAME` / `${NAME}`.
fn expand_vars(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        let current = chars[index];
        if current == '%' {
            if let Some(end) = (index + 1..chars.len()).find(|&probe| chars[probe] == '%') {
                let name: String = chars[index + 1..end].iter().collect();
                if !name.is_empty()
                    && let Ok(value) = env::var(&name)
                {
                    out.push_str(&value);
                    index = end + 1;
                    continue;
                }
            }
            out.push(current);
            index += 1;
        } else if current == '$' {
            if index + 1 < chars.len() && chars[index + 1] == '{' {
                if let Some(end) = (index + 2..chars.len()).find(|&probe| chars[probe] == '}') {
                    let name: String = chars[index + 2..end].iter().collect();
                    if !name.is_empty()
                        && let Ok(value) = env::var(&name)
                    {
                        out.push_str(&value);
                        index = end + 1;
                        continue;
                    }
                }
                out.push(current);
                index += 1;
            } else {
                let end = (index + 1..chars.len())
                    .find(|&probe| !(chars[probe].is_ascii_alphanumeric() || chars[probe] == '_'))
                    .unwrap_or(chars.len());
                if end > index + 1 {
                    let name: String = chars[index + 1..end].iter().collect();
                    if let Ok(value) = env::var(&name) {
                        out.push_str(&value);
                        index = end;
                        continue;
                    }
                }
                out.push(current);
                index += 1;
            }
        } else {
            out.push(current);
            index += 1;
        }
    }
    out
}
