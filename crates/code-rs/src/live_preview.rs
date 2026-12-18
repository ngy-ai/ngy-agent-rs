//! Live preview of a workspace's HTML files (ADR-219).
//!
//! The embedded WebView2 loads preview pages through its custom protocol
//! (`http://ngylive.localhost/...`) instead of a listening TCP port (ADR-001).
//! This module maps request paths to workspace files with a root check, serves
//! directory indexes / listings, and watches the workspace so the window can
//! reload the webview when a file changes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use notify::{EventKind, RecursiveMode, Watcher};

use crate::paths::{relative_from_absolute, resolve_in_workspace, resolve_path};
use crate::CodeError;

mod file;
pub use file::live_preview_mime;
use file::preview_file_response;

pub const LIVE_PREVIEW_PROTOCOL: &str = "ngylive";
pub const LIVE_PREVIEW_ORIGIN: &str = "http://ngylive.localhost";

/// Cache, VCS and build directories that never need to refresh the preview and
/// are skipped while looking for an entry HTML file.
const IGNORED_DIRS: [&str; 7] = [
    ".git",
    ".hg",
    ".svn",
    ".venv",
    "node_modules",
    "target",
    "__pycache__",
];

const MAX_ENTRY_SCAN: usize = 4000;
const MAX_ENTRY_DEPTH: usize = 6;

/// A protocol response shaped like an HTTP reply; the window converts it to a
/// `wry::http::Response` so this crate stays free of WebView dependencies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivePreviewResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    pub location: Option<String>,
}

impl LivePreviewResponse {
    fn ok(content_type: &'static str, body: Vec<u8>) -> Self {
        Self {
            status: 200,
            content_type,
            body,
            location: None,
        }
    }

    fn status(status: u16) -> Self {
        let text = match status {
            400 => "400 Bad Request",
            403 => "403 Forbidden",
            _ => "404 Not Found",
        };
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            body: text.as_bytes().to_vec(),
            location: None,
        }
    }
}

/// Shared between the protocol handler and the window's reload loop: the
/// watched workspace root, unsaved editor buffers overlaid on disk files, and
/// a revision bumped by either the file watcher or a buffer change.
#[derive(Default)]
pub struct LivePreviewState {
    root: RwLock<Option<PathBuf>>,
    buffers: RwLock<BTreeMap<String, String>>,
    /// 用户按 HTML 类型添加的额外后缀（ADR-233）；内置 html / htm 仍由
    /// `live_preview_mime` 直接匹配。
    html_suffixes: RwLock<BTreeSet<String>>,
    revision: AtomicU64,
    watch_token: AtomicU64,
}

impl LivePreviewState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn set_root(&self, root: Option<PathBuf>) {
        let mut slot = self.root.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        let changed = *slot != root;
        *slot = root;
        drop(slot);
        if changed {
            self.buffers
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clear();
        }
        self.bump();
    }

    /// 记住按 HTML 提供内容类型的自定义后缀（ADR-233）：配置了自定义 HTML
    /// 规则后，实时预览里的 `.tpl` 等文件才能被 WebView 当文档渲染。
    pub fn set_html_suffixes(&self, suffixes: impl IntoIterator<Item = String>) {
        let next: BTreeSet<String> = suffixes
            .into_iter()
            .map(|suffix| suffix.trim().trim_start_matches("*.").to_ascii_lowercase())
            .filter(|suffix| !suffix.is_empty())
            .collect();
        let mut current = self
            .html_suffixes
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *current != next {
            *current = next;
            drop(current);
            self.bump();
        }
    }

    pub fn root(&self) -> Option<PathBuf> {
        self.root
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    pub fn bump(&self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    /// Overlay an editor buffer (including unsaved edits) for a workspace file.
    pub fn set_buffer(&self, relative: &str, body: &str) {
        let key = normalize_buffer_path(relative);
        if key.is_empty() {
            return;
        }
        let mut buffers = self
            .buffers
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if buffers.get(&key).is_some_and(|current| current == body) {
            return;
        }
        buffers.insert(key, body.to_string());
        drop(buffers);
        self.bump();
    }

    /// Drop one buffer overlay so requests fall back to the file on disk.
    pub fn remove_buffer(&self, relative: &str) {
        let key = normalize_buffer_path(relative);
        let mut buffers = self
            .buffers
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if buffers.remove(&key).is_some() {
            drop(buffers);
            self.bump();
        }
    }

    /// Keep an open tab's unsaved content attached to its new path.
    pub fn rename_buffer(&self, old_relative: &str, new_relative: &str) {
        let old_key = normalize_buffer_path(old_relative);
        let new_key = normalize_buffer_path(new_relative);
        if old_key == new_key || new_key.is_empty() {
            return;
        }
        let mut buffers = self
            .buffers
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(body) = buffers.remove(&old_key) {
            buffers.insert(new_key, body);
            drop(buffers);
            self.bump();
        }
    }

    pub fn clear_buffers(&self) {
        let mut buffers = self
            .buffers
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !buffers.is_empty() {
            buffers.clear();
            drop(buffers);
            self.bump();
        }
    }

    pub fn buffer(&self, relative: &str) -> Option<String> {
        let key = normalize_buffer_path(relative);
        self.buffers
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&key)
            .cloned()
    }

    /// Serve one protocol request with the current buffer overlays applied.
    pub fn response(&self, url_path: &str) -> LivePreviewResponse {
        let Some(root) = self.root() else {
            return LivePreviewResponse::status(404);
        };
        let html_suffixes = self
            .html_suffixes
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        live_preview_response_with_buffers_and_html_suffixes(
            &root,
            url_path,
            |relative| self.buffer(relative),
            &html_suffixes,
        )
    }
}

