//! The skills library, from `agent/skills.py` and `agent/runtime/config.py`.
//!
//! Every skill is one folder under one of the configured roots. This module is the
//! first read in the port whose answer comes from the **file system instead of
//! SQLite**, which changes what can go wrong: the ordering is the directory's, the
//! text is whatever the file holds, and a folder without a `SKILL.md`'s replacements
//! is still a skill. The rules reproduced here are all of those:
//!
//! * folder order is `name.lower()`, and the sort is **stable** — Python's is, so
//!   two folders that differ only by case keep the order the directory listed them;
//! * hidden folders (leading `.`) and plain files are skipped before anything is read;
//! * `SKILL.md` / `skill.md` / `Skill.md` are tried in that order, and an unreadable
//!   one falls through to the next rather than failing the scan;
//! * the display name and description come from `---` frontmatter, and each falls
//!   back on its own: the folder name, and the first body line that is neither blank
//!   nor a heading.
//!
//! The frontmatter reader has two shapes worth naming, because both are reachable
//! from a real file and neither is what a person would guess:
//!
//! * an **unterminated** block is discarded entirely — the whole document, opening
//!   `---` included, is treated as body, so its description can come out as `---`;
//! * an **empty** value (`name:`) is falsy in Python, so it falls back exactly like a
//!   missing key.
//!
//! The two write routes live here as well, because both of them are file system
//! questions too: `import_skill` copies a folder in, `delete_skill_from_roots`
//! removes one. Their rules are the source's, including the ones that look like
//! accidents — a blank source is `"."`, so it names the root itself and collides
//! with it; a root path occupied by a file comes back as a **conflict**, because the
//! route catches `FileExistsError` around a call whose first statement also raises
//! it.

use serde::Serialize;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// The file names `read_skill_metadata` accepts, in the order it tries them.
pub const SKILL_FILE_NAMES: [&str; 3] = ["SKILL.md", "skill.md", "Skill.md"];

/// `os.pathsep`: what separates the paths in `SKILLS_ROOT`.
const PATH_SEP: char = if cfg!(windows) { ';' } else { ':' };

/// One configured root folder (`SkillRoot` in `dao/settings.py`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkillRoot {
    pub path: String,
    pub is_default: bool,
}

/// One skill folder, as `list_skills` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skill {
    /// The folder name. Saving a skill again replaces this name, so it is the id.
    pub name: String,
    /// The frontmatter `name`, or the folder name when there is none.
    pub display_name: String,
    /// The frontmatter `description`, or the first body line, or `""`.
    pub description: String,
    /// The folder, spelled the way the root was spelled plus this folder.
    pub path: String,
    /// Which root produced it. Added by `list_skills_in_roots`, not by the scan —
    /// two roots can hold a folder of the same name and both are listed.
    pub root: String,
}

/// `normalize_skills_roots`: drop blanks and duplicates, keep exactly one default.
///
/// Duplicates are compared the way `os.path.normcase` does it, so `E:/skills` and
/// `e:\skills\` are one folder and cannot be scanned twice. The spelling of the
/// first entry is what survives, because that is the one a person typed first.
pub fn normalize_roots(entries: &[SkillRoot]) -> Vec<SkillRoot> {
    let mut roots: Vec<SkillRoot> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for entry in entries {
        let path = entry.path.trim();
        if path.is_empty() {
            continue;
        }
        let key = norm_key(path);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        roots.push(SkillRoot {
            path: path.to_string(),
            is_default: entry.is_default,
        });
    }
    if !roots.is_empty() && !roots.iter().any(|root| root.is_default) {
        roots[0].is_default = true;
    }
    // Two `is_default` flags are a stored mistake; the first one wins.
    let mut default_seen = false;
    for root in &mut roots {
        if !root.is_default {
            continue;
        }
        if default_seen {
            root.is_default = false;
        } else {
            default_seen = true;
        }
    }
    roots
}

