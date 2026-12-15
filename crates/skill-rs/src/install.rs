//! Validate and install one skill from a file list: one folder plus `SKILL.md`.
//!
//! Every install source (a folder upload, a ZIP archive, GitHub) normalizes to a
//! skill name plus `{path, content}` text files and funnels through
//! [`install_skill_files`], so the safety rules live in one place: relative POSIX
//! paths only, one `SKILL.md` at the root, bounded sizes, and an existing skill
//! is never overwritten.

use std::fs;
use std::path::Path;

use pycompat::string_repr;
use serde::Serialize;

use super::{SKILL_FILE_NAMES, SkillRoot, display_path, expand_user, resolve_root};

/// A skill folder name: lowercase ASCII slug, safe on every file system and URL.
pub const MAX_FILES: usize = 128;
pub const MAX_FILE_BYTES: usize = 256 * 1024;
pub const MAX_TOTAL_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkillFile {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstalledSkill {
    pub name: String,
    pub path: String,
    pub file_count: usize,
}

/// A source that cannot become a skill as sent in; the variants are the route's
/// status mapping (400 invalid, 409 conflict, 500 store failure).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    Invalid(String),
    Conflict(String),
    Store(String),
}

impl SourceError {
    pub fn status(&self) -> u16 {
        match self {
            Self::Invalid(_) => 400,
            Self::Conflict(_) => 409,
            Self::Store(_) => 500,
        }
    }

    pub fn reason(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "invalid",
            Self::Conflict(_) => "conflict",
            Self::Store(_) => "store",
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            Self::Invalid(text) | Self::Conflict(text) | Self::Store(text) => text,
        }
    }
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.detail())
    }
}

impl std::error::Error for SourceError {}

