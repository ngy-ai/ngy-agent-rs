//! Pure decisions behind the coding-mode page (ADR-111): which grammar a file
//! path gets, which rows a lazy tree currently shows, how search hits group by
//! file, and how `git status` codes read as a tone.
//!
//! The web page answered these inside React components and `utils/language.js`;
//! the window keeps them free of gpui so they can be tested directly.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use code_rs::{CodeEntry, CodeSearchMatch};

/// Monaco language ids from `web-admin/src/utils/language.js`, plus the file
/// kinds the agent writes that the source map missed (ADR-134: jsonl, diff /
/// patch, protobuf, scala, svelte, zig, astro, elixir, erb, ejs, graphql).
const LANGUAGE_BY_EXTENSION: [(&str, &str); 63] = [
    ("astro", "astro"),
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
    ("diff", "diff"),
    ("ejs", "ejs"),
    ("elixir", "elixir"),
    ("erb", "erb"),
    ("ex", "elixir"),
    ("go", "go"),
    ("gql", "graphql"),
    ("graphql", "graphql"),
    ("h", "c"),
    ("hpp", "cpp"),
    ("htm", "html"),
    ("html", "html"),
    ("ini", "ini"),
    ("java", "java"),
    ("js", "javascript"),
    ("json", "json"),
    ("jsonc", "json"),
    ("jsonl", "json"),
    ("jsx", "javascript"),
    ("kt", "kotlin"),
    ("kts", "kotlin"),
    ("less", "less"),
    ("lua", "lua"),
    ("markdown", "markdown"),
    ("md", "markdown"),
    ("mjs", "javascript"),
    ("patch", "diff"),
    ("php", "php"),
    ("proto", "proto"),
    ("ps1", "powershell"),
    ("py", "python"),
    ("pyi", "python"),
    ("rb", "ruby"),
    ("rs", "rust"),
    ("sc", "scala"),
    ("scala", "scala"),
    ("scss", "scss"),
    ("sh", "shell"),
    ("sql", "sql"),
    ("svelte", "svelte"),
    ("svg", "xml"),
    ("swift", "swift"),
    ("toml", "ini"),
    ("ts", "typescript"),
    ("tsx", "typescript"),
    ("vue", "html"),
    ("xml", "xml"),
    ("yaml", "yaml"),
    ("yml", "yaml"),
    ("zig", "zig"),
    ("zsh", "shell"),
];