/// `resolve_skills_roots`: the stored roots, else `SKILLS_ROOT`, else the default.
///
/// Empty stored roots are *not* the same as none: the source tests truthiness, so
/// `[]` falls through to the environment variable. `None` is "nothing usable was
/// saved"; only then is the legacy `SKILLS_ROOT` consulted.
pub fn resolve_roots(
    stored: Option<&[SkillRoot]>,
    skills_root_env: Option<&str>,
    default_dir: &str,
) -> Vec<SkillRoot> {
    if let Some(stored) = stored {
        if !stored.is_empty() {
            return normalize_roots(stored);
        }
    }
    if let Some(value) = skills_root_env {
        if !value.trim().is_empty() {
            // The first *entry* is marked before normalization, matching the
            // generator expression in the source — a blank first path therefore
            // loses its flag, and normalization then promotes the first remaining.
            let entries: Vec<SkillRoot> = value
                .split(PATH_SEP)
                .enumerate()
                .map(|(index, part)| SkillRoot {
                    path: part.trim().to_string(),
                    is_default: index == 0,
                })
                .collect();
            return normalize_roots(&entries);
        }
    }
    vec![SkillRoot {
        path: default_dir.to_string(),
        is_default: true,
    }]
}

/// `resolve_skills_root`: where an imported skill is copied.
pub fn resolve_root(roots: &[SkillRoot]) -> String {
    roots
        .iter()
        .find(|root| root.is_default)
        .or_else(|| roots.first())
        .map(|root| root.path.clone())
        .unwrap_or_default()
}

/// `list_skills`: every skill folder directly under `root`.
pub fn list_skills(root: &str) -> Vec<Skill> {
    // `if not root`: an unset root is an empty list, not the current directory.
    if root.is_empty() {
        return Vec::new();
    }
    let root_path = expand_user(root);
    if !root_path.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(&root_path) else {
        // `iterdir` raises for a folder the process cannot list; the source does not
        // catch it, but a page that shows nothing beats a page that crashes.
        return Vec::new();
    };
    let mut children: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    // Stable, and keyed on the lower-cased name only: Python's `sorted` is stable and
    // its key is `item.name.lower()`, so folders that differ only by case keep the
    // order the directory listed them in.
    children.sort_by_cached_key(|path| file_name(path).to_lowercase());

    let mut skills = Vec::new();
    for child in children {
        let name = file_name(&child);
        if !child.is_dir() || name.starts_with('.') {
            continue;
        }
        let (display_name, description) = read_metadata(&child, &name);
        skills.push(Skill {
            name,
            display_name,
            description,
            path: child.to_string_lossy().into_owned(),
            root: String::new(),
        });
    }
    skills
}

/// `list_skills_in_roots`: every root's folders in root order, each tagged with it.
pub fn list_skills_in_roots(roots: &[SkillRoot]) -> Vec<Skill> {
    let mut skills = Vec::new();
    for entry in roots {
        for mut skill in list_skills(&entry.path) {
            skill.root = entry.path.clone();
            skills.push(skill);
        }
    }
    skills
}

/// What `POST /api/skills/import` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportedSkill {
    /// The folder name that was copied, which is also the skill's id.
    pub name: String,
    /// The folder that now exists, spelled the way the root was spelled.
    pub path: String,
}

/// Why an import was refused. The four answers are the route's four.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    /// No root to copy into (`ValueError` in the source) — 400.
    Invalid,
    /// The source is not a folder (`FileNotFoundError`) — 404.
    NotFound,
    /// The name is already taken, or the root is occupied by a file — 409.
    ///
    /// The second case is the source's own accident and is kept on purpose: the
    /// route catches `FileExistsError` around the whole call, and `mkdir` raises the
    /// same type, so "the root path is a file" comes back as a conflict carrying the
    /// operating system's sentence. The port keeps the status and says something a
    /// person can act on.
    Conflict(String),
    /// The copy itself failed — 500.
    Store(String),
}

impl ImportError {
    pub fn status(&self) -> u16 {
        match self {
            Self::Invalid => 400,
            Self::NotFound => 404,
            Self::Conflict(_) => 409,
            Self::Store(_) => 500,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Invalid => "没有配置技能根文件夹。".to_string(),
            Self::NotFound => "源文件夹不存在。".to_string(),
            Self::Conflict(message) | Self::Store(message) => message.clone(),
        }
    }

    /// The coarse answer the fixture can compare: the route's English sentences are
    /// the server's, and the window speaks Chinese (ADR-035).
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::NotFound => "not-found",
            Self::Conflict(_) => "conflict",
            Self::Store(_) => "store",
        }
    }
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.detail())
    }
}

impl std::error::Error for ImportError {}

/// Why a delete was refused: the route has only two answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteError {
    /// No root holds a folder of that name — 404.
    NotFound,
    /// `rmtree` failed — 500.
    Store(String),
}

