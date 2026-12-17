//! ffprobe metadata: container, audio stream, video stream and common tags.
//!
//! `probe` runs ffprobe once and turns its JSON into a small, GPUI-independent
//! summary. An attached cover image (`attached_pic`) is not a video track; an
//! MP3 with album art must still be treated as audio.

mod parse;

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::binary::{ffprobe_path, no_window};

const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaError {
    pub message: String,
}

impl MediaError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MediaError {}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<String>,
    pub track: Option<String>,
    pub comment: Option<String>,
}

impl MediaTags {
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.artist.is_none()
            && self.album.is_none()
            && self.album_artist.is_none()
            && self.genre.is_none()
            && self.year.is_none()
            && self.track.is_none()
            && self.comment.is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaTag {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AudioStreamInfo {
    pub index: usize,
    pub codec: String,
    pub codec_long: String,
    pub profile: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub channel_layout: String,
    pub sample_fmt: String,
    pub bit_rate: Option<u64>,
    pub bits_per_sample: Option<u32>,
    pub duration: f64,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoStreamInfo {
    pub index: usize,
    pub codec: String,
    pub codec_long: String,
    pub profile: String,
    pub width: u32,
    pub height: u32,
    pub sample_aspect_ratio: String,
    pub display_aspect_ratio: String,
    pub fps: f64,
    pub bit_rate: Option<u64>,
    pub pix_fmt: String,
    pub bit_depth: Option<u32>,
    pub color_range: String,
    pub color_space: String,
    pub color_primaries: String,
    pub color_transfer: String,
    pub chroma_location: String,
    pub field_order: String,
    pub level: Option<i32>,
    pub duration: f64,
    /// Display-matrix rotation in degrees (0, 90, 180 or 270).
    pub rotation: i32,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
}

impl VideoStreamInfo {
    /// Dimensions after applying the display-matrix rotation; ffmpeg
    /// auto-rotates decoded frames to this orientation.
    pub fn display_size(&self) -> (u32, u32) {
        if self.rotation.rem_euclid(180) == 90 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SubtitleStreamInfo {
    pub index: usize,
    pub codec: String,
    pub codec_long: String,
    pub profile: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CoverArtStreamInfo {
    pub index: usize,
    pub codec: String,
    pub codec_long: String,
    pub width: u32,
    pub height: u32,
    pub language: Option<String>,
    pub title: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AttachmentStreamInfo {
    pub index: usize,
    pub codec: String,
    pub codec_long: String,
    pub filename: Option<String>,
    pub mime_type: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DataStreamInfo {
    pub index: usize,
    pub codec: String,
    pub codec_long: String,
    pub codec_type: String,
    pub profile: String,
    pub language: Option<String>,
    pub title: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaMetadata {
    pub path: PathBuf,
    pub file_size: u64,
    pub format_name: String,
    pub format_long_name: String,
    pub start_time: Option<f64>,
    pub stream_count: usize,
    pub duration: f64,
    pub bit_rate: Option<u64>,
    pub audio: Option<AudioStreamInfo>,
    pub video: Option<VideoStreamInfo>,
    pub audio_streams: Vec<AudioStreamInfo>,
    pub video_streams: Vec<VideoStreamInfo>,
    pub subtitle_streams: Vec<SubtitleStreamInfo>,
    pub cover_art_streams: Vec<CoverArtStreamInfo>,
    pub attachment_streams: Vec<AttachmentStreamInfo>,
    pub data_streams: Vec<DataStreamInfo>,
    pub has_cover_art: bool,
    pub tags: MediaTags,
    pub all_tags: Vec<MediaTag>,
}

impl MediaMetadata {
    pub fn has_audio(&self) -> bool {
        self.audio.is_some() || !self.audio_streams.is_empty()
    }

    pub fn has_video(&self) -> bool {
        self.video.is_some() || !self.video_streams.is_empty()
    }

    /// A human-readable container label; ffprobe's long name is the most
    /// descriptive when present, then the raw format name.
    pub fn format_label(&self) -> String {
        let long = self.format_long_name.trim();
        if !long.is_empty() {
            return long.to_string();
        }
        let name = self.format_name.trim();
        if !name.is_empty() {
            return name.split(',').next().unwrap_or(name).to_ascii_uppercase();
        }
        self.path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_uppercase())
            .unwrap_or_default()
    }
}

/// Run ffprobe on one file and summarise it.
pub fn probe(path: &Path) -> Result<MediaMetadata, MediaError> {
    if !path.is_file() {
        return Err(MediaError::new("File not found."));
    }
    let ffprobe = ffprobe_path().ok_or_else(|| {
        MediaError::new("ffprobe is not installed; media files cannot be inspected.")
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
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut command);
    let output = run_with_timeout(command, PROBE_TIMEOUT)
        .map_err(|error| MediaError::new(format!("Cannot run ffprobe: {error}")))?;
    if !output.status.success() {
        let detail = last_line(&output.stderr);
        return Err(MediaError::new(format!(
            "Cannot read this file: {}",
            if detail.is_empty() {
                "ffprobe refused the file."
            } else {
                &detail
            }
        )));
    }
    let data: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| MediaError::new("ffprobe returned invalid JSON."))?;
    Ok(parse::summarize(path, &data))
}

fn last_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Run a short-lived command and return its captured output, killing it when
/// `timeout` elapses. Reader threads keep the pipes draining so a verbose
/// ffprobe cannot deadlock on a full pipe.
fn run_with_timeout(mut command: Command, timeout: Duration) -> std::io::Result<Output> {
    let mut child = command.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_thread = thread::spawn(move || read_all(stdout));
    let stderr_thread = thread::spawn(move || read_all(stderr));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= timeout {
            let _ = child.kill();
            break child.wait()?;
        }
        thread::sleep(Duration::from_millis(10));
    };
    Ok(Output {
        status,
        stdout: stdout_thread.join().unwrap_or_default(),
        stderr: stderr_thread.join().unwrap_or_default(),
    })
}

fn read_all(source: Option<impl Read>) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Some(mut source) = source {
        let _ = source.read_to_end(&mut bytes);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::parse::parse_rate_text;
    use super::*;

    #[test]
    fn rates_cover_rational_and_plain_forms() {
        assert_eq!(
            parse_rate_text("30000/1001").map(|v| (v * 100.0).round()),
            Some(2997.0)
        );
        assert_eq!(parse_rate_text("25/1"), Some(25.0));
        assert_eq!(parse_rate_text("24"), Some(24.0));
        assert_eq!(parse_rate_text("0/0"), None);
        assert_eq!(parse_rate_text(""), None);
    }

    #[test]
    fn rotation_swaps_display_dimensions() {
        let portrait = VideoStreamInfo {
            width: 1920,
            height: 1080,
            rotation: 90,
            ..VideoStreamInfo::default()
        };
        assert_eq!(portrait.display_size(), (1080, 1920));
        let landscape = VideoStreamInfo {
            width: 1920,
            height: 1080,
            rotation: 180,
            ..VideoStreamInfo::default()
        };
        assert_eq!(landscape.display_size(), (1920, 1080));
    }
}