/// The tree-sitter grammar id gpui-component ships for a Monaco language id
/// (ADR-134). The two vocabularies differ: `shell` is `bash` there, `ini` /
/// `toml` both ride on the TOML grammar, `xml` on HTML's, and gpui-component
/// has no PowerShell or Dockerfile grammar. Those last three fall back to the
/// closest grammar (bash / html) rather than losing colour entirely.
const GRAMMAR_BY_LANGUAGE: [(&str, &str); 37] = [
    ("astro", "astro"),
    ("c", "c"),
    ("cpp", "cpp"),
    ("csharp", "csharp"),
    ("css", "css"),
    ("diff", "diff"),
    ("dockerfile", "bash"),
    ("ejs", "ejs"),
    ("elixir", "elixir"),
    ("erb", "erb"),
    ("go", "go"),
    ("graphql", "graphql"),
    ("html", "html"),
    ("ini", "toml"),
    ("java", "java"),
    ("javascript", "javascript"),
    ("json", "json"),
    ("kotlin", "kotlin"),
    ("lua", "lua"),
    ("makefile", "make"),
    ("markdown", "markdown"),
    ("php", "php"),
    ("powershell", "bash"),
    ("proto", "proto"),
    ("python", "python"),
    ("ruby", "ruby"),
    ("rust", "rust"),
    ("scala", "scala"),
    ("scss", "css"),
    ("shell", "bash"),
    ("sql", "sql"),
    ("svelte", "svelte"),
    ("swift", "swift"),
    ("typescript", "typescript"),
    ("xml", "html"),
    ("yaml", "yaml"),
    ("zig", "zig"),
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

/// The grammar id to hand to `EditorState::language` for a workspace-relative
/// path; `plaintext` means no colouring. Kept apart from
/// `code_language_for_path` because the status bar keeps the source's Monaco
/// vocabulary while gpui-component's tree-sitter grammars use their own names.
pub(crate) fn code_grammar_for_path(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or("").to_lowercase();
    // `.tsx` is TypeScript's own language id in Monaco, but gpui-component ships
    // a separate TSX grammar that understands the JSX tags inside it.
    if name.ends_with(".tsx") {
        return "tsx";
    }
    let language = code_language_for_path(path);
    GRAMMAR_BY_LANGUAGE
        .iter()
        .find(|(monaco, _)| *monaco == language)
        .map(|(_, grammar)| *grammar)
        .unwrap_or("plaintext")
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

/// One row of the source-control tree view: a folder (collapsible) or a
/// changed file. Folders keep the first-seen order of their changed paths;
/// folders come before files inside a directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GitTreeRow {
    Folder {
        path: String,
        name: String,
        depth: usize,
        /// Number of changed files anywhere under this folder.
        count: usize,
        collapsed: bool,
    },
    File {
        depth: usize,
        change: code_rs::CodeGitChange,
    },
}

/// Build the nested rows for the working-tree changes. `collapsed` holds the
/// full relative folder paths the user folded away; absent folders are open.
pub(crate) fn code_git_tree_rows(
    changes: &[code_rs::CodeGitChange],
    collapsed: &BTreeSet<String>,
) -> Vec<GitTreeRow> {
    let mut root = GitDir::default();
    for change in changes {
        let mut dir = &mut root;
        let parts: Vec<&str> = change
            .path
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        let Some((_, folder_parts)) = parts.split_last() else {
            continue;
        };
        let mut prefix = String::new();
        for part in folder_parts {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            dir = dir.child(part, &prefix);
        }
        dir.files.push(change.clone());
    }
    let mut rows = Vec::new();
    collect_git_rows(&root, 0, collapsed, &mut rows);
    rows
}

#[derive(Default)]
struct GitDir {
    folders: Vec<(String, String, GitDir)>,
    files: Vec<code_rs::CodeGitChange>,
}

impl GitDir {
    fn child(&mut self, name: &str, path: &str) -> &mut GitDir {
        if let Some(index) = self.folders.iter().position(|(known, _, _)| known == name) {
            return &mut self.folders[index].2;
        }
        self.folders
            .push((name.to_string(), path.to_string(), GitDir::default()));
        let index = self.folders.len() - 1;
        &mut self.folders[index].2
    }

    fn file_count(&self) -> usize {
        self.files.len() + self.folders.iter().map(|(_, _, dir)| dir.file_count()).sum::<usize>()
    }
}

fn collect_git_rows(
    dir: &GitDir,
    depth: usize,
    collapsed: &BTreeSet<String>,
    out: &mut Vec<GitTreeRow>,
) {
    for (name, path, child) in &dir.folders {
        let is_collapsed = collapsed.contains(path);
        out.push(GitTreeRow::Folder {
            path: path.clone(),
            name: name.clone(),
            depth,
            count: child.file_count(),
            collapsed: is_collapsed,
        });
        if !is_collapsed {
            collect_git_rows(child, depth + 1, collapsed, out);
        }
    }
    for change in &dir.files {
        out.push(GitTreeRow::File {
            depth,
            change: change.clone(),
        });
    }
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

/// The batch-close scopes the tab context menu offers; closing the tab under
/// the pointer goes through `close_code_tab_path` instead. Pinned tabs survive
/// every one of these four scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeTabCloseScope {
    Others,
    Left,
    Right,
    All,
}

/// The paths a batch close should remove, in tab order. `tabs` is
/// `(path, pinned)` in display order and `index` is the tab the menu opened on.
/// Pinned tabs are never targets.
pub(crate) fn code_tab_close_targets(
    tabs: &[(String, bool)],
    index: usize,
    scope: CodeTabCloseScope,
) -> Vec<String> {
    if index >= tabs.len() {
        return Vec::new();
    }
    tabs.iter()
        .enumerate()
        .filter(|(at, (_, pinned))| {
            !*pinned
                && match scope {
                    CodeTabCloseScope::Others => *at != index,
                    CodeTabCloseScope::Left => *at < index,
                    CodeTabCloseScope::Right => *at > index,
                    CodeTabCloseScope::All => true,
                }
        })
        .map(|(_, (path, _))| path.clone())
        .collect()
}

/// The ways 「重新打开编辑器的方式」 can reopen a tab. Only renderers the window
/// actually has are listed: the text editor, the image viewer, the media player
/// card and the system default application. HTML / Markdown document preview is
/// a reading mode of the text tab itself (ADR-147), not a reopening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeOpenWith {
    Text,
    Image,
    Media,
    System,
}