fn normalize_buffer_path(path: &str) -> String {
    // Windows paths are case-insensitive: a link or tab may spell the file
    // with different casing than the canonical path read from disk.
    path.trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_lowercase()
}

/// Keeps a recursive workspace watcher alive. Dropping it stops watching and
/// clears the root unless a newer watch has already taken over the state.
pub struct LivePreviewWatch {
    state: Arc<LivePreviewState>,
    token: u64,
    _watcher: notify::RecommendedWatcher,
}

impl LivePreviewWatch {
    pub fn start(state: Arc<LivePreviewState>, root: &Path) -> Result<Self, CodeError> {
        let canonical = resolve_path(root);
        if !canonical.is_dir() {
            return Err(CodeError::not_found(
                "Workspace root folder does not exist.",
            ));
        }
        let watch_root = canonical.clone();
        let watch_state = state.clone();
        let mut watcher =
            notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
                let Ok(event) = result else {
                    return;
                };
                if matches!(event.kind, EventKind::Access(_)) {
                    return;
                }
                if event.paths.is_empty()
                    || event
                        .paths
                        .iter()
                        .any(|path| watch_path_relevant(&watch_root, path))
                {
                    watch_state.bump();
                }
            })
            .map_err(|error| {
                CodeError::internal(format!("Live preview watcher failed: {error}"))
            })?;
        watcher
            .watch(&canonical, RecursiveMode::Recursive)
            .map_err(|error| {
                CodeError::internal(format!("Live preview watch failed: {error}"))
            })?;
        let token = state.watch_token.fetch_add(1, Ordering::Relaxed) + 1;
        state.set_root(Some(canonical));
        Ok(Self {
            state,
            token,
            _watcher: watcher,
        })
    }
}

impl Drop for LivePreviewWatch {
    fn drop(&mut self) {
        if self.state.watch_token.load(Ordering::Relaxed) == self.token {
            self.state.set_root(None);
        }
    }
}

fn watch_path_relevant(root: &Path, path: &Path) -> bool {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative.components().all(|component| match component {
        Component::Normal(name) => {
            let name = name.to_string_lossy();
            !IGNORED_DIRS
                .iter()
                .any(|ignored| name.eq_ignore_ascii_case(ignored))
        }
        _ => true,
    })
}

fn is_html_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".html") || lower.ends_with(".htm")
}

fn sorted_entries(dir: &Path) -> io::Result<Vec<fs::DirEntry>> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)?.filter_map(Result::ok).collect();
    entries.sort_by(|left, right| {
        let left_name = left.file_name().to_string_lossy().to_ascii_lowercase();
        let right_name = right.file_name().to_string_lossy().to_ascii_lowercase();
        left_name.cmp(&right_name)
    });
    Ok(entries)
}

