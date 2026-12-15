//! Read a folder the way the add-skill dialog's browser folder upload does.
//!
//! The web dialog walks the picked `FileList`, drops hidden top-level entries,
//! skips anything that is not text (images, binaries), decodes text leniently,
//! and posts `{name, files}`. The desktop picker hands over a folder path, so
//! the same rules are applied here before installing the skill.

use std::fs;
use std::path::Path;

use super::install::SkillFile;

/// Suffixes a folder upload reads as skill content; everything else is skipped.
const TEXT_SUFFIXES: [&str; 7] = [".md", ".markdown", ".txt", ".json", ".yaml", ".yml", ".csv"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderSource {
    pub name: String,
    pub files: Vec<SkillFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderReadError {
    /// Files existed, but none were readable text (`no-readable-files` in the web
    /// dialog). A folder with no files at all yields `None` instead, like the
    /// dialog's early return before it calls `readFileList`.
    NoTextFiles,
    Io(String),
}

impl std::fmt::Display for FolderReadError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoTextFiles => formatter.write_str("no-readable-files"),
            Self::Io(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for FolderReadError {}

/// Whether a relative path is read as skill text content.
pub fn is_text_file(relative: &str) -> bool {
    let lower = relative.to_lowercase();
    TEXT_SUFFIXES
        .iter()
        .any(|suffix| lower.ends_with(suffix))
        || !lower.contains('.')
}

/// Collect a picked folder into the dialog's `{name, files}` payload.
pub fn read_folder_source(folder: &str) -> Result<Option<FolderSource>, FolderReadError> {
    let folder_path = Path::new(folder);
    let name = folder_path
        .file_name()
        .map(|part| part.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut files = Vec::new();
    let mut seen_files = 0usize;
    walk(folder_path, folder_path, &mut seen_files, &mut files)?;
    if seen_files == 0 {
        return Ok(None);
    }
    if files.is_empty() {
        return Err(FolderReadError::NoTextFiles);
    }
    Ok(Some(FolderSource { name, files }))
}

fn walk(
    root: &Path,
    current: &Path,
    seen_files: &mut usize,
    files: &mut Vec<SkillFile>,
) -> Result<(), FolderReadError> {
    let entries = fs::read_dir(current).map_err(|error| FolderReadError::Io(error.to_string()))?;
    let mut entries: Vec<_> = entries
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            walk(root, &path, seen_files, files)?;
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        *seen_files += 1;
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if relative.is_empty() || relative.starts_with('.') || !is_text_file(&relative) {
            continue;
        }
        // FileReader.readAsText decodes UTF-8 with replacement characters.
        let bytes = fs::read(&path).map_err(|error| FolderReadError::Io(error.to_string()))?;
        let content = String::from_utf8_lossy(&bytes).into_owned();
        files.push(SkillFile {
            path: relative,
            content,
        });
    }
    Ok(())
}
