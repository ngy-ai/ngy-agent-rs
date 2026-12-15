//! Pure decisions behind the coding-mode page (ADR-111): which grammar a file
//! path gets, which rows a lazy tree currently shows, how search hits group by
//! file, and how `git status` codes read as a tone.
//!
//! The web page answered these inside React components and `utils/language.js`;
//! the window keeps them free of gpui so they can be tested directly.

use std::collections::{BTreeMap, BTreeSet};

use code_rs::{CodeEntry, CodeSearchMatch};

/// Monaco language ids from `web-admin/src/utils/language.js`.
const LANGUAGE_BY_EXTENSION: [(&str, &str); 48] = [
    ("bash", "shell"),
    ("c", "c"),
    ("cc", "cpp"),
    ("cfg", "ini"),
    ("cjs", "javascript"),
    ("conf", "ini"),
    ("cpp", "cpp"),
    ("cs", "csharp"),
    ("css", "css"),
    ("cxx", "cpp"),
    ("dart", "dart"),
    ("go", "go"),
    ("h", "c"),
    ("hpp", "cpp"),
    ("htm", "html"),
    ("html", "html"),
    ("ini", "ini"),
    ("java", "java"),
    ("js", "javascript"),
    ("json", "json"),
    ("jsonc", "json"),
    ("jsx", "javascript"),
    ("kt", "kotlin"),
    ("kts", "kotlin"),
    ("less", "less"),
    ("lua", "lua"),
    ("markdown", "markdown"),
    ("md", "markdown"),
    ("mjs", "javascript"),
    ("php", "php"),
    ("ps1", "powershell"),
    ("py", "python"),
    ("pyi", "python"),
    ("rb", "ruby"),
    ("rs", "rust"),
    ("scss", "scss"),
    ("sh", "shell"),
    ("sql", "sql"),
    ("svg", "xml"),
    ("swift", "swift"),
    ("toml", "ini"),
    ("ts", "typescript"),
    ("tsx", "typescript"),
    ("vue", "html"),
    ("xml", "xml"),
    ("yaml", "yaml"),
    ("yml", "yaml"),
    ("zsh", "shell"),
];

/// The grammar id for a workspace-relative path. Only the last segment is read
/// so a directory named `json/` does not decide the grammar of its contents.
pub(crate) fn code_language_for_path(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or("").to_lowercase();
    match name.as_str() {
        "dockerfile" => return "dockerfile",
        "makefile" => return "makefile",
        _ => {}
    }
    if let Some((_, extension)) = name.rsplit_once('.')
        && let Some((_, language)) = LANGUAGE_BY_EXTENSION
            .iter()
            .find(|(known, _)| *known == extension)
    {
        return language;
    }
    "plaintext"
}

/// The rows the explorer shows right now: every root entry, plus the children
/// of each expanded folder that has been loaded (lazily, never walked ahead).
pub(crate) fn code_tree_rows(
    root: &[CodeEntry],
    children: &BTreeMap<String, Vec<CodeEntry>>,
    expanded: &BTreeSet<String>,
) -> Vec<(usize, CodeEntry)> {
    let mut rows = Vec::new();
    collect_code_rows(root, 0, children, expanded, &mut rows);
    rows
}

fn collect_code_rows(
    entries: &[CodeEntry],
    depth: usize,
    children: &BTreeMap<String, Vec<CodeEntry>>,
    expanded: &BTreeSet<String>,
    out: &mut Vec<(usize, CodeEntry)>,
) {
    for entry in entries {
        out.push((depth, entry.clone()));
        if entry.is_dir
            && expanded.contains(&entry.path)
            && let Some(next) = children.get(&entry.path)
        {
            collect_code_rows(next, depth + 1, children, expanded, out);
        }
    }
}

/// Search hits grouped per file, in the order the scan first met each file —
/// the order `CodeSearchPanel` walks its `Map` insertion order.
pub(crate) fn code_search_groups(response: &code_rs::CodeSearchResponse) -> Vec<(String, Vec<CodeSearchMatch>)> {
    let mut groups: Vec<(String, Vec<CodeSearchMatch>)> = Vec::new();
    for hit in &response.matches {
        match groups.iter_mut().find(|(path, _)| *path == hit.path) {
            Some((_, hits)) => hits.push(hit.clone()),
            None => groups.push((hit.path.clone(), vec![hit.clone()])),
        }
    }
    groups
}

/// The three tones `CodeSourceControl.jsx` paints a status badge with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GitChangeTone {
    Untracked,
    Deleted,
    Added,
    Modified,
}

/// Group the working-tree changes by their containing folder for the tree view;
/// files at the root land under `""` first, then folders in first-seen order.
pub(crate) fn code_git_groups(
    changes: &[code_rs::CodeGitChange],
) -> Vec<(String, Vec<code_rs::CodeGitChange>)> {
    let mut groups: Vec<(String, Vec<code_rs::CodeGitChange>)> = Vec::new();
    for change in changes {
        let folder = change
            .path
            .rsplit_once('/')
            .map(|(head, _)| head.to_string())
            .unwrap_or_default();
        match groups.iter_mut().find(|(known, _)| *known == folder) {
            Some((_, items)) => items.push(change.clone()),
            None => groups.push((folder, vec![change.clone()])),
        }
    }
    // 根目录的文件排在文件夹前面（源里的树视图就是这么分的）。
    if let Some(index) = groups.iter().position(|(folder, _)| folder.is_empty())
        && index > 0
    {
        let root = groups.remove(index);
        groups.insert(0, root);
    }
    groups
}

/// `statusTone` in `CodeSourceControl.jsx`: `?` first, then `D`, then `A`.
pub(crate) fn git_change_tone(status: &str) -> GitChangeTone {
    if status.contains('?') {
        GitChangeTone::Untracked
    } else if status.contains('D') {
        GitChangeTone::Deleted
    } else if status.contains('A') {
        GitChangeTone::Added
    } else {
        GitChangeTone::Modified
    }
}

/// A tab is dirty when the editor text no longer equals what was read from disk.
pub(crate) fn code_tab_dirty(value: &str, saved: &str) -> bool {
    value != saved
}

/// The absolute path a "复制绝对路径" menu entry puts on the clipboard. Windows
/// roots use backslashes, POSIX roots keep slashes, trailing separators drop.
pub(crate) fn absolute_code_path(root: &str, relative: &str) -> String {
    let root = root.trim_end_matches(['/', '\\']);
    let separator = if root.contains('\\') { '\\' } else { '/' };
    let tail: Vec<&str> = relative.split('/').filter(|part| !part.is_empty()).collect();
    if root.is_empty() {
        tail.join(&separator.to_string())
    } else if tail.is_empty() {
        root.to_string()
    } else {
        format!("{root}{separator}{}", tail.join(&separator.to_string()))
    }
}

/// The ancestor folders that must be open for "在资源管理器中定位" to see a file:
/// `agent/task/x.md` -> `["agent", "agent/task"]`.
pub(crate) fn code_ancestor_folders(path: &str) -> Vec<String> {
    let mut parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    parts.pop();
    let mut folders = Vec::new();
    let mut prefix = String::new();
    for part in parts {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        folders.push(prefix.clone());
    }
    folders
}

/// The branch name is needed as plain text in the panel; this is just the one
/// fallback the panel applies when git answered without one.
pub(crate) fn code_git_branch_label(response: &code_rs::CodeGitResponse) -> &str {
    response.branch.as_str()
}