fn find_html_entry(
    dir: &Path,
    entries: &[fs::DirEntry],
    prefix: &str,
    depth: usize,
    budget: &mut usize,
) -> Option<String> {
    if depth >= MAX_ENTRY_DEPTH {
        return None;
    }
    for wanted in ["index.html", "index.htm"] {
        if let Some(entry) = entries.iter().find(|entry| {
            entry.path().is_file()
                && entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(wanted)
        }) {
            return Some(join_relative(prefix, &entry.file_name().to_string_lossy()));
        }
    }
    for entry in entries {
        if entry.path().is_file() && is_html_path(&entry.file_name().to_string_lossy()) {
            return Some(join_relative(prefix, &entry.file_name().to_string_lossy()));
        }
    }
    for entry in entries {
        if *budget == 0 {
            return None;
        }
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if IGNORED_DIRS
            .iter()
            .any(|ignored| name.eq_ignore_ascii_case(ignored))
        {
            continue;
        }
        *budget = budget.saturating_sub(1);
        let child_prefix = join_relative(prefix, &name);
        let child = dir.join(&name);
        if let Ok(child_entries) = sorted_entries(&child)
            && let Some(found) = find_html_entry(
                &child,
                &child_entries,
                &child_prefix,
                depth + 1,
                budget,
            )
        {
            return Some(found);
        }
    }
    None
}

fn join_relative(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}/{name}")
    }
}

/// Pick the HTML entry for live preview: the active HTML tab when it belongs
/// to the workspace, then `index.html` / `index.htm` at the root, then the
/// first HTML file in the root, then the first one found recursively.
pub fn live_preview_entry(root: &Path, active: Option<&str>) -> Option<String> {
    let root = resolve_path(root);
    if let Some(active) = active
        && is_html_path(active)
    {
        let relative = if Path::new(active).is_absolute() {
            relative_from_absolute(&root, Path::new(active))
        } else {
            Some(active.replace('\\', "/").trim_start_matches('/').to_string())
        };
        if let Some(relative) = relative
            && !relative.is_empty()
            && resolve_in_workspace(&root, &relative).is_ok_and(|path| path.is_file())
        {
            return Some(relative);
        }
    }
    let entries = sorted_entries(&root).ok()?;
    for wanted in ["index.html", "index.htm"] {
        if let Some(entry) = entries.iter().find(|entry| {
            entry.path().is_file()
                && entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(wanted)
        }) {
            return Some(entry.file_name().to_string_lossy().into_owned());
        }
    }
    if let Some(entry) = entries.iter().find(|entry| {
        entry.path().is_file() && is_html_path(&entry.file_name().to_string_lossy())
    }) {
        return Some(entry.file_name().to_string_lossy().into_owned());
    }
    let mut budget = MAX_ENTRY_SCAN;
    find_html_entry(&root, &entries, "", 0, &mut budget)
}

/// The custom-protocol URL of a workspace-relative file.
pub fn live_preview_url(relative: &str) -> String {
    let cleaned = relative.replace('\\', "/");
    let cleaned = cleaned.trim_start_matches('/');
    if cleaned.is_empty() {
        return format!("{LIVE_PREVIEW_ORIGIN}/");
    }
    let encoded = cleaned
        .split('/')
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/");
    format!("{LIVE_PREVIEW_ORIGIN}/{encoded}")
}

fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return None;
            }
            let high = hex_value(bytes[index + 1])?;
            let low = hex_value(bytes[index + 2])?;
            out.push((high << 4) | low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    Some(out)
}

fn safe_segments(decoded: &str) -> Result<Vec<String>, u16> {
    if decoded.contains('\0') {
        return Err(400);
    }
    let trimmed = decoded.trim_start_matches('/');
    let mut segments = Vec::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." || segment.contains('\\') || segment.contains(':') {
            return Err(403);
        }
        segments.push(segment.to_string());
    }
    Ok(segments)
}

