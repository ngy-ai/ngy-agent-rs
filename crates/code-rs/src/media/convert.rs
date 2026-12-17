//! The conversion half of the media bridge: run ffmpeg, report progress, and
//! cache the result under the system temp folder keyed by file identity.
//!
//! A conversion writes to `<key>.<ext>.part` first and only replaces the final
//! file once ffmpeg exits cleanly, so an interrupted run never leaves a
//! half-written file the player could pick up.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::CodeError;

use super::{ConversionPlan, binary};

/// How long one conversion may run before it is stopped.
const CONVERT_TIMEOUT: Duration = Duration::from_secs(60 * 30);
/// Cached copies older than this are removed on the next preparation.
const CACHE_RETENTION: Duration = Duration::from_secs(60 * 60 * 24 * 7);

const PROGRESS_KEYS: &[&str] = &[
    "frame",
    "fps",
    "stream_0_0_q",
    "bitrate",
    "total_size",
    "out_time_us",
    "out_time_ms",
    "out_time",
    "dup_frames",
    "drop_frames",
    "speed",
    "progress",
];

/// Where converted copies live. `CODE_MEDIA_CACHE_DIR` makes tests and
/// sandboxed runs able to point this somewhere disposable.
pub fn cache_dir() -> PathBuf {
    if let Ok(value) = std::env::var("CODE_MEDIA_CACHE_DIR")
        && !value.trim().is_empty()
    {
        return PathBuf::from(value.trim());
    }
    std::env::temp_dir().join("ngy-code-media")
}

/// A stable, dependency-free 64-bit hash (FNV-1a). The original used SHA-1 of
/// the same identity; only uniqueness matters here, not cryptographic strength.
fn cache_key(target: &Path, plan: &ConversionPlan) -> String {
    let metadata = fs::metadata(target);
    let (mtime_ns, size) = match metadata {
        Ok(meta) => {
            let modified = meta.modified().ok();
            let nanos = modified
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_nanos() as u64)
                .unwrap_or(0);
            (nanos, meta.len())
        }
        Err(_) => (0, 0),
    };
    let path = dunce::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
    let seed = format!("{}|{}|{}|{}", path.display(), mtime_ns, size, plan.mode);
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in seed.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Drop copies nobody came back for; temp folders are cleaned by the OS too,
/// but a long-lived desktop app should not grow without bound.
pub fn prune_cache() {
    let Ok(entries) = fs::read_dir(cache_dir()) else {
        return;
    };
    let deadline = Instant::now().checked_sub(CACHE_RETENTION);
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let stale = meta
            .modified()
            .ok()
            .and_then(|time| now.duration_since(time).ok())
            .map(|age| age >= CACHE_RETENTION)
            .unwrap_or(false);
        if meta.is_file() && stale && deadline.is_some() {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Ensure a playable copy exists, converting when the cached file is missing.
/// Returns the path the WebView should actually load.
pub fn prepare_conversion(
    target: &Path,
    plan: &ConversionPlan,
    duration: f64,
    on_progress: impl Fn(f64),
) -> Result<PathBuf, CodeError> {
    let dir = cache_dir();
    if let Err(error) = fs::create_dir_all(&dir) {
        return Err(CodeError::internal(format!(
            "Cannot create the media cache: {error}"
        )));
    }
    prune_cache();
    let output = dir.join(format!("{}{}", cache_key(target, plan), plan.extension));
    if output.is_file() {
        on_progress(100.);
        return Ok(output);
    }
    let ffmpeg = binary("ffmpeg").ok_or_else(|| {
        CodeError::new(
            503,
            "ffmpeg is not installed; this file needs a conversion first.",
        )
    })?;
    let part = dir.join(format!("{}{}.part", cache_key(target, plan), plan.extension));
    let mut command = Command::new(ffmpeg);
    command
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-nostdin")
        .arg("-y")
        .arg("-i")
        .arg(target)
        .args(&plan.args)
        .arg("-progress")
        .arg("pipe:1")
        .arg("-nostats")
        .arg("-f")
        .arg(plan.container)
        .arg(&part)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .map_err(|error| CodeError::new(500, format!("Cannot run ffmpeg: {error}")))?;
    let stdout = child.stdout.take();
    let mut tail: Vec<String> = Vec::new();
    let started = Instant::now();
    let mut progress = 0_f64;
    let mut timed_out = false;
    if let Some(stdout) = stdout {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let (name, value) = match line.split_once('=') {
                Some((name, value)) => (name.trim(), value),
                None => {
                    push_tail(&mut tail, &line);
                    continue;
                }
            };
            if !PROGRESS_KEYS.contains(&name) {
                push_tail(&mut tail, &line);
            } else if duration > 0. && (name == "out_time_us" || name == "out_time_ms") {
                let micros = value.parse::<f64>().unwrap_or(0.);
                let seconds = if name == "out_time_us" {
                    micros / 1_000_000.
                } else {
                    micros / 1_000.
                };
                progress = progress.max((seconds / duration * 100.).min(99.));
                on_progress(progress);
            }
            if started.elapsed() >= CONVERT_TIMEOUT {
                timed_out = true;
                let _ = child.kill();
                break;
            }
        }
    }
    let status = child
        .wait()
        .map_err(|error| CodeError::new(500, format!("ffmpeg failed: {error}")))?;
    if timed_out {
        let _ = fs::remove_file(&part);
        return Err(CodeError::new(
            504,
            "ffmpeg took too long and was stopped.".to_string(),
        ));
    }
    if !status.success() || !part.is_file() {
        let _ = fs::remove_file(&part);
        let detail = tail
            .last()
            .cloned()
            .unwrap_or_else(|| format!("ffmpeg exited with status {status}."));
        return Err(CodeError::new(500, detail));
    }
    if output.exists() {
        let _ = fs::remove_file(&output);
    }
    fs::rename(&part, &output)
        .map_err(|error| CodeError::new(500, format!("Cannot store the converted file: {error}")))?;
    on_progress(100.);
    Ok(output)
}

fn push_tail(tail: &mut Vec<String>, line: &str) {
    let line = line.trim();
    if !line.is_empty() {
        tail.push(line.to_string());
        let overflow = tail.len().saturating_sub(8);
        tail.drain(..overflow);
    }
}
