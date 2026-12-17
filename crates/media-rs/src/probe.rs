//! ffprobe metadata: container, audio stream, video stream and common tags.
//!
//! `probe` runs ffprobe once and turns its JSON into a small, GPUI-independent
//! summary. An attached cover image (`attached_pic`) is not a video track; an
//! MP3 with album art must still be treated as audio.

use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AudioStreamInfo {
    pub codec: String,
    pub codec_long: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub channel_layout: String,
    pub bit_rate: Option<u64>,
    pub bits_per_sample: Option<u32>,
    pub duration: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoStreamInfo {
    pub codec: String,
    pub codec_long: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub bit_rate: Option<u64>,
    pub pix_fmt: String,
    pub duration: f64,
    /// Display-matrix rotation in degrees (0, 90, 180 or 270).
    pub rotation: i32,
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
pub struct MediaMetadata {
    pub path: PathBuf,
    pub file_size: u64,
    pub format_name: String,
    pub format_long_name: String,
    pub duration: f64,
    pub bit_rate: Option<u64>,
    pub audio: Option<AudioStreamInfo>,
    pub video: Option<VideoStreamInfo>,
    pub has_cover_art: bool,
    pub tags: MediaTags,
}

impl MediaMetadata {
    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    pub fn has_video(&self) -> bool {
        self.video.is_some()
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
    Ok(summarize(path, &data))
}

fn summarize(path: &Path, data: &Value) -> MediaMetadata {
    let streams = data.get("streams").and_then(Value::as_array);
    let mut audio = None;
    let mut video = None;
    let mut has_cover_art = false;
    let mut stream_tags: Vec<&Map<String, Value>> = Vec::new();
    if let Some(list) = streams {
        for stream in list {
            if let Some(tags) = stream.get("tags").and_then(Value::as_object) {
                stream_tags.push(tags);
            }
            match stream.get("codec_type").and_then(Value::as_str) {
                Some("audio") if audio.is_none() => audio = Some(parse_audio(stream)),
                Some("video") => {
                    if is_attached_pic(stream) {
                        has_cover_art = true;
                    } else if video.is_none() {
                        video = Some(parse_video(stream));
                    }
                }
                _ => {}
            }
        }
    }

    let format = data.get("format");
    let mut tags = MediaTags::default();
    if let Some(format_tags) = format
        .and_then(|format| format.get("tags"))
        .and_then(Value::as_object)
    {
        merge_tags(&mut tags, format_tags);
    }
    for map in stream_tags {
        merge_tags(&mut tags, map);
    }

    let audio_duration = audio.as_ref().map(|stream| stream.duration).unwrap_or(0.0);
    let video_duration = video.as_ref().map(|stream| stream.duration).unwrap_or(0.0);
    let duration = as_f64(format.and_then(|format| format.get("duration")))
        .max(audio_duration)
        .max(video_duration);
    let bit_rate = as_u64(format.and_then(|format| format.get("bit_rate")))
        .or_else(|| audio.as_ref().and_then(|stream| stream.bit_rate))
        .or_else(|| video.as_ref().and_then(|stream| stream.bit_rate));
    let file_size = as_u64(format.and_then(|format| format.get("size")))
        .or_else(|| fs::metadata(path).ok().map(|meta| meta.len()))
        .unwrap_or(0);

    MediaMetadata {
        path: path.to_path_buf(),
        file_size,
        format_name: as_str(format.and_then(|format| format.get("format_name"))),
        format_long_name: as_str(format.and_then(|format| format.get("format_long_name"))),
        duration: round_millis(duration),
        bit_rate,
        audio,
        video,
        has_cover_art,
        tags,
    }
}

fn parse_audio(stream: &Value) -> AudioStreamInfo {
    let bits = as_u32(stream.get("bits_per_raw_sample"))
        .filter(|bits| *bits > 0)
        .or_else(|| as_u32(stream.get("bits_per_sample")).filter(|bits| *bits > 0));
    AudioStreamInfo {
        codec: as_str(stream.get("codec_name")),
        codec_long: as_str(stream.get("codec_long_name")),
        sample_rate: as_u32(stream.get("sample_rate")).unwrap_or(0),
        channels: as_u32(stream.get("channels")).unwrap_or(0) as u16,
        channel_layout: as_str(stream.get("channel_layout")),
        bit_rate: as_u64(stream.get("bit_rate")),
        bits_per_sample: bits,
        duration: round_millis(as_f64(stream.get("duration"))),
    }
}

fn parse_video(stream: &Value) -> VideoStreamInfo {
    let fps = parse_rate(stream.get("avg_frame_rate"))
        .filter(|fps| *fps > 0.0)
        .or_else(|| parse_rate(stream.get("r_frame_rate")))
        .filter(|fps| *fps > 0.0)
        .unwrap_or(30.0);
    VideoStreamInfo {
        codec: as_str(stream.get("codec_name")),
        codec_long: as_str(stream.get("codec_long_name")),
        width: as_u32(stream.get("width")).unwrap_or(0),
        height: as_u32(stream.get("height")).unwrap_or(0),
        fps,
        bit_rate: as_u64(stream.get("bit_rate")),
        pix_fmt: as_str(stream.get("pix_fmt")),
        duration: round_millis(as_f64(stream.get("duration"))),
        rotation: parse_rotation(stream),
    }
}

fn parse_rotation(stream: &Value) -> i32 {
    let mut raw = None;
    if let Some(list) = stream.get("side_data_list").and_then(Value::as_array) {
        for entry in list {
            if let Some(value) = entry.get("rotation") {
                raw = as_i32(Some(value));
                if raw.is_some() {
                    break;
                }
            }
        }
    }
    if raw.is_none() {
        raw = stream
            .get("tags")
            .and_then(|tags| tags.get("rotate"))
            .and_then(Value::as_str)
            .and_then(|text| text.trim().parse::<i32>().ok());
    }
    let value = raw.unwrap_or(0);
    ((value % 360) + 360) % 360
}

fn is_attached_pic(stream: &Value) -> bool {
    match stream
        .get("disposition")
        .and_then(|disposition| disposition.get("attached_pic"))
    {
        Some(Value::Bool(true)) => true,
        Some(Value::Number(number)) => number.as_f64() == Some(1.0),
        _ => false,
    }
}

fn merge_tags(target: &mut MediaTags, source: &Map<String, Value>) {
    for (key, value) in source {
        let Some(text) = value
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        else {
            continue;
        };
        match key.to_ascii_lowercase().as_str() {
            "title" => set_once(&mut target.title, text),
            "artist" => set_once(&mut target.artist, text),
            "album" => set_once(&mut target.album, text),
            "album_artist" | "albumartist" => set_once(&mut target.album_artist, text),
            "genre" => set_once(&mut target.genre, text),
            "date" | "year" => {
                if target.year.is_none() {
                    target.year = Some(normalize_year(text));
                }
            }
            "track" => set_once(&mut target.track, text),
            "comment" | "description" => set_once(&mut target.comment, text),
            _ => {}
        }
    }
}

fn set_once(slot: &mut Option<String>, value: &str) {
    if slot.is_none() {
        *slot = Some(value.to_string());
    }
}

fn normalize_year(text: &str) -> String {
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    if digits.len() >= 4 {
        digits[..4].to_string()
    } else {
        text.to_string()
    }
}

fn parse_rate(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(number)) => number.as_f64().filter(|v| v.is_finite()),
        Some(Value::String(text)) => parse_rate_text(text),
        _ => None,
    }
}

fn parse_rate_text(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Some((numerator, denominator)) = text.split_once('/') {
        let numerator: f64 = numerator.trim().parse().ok()?;
        let denominator: f64 = denominator.trim().parse().ok()?;
        if denominator == 0.0 {
            return None;
        }
        let rate = numerator / denominator;
        return rate.is_finite().then_some(rate);
    }
    text.parse::<f64>().ok().filter(|rate| rate.is_finite())
}

fn as_str(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn as_f64(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(number)) => number.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0),
        Some(Value::String(text)) => text
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .unwrap_or(0.0),
        _ => 0.0,
    }
}

fn as_u64(value: Option<&Value>) -> Option<u64> {
    match value {
        Some(Value::Number(number)) => number.as_u64().or_else(|| {
            number
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .map(|n| n.round() as u64)
        }),
        Some(Value::String(text)) => text.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn as_u32(value: Option<&Value>) -> Option<u32> {
    as_u64(value).and_then(|value| u32::try_from(value).ok())
}

fn as_i32(value: Option<&Value>) -> Option<i32> {
    match value {
        Some(Value::Number(number)) => {
            number
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .or_else(|| {
                    number
                        .as_f64()
                        .filter(|n| n.is_finite())
                        .map(|n| n.round() as i32)
                })
        }
        Some(Value::String(text)) => text.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn round_millis(seconds: f64) -> f64 {
    if seconds.is_finite() && seconds > 0.0 {
        (seconds * 1000.0).round() / 1000.0
    } else {
        0.0
    }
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
