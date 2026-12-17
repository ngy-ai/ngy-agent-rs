//! Turns ffprobe's JSON into the crate's metadata types.

use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

use super::{AudioStreamInfo, MediaMetadata, MediaTags, VideoStreamInfo};

pub(super) fn summarize(path: &Path, data: &Value) -> MediaMetadata {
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

pub(super) fn parse_rate_text(text: &str) -> Option<f64> {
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
