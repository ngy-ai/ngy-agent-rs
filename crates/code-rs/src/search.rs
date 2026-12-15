//! Case-insensitive search over names and lines of text files.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths::relative_to_root;
use crate::{CodeError, MAX_SEARCH_FILES, MAX_SEARCH_FILE_BYTES, SKIP_DIRS};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeSearchMatch {
    pub path: String,
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeSearchResponse {
    pub query: String,
    pub matches: Vec<CodeSearchMatch>,
    #[serde(default)]
    pub truncated: bool,
}

/// Case-insensitive substring search over names and lines of text files.
/// `q` is the query text as typed; the caller enforces the API's 1..=200 route
/// bounds. `limit` defaults to [`crate::DEFAULT_SEARCH_RESULTS`].
pub fn search_files(
    root: &Path,
    q: &str,
    limit: usize,
) -> Result<CodeSearchResponse, CodeError> {
    let needle = q.to_lowercase();
    let limit = limit.max(1);
    let mut state = WalkState {
        root,
        needle: &needle,
        limit,
        matches: Vec::new(),
        scanned: 0,
    };
    let truncated = state.walk_dir(root);
    Ok(CodeSearchResponse {
        query: q.to_string(),
        matches: state.matches,
        truncated,
    })
}

struct WalkState<'a> {
    root: &'a Path,
    needle: &'a str,
    limit: usize,
    matches: Vec<CodeSearchMatch>,
    scanned: usize,
}

impl WalkState<'_> {
    /// Returns `true` once the scan stopped early (limit or file budget).
    fn walk_dir(&mut self, current: &Path) -> bool {
        let Ok(read) = fs::read_dir(current) else {
            return false;
        };
        let mut dirs: Vec<(String, PathBuf)> = Vec::new();
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        for entry in read.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if path.is_dir() {
                dirs.push((name, path));
            } else {
                files.push((name, path));
            }
        }
        dirs.sort_by(|left, right| left.0.cmp(&right.0));
        files.sort_by(|left, right| left.0.cmp(&right.0));
        dirs.retain(|(name, _)| !SKIP_DIRS.contains(&name.as_str()));
        for (name, path) in files {
            if name.ends_with(".pyc") {
                continue;
            }
            let relative = relative_to_root(self.root, &path).unwrap_or_default();
            self.scanned += 1;
            if self.scanned > MAX_SEARCH_FILES {
                return true;
            }
            if name.to_lowercase().contains(self.needle) {
                self.matches.push(CodeSearchMatch {
                    path: relative.clone(),
                    line: 0,
                    text: name,
                });
                if self.matches.len() >= self.limit {
                    return true;
                }
            }
            let Ok(metadata) = path.metadata() else {
                continue;
            };
            if metadata.len() > MAX_SEARCH_FILE_BYTES {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
            if normalized.is_empty() {
                continue;
            }
            let mut lines: Vec<&str> = normalized.split('\n').collect();
            if normalized.ends_with('\n') {
                lines.pop();
            }
            for (index, line) in lines.iter().enumerate() {
                if line.to_lowercase().contains(self.needle) {
                    let snippet: String = line.trim().chars().take(400).collect();
                    self.matches.push(CodeSearchMatch {
                        path: relative.clone(),
                        line: index + 1,
                        text: snippet,
                    });
                    if self.matches.len() >= self.limit {
                        return true;
                    }
                }
            }
        }
        for (_name, path) in dirs {
            if self.walk_dir(&path) {
                return true;
            }
        }
        false
    }
}
