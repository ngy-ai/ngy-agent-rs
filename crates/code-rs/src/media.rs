//! Playback preparation for formats a browser cannot open by itself.
//!
//! Port of `routes/code_media.py` (and the browser-side `useMediaSource.js`).
//! ffprobe says what a file holds; when the container or its codecs are not
//! something an HTML media element decodes, ffmpeg remuxes or transcodes the
//! file into a cached, browser-playable copy. The desktop player then loads
//! that copy from its own custom protocol, which answers Range requests.
//!
//! Everything here is process-and-filesystem only: no gpui, no WebView. The
//! window calls [`prepare`] on its background executor and gets back the path
//! that should actually be played.

mod convert;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::CodeError;

pub use convert::{cache_dir, prepare_conversion, prune_cache};

/// How long a single ffprobe run may take before it is killed.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

/// Containers an HTML media element can open when the codecs inside are ones it
/// decodes. Kept as the Python module's exact lists so decisions stay aligned.
const DIRECT_CONTAINERS: &[&str] = &[
    "mp4", "m4v", "webm", "ogv", "ogg", "oga", "mp3", "wav", "flac", "m4a", "mov",
];
const DIRECT_VIDEO_CODECS: &[&str] = &["h264", "vp8", "vp9", "av1"];
const DIRECT_AUDIO_CODECS: &[&str] = &[
    "aac",
    "mp3",
    "opus",
    "vorbis",
    "flac",
    "pcm_s16le",
    "pcm_s24le",
    "pcm_s32le",
    "pcm_f32le",
    "pcm_u8",
];

/// What ffprobe found. A cover image attached to an audio file is not a video
/// track — an mp3 with album art must still be treated as audio.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaInfo {
    pub duration: f64,
    pub format: String,
    pub video_codec: String,
    pub audio_codec: String,
    pub width: u64,
    pub height: u64,
    pub has_video: bool,
    pub has_audio: bool,
}

/// What should be handed to the media element, and whether it is a copy.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedMedia {
    pub play_path: PathBuf,
    pub mime: String,
    pub converted: bool,
    /// Non-fatal reason, shown under the player (e.g. ffprobe was missing).
    pub note: String,
    pub info: MediaInfo,
}

/// Locate ffmpeg / ffprobe: the environment override first, then PATH.
/// `code_rs::which` already handles Windows PATHEXT, so no extra dependency.
pub fn binary(name: &str) -> Option<PathBuf> {
    let override_key = format!("{}_PATH", name.to_uppercase());
    if let Ok(value) = std::env::var(&override_key) {
        let value = value.trim();
        if !value.is_empty() {
            let candidate = PathBuf::from(value);
            return candidate.is_file().then_some(candidate);
        }
    }
    crate::which::which(name)
}

fn no_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Same flag the terminal and reveal code use: never flash a console
        // window while probing or converting.
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

fn as_f64(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(number)) => number.as_f64().filter(|n| n.is_finite()).unwrap_or(0.),
        Some(Value::String(text)) => text.parse::<f64>().unwrap_or(0.),
        _ => 0.,
    }
}

fn as_str(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

/// ffprobe writes dispositions as `0` / `1` numbers (newer builds may use
/// booleans); both forms mean "this video stream is album art".
fn is_attached_pic(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Bool(true)))
        || matches!(value, Some(Value::Number(number)) if number.as_f64() == Some(1.))
}

/// The parts of ffprobe's answer the conversion decision needs.
fn summarize(data: &Value) -> MediaInfo {
    let streams = data.get("streams").and_then(Value::as_array);
    let video = streams.and_then(|list| {
        list.iter().find(|stream| {
            stream.get("codec_type").and_then(Value::as_str) == Some("video")
                && !is_attached_pic(
                    stream
                        .get("disposition")
                        .and_then(|d| d.get("attached_pic")),
                )
        })
    });
    let audio = streams.and_then(|list| {
        list.iter()
            .find(|stream| stream.get("codec_type").and_then(Value::as_str) == Some("audio"))
    });
    let format = data.get("format");
    let duration = as_f64(format.and_then(|f| f.get("duration")))
        .max(as_f64(video.and_then(|s| s.get("duration"))))
        .max(as_f64(audio.and_then(|s| s.get("duration"))));
    MediaInfo {
        duration: (duration * 1000.).round() / 1000.,
        format: as_str(format.and_then(|f| f.get("format_name"))),
        video_codec: as_str(video.and_then(|s| s.get("codec_name"))),
        audio_codec: as_str(audio.and_then(|s| s.get("codec_name"))),
        width: as_f64(video.and_then(|s| s.get("width"))) as u64,
        height: as_f64(video.and_then(|s| s.get("height"))) as u64,
        has_video: video.is_some(),
        has_audio: audio.is_some(),
    }
}

