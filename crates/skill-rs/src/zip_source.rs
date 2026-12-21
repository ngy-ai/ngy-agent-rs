//! A ZIP archive as a skill source: bytes in, a validated file list out.
//!
//! One common top-level folder - what GitHub and most archive tools wrap a skill
//! in - is stripped, and the folder (or archive) name becomes the fallback skill
//! name when the caller does not choose one.

use std::io::{Cursor, Read};

use zip::ZipArchive;

use super::SKILL_FILE_NAMES;
use super::install::{
    MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES, SkillFile, SourceError, validated_relative_path,
};

/// Entries that are archive tooling noise rather than skill content.
const SKIP_BASENAMES: [&str; 2] = [".DS_Store", "Thumbs.db"];
const SKIP_PREFIXES: [&str; 1] = ["__MACOSX/"];

struct Entry {
    index: usize,
    filename: String,
    size: u64,
}

/// Read one ZIP archive into `(skill_name, files)` without writing anything.
pub fn zip_bytes_to_files(
    data: &[u8],
    fallback_name: &str,
    name: &str,
) -> Result<(String, Vec<SkillFile>), SourceError> {
    let unreadable = || SourceError::Invalid("The file is not a readable ZIP archive.".to_string());
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(|_| unreadable())?;

    let mut entries: Vec<Entry> = Vec::new();
    for index in 0..archive.len() {
        let file = archive.by_index_raw(index).map_err(|_| unreadable())?;
        let filename = file.name().to_string();
        if filename.ends_with('/') {
            continue;
        }
        if SKIP_PREFIXES
            .iter()
            .any(|prefix| filename.starts_with(prefix))
        {
            continue;
        }
        let basename = filename.rsplit('/').next().unwrap_or("");
        if SKIP_BASENAMES.contains(&basename) {
            continue;
        }
        entries.push(Entry {
            index,
            filename,
            size: file.size(),
        });
    }
    if entries.is_empty() {
        return Err(SourceError::Invalid(
            "The archive holds no files.".to_string(),
        ));
    }
    if entries.len() > MAX_FILES {
        return Err(SourceError::Invalid(format!(
            "A skill may hold at most {MAX_FILES} files."
        )));
    }

    let top = single_top_folder(&entries);
    let mut files: Vec<SkillFile> = Vec::with_capacity(entries.len());
    let mut total = 0usize;
    for entry in &entries {
        let path = stripped_path(&entry.filename, &top)?;
        let content = decoded_entry(&mut archive, entry, &path)?;
        total += content.len();
        if total > MAX_TOTAL_BYTES {
            return Err(SourceError::Invalid(format!(
                "The skill exceeds the {} MiB total size limit.",
                MAX_TOTAL_BYTES / (1024 * 1024)
            )));
        }
        files.push(SkillFile { path, content });
    }

    let has_root_skill = files
        .iter()
        .any(|file| !file.path.contains('/') && SKILL_FILE_NAMES.contains(&file.path.as_str()));
    if !has_root_skill {
        return Err(SourceError::Invalid(
            "The archive has no SKILL.md at the skill's top level; pack the skill \
             folder itself (the folder that contains SKILL.md), not a parent folder."
                .to_string(),
        ));
    }

    let skill_name = name.trim();
    let skill_name = if !skill_name.is_empty() {
        skill_name.to_string()
    } else if !top.is_empty() {
        top
    } else {
        fallback_name.trim().to_string()
    };
    if skill_name.is_empty() {
        return Err(SourceError::Invalid(
            "Cannot derive a skill name from the archive; pass an explicit name.".to_string(),
        ));
    }
    Ok((skill_name, files))
}

/// The one common top-level folder, or `""` when the archive is flat.
fn single_top_folder(entries: &[Entry]) -> String {
    let mut tops: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for entry in entries {
        let Some((first, _rest)) = entry.filename.split_once('/') else {
            return String::new();
        };
        tops.insert(first);
    }
    if tops.len() == 1 {
        tops.into_iter().next().unwrap_or_default().to_string()
    } else {
        String::new()
    }
}

/// The entry's path relative to the stripped top folder, validated safe.
fn stripped_path(filename: &str, top: &str) -> Result<String, SourceError> {
    let mut path = filename.replace('\\', "/");
    if !top.is_empty() {
        let prefix = format!("{top}/");
        if let Some(rest) = path.strip_prefix(&prefix) {
            path = rest.to_string();
        }
    }
    validated_relative_path(&normpath(&path))
}

/// Python's `posixpath.normpath`, narrowed to the relative names ZIP entries use.
fn normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let initial_slashes = if path.starts_with("//") && !path.starts_with("///") {
        2
    } else if path.starts_with('/') {
        1
    } else {
        0
    };
    let mut components: Vec<&str> = Vec::new();
    for component in path.split('/') {
        if component.is_empty() || component == "." {
            continue;
        }
        if component != ".."
            || (initial_slashes == 0 && components.is_empty())
            || components.last() == Some(&"..")
        {
            components.push(component);
        } else if !components.is_empty() {
            components.pop();
        }
    }
    let mut result = "/".repeat(initial_slashes);
    result.push_str(&components.join("/"));
    if result.is_empty() {
        ".".to_string()
    } else {
        result
    }
}

/// One entry as UTF-8 text, bounded; a binary resource is refused.
fn decoded_entry(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    entry: &Entry,
    path: &str,
) -> Result<String, SourceError> {
    if entry.size > MAX_FILE_BYTES as u64 {
        return Err(SourceError::Invalid(format!(
            "File {} is larger than the {} KiB per-file limit.",
            pycompat::string_repr(path),
            MAX_FILE_BYTES / 1024
        )));
    }
    let mut file = archive
        .by_index(entry.index)
        .map_err(|_| SourceError::Invalid("The file is not a readable ZIP archive.".to_string()))?;
    let mut raw = Vec::new();
    file.read_to_end(&mut raw)
        .map_err(|_| SourceError::Invalid("The file is not a readable ZIP archive.".to_string()))?;
    String::from_utf8(raw).map_err(|_| {
        SourceError::Invalid(format!(
            "File {} is not UTF-8 text; a skill archive may only hold text resources.",
            pycompat::string_repr(path)
        ))
    })
}
