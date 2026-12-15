//! Workspace project instructions (`AGENTS.md`), from `agent/agents_md.py`.
//!
//! The root file is inlined in the system prompt; nested files are only indexed,
//! with a note to read the nearest one before editing inside that folder.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub const AGENTS_FILENAME: &str = "AGENTS.md";
pub const LEGACY_FILENAME: &str = "AGENT.md";
pub const DEFAULT_MAX_BYTES: usize = 32 * 1024;
const SCAN_DEPTH: usize = 3;
const NESTED_FILE_LIMIT: usize = 20;
const SKIPPED_DIRS: [&str; 7] = [
    "node_modules",
    "__pycache__",
    "venv",
    "dist",
    "build",
    "target",
    "vendor",
];

#[derive(Debug, Clone, Copy)]
pub struct AgentsMdSettings {
    pub enabled: bool,
    pub max_bytes: usize,
}

impl Default for AgentsMdSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentsMdDocument {
    pub path: PathBuf,
    pub relative_path: String,
    pub content: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentsMdInstructions {
    pub root: Option<AgentsMdDocument>,
    pub nested: Vec<String>,
    pub skipped: usize,
}

impl AgentsMdInstructions {
    /// Debug-event form: what was loaded, without the instruction text itself.
    pub fn describe(&self) -> Value {
        json!({
            "root": self.root.as_ref().map(|doc| doc.relative_path.as_str()).unwrap_or(""),
            "root_chars": self.root.as_ref().map(|doc| doc.content.chars().count()).unwrap_or(0),
            "root_truncated": self.root.as_ref().map(|doc| doc.truncated).unwrap_or(false),
            "nested": self.nested,
            "nested_skipped": self.skipped,
        })
    }
}

/// `load_instructions`: read the workspace's instruction files, or `None`.
pub fn load_instructions(
    base_dir: Option<&str>,
    settings: Option<AgentsMdSettings>,
) -> Option<AgentsMdInstructions> {
    let settings = settings.unwrap_or_default();
    if !settings.enabled {
        return None;
    }
    let text = base_dir.unwrap_or("").trim();
    if text.is_empty() {
        return None;
    }
    let expanded = expand_user(text);
    if !expanded.is_dir() {
        return None;
    }
    let root = fs::canonicalize(&expanded).ok()?;
    let document = load_root(&root, settings.max_bytes);
    let (nested, skipped) = nested_paths(&root);
    if document.is_none() && nested.is_empty() {
        return None;
    }
    Some(AgentsMdInstructions {
        root: document,
        nested,
        skipped,
    })
}

fn expand_user(text: &str) -> PathBuf {
    if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(text)
}

pub fn append_project_instructions(prompt: &str, instructions: &AgentsMdInstructions) -> String {
    format!("{prompt}\n\n{}", format_instructions(instructions))
}

/// `format_instructions`: the Markdown block as the model sees it.
pub fn format_instructions(instructions: &AgentsMdInstructions) -> String {
    let mut blocks = Vec::new();
    if let Some(root) = &instructions.root {
        blocks.push(root_block(root));
    }
    if !instructions.nested.is_empty() {
        blocks.push(nested_block(
            &instructions.nested,
            instructions.skipped,
            instructions.root.is_some(),
        ));
    }
    blocks.join("\n\n")
}

fn root_block(document: &AgentsMdDocument) -> String {
    format!(
        "## Project instructions (AGENTS.md)\n\n\
         This workspace carries agent instructions in `AGENTS.md` (https://agents.md/): \
         project rules that apply to every task here. Follow them. A requirement stated \
         by the user in the conversation outranks them.\n\n\
         Instructions from `{}`:\n\n{}",
        document.relative_path, document.content
    )
}

fn nested_block(nested: &[String], skipped: usize, has_root: bool) -> String {
    let intro = if has_root {
        "### Nested AGENTS.md files\n\n\
         More specific instructions live closer to the code. Before editing files \
         below one of these folders, read its `AGENTS.md` with read_file: the closest \
         file takes precedence over the instructions above.\n"
    } else {
        "## Project instructions (AGENTS.md)\n\n\
         This workspace has no root `AGENTS.md`, but these folders carry their own \
         instructions (https://agents.md/). Read the one closest to the files you \
         touch before editing:\n"
    };
    let mut lines = vec![intro.to_string()];
    for path in nested {
        lines.push(format!("- `{path}`"));
    }
    if skipped > 0 {
        lines.push(format!(
            "- ({skipped} more not listed; find them with the glob tool, pattern `**/{AGENTS_FILENAME}`)"
        ));
    }
    lines.join("\n")
}

fn load_root(root: &Path, limit: usize) -> Option<AgentsMdDocument> {
    for name in [AGENTS_FILENAME, LEGACY_FILENAME] {
        let candidate = root.join(name);
        if !candidate.is_file() {
            continue;
        }
        if let Some(document) = read_document(&candidate, root, limit) {
            return Some(document);
        }
    }
    None
}

fn read_document(path: &Path, root: &Path, limit: usize) -> Option<AgentsMdDocument> {
    let bytes = fs::read(path).ok()?;
    let raw = String::from_utf8_lossy(strip_utf8_bom(&bytes)).to_string();
    let body = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim()
        .to_string();
    if body.is_empty() {
        return None;
    }
    let (mut content, truncated) = truncate(&body, limit);
    if truncated {
        content.push_str(&format!(
            "\n\n[Truncated at {limit} bytes: the byte cap set in the global config. \
             Ask the user, or read the rest with read_file.]"
        ));
    }
    let relative = path
        .strip_prefix(root)
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"));
    Some(AgentsMdDocument {
        path: path.to_path_buf(),
        relative_path: relative,
        content,
        truncated,
    })
}

fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

/// Cut on a byte boundary, never in the middle of a character.
fn truncate(text: &str, limit: usize) -> (String, bool) {
    let data = text.as_bytes();
    if data.len() <= limit {
        return (text.to_string(), false);
    }
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_string(), true)
}