/// Run ffprobe once and summarise the file. Refusals become `CodeError`s with
/// the status the original route raised, so the caller can fall back to raw.
pub fn probe(target: &Path) -> Result<MediaInfo, CodeError> {
    let ffprobe = binary("ffprobe").ok_or_else(|| {
        CodeError::new(503, "ffprobe is not installed; this file cannot be inspected.")
    })?;
    let mut command = Command::new(ffprobe);
    command
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut command);
    let output = run_with_timeout(command, PROBE_TIMEOUT)
        .map_err(|error| CodeError::new(500, format!("Cannot run ffprobe: {error}")))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr)
            .lines()
            .last()
            .unwrap_or("ffprobe refused the file.")
            .trim()
            .to_string();
        return Err(CodeError::bad_request(format!(
            "Cannot read this file: {}",
            if detail.is_empty() {
                "ffprobe refused the file."
            } else {
                &detail
            }
        )));
    }
    let data: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| CodeError::internal("ffprobe returned invalid JSON."))?;
    Ok(summarize(&data))
}

/// Run a short-lived command and kill it if it overruns `timeout`.
/// ffprobe's JSON is small, so reading the pipes after it exits cannot block.
fn run_with_timeout(
    mut command: Command,
    timeout: Duration,
) -> std::io::Result<std::process::Output> {
    let mut child = command.spawn()?;
    let started = Instant::now();
    loop {
        match child.try_wait()? {
            Some(_) => return child.wait_with_output(),
            None if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return child.wait_with_output();
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether the raw file should be loaded as-is (the browser knows the format).
pub fn is_direct_playable(extension: &str, info: &MediaInfo) -> bool {
    let extension = extension.to_ascii_lowercase();
    if !DIRECT_CONTAINERS.contains(&extension.as_str()) {
        return false;
    }
    if !info.has_video && !info.has_audio {
        return false;
    }
    if info.has_video && !DIRECT_VIDEO_CODECS.contains(&info.video_codec.as_str()) {
        return false;
    }
    if info.has_audio && !DIRECT_AUDIO_CODECS.contains(&info.audio_codec.as_str()) {
        return false;
    }
    true
}

/// What the shortest ffmpeg action is for this file.
///
/// * `copy` — the codecs already play, only the wrapper is wrong (an mkv with
///   h264 + aac costs about a second to remux into mp4).
/// * `video` — transcode video to h264/yuv420p + aac; other pixel formats and
///   10-bit sources are refused by HTML media elements.
/// * `audio` — transcode the first audio stream to mp3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionPlan {
    pub mode: &'static str,
    pub extension: &'static str,
    pub container: &'static str,
    pub args: Vec<String>,
}

pub fn plan_conversion(info: &MediaInfo) -> ConversionPlan {
    if info.has_video {
        let audio_ok = !info.has_audio || DIRECT_AUDIO_CODECS.contains(&info.audio_codec.as_str());
        if info.video_codec == "h264" {
            let audio: Vec<&str> = if audio_ok {
                vec!["-c:a", "copy"]
            } else {
                vec!["-c:a", "aac", "-b:a", "160k"]
            };
            return ConversionPlan {
                mode: "copy",
                extension: ".mp4",
                container: "mp4",
                args: [
                    vec!["-map", "0:v:0", "-map", "0:a:0?", "-c:v", "copy"],
                    audio,
                    vec!["-movflags", "+faststart"],
                ]
                .concat()
                .into_iter()
                .map(String::from)
                .collect(),
            };
        }
        return ConversionPlan {
            mode: "video",
            extension: ".mp4",
            container: "mp4",
            args: [
                "-map",
                "0:v:0",
                "-map",
                "0:a:0?",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "23",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "160k",
                "-movflags",
                "+faststart",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        };
    }
    ConversionPlan {
        mode: "audio",
        extension: ".mp3",
        container: "mp3",
        args: ["-map", "0:a:0", "-vn", "-c:a", "libmp3lame", "-q:a", "4"]
            .into_iter()
            .map(String::from)
            .collect(),
    }
}

/// A best-effort MIME type for the custom protocol's response headers.
pub fn mime_for_path(path: &Path) -> &'static str {
    let extension = extension(path);
    match extension.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" | "ogm" => "video/ogg",
        "mov" => "video/quicktime",
        "3gp" | "3g2" => "video/3gpp",
        "avi" => "video/x-msvideo",
        "mkv" => "video/x-matroska",
        "wmv" | "asf" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "mpg" | "mpeg" | "m2v" => "video/mpeg",
        "ts" | "m2ts" | "tp" => "video/mp2t",
        "ogg" | "oga" | "opus" | "spx" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "wav" | "wave" | "rf64" => "audio/wav",
        "flac" => "audio/flac",
        "m4a" | "m4b" | "aac" => "audio/mp4",
        "ape" => "audio/x-ape",
        "wma" => "audio/x-ms-wma",
        "aiff" | "aif" | "aifc" => "audio/aiff",
        "amr" => "audio/amr",
        "mid" | "midi" => "audio/midi",
        _ => "application/octet-stream",
    }
}

/// The full decision: probe (if possible), and prepare a playable file.
///
/// `on_progress` receives 0..=100 while ffmpeg runs. A missing or refusing
/// ffprobe is not fatal: like the original UI, we still point the element at
/// the raw file and explain why in `note`.
pub fn prepare(
    root: &Path,
    relative: &str,
    on_progress: impl Fn(f64),
) -> Result<PreparedMedia, CodeError> {
    let target = crate::resolve_in_workspace(root, relative)?;
    prepare_at(&target, on_progress)
}

/// 工作区外文件的准备（ADR-181）：路径已由用户在确认层放行，其余与
/// `prepare` 完全一致。
pub fn prepare_absolute(
    path: &str,
    on_progress: impl Fn(f64),
) -> Result<PreparedMedia, CodeError> {
    let target = crate::paths::resolve_absolute_path(path)?;
    prepare_at(&target, on_progress)
}

fn prepare_at(target: &Path, on_progress: impl Fn(f64)) -> Result<PreparedMedia, CodeError> {
    if !target.is_file() {
        return Err(CodeError::not_found("File not found."));
    }
    let ext = extension(target);
    match probe(target) {
        Ok(info) if !is_direct_playable(&ext, &info) => {
            let plan = plan_conversion(&info);
            match convert::prepare_conversion(target, &plan, info.duration, on_progress) {
                Ok(play_path) => {
                    let mime = if plan.extension == ".mp4" {
                        "video/mp4"
                    } else {
                        "audio/mpeg"
                    };
                    Ok(PreparedMedia {
                        play_path,
                        mime: mime.to_string(),
                        converted: true,
                        note: String::new(),
                        info,
                    })
                }
                // The raw file is the honest fallback even when ffmpeg refuses
                // it: the browser may still know the format (ADR-175).
                Err(error) => Ok(PreparedMedia {
                    mime: mime_for_path(target).to_string(),
                    play_path: target.to_path_buf(),
                    converted: false,
                    note: error.detail,
                    info,
                }),
            }
        }
        Ok(info) => Ok(PreparedMedia {
            mime: mime_for_path(target).to_string(),
            play_path: target.to_path_buf(),
            converted: false,
            note: String::new(),
            info,
        }),
        Err(error) => Ok(PreparedMedia {
            mime: mime_for_path(target).to_string(),
            play_path: target.to_path_buf(),
            converted: false,
            note: error.detail,
            info: MediaInfo::default(),
        }),
    }
}
