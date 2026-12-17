//! File and folder operations behind the code view's explorer, editor and
//! version-control panels (port of the endpoints in `routes/code_api.py`).

use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::paths::{relative_to_root, resolve_in_workspace};
use crate::{CodeError, MAX_FILE_BYTES, SKIP_DIRS};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeListing {
    pub path: String,
    pub entries: Vec<CodeEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeFileStat {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeFile {
    pub path: String,
    pub content: String,
    pub size: u64,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeFileWrite {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeEntryCreate {
    pub path: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeRename {
    pub path: String,
}

/// One folder listing: sub-folders first, then files, both by name.
pub fn read_tree(root: &Path, path: &str) -> Result<TreeListing, CodeError> {
    let target = resolve_in_workspace(root, path)?;
    if !target.is_dir() {
        return Err(CodeError::not_found("Folder not found."));
    }
    let read = fs::read_dir(&target)
        .map_err(|error| CodeError::bad_request(format!("Cannot read folder: {error}")))?;
    let mut children: Vec<(String, std::path::PathBuf)> = Vec::new();
    for entry in read {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                return Err(CodeError::bad_request(format!(
                    "Cannot read folder: {error}"
                )));
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        children.push((name, entry.path()));
    }
    children.sort_by(|left, right| {
        let left_dir = left.1.is_dir();
        let right_dir = right.1.is_dir();
        (!left_dir, left.0.to_lowercase()).cmp(&(!right_dir, right.0.to_lowercase()))
    });
    let mut entries = Vec::new();
    for (name, child) in children {
        let is_dir = child.is_dir();
        if is_dir && SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        if name.ends_with(".pyc") {
            continue;
        }
        let mut size = 0;
        if child.is_file() {
            size = child.metadata().map(|meta| meta.len()).unwrap_or(0);
        }
        entries.push(CodeEntry {
            name,
            path: relative_to_root(root, &child)?,
            is_dir,
            size,
        });
    }
    let listing_path = if target == root {
        String::new()
    } else {
        relative_to_root(root, &target)?
    };
    Ok(TreeListing {
        path: listing_path,
        entries,
    })
}

/// The text of one file. Binary and oversized files are refused, not mangled.
pub fn read_file(root: &Path, path: &str) -> Result<CodeFile, CodeError> {
    let target = resolve_in_workspace(root, path)?;
    if !target.is_file() {
        return Err(CodeError::not_found("File not found."));
    }
    let mut head = [0u8; 8192];
    let (head_len, size) = {
        let mut handle = File::open(&target)
            .map_err(|error| CodeError::bad_request(format!("Cannot read file: {error}")))?;
        let read = handle
            .read(&mut head)
            .map_err(|error| CodeError::bad_request(format!("Cannot read file: {error}")))?;
        let metadata = target
            .metadata()
            .map_err(|error| CodeError::bad_request(format!("Cannot read file: {error}")))?;
        (read, metadata.len())
    };
    if head[..head_len].contains(&0) {
        return Err(CodeError::unsupported_media_type(
            "File is binary and cannot be edited here.",
        ));
    }
    if size > MAX_FILE_BYTES {
        return Err(CodeError::too_large(format!(
            "File is larger than {MAX_FILE_BYTES} bytes; open it in another tool."
        )));
    }
    let data = fs::read(&target)
        .map_err(|error| CodeError::bad_request(format!("Cannot read file: {error}")))?;
    Ok(CodeFile {
        path: relative_to_root(root, &target)?,
        content: String::from_utf8_lossy(&data).into_owned(),
        size: data.len() as u64,
        truncated: false,
    })
}

/// Size and relative path of one file, used by media and blocked-file cards
/// without reading its bytes.
pub fn stat_file(root: &Path, path: &str) -> Result<CodeFileStat, CodeError> {
    let target = resolve_in_workspace(root, path)?;
    if !target.is_file() {
        return Err(CodeError::not_found("File not found."));
    }
    let metadata = target
        .metadata()
        .map_err(|error| CodeError::bad_request(format!("Cannot read file: {error}")))?;
    Ok(CodeFileStat {
        path: relative_to_root(root, &target)?,
        size: metadata.len(),
    })
}

/// Save one file. Missing parent folders are created.
pub fn write_file(root: &Path, path: &str, content: &str) -> Result<CodeFileWrite, CodeError> {
    let target = resolve_in_workspace(root, path)?;
    if target.is_dir() {
        return Err(CodeError::bad_request("Path is a folder."));
    }
    let data = content.as_bytes();
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| CodeError::internal(format!("Cannot write file: {error}")))?;
    }
    fs::write(&target, data)
        .map_err(|error| CodeError::internal(format!("Cannot write file: {error}")))?;
    Ok(CodeFileWrite {
        path: relative_to_root(root, &target)?,
        size: data.len() as u64,
    })
}

/// Delete one file. Folders are refused: a stray click must not take a tree.
pub fn delete_file(root: &Path, path: &str) -> Result<(), CodeError> {
    let target = resolve_in_workspace(root, path)?;
    if target.is_dir() {
        return Err(CodeError::bad_request("Path is a folder."));
    }
    if !target.is_file() {
        return Err(CodeError::not_found("File not found."));
    }
    fs::remove_file(&target)
        .map_err(|error| CodeError::bad_request(format!("Cannot delete file: {error}")))?;
    Ok(())
}

/// Create one empty file or folder. Never overwrites.
pub fn create_entry(root: &Path, path: &str, is_dir: bool) -> Result<CodeEntryCreate, CodeError> {
    let target = resolve_in_workspace(root, path)?;
    if target == root || target.exists() {
        return Err(CodeError::conflict("That path already exists."));
    }
    if is_dir {
        fs::create_dir_all(&target)
            .map_err(|error| CodeError::bad_request(format!("Cannot create: {error}")))?;
    } else {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| CodeError::bad_request(format!("Cannot create: {error}")))?;
        }
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|error| CodeError::bad_request(format!("Cannot create: {error}")))?;
    }
    Ok(CodeEntryCreate {
        path: relative_to_root(root, &target)?,
        is_dir,
    })
}

/// A name is one path segment. Separators would move the entry, and the rest
/// are characters Windows refuses.
const BAD_NAME_CHARS: &str = "/\\:*?\"<>|";

/// Rename one file or folder in place: the parent folder never changes.
pub fn rename_entry(root: &Path, path: &str, name: &str) -> Result<CodeRename, CodeError> {
    let name = name.trim();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.chars().any(|character| BAD_NAME_CHARS.contains(character))
    {
        return Err(CodeError::bad_request("That is not a usable name."));
    }
    let source = resolve_in_workspace(root, path)?;
    if source == root {
        return Err(CodeError::bad_request(
            "The workspace root cannot be renamed.",
        ));
    }
    if !source.exists() {
        return Err(CodeError::not_found("File or folder not found."));
    }
    let parent = source.parent().unwrap_or(root);
    let destination = parent.join(name);
    if destination.strip_prefix(root).is_err() {
        return Err(CodeError::forbidden());
    }
    if destination == source {
        return Ok(CodeRename {
            path: relative_to_root(root, &source)?,
        });
    }
    if destination.exists() {
        return Err(CodeError::conflict("Something already has that name."));
    }
    fs::rename(&source, &destination)
        .map_err(|error| CodeError::bad_request(format!("Cannot rename: {error}")))?;
    Ok(CodeRename {
        path: relative_to_root(root, &destination)?,
    })
}