fn directory_index(dir: &Path) -> Option<PathBuf> {
    let entries = sorted_entries(dir).ok()?;
    for wanted in ["index.html", "index.htm"] {
        if let Some(entry) = entries.iter().find(|entry| {
            entry.path().is_file()
                && entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(wanted)
        }) {
            return Some(entry.path());
        }
    }
    None
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn directory_listing(dir: &Path, segments: &[String]) -> LivePreviewResponse {
    let display_path = if segments.is_empty() {
        "/".to_string()
    } else {
        format!("/{}/", segments.join("/"))
    };
    let mut entries = match sorted_entries(dir) {
        Ok(entries) => entries,
        Err(_) => return LivePreviewResponse::status(404),
    };
    entries.sort_by(|left, right| {
        let left_dir = left.path().is_dir();
        let right_dir = right.path().is_dir();
        right_dir
            .cmp(&left_dir)
            .then_with(|| {
                left.file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .cmp(&right.file_name().to_string_lossy().to_ascii_lowercase())
            })
    });
    let mut html = String::from(
        "<!doctype html><html><head><meta charset=\"utf-8\">",
    );
    html.push_str(&format!(
        "<title>Index of {}</title>",
        escape_html(&display_path)
    ));
    html.push_str(
        "<style>body{font-family:system-ui,sans-serif;padding:16px 24px;}li{margin:4px 0;}a{text-decoration:none;}</style>",
    );
    html.push_str("</head><body>");
    html.push_str(&format!("<h1>Index of {}</h1><ul>", escape_html(&display_path)));
    if !segments.is_empty() {
        html.push_str("<li><a href=\"../\">../</a></li>");
    }
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.path().is_dir();
        let mut href = encode_segment(&name);
        if is_dir {
            href.push('/');
        }
        let label = if is_dir {
            format!("{name}/")
        } else {
            name
        };
        html.push_str(&format!(
            "<li><a href=\"{href}\">{}</a></li>",
            escape_html(&label)
        ));
    }
    html.push_str("</ul></body></html>");
    LivePreviewResponse::ok("text/html; charset=utf-8", html.into_bytes())
}

/// Serve one `ngylive` protocol request from `root`.
pub fn live_preview_response(root: &Path, url_path: &str) -> LivePreviewResponse {
    live_preview_response_with_buffers_and_html_suffixes(
        root,
        url_path,
        |_| None,
        &BTreeSet::new(),
    )
}

/// Serve a request, letting `buffer` replace the body of any resolved
/// workspace file with the editor's current text (including unsaved edits).
pub fn live_preview_response_with_buffers<F>(
    root: &Path,
    url_path: &str,
    buffer: F,
) -> LivePreviewResponse
where
    F: Fn(&str) -> Option<String>,
{
    live_preview_response_with_buffers_and_html_suffixes(
        root,
        url_path,
        buffer,
        &BTreeSet::new(),
    )
}

fn live_preview_response_with_buffers_and_html_suffixes<F>(
    root: &Path,
    url_path: &str,
    buffer: F,
    html_suffixes: &BTreeSet<String>,
) -> LivePreviewResponse
where
    F: Fn(&str) -> Option<String>,
{
    let root = resolve_path(root);
    if !root.is_dir() {
        return LivePreviewResponse::status(404);
    }
    let decoded = match percent_decode(url_path) {
        Some(bytes) => match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => return LivePreviewResponse::status(400),
        },
        None => return LivePreviewResponse::status(400),
    };
    let segments = match safe_segments(&decoded) {
        Ok(segments) => segments,
        Err(status) => return LivePreviewResponse::status(status),
    };
    let mut target = root.clone();
    for segment in &segments {
        target.push(segment);
    }
    let canonical = match dunce::canonicalize(&target) {
        Ok(path) => path,
        Err(_) => return LivePreviewResponse::status(404),
    };
    if !canonical.starts_with(&root) {
        return LivePreviewResponse::status(403);
    }
    if canonical.is_dir() {
        if !decoded.ends_with('/') {
            let mut location = String::from("/");
            for segment in &segments {
                location.push_str(&encode_segment(segment));
                location.push('/');
            }
            return LivePreviewResponse {
                status: 302,
                content_type: "text/plain; charset=utf-8",
                body: Vec::new(),
                location: Some(location),
            };
        }
        if let Some(index) = directory_index(&canonical) {
            return preview_file_response(&root, &index, &buffer, html_suffixes);
        }
        return directory_listing(&canonical, &segments);
    }
    if canonical.is_file() {
        return preview_file_response(&root, &canonical, &buffer, html_suffixes);
    }
    LivePreviewResponse::status(404)
}