/// Return the trimmed name, or error when it is not a safe directory slug.
pub fn validate_skill_name(name: &str) -> Result<String, SourceError> {
    let trimmed = name.trim();
    if !is_skill_slug(trimmed) {
        return Err(SourceError::Invalid(
            "Skill name must be 1-64 lowercase letters, digits, dots, underscores or \
             hyphens and start with a letter or digit (for example 'weekly-report'); \
             put the display name into SKILL.md's frontmatter instead."
                .to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

fn is_skill_slug(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    if name.len() > 64 {
        return false;
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '_' | '-'))
}

fn invalid_path(raw_path: &str) -> SourceError {
    SourceError::Invalid(format!(
        "Invalid skill file path: {}.",
        string_repr(raw_path)
    ))
}

/// One safe, relative, POSIX-style path inside the skill folder, or error.
pub(super) fn validated_relative_path(raw_path: &str) -> Result<String, SourceError> {
    if raw_path.is_empty() || raw_path.contains('\\') || raw_path.trim() != raw_path {
        return Err(invalid_path(raw_path));
    }
    if raw_path.starts_with('/') || raw_path.ends_with('/') {
        return Err(invalid_path(raw_path));
    }
    if raw_path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(invalid_path(raw_path));
    }
    Ok(raw_path.to_string())
}

/// Normalize the file list into validated pairs, or error.
fn validated_paths(files: &[SkillFile]) -> Result<Vec<(String, String)>, SourceError> {
    if files.is_empty() {
        return Err(SourceError::Invalid(
            "A skill needs at least one file.".to_string(),
        ));
    }
    if files.len() > MAX_FILES {
        return Err(SourceError::Invalid(format!(
            "A skill may hold at most {MAX_FILES} files."
        )));
    }

    let mut normalized: Vec<(String, String)> = Vec::with_capacity(files.len());
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut total = 0usize;
    for entry in files {
        let path = validated_relative_path(&entry.path)?;
        // Python's str.casefold; lowercase is the same for ASCII skill paths.
        let folded = path.to_lowercase();
        if !seen.insert(folded) {
            return Err(SourceError::Invalid(format!(
                "Duplicate file path (case-insensitive): {}.",
                string_repr(&path)
            )));
        }
        let size = entry.content.len();
        if size > MAX_FILE_BYTES {
            return Err(SourceError::Invalid(format!(
                "File {} is larger than the {} KiB per-file limit.",
                string_repr(&path),
                MAX_FILE_BYTES / 1024
            )));
        }
        total += size;
        if total > MAX_TOTAL_BYTES {
            return Err(SourceError::Invalid(format!(
                "The skill exceeds the {} MiB total size limit.",
                MAX_TOTAL_BYTES / (1024 * 1024)
            )));
        }
        normalized.push((path, entry.content.clone()));
    }

    let has_root_skill = normalized
        .iter()
        .any(|(path, _)| !path.contains('/') && SKILL_FILE_NAMES.contains(&path.as_str()));
    if !has_root_skill {
        return Err(SourceError::Invalid(
            "A skill needs a SKILL.md at its top level (frontmatter 'name' and 'description')."
                .to_string(),
        ));
    }
    let nested = normalized
        .iter()
        .map(|(path, _)| path)
        .find(|path| {
            path.rsplit_once('/')
                .is_some_and(|(_, basename)| SKILL_FILE_NAMES.contains(&basename))
        });
    if let Some(path) = nested {
        return Err(SourceError::Invalid(format!(
            "{}: a skill folder must hold exactly one SKILL.md at its top level; \
             import the skill's own subdirectory instead of a parent folder.",
            string_repr(path)
        )));
    }
    Ok(normalized)
}

/// Validate and write one skill folder under `root`; never overwrite.
pub fn install_skill_files(
    root: &str,
    name: &str,
    files: &[SkillFile],
) -> Result<InstalledSkill, SourceError> {
    if root.is_empty() {
        return Err(SourceError::Invalid(
            "Skills root is not configured.".to_string(),
        ));
    }
    let safe_name = validate_skill_name(name)?;
    let normalized = validated_paths(files)?;

    let root_path = expand_user(root);
    let target = root_path.join(&safe_name);
    if target.exists() {
        return Err(SourceError::Conflict(format!(
            "Skill '{safe_name}' already exists."
        )));
    }

    if let Err(error) = fs::create_dir_all(&root_path) {
        return Err(match error.kind() {
            std::io::ErrorKind::AlreadyExists => SourceError::Conflict(error.to_string()),
            _ => SourceError::Store(error.to_string()),
        });
    }
    if let Err(error) = write_skill(&target, &normalized) {
        // Leave no half-written skill behind: the source can simply be retried.
        let _ = fs::remove_dir_all(&target);
        // The route's `_install_into` also catches `FileExistsError` as a conflict.
        return Err(match error.kind() {
            std::io::ErrorKind::AlreadyExists => SourceError::Conflict(error.to_string()),
            _ => SourceError::Store(error.to_string()),
        });
    }
    Ok(InstalledSkill {
        name: safe_name,
        path: display_path(&target),
        file_count: normalized.len(),
    })
}

fn write_skill(target: &Path, normalized: &[(String, String)]) -> std::io::Result<()> {
    for (path, text) in normalized {
        let destination = target.join(path);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        // write_text(..., encoding="utf-8", newline="\n") writes the text verbatim.
        fs::write(destination, text.as_bytes())?;
    }
    Ok(())
}

/// The route's `_install_into`: an empty root means the default one, and route
/// source errors are mapped onto the 400/409/500 reasons above.
pub fn install_into_roots(
    roots: &[SkillRoot],
    root: &str,
    name: &str,
    files: &[SkillFile],
) -> Result<InstalledSkill, SourceError> {
    let resolved = if root.is_empty() {
        resolve_root(roots)
    } else {
        root.to_string()
    };
    install_skill_files(&resolved, name, files)
}

/// Install several skills under the same root, all or nothing: a later failure
/// removes the folders this call already wrote, so a retry starts clean.
pub fn install_skills_into_roots(
    roots: &[SkillRoot],
    root: &str,
    skills: &[(&str, &[SkillFile])],
) -> Result<Vec<InstalledSkill>, SourceError> {
    let resolved = if root.is_empty() {
        resolve_root(roots)
    } else {
        root.to_string()
    };
    let mut installed: Vec<InstalledSkill> = Vec::with_capacity(skills.len());
    for (name, files) in skills {
        match install_skill_files(&resolved, name, files) {
            Ok(skill) => installed.push(skill),
            Err(error) => {
                for done in installed.iter().rev() {
                    let _ = fs::remove_dir_all(&done.path);
                }
                return Err(error);
            }
        }
    }
    Ok(installed)
}
