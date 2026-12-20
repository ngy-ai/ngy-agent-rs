//! Scratch files for large tool output, from `agent/tools/output_store.py`.
//!
//! Large results are written outside the workspace and the model receives a short
//! preview plus the absolute path. The directory layout keeps the source shape:
//! `<base>/<workspace-slug>/<session-or-task-slug>/`, with a timestamp and a random
//! suffix on each file. The Rust tree names its root `ngy-rust-agent/output` so it
//! cannot collide with temporary files left by the Python program.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use uuid::Uuid;

use crate::token_budget::resolve_max_tokens;

pub const OUTPUT_DIR_ENV: &str = "EXEC_OUTPUT_DIR";
pub const OUTPUT_DIR_NAME: &str = "ngy-rust-agent";
pub const OUTPUT_SUBDIR_NAME: &str = "output";
pub const UNBOUND_WORKSPACE: &str = "unbound";
pub const DEFAULT_SCOPE: &str = "default";
pub const PREVIEW_CHARS: usize = 2000;
pub const MIN_PREVIEW_CHARS: usize = 200;
pub const WORKSPACE_DATA_DIRNAME: &str = ".ngy-agent";
pub const RESULT_DIR_NAME: &str = ".task_outputs";
pub const RESULT_SUBDIR_NAME: &str = "tool-results";
pub const TRANSCRIPT_DIR_NAME: &str = ".transcripts";
pub const WORKFLOW_DIR_NAME: &str = ".workflows";
pub const RESULT_GITIGNORE: &str = "*\n";
pub const MAX_FULL_READ_BYTES: usize = 256 * 1024;

pub fn output_base_dir() -> PathBuf {
    if let Ok(raw) = env::var(OUTPUT_DIR_ENV) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    env::temp_dir()
        .join(OUTPUT_DIR_NAME)
        .join(OUTPUT_SUBDIR_NAME)
}

pub fn output_root_path(base_dir: Option<&str>, scope: &str) -> PathBuf {
    let workspace = base_dir
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(UNBOUND_WORKSPACE);
    let scope = scope.trim();
    let scope = if scope.is_empty() {
        DEFAULT_SCOPE
    } else {
        scope
    };
    output_base_dir().join(slug(workspace)).join(slug(scope))
}

fn workspace_data_dir(base_dir: Option<&str>, parts: &[&str]) -> PathBuf {
    let root = match base_dir.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => crate::file_access::expand_user(text),
        None => crate::file_access::default_workspace_root(false),
    };
    let mut path = crate::file_access::normalize(&root);
    path.push(WORKSPACE_DATA_DIRNAME);
    for part in parts {
        path.push(part);
    }
    path
}

/// Where persisted tool results live: inside the workspace so a later turn can
/// still read them by absolute path (`agent.tools.output_store`).
pub fn workspace_result_directory(base_dir: Option<&str>) -> PathBuf {
    workspace_data_dir(base_dir, &[RESULT_DIR_NAME, RESULT_SUBDIR_NAME])
}

/// Where archived conversations live, next to the persisted results.
pub fn workspace_transcript_directory(base_dir: Option<&str>) -> PathBuf {
    workspace_data_dir(base_dir, &[TRANSCRIPT_DIR_NAME])
}

/// Where workflow runs live: `<workspace>/.ngy-agent/.workflows`, beside the
/// persisted results and transcript archive (`agent.tools.output_store`).
pub fn workspace_workflow_directory(base_dir: Option<&str>) -> PathBuf {
    workspace_data_dir(base_dir, &[WORKFLOW_DIR_NAME])
}

/// `<tool_call_id>.txt`, reduced to characters every filesystem accepts.
pub fn result_file_name(tool_call_id: &str) -> String {
    let mut cleaned = String::new();
    for character in tool_call_id.trim().chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            cleaned.push(character);
        } else if !cleaned.ends_with('-') {
            cleaned.push('-');
        }
    }
    let trimmed = cleaned.trim_matches(|c| c == '-' || c == '.');
    let stem: String = if trimmed.is_empty() {
        "tool-result".to_string()
    } else {
        trimmed.chars().take(80).collect()
    };
    format!("{stem}.txt")
}

/// Create a persisted-output directory and drop a nested `.gitignore` holding
/// `*`, so the app's scratch files stay out of the user's `git status`.
pub fn ensure_result_directory(directory: &Path) -> std::io::Result<PathBuf> {
    let directory = ensure_dir(directory)?;
    let ignore = directory.join(".gitignore");
    if !ignore.exists() {
        let _ = fs::write(ignore, RESULT_GITIGNORE);
    }
    Ok(directory)
}

fn char_count(text: &str) -> usize {
    text.chars().count()
}

/// Count lines with Python's `splitlines` semantics for `\r\n` / `\n` / `\r`.
fn line_count(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let mut count = 0_usize;
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            count += 1;
        } else if character == '\n' {
            count += 1;
        }
    }
    if !text.ends_with('\n') && !text.ends_with('\r') {
        count += 1;
    }
    count
}