impl CodeOpenWith {
    pub(crate) const ALL: [CodeOpenWith; 4] = [
        CodeOpenWith::Text,
        CodeOpenWith::Image,
        CodeOpenWith::Media,
        CodeOpenWith::System,
    ];

    pub(crate) fn label_key(self) -> &'static str {
        match self {
            CodeOpenWith::Text => "codeTabOpenWithText",
            CodeOpenWith::Image => "codeTabOpenWithImage",
            CodeOpenWith::Media => "codeTabOpenWithMedia",
            CodeOpenWith::System => "codeTabOpenWithSystem",
        }
    }

    /// Available for the file: text only on a tab that holds text now, image /
    /// media by the same extension table the opener uses, and the system
    /// default application for every file.
    pub(crate) fn available(self, path: &str, is_text_tab: bool) -> bool {
        let kind = code_media_kind_for_path(path);
        match self {
            CodeOpenWith::Text => is_text_tab,
            CodeOpenWith::Image => kind == Some(CodeMediaKind::Image),
            CodeOpenWith::Media => matches!(kind, Some(CodeMediaKind::Audio | CodeMediaKind::Video)),
            CodeOpenWith::System => true,
        }
    }
}

/// The composer reference 「将文件添加到聊天」 appends, byte for byte the block
/// `utils/composerBlocks.js::formatReferencePrompt` produces: `path:1-N` (or
/// `path:1` for a single line), then the text in a fenced block. The window's
/// composer is plain text, so the reference is appended as text, not a chip.
pub(crate) fn code_chat_reference(path: &str, text: &str) -> String {
    let lines = text.split('\n').count().max(1);
    let label = if lines > 1 {
        format!("{path}:1-{lines}")
    } else {
        format!("{path}:1")
    };
    format!("{label}\n```\n{text}\n```")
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

/// 系统拖入的文件按工作区分流（ADR-181）：工作区内的相对路径直接打开；工作区
/// 外的文件转成正斜杠绝对路径，交给确认层再决定是否打开。目录由调用方在上游
/// 跳过，这里不碰文件系统。
pub(crate) fn code_drop_plan(root: &Path, files: &[PathBuf]) -> (Vec<String>, Vec<String>) {
    let mut inside = Vec::new();
    let mut outside = Vec::new();
    for file in files {
        match code_rs::relative_from_absolute(root, file) {
            Some(relative) => inside.push(relative),
            None => {
                if let Some(absolute) = code_rs::absolute_code_path(file) {
                    outside.push(absolute);
                }
            }
        }
    }
    (inside, outside)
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

/// What kind of media element a path can be shown with. Mirrors
/// `web-admin/src/utils/media.js`: image / audio / video lists are the exact
/// extension sets, and SVG stays a text document people edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeMediaKind {
    Image,
    Audio,
    Video,
}

const CODE_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "avif"];

