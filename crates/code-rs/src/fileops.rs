//! File and folder operations behind the code view's explorer, editor and
//! version-control panels (port of the endpoints in `routes/code_api.py`).

use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths::{
    absolute_code_path, relative_to_root, resolve_absolute_path, resolve_in_workspace,
    resolve_path,
};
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeCopy {
    pub dir: String,
    pub copied: Vec<String>,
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

/// 读一份文本文件的内容与字节数：二进制 / 过大仍以 415 / 413 拒绝，不截断。
fn read_text_at(target: &Path) -> Result<(String, u64), CodeError> {
    if !target.is_file() {
        return Err(CodeError::not_found("File not found."));
    }
    let mut head = [0u8; 8192];
    let (head_len, size) = {
        let mut handle = File::open(target)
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
    let data = fs::read(target)
        .map_err(|error| CodeError::bad_request(format!("Cannot read file: {error}")))?;
    Ok((String::from_utf8_lossy(&data).into_owned(), data.len() as u64))
}

/// The text of one file. Binary and oversized files are refused, not mangled.
pub fn read_file(root: &Path, path: &str) -> Result<CodeFile, CodeError> {
    let target = resolve_in_workspace(root, path)?;
    let (content, size) = read_text_at(&target)?;
    Ok(CodeFile {
        path: relative_to_root(root, &target)?,
        content,
        size,
        truncated: false,
    })
}

/// 工作区之外的一个文件（ADR-181）：只在用户确认打开后由窗口调用；`path`
/// 必须本身就是绝对路径（相对串 403），工作区的沙箱没有放宽。
pub fn read_absolute_file(path: &str) -> Result<CodeFile, CodeError> {
    let target = resolve_absolute_path(path)?;
    let (content, size) = read_text_at(&target)?;
    Ok(CodeFile {
        path: absolute_code_path(&target).unwrap_or_else(|| path.to_string()),
        content,
        size,
        truncated: false,
    })
}

fn stat_at(target: &Path) -> Result<u64, CodeError> {
    if !target.is_file() {
        return Err(CodeError::not_found("File not found."));
    }
    let metadata = target
        .metadata()
        .map_err(|error| CodeError::bad_request(format!("Cannot read file: {error}")))?;
    Ok(metadata.len())
}

/// Size and relative path of one file, used by media and blocked-file cards
/// without reading its bytes.
pub fn stat_file(root: &Path, path: &str) -> Result<CodeFileStat, CodeError> {
    let target = resolve_in_workspace(root, path)?;
    let size = stat_at(&target)?;
    Ok(CodeFileStat {
        path: relative_to_root(root, &target)?,
        size,
    })
}

/// `stat_file` 的工作区外版本（ADR-181）：同样的字节数，路径记绝对写法。
pub fn stat_absolute_file(path: &str) -> Result<CodeFileStat, CodeError> {
    let target = resolve_absolute_path(path)?;
    let size = stat_at(&target)?;
    Ok(CodeFileStat {
        path: absolute_code_path(&target).unwrap_or_else(|| path.to_string()),
        size,
    })
}

fn write_at(target: &Path, content: &str) -> Result<u64, CodeError> {
    if target.is_dir() {
        return Err(CodeError::bad_request("Path is a folder."));
    }
    let data = content.as_bytes();
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| CodeError::internal(format!("Cannot write file: {error}")))?;
    }
    fs::write(target, data)
        .map_err(|error| CodeError::internal(format!("Cannot write file: {error}")))?;
    Ok(data.len() as u64)
}

/// Save one file. Missing parent folders are created.
pub fn write_file(root: &Path, path: &str, content: &str) -> Result<CodeFileWrite, CodeError> {
    let target = resolve_in_workspace(root, path)?;
    let size = write_at(&target, content)?;
    Ok(CodeFileWrite {
        path: relative_to_root(root, &target)?,
        size,
    })
}

/// `write_file` 的工作区外版本（ADR-181）：写回用户确认打开的那个绝对路径。
pub fn write_absolute_file(path: &str, content: &str) -> Result<CodeFileWrite, CodeError> {
    let target = resolve_absolute_path(path)?;
    let size = write_at(&target, content)?;
    Ok(CodeFileWrite {
        path: absolute_code_path(&target).unwrap_or_else(|| path.to_string()),
        size,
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

/// Copy files dragged in from the operating system into one folder inside the
/// workspace (ADR-182). Only files are copied: folders are skipped. Existing
/// destinations and duplicate names inside one batch are a 409 checked before
/// anything is written, so a drop neither overwrites nor leaves half a batch.
pub fn copy_files_into(
    root: &Path,
    dir: &str,
    sources: &[PathBuf],
) -> Result<CodeCopy, CodeError> {
    let target_dir = resolve_in_workspace(root, dir)?;
    if !target_dir.is_dir() {
        return Err(CodeError::not_found("Folder not found."));
    }
    let mut plan: Vec<(PathBuf, PathBuf)> = Vec::new();
    for source in sources {
        let source = resolve_path(source);
        if source.is_dir() {
            continue;
        }
        if !source.is_file() {
            return Err(CodeError::not_found("File not found."));
        }
        let Some(name) = source.file_name() else {
            return Err(CodeError::bad_request("Cannot copy: nameless file."));
        };
        let destination = target_dir.join(name);
        if destination.exists() || plan.iter().any(|(_, planned)| planned == &destination) {
            return Err(CodeError::conflict(format!(
                "{} already exists.",
                name.to_string_lossy()
            )));
        }
        plan.push((source, destination));
    }
    let mut copied = Vec::new();
    for (source, destination) in plan {
        fs::copy(&source, &destination)
            .map_err(|error| CodeError::bad_request(format!("Cannot copy file: {error}")))?;
        copied.push(relative_to_root(root, &destination)?);
    }
    Ok(CodeCopy {
        dir: relative_to_root(root, &target_dir)?,
        copied,
    })
}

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