impl DeleteError {
    pub fn status(&self) -> u16 {
        match self {
            Self::NotFound => 404,
            Self::Store(_) => 500,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::NotFound => "未找到这个技能。".to_string(),
            Self::Store(message) => message.clone(),
        }
    }

    pub fn reason(&self) -> &'static str {
        match self {
            Self::NotFound => "not-found",
            Self::Store(_) => "store",
        }
    }
}

impl std::fmt::Display for DeleteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.detail())
    }
}

impl std::error::Error for DeleteError {}

/// `POST /api/skills/import`, as the route spells it: two fields, both stripped,
/// and a blank root meaning "the default one".
///
/// The split matters: `import_skill` below is the library call and refuses a blank
/// root, while the route never passes one — it resolves the default first. A window
/// has no list of roots in hand when it imports, so it asks this one.
pub fn import_into_roots(
    roots: &[SkillRoot],
    root: &str,
    source: &str,
) -> Result<ImportedSkill, ImportError> {
    let root = root.trim();
    let root = if root.is_empty() {
        resolve_root(roots)
    } else {
        root.to_string()
    };
    import_skill(&root, source.trim())
}

/// `import_skill`: copy a local folder into a root as a new skill.
///
/// The route strips both fields before the library sees them, so the blank-source
/// case is `Path("")` — which is `"."`, a folder that exists, whose name is empty,
/// and whose target is therefore the root itself. That case answers **409 with an
/// empty name**, which is what the fixture records; it is not a typo.
pub fn import_skill(root: &str, source: &str) -> Result<ImportedSkill, ImportError> {
    if root.is_empty() {
        return Err(ImportError::Invalid);
    }
    let source_path = if source.is_empty() {
        PathBuf::from(".")
    } else {
        expand_user(source)
    };
    if !source_path.is_dir() {
        return Err(ImportError::NotFound);
    }
    let root_path = expand_user(root);
    // `mkdir(parents=True, exist_ok=True)`: a missing root is created, an existing
    // folder is fine, and an existing *file* is the conflict described above.
    if let Err(error) = fs::create_dir_all(&root_path) {
        return Err(match error.kind() {
            std::io::ErrorKind::AlreadyExists => {
                ImportError::Conflict(format!("根文件夹不是文件夹：{root}"))
            }
            _ => ImportError::Store(format!("创建根文件夹失败：{error}")),
        });
    }
    let name = file_name(&source_path);
    let target = root_path.join(&name);
    if target.exists() {
        return Err(ImportError::Conflict(format!(
            "已存在同名技能「{name}」。"
        )));
    }
    copy_tree(&source_path, &target).map_err(|error| ImportError::Store(format!("复制技能失败：{error}")))?;
    Ok(ImportedSkill {
        name,
        path: display_path(&target),
    })
}

/// `resolve_skill_dir`: a skill folder that is a **direct** child of `root`.
///
/// Both sides are resolved before the parent is compared, so `..`, `.` and a
/// symlink that points elsewhere all fail the check — the source deletes folders it
/// can see are inside the root, and nothing else.
pub fn resolve_skill_dir(root: &str, name: &str) -> Option<PathBuf> {
    if root.is_empty() || name.is_empty() || name.contains('/') || name.contains('\\') {
        return None;
    }
    // `Path.resolve()` on a path that does not exist still answers; `canonicalize`
    // refuses. The only caller then asks `is_dir()`, so both end at `None`.
    let root_path = fs::canonicalize(expand_user(root)).ok()?;
    let target = fs::canonicalize(root_path.join(name)).ok()?;
    if target.parent() != Some(root_path.as_path()) || !target.is_dir() {
        return None;
    }
    Some(target)
}

/// `find_skill_dir`: the first root that holds `name`, limited to `root` when named.
///
/// The limit is compared the way the roots editor deduplicates: `norm_key`, i.e.
/// `normcase(normpath(…))`, so a trailing separator or another case is the same root.
pub fn find_skill_dir(roots: &[SkillRoot], name: &str, root: &str) -> Option<PathBuf> {
    let wanted = if root.is_empty() {
        String::new()
    } else {
        norm_key(root)
    };
    for entry in roots {
        if !wanted.is_empty() && norm_key(&entry.path) != wanted {
            continue;
        }
        if let Some(target) = resolve_skill_dir(&entry.path, name) {
            return Some(target);
        }
    }
    None
}