const CODE_AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "mp2", "mp1", "mpa", "wav", "wave", "ogg", "oga", "ogx", "spx", "opus", "weba",
    "m4a", "m4b", "m4r", "m4p", "alac", "aac", "adts", "flac", "wma", "ape", "aiff", "aif",
    "aifc", "amr", "awb", "ac3", "eac3", "ec3", "dts", "dtshd", "au", "snd", "mka", "wv", "tta",
    "tak", "shn", "mpc", "dsf", "dff", "ra", "voc", "w64", "paf", "svx", "ircam", "sf", "mod",
    "xm", "s3m", "it", "mtm", "umx", "gme", "nsf", "spc", "vgm", "vgz", "ay", "gbs", "hes",
    "kss", "sap", "caf", "rf64", "mid", "midi",
];

const CODE_VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "webm", "ogv", "mov", "avi", "mkv", "wmv", "asf", "flv", "f4v", "m2ts", "tp",
    "mpg", "mpeg", "mpe", "m2v", "3gp", "3g2", "vob", "rm", "rmvb", "divx", "ogm", "drc", "mxf",
    "y4m", "h264", "h265", "hevc", "264", "265", "ivf",
];

fn code_extension(path: &str) -> String {
    let name = path
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_lowercase();
    match name.rsplit_once('.') {
        Some((_, extension)) => extension.to_string(),
        None => String::new(),
    }
}

/// `"image" | "audio" | "video"`, or `None` for anything the editor reads as
/// text. Extension only: `src/loop.ts` is TypeScript, not a transport stream.
pub(crate) fn code_media_kind_for_path(path: &str) -> Option<CodeMediaKind> {
    let extension = code_extension(path);
    if CODE_IMAGE_EXTENSIONS.contains(&extension.as_str()) {
        Some(CodeMediaKind::Image)
    } else if CODE_AUDIO_EXTENSIONS.contains(&extension.as_str()) {
        Some(CodeMediaKind::Audio)
    } else if CODE_VIDEO_EXTENSIONS.contains(&extension.as_str()) {
        Some(CodeMediaKind::Video)
    } else {
        None
    }
}

/// ffprobe 结果比扩展名更权威：纯音频的 `.3gp` / `.mp4` 该按音频展示，
/// 带视频轨的文件即使落在音频扩展名上也按视频展示（ADR-184）。
pub(crate) fn code_effective_media_kind(
    requested: CodeMediaKind,
    has_audio: bool,
    has_video: bool,
) -> CodeMediaKind {
    match (has_audio, has_video) {
        (_, true) => CodeMediaKind::Video,
        (true, false) => CodeMediaKind::Audio,
        (false, false) => requested,
    }
}

/// 文本页签能切换的文档预览种类（源 `utils/language.js` 的
/// `isMarkdownPath` / `isHtmlPath`）：只有 `.md` / `.markdown` 和
/// `.html` / `.htm`。`.mdx` 是 JSX，`.vue` 也不是一份独立的 HTML 文档
/// （Monaco 仍把 `.vue` 当 html 着色，但渲染成页面只会是空白），所以两者
/// 都没有预览（ADR-147）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodePreviewKind {
    Markdown,
    Html,
}

/// 按扩展名选文档预览器；`None` 表示这个文件只有源码。
pub(crate) fn code_preview_kind_for_path(path: &str) -> Option<CodePreviewKind> {
    match code_extension(path).as_str() {
        "md" | "markdown" => Some(CodePreviewKind::Markdown),
        "html" | "htm" => Some(CodePreviewKind::Html),
        _ => None,
    }
}

/// 预览里的链接是否指向工作区之外（源 `utils/codePath.js::isExternalHref`）：
/// 带 RFC-3986 scheme（`http:`、`mailto:`、`javascript:` …）或以 `//` 开头。
pub(crate) fn is_external_code_href(href: &str) -> bool {
    let value = href.trim();
    if value.starts_with("//") {
        return true;
    }
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    for ch in chars {
        if ch == ':' {
            return true;
        }
        if !(ch.is_ascii_alphanumeric() || ch == '+' || ch == '.' || ch == '-') {
            return false;
        }
    }
    false
}