fn skipped(dirname: &str) -> bool {
    dirname.starts_with('.') || SKIPPED_DIRS.contains(&dirname)
}

fn instruction_name(dirnames: &std::collections::BTreeSet<String>) -> Option<&'static str> {
    for name in [AGENTS_FILENAME, LEGACY_FILENAME] {
        if dirnames.contains(name) {
            return Some(name);
        }
    }
    None
}

/// `_nested_paths`: breadth-first walk up to `SCAN_DEPTH`, sorted by depth then path.
fn nested_paths(root: &Path) -> (Vec<String>, usize) {
    let mut found: Vec<(usize, String)> = Vec::new();
    let mut queue: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((current, depth)) = queue.pop() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        let mut files = std::collections::BTreeSet::new();
        let mut dirs: Vec<String> = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                dirs.push(name);
            } else {
                files.insert(name);
            }
        }
        if let Some(name) = instruction_name(&files) {
            if depth > 0 {
                let relative = current
                    .strip_prefix(root)
                    .map(|relative| relative.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                let path = if relative.is_empty() {
                    name.to_string()
                } else {
                    format!("{relative}/{name}")
                };
                found.push((depth, path));
            }
        }
        if depth < SCAN_DEPTH {
            dirs.sort();
            // Push in reverse so pop() visits in sorted order; order only affects the
            // final sort anyway, which is by (depth, path).
            for dir in dirs.into_iter().rev().filter(|dir| !skipped(dir)) {
                queue.push((current.join(dir), depth + 1));
            }
        }
    }
    found.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    let paths: Vec<String> = found
        .iter()
        .take(NESTED_FILE_LIMIT)
        .map(|(_, path)| path.clone())
        .collect();
    let skipped_count = found.len().saturating_sub(NESTED_FILE_LIMIT);
    (paths, skipped_count)
}
