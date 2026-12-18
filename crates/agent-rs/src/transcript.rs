//! Archive a conversation to disk before compaction drops any of it, from
//! `agent/agent_loop/transcript.py`.
//!
//! One JSON object per line under `<workspace>/.ngy-agent/.transcripts/`, with
//! inline image payloads redacted. A new file per call: an older marker in the
//! conversation may still point at the previous archive, and overwriting it would
//! delete the evidence that marker promises.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::jsonutil::dumps;
use crate::output_store::{new_stem, workspace_transcript_directory};
use crate::vision::redact_image_payload;

pub const TRANSCRIPT_PREFIX: &str = "transcript-";
pub const TRANSCRIPT_EXTENSION: &str = ".jsonl";

/// Write `messages` to a fresh transcript file and return its absolute path.
pub fn write_transcript(messages: &[Value], base_dir: Option<&str>) -> std::io::Result<PathBuf> {
    let directory = workspace_transcript_directory(base_dir);
    fs::create_dir_all(&directory)?;
    let ignore = directory.join(".gitignore");
    if !ignore.exists() {
        let _ = fs::write(ignore, "*\n");
    }
    let lines: Vec<String> = messages
        .iter()
        .map(|message| dumps(&redact_image_payload(message)))
        .collect();
    let body = format!("{}\n", lines.join("\n"));
    let name = format!("{}{}", new_stem(TRANSCRIPT_PREFIX), TRANSCRIPT_EXTENSION);
    let path = directory.join(name);
    fs::write(&path, body.as_bytes())?;
    Ok(path)
}

/// Test seam mirroring `Path.as_posix()` for transcript markers.
pub fn transcript_path(path: &Path) -> String {
    crate::output_store::path_text(path)
}