/// 把预览文档里点到的 href 解析成工作区相对路径（源
/// `utils/codePath.js::resolveWorkspacePath`）：片段 / 查询只定位文档内的位置，
/// 相对路径按 `from_path` 所在目录展开，`..` 走出根目录就拒绝（返回 `None`）。
pub(crate) fn resolve_code_preview_path(from_path: &str, href: &str) -> Option<String> {
    let raw = href.trim();
    if raw.is_empty() || raw.starts_with('#') || is_external_code_href(raw) {
        return None;
    }
    let address = raw.split('#').next().unwrap_or("").split('?').next().unwrap_or("");
    if address.is_empty() {
        return None;
    }
    let decoded = decode_uri_component(address);
    let absolute = decoded.starts_with('/');
    let mut stack: Vec<&str> = if absolute {
        Vec::new()
    } else {
        let mut parts: Vec<&str> = from_path.split('/').collect();
        parts.pop();
        parts.into_iter().filter(|part| !part.is_empty()).collect()
    };
    for segment in decoded.trim_start_matches('/').split('/') {
        match segment {
            "" | "." => continue,
            ".." => {
                stack.pop()?;
            }
            other => stack.push(other),
        }
    }
    if stack.is_empty() {
        None
    } else {
        Some(stack.join("/"))
    }
}

/// `decodeURIComponent` 的字节口径：遇到残缺的 `%` 或非 UTF-8 字节就退回原串
/// （源里 `try { decodeURIComponent } catch` 保留原文），不让一次坏编码吃掉点击。
fn decode_uri_component(text: &str) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let Some(high) = bytes.get(index + 1).copied().and_then(hex_value) else {
                return text.to_string();
            };
            let Some(low) = bytes.get(index + 2).copied().and_then(hex_value) else {
                return text.to_string();
            };
            out.push((high << 4) | low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The Content-Type a blocked-file card prints. The web console got this from
/// the service's `mimetypes.guess_type`; the window has no HTTP layer, so the
/// common extensions are mapped here and everything else falls back to the
/// same `application/octet-stream` the service uses.
pub(crate) fn code_mime_for_path(path: &str) -> &'static str {
    match code_extension(path).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "wav" | "wave" | "w64" | "rf64" => "audio/wav",
        "ogg" | "oga" | "opus" | "spx" => "audio/ogg",
        "m4a" | "m4b" | "m4r" | "m4p" | "alac" => "audio/mp4",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "ape" => "audio/x-ape",
        "wma" => "audio/x-ms-wma",
        "aiff" | "aif" | "aifc" => "audio/aiff",
        "amr" | "awb" => "audio/amr",
        "mid" | "midi" => "audio/midi",
        "mka" => "audio/x-matroska",
        "ac3" | "eac3" | "ec3" => "audio/ac3",
        "dts" | "dtshd" => "audio/vnd.dts",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "mpg" | "mpeg" => "video/mpeg",
        "txt" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "tar" => "application/x-tar",
        "exe" | "dll" => "application/x-msdownload",
        "wasm" => "application/wasm",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "db" | "sqlite" => "application/vnd.sqlite3",
        _ => "application/octet-stream",
    }
}

/// `formatBytes` from `web-admin/src/utils/format.js`, used by the media and
/// blocked-file cards.
pub(crate) fn code_format_bytes(value: u64) -> String {
    let size = value as f64;
    if size < 1024.0 {
        format!("{} B", size.round() as u64)
    } else if size < 1024.0 * 1024.0 {
        format!("{:.1} KB", size / 1024.0)
    } else if size < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", size / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", size / (1024.0 * 1024.0 * 1024.0))
    }
}