/// `delete_skill_from_roots`: remove the folder from the root that holds it.
pub fn delete_skill_from_roots(
    roots: &[SkillRoot],
    name: &str,
    root: &str,
) -> Result<(), DeleteError> {
    let target = find_skill_dir(roots, name, root).ok_or(DeleteError::NotFound)?;
    fs::remove_dir_all(&target)
        .map_err(|error| DeleteError::Store(format!("删除技能失败：{error}")))
}

/// `shutil.copytree(source, target)` with `symlinks=False`: folders are recreated,
/// files are copied byte for byte, hidden entries ride along, and a symlink copies
/// what it points at.
fn copy_tree(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::create_dir(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        // `metadata` follows a symlink; a link to a folder therefore copies the
        // folder, which is what `copytree` without `symlinks=True` does.
        if fs::metadata(&from)?.is_dir() {
            copy_tree(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// `str(Path)`: on Windows the source renders every separator as `\`, including
/// ones the caller typed as `/`.
fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text
    }
}

/// `read_skill_metadata`: `(display_name, description)` for one skill folder.
fn read_metadata(skill_dir: &Path, folder_name: &str) -> (String, String) {
    for filename in SKILL_FILE_NAMES {
        let skill_file = skill_dir.join(filename);
        if !skill_file.is_file() {
            continue;
        }
        // The source reads with `errors="replace"`, so a file that is not UTF-8 still
        // reports a name and a description instead of being skipped.
        let Ok(bytes) = fs::read(&skill_file) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let (meta, body) = split_frontmatter(&text);
        let display_name = meta
            .get("name")
            .filter(|value| !value.is_empty())
            .cloned()
            .unwrap_or_else(|| folder_name.to_string());
        let description = meta
            .get("description")
            .filter(|value| !value.is_empty())
            .cloned()
            .unwrap_or_else(|| first_body_line(&body));
        return (display_name, description);
    }
    (folder_name.to_string(), String::new())
}

/// `_split_frontmatter`: `(mapping, body)` for a `---` delimited document.
///
/// The mapping is empty and the body is the whole text when the first line is not
/// `---`, and also when the closing `---` never arrives — the source iterates to the
/// end and then returns `({}, text)`, which is why an unterminated block shows its
/// opening delimiter as the description.
fn split_frontmatter(text: &str) -> (HashMap<String, String>, String) {
    // `str::lines` splits on `\n` and drops a trailing `\r`, which covers the two
    // endings a text file uses. Python's `splitlines` also splits on `\r` alone and
    // on a few control characters; a SKILL.md with those is not a case worth
    // reproducing, and would read the same way anyway.
    let lines: Vec<&str> = text.lines().collect();
    if lines.first().map(|line| line.trim()) != Some("---") {
        return (HashMap::new(), text.to_string());
    }
    let mut meta = HashMap::new();
    for index in 1..lines.len() {
        let line = lines[index];
        if line.trim() == "---" {
            return (meta, lines[index + 1..].join("\n"));
        }
        // `line.partition(":")`: the key is trimmed and lower-cased, and the value is
        // trimmed then stripped of surrounding quotes in either style. Only the first
        // colon separates, so a description may contain one.
        if let Some((key, value)) = line.split_once(':') {
            meta.insert(
                key.trim().to_lowercase(),
                value.trim().trim_matches('"').trim_matches('\'').to_string(),
            );
        }
    }
    (HashMap::new(), text.to_string())
}

/// `_first_body_line`: the first line that is neither blank nor a heading.
fn first_body_line(body: &str) -> String {
    for line in body.lines() {
        let stripped = line.trim();
        if !stripped.is_empty() && !stripped.starts_with('#') {
            return stripped.to_string();
        }
    }
    String::new()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `Path.expanduser()` for the shapes a configured root can take: `~`, `~/x`, `~\x`.
fn expand_user(path: &str) -> PathBuf {
    let Some(rest) = path.strip_prefix('~') else {
        return PathBuf::from(path);
    };
    if !rest.is_empty() && !rest.starts_with(['/', '\\']) {
        return PathBuf::from(path);
    }
    let home = if cfg!(windows) {
        env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"))
    } else {
        env::var_os("HOME")
    };
    match home {
        Some(home) => Path::new(&home).join(rest.trim_start_matches(['/', '\\'])),
        // No home to expand into: `~` stays a relative name, like the shell would.
        None => PathBuf::from(path),
    }
}

/// `os.path.normcase(os.path.normpath(path))`, for the duplicate check only.
fn norm_key(path: &str) -> String {
    let normalized = norm_path(path);
    if cfg!(windows) {
        normalized.to_lowercase()
    } else {
        normalized
    }
}

/// `os.path.normpath`. Only the parts that decide equality are reproduced: separator
/// style, `.` / `..` segments, repeated separators, and a trailing separator.
fn norm_path(path: &str) -> String {
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let text: String = if cfg!(windows) {
        path.chars()
            .map(|c| if c == '/' { '\\' } else { c })
            .collect()
    } else {
        path.to_string()
    };
    let (prefix, rest) = split_prefix(&text, sep);
    let absolute = rest.starts_with(sep);
    let mut segments: Vec<&str> = Vec::new();
    for segment in rest.split(sep) {
        match segment {
            "" | "." => {}
            // `..` at the root has nowhere to go, which is also what normpath does.
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut out = prefix;
    if absolute && !out.ends_with(sep) {
        out.push(sep);
    }
    out.push_str(&segments.join(&sep.to_string()));
    if out.is_empty() {
        return ".".to_string();
    }
    out
}

/// The part of a path that is not a segment: `C:` on Windows, `\\server\share` for
/// a UNC path.
fn split_prefix(text: &str, _sep: char) -> (String, String) {
    if !cfg!(windows) {
        return (String::new(), text.to_string());
    }
    if let Some(unc) = text.strip_prefix("\\\\") {
        let mut parts = unc.splitn(3, '\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("");
        return (format!("\\\\{server}\\{share}"), rest.to_string());
    }
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        return (text[..2].to_string(), text[2..].to_string());
    }
    (String::new(), text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// `dao-rs/fixtures/skills.json`, produced by `fixtures/gen_skills.py` from the
    /// real scanner.
    fn fixture() -> Value {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dao-rs/fixtures/skills.json");
        let text = fs::read_to_string(&path).expect("skills.json");
        serde_json::from_str(&text).expect("skills.json parses")
    }

    fn to_json<T: Serialize>(value: &T) -> Value {
        serde_json::to_value(value).expect("serializes")
    }

    /// Rebuild a recorded tree under `base` and answer the substituted roots.
    ///
    /// The fixture keys paths as `<rootN>/…`; the scan has to see real folders, so
    /// every key is mapped onto `base` before it is created. Returns the roots with
    /// their real spelling, which is what `list_skills_in_roots` is handed.
    fn plant(base: &Path, tree: &Value) -> Vec<SkillRoot> {
        let roots: Vec<String> = tree["roots"]
            .as_array()
            .expect("roots")
            .iter()
            .map(|root| root.as_str().unwrap_or_default().to_string())
            .collect();
        let planted: Vec<String> = roots
            .iter()
            .enumerate()
            .map(|(index, _)| base.join(format!("root{index}")).to_string_lossy().into_owned())
            .collect();

        // Empty roots are recorded because a folder that exists and holds nothing
        // answers differently from one that does not exist — in the log, not in the
        // answer, so a test that skipped it could not tell the two apart.
        for dir in tree["dirs"].as_array().expect("dirs") {
            let dir = dir.as_str().unwrap_or_default();
            let target = to_local(&substitute(dir, &roots, &planted));
            assert!(
                !target.is_empty() && !target.contains('<'),
                "dir {dir:?} became {target:?}"
            );
            fs::create_dir_all(&target).expect("create dir");
        }
        for (key, text) in tree["files"].as_object().expect("files") {
            let relative = to_local(&substitute(key, &roots, &planted));
            let path = Path::new(&relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent");
            }
            fs::write(path, text.as_str().unwrap_or_default()).expect("write file");
        }
        // A skill folder with no candidate file (`epsilon`) is a skill too: its name
        // is the display name and its description is empty.
        for skill in tree["skills"].as_array().expect("skills") {
            let path = to_local(&substitute(
                skill["path"].as_str().unwrap_or_default(),
                &roots,
                &planted,
            ));
            fs::create_dir_all(path).expect("create skill dir");
        }

        planted
            .into_iter()
            .enumerate()
            .map(|(index, path)| SkillRoot {
                path,
                is_default: index == 0,
            })
            .collect()
    }

    /// The fixture records Windows-style paths because that is what the dump saw;
    /// a test on another platform has to spell them the way its own file system does.
    fn to_local(path: &str) -> String {
        let sep = std::path::MAIN_SEPARATOR;
        path.replace('/', &sep.to_string())
            .replace('\\', &sep.to_string())
    }

    fn substitute(text: &str, from: &[String], to: &[String]) -> String {
        for (index, prefix) in from.iter().enumerate() {
            if text == prefix.as_str() {
                return to[index].clone();
            }
            for sep in ['\\', '/'] {
                let head = format!("{prefix}{sep}");
                if let Some(tail) = text.strip_prefix(&head) {
                    return format!("{}{sep}{tail}", to[index]);
                }
            }
        }
        text.to_string()
    }

    /// Put the planted prefix back, so the answer is comparable with the fixture.
    fn unplant(skills: &[Skill], planted: &[String], roots: &[String]) -> Vec<Value> {
        skills
            .iter()
            .map(|skill| {
                let mut row = to_json(skill);
                for (index, prefix) in planted.iter().enumerate() {
                    if skill.root == *prefix {
                        row["root"] = Value::String(roots[index].clone());
                    }
                    for sep in ['\\', '/'] {
                        let head = format!("{prefix}{sep}");
                        if let Some(tail) = skill.path.strip_prefix(&head) {
                            row["path"] = Value::String(format!("{}{sep}{tail}", roots[index]));
                        }
                    }
                }
                row
            })
            .collect()
    }

    #[test]
    fn normalize_matches_python() {
        let fixture = fixture();
        for case in fixture["normalize_cases"].as_array().expect("cases") {
            let entries: Vec<SkillRoot> = case["entries"]
                .as_array()
                .expect("entries")
                .iter()
                .map(|entry| SkillRoot {
                    path: entry["path"].as_str().unwrap_or_default().to_string(),
                    is_default: entry["is_default"].as_bool().unwrap_or(false),
                })
                .collect();
            assert_eq!(
                to_json(&normalize_roots(&entries)),
                case["expected"],
                "{}",
                case["label"].as_str().unwrap_or_default()
            );
        }
    }

    /// Plant one recorded tree, scan it, and compare every field the fixture holds.
    fn assert_scan(tree: &Value, label: &str) {
        let base = tempfile::tempdir().expect("tempdir");
        let planted = plant(base.path(), tree);
        let planted_paths: Vec<String> = planted.iter().map(|root| root.path.clone()).collect();
        let roots: Vec<String> = tree["roots"]
            .as_array()
            .expect("roots")
            .iter()
            .map(|root| root.as_str().unwrap_or_default().to_string())
            .collect();
        let skills = list_skills_in_roots(&planted);
        assert_eq!(
            Value::Array(unplant(&skills, &planted_paths, &roots)),
            tree["skills"],
            "{label}"
        );
    }

    #[test]
    fn live_scan_matches_python() {
        let fixture = fixture();
        assert_scan(&fixture["live"], "live tree");
    }

    #[test]
    fn synthetic_scan_matches_python() {
        let fixture = fixture();
        assert_scan(&fixture["synthetic"], "synthetic tree");
    }

    #[test]
    fn frontmatter_edges() {
        // An unterminated block discards the mapping and keeps the document, so the
        // first body line is the opening delimiter.
        let (meta, body) = split_frontmatter("---\nname: x\n\nbody\n");
        assert!(meta.is_empty());
        assert_eq!(first_body_line(&body), "---");
        // Values lose surrounding quotes of either style, keys are lower-cased, and
        // only the first colon separates.
        let (meta, _) = split_frontmatter("---\nName: \"A: b\"\ndescription: 'x'\n---\n");
        assert_eq!(meta.get("name").map(String::as_str), Some("A: b"));
        assert_eq!(meta.get("description").map(String::as_str), Some("x"));
        // A heading is never the description, and neither is an empty line.
        assert_eq!(first_body_line("\n\n# Title\n\nreal line\n"), "real line");
    }

    #[test]
    fn resolution_order() {
        let stored = vec![SkillRoot {
            path: "E:/stored".to_string(),
            is_default: true,
        }];
        assert_eq!(
            resolve_roots(Some(&stored), Some("E:/env"), "E:/default")[0].path,
            "E:/stored"
        );
        // `[]` is falsy in the source, so the environment variable wins next.
        assert_eq!(
            resolve_roots(Some(&[]), Some("E:/a;E:/b"), "E:/default")[0].path,
            "E:/a"
        );
        assert_eq!(
            resolve_roots(None, Some("   "), "E:/default")[0].path,
            "E:/default"
        );
        assert_eq!(resolve_root(&resolve_roots(None, None, "E:/default")), "E:/default");
    }
}