/// What the model sees instead of an oversized result: where it went, a preview
/// and how to read it back (`output_store.persisted_note`).
pub fn persisted_note(path: &Path, content: &str, preview_chars: usize) -> String {
    let preview: String = content.chars().take(preview_chars).collect();
    format!(
        "<persisted-output>\nFull output: {} ({} chars, {} lines)\n\
         Preview (first {} chars):\n{}\n\
         Read it back with read_file (offset/limit): one call is capped by the output\n\
         token budget, a file above {} KB cannot be read whole, and the `N<TAB>` prefixes \
         are line numbers, not file content.\n</persisted-output>",
        path_text(path),
        format_count(char_count(content)),
        format_count(line_count(content)),
        format_count(preview_chars),
        preview,
        MAX_FULL_READ_BYTES / 1024,
    )
}

pub fn ensure_dir(directory: &Path) -> std::io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    Ok(directory.to_path_buf())
}

pub fn new_stem(prefix: &str) -> String {
    let stamp = Utc::now().format("%Y%m%d-%H%M%S");
    let id = Uuid::new_v4().simple().to_string();
    format!("{prefix}{stamp}-{}", &id[..6])
}

pub fn persist_text(directory: &Path, name: &str, text: &str) -> std::io::Result<PathBuf> {
    let path = ensure_dir(directory)?.join(name);
    fs::write(&path, text.as_bytes())?;
    Ok(path)
}

pub fn persist_bytes(directory: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let path = ensure_dir(directory)?.join(name);
    fs::write(&path, bytes)?;
    Ok(path)
}

pub fn path_text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub fn preview(text: &str, limit: usize) -> String {
    let total = text.chars().count();
    if total <= limit {
        return text.to_string();
    }
    let head: String = text.chars().take(limit).collect();
    format!(
        "{head}\n... [truncated: {} more characters in the persisted file]\n",
        total - limit
    )
}

pub fn preview_chars(max_tokens: i64) -> usize {
    let sized = resolve_max_tokens(max_tokens).saturating_mul(3);
    (sized
        .max(MIN_PREVIEW_CHARS as i64)
        .min(PREVIEW_CHARS as i64)) as usize
}

pub fn format_count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(character);
    }
    out
}

pub fn save_binary(
    body: &[u8],
    directory: Option<&Path>,
    media_type: &str,
) -> (Option<String>, Option<String>) {
    let Some(directory) = directory else {
        return (None, Some("this run has no scratch directory".to_string()));
    };
    let suffix = extension_for(media_type);
    let name = format!("{}{suffix}", new_stem("fetch-"));
    match persist_bytes(directory, &name, body) {
        Ok(path) => (Some(path_text(&path)), None),
        Err(error) => (None, Some(error.to_string())),
    }
}

fn extension_for(media_type: &str) -> String {
    let preferred = match media_type {
        "image/jpeg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "application/pdf" => Some("pdf"),
        "application/zip" => Some("zip"),
        "application/octet-stream" => Some("bin"),
        _ => None,
    };
    if let Some(extension) = preferred {
        return format!(".{extension}");
    }
    mime_guess::get_mime_extensions_str(media_type)
        .and_then(|extensions| extensions.first())
        .map(|extension| format!(".{extension}"))
        .unwrap_or_else(|| ".bin".to_string())
}

fn slug(value: &str) -> String {
    let digest: String = sha1_hex(value).chars().take(8).collect();
    let mut cleaned = String::new();
    for character in value.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            cleaned.push(character);
        } else if !cleaned.ends_with('-') {
            cleaned.push('-');
        }
    }
    let cleaned = cleaned.trim_matches('-');
    let cleaned: String = cleaned.chars().take(32).collect();
    if cleaned.is_empty() {
        digest
    } else {
        format!("{cleaned}-{digest}")
    }
}

fn sha1_hex(text: &str) -> String {
    let mut hash = [
        0x6745_2301_u32,
        0xEFCD_AB89_u32,
        0x98BA_DCFE_u32,
        0x1032_5476_u32,
        0xC3D2_E1F0_u32,
    ];
    let bytes = text.as_bytes();
    let bit_length = (bytes.len() as u64).wrapping_mul(8);
    let mut message = bytes.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());
    for chunk in message.as_chunks::<64>().0 {
        let mut words = [0_u32; 80];
        for (index, word) in words.iter_mut().take(16).enumerate() {
            let offset = index * 4;
            *word = u32::from_be_bytes([
                chunk[offset],
                chunk[offset + 1],
                chunk[offset + 2],
                chunk[offset + 3],
            ]);
        }
        for index in 16..80 {
            words[index] =
                (words[index - 3] ^ words[index - 8] ^ words[index - 14] ^ words[index - 16])
                    .rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = hash;
        for (index, word) in words.iter().enumerate() {
            let (function, constant) = match index {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(function)
                .wrapping_add(e)
                .wrapping_add(constant)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        hash[0] = hash[0].wrapping_add(a);
        hash[1] = hash[1].wrapping_add(b);
        hash[2] = hash[2].wrapping_add(c);
        hash[3] = hash[3].wrapping_add(d);
        hash[4] = hash[4].wrapping_add(e);
    }
    hash.iter().map(|word| format!("{word:08x}")).collect()
}
