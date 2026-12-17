//! Turns ffprobe's JSON into the crate's metadata types.

use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

use super::{
    AttachmentStreamInfo, AudioStreamInfo, CoverArtStreamInfo, DataStreamInfo, MediaMetadata,
    MediaTag, MediaTags, SubtitleStreamInfo, VideoStreamInfo,
};

pub(super) fn summarize(path: &Path, data: &Value) -> MediaMetadata {
    let streams = data.get("streams").and_then(Value::as_array);
    let mut audio_streams = Vec::new();
    let mut video_streams = Vec::new();
    let mut subtitle_streams = Vec::new();
    let mut cover_art_streams = Vec::new();
    let mut attachment_streams = Vec::new();
    let mut data_streams = Vec::new();
    let mut stream_tags: Vec<&Map<String, Value>> = Vec::new();
    let format = data.get("format");
    let mut all_tags = Vec::new();
    if let Some(format_tags) = format
        .and_then(|format| format.get("tags"))
        .and_then(Value::as_object)
    {
        collect_tags(&mut all_tags, format_tags);
    }
    if let Some(list) = streams {
        for stream in list {
            if let Some(tags) = stream.get("tags").and_then(Value::as_object) {
                collect_tags(&mut all_tags, tags);
                stream_tags.push(tags);
            }
            match stream.get("codec_type").and_then(Value::as_str) {
                Some("audio") => audio_streams.push(parse_audio(stream)),
                Some("video") => {
                    if is_attached_pic(stream) {
                        cover_art_streams.push(parse_cover_art(stream));
                    } else {
                        video_streams.push(parse_video(stream));
                    }
                }
                Some("subtitle") => subtitle_streams.push(parse_subtitle(stream)),
                Some("attachment") => attachment_streams.push(parse_attachment(stream)),
                Some(kind) => data_streams.push(parse_data(stream, kind)),
                None => data_streams.push(parse_data(stream, "unknown")),
            }
        }
    }

    let audio = audio_streams.first().cloned();
    let video = video_streams.first().cloned();
    let has_cover_art = !cover_art_streams.is_empty();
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
    let counted_streams = audio_streams.len()
        + video_streams.len()
        + subtitle_streams.len()
        + cover_art_streams.len()
        + attachment_streams.len()
        + data_streams.len();
    let stream_count = as_u64(format.and_then(|format| format.get("nb_streams")))
        .map(|count| count as usize)
        .filter(|count| *count > 0)
        .unwrap_or(counted_streams);

    MediaMetadata {
        path: path.to_path_buf(),
        file_size,
        format_name: as_str(format.and_then(|format| format.get("format_name"))),
        format_long_name: as_str(format.and_then(|format| format.get("format_long_name"))),
        start_time: as_optional_f64(format.and_then(|format| format.get("start_time"))),
        stream_count,
        duration: round_millis(duration),
        bit_rate,
        audio,
        video,
        audio_streams,
        video_streams,
        subtitle_streams,
        cover_art_streams,
        attachment_streams,
        data_streams,
        has_cover_art,
        tags,
        all_tags,
    }
}

fn parse_audio(stream: &Value) -> AudioStreamInfo {
    let bits = as_u32(stream.get("bits_per_raw_sample"))
        .filter(|bits| *bits > 0)
        .or_else(|| as_u32(stream.get("bits_per_sample")).filter(|bits| *bits > 0));
    AudioStreamInfo {
        index: stream_index(stream),
        codec: as_str(stream.get("codec_name")),
        codec_long: as_str(stream.get("codec_long_name")),
        profile: as_str(stream.get("profile")),
        sample_rate: as_u32(stream.get("sample_rate")).unwrap_or(0),
        channels: as_u32(stream.get("channels")).unwrap_or(0) as u16,
        channel_layout: as_str(stream.get("channel_layout")),
        sample_fmt: as_str(stream.get("sample_fmt")),
        bit_rate: as_u64(stream.get("bit_rate")),
        bits_per_sample: bits,
        duration: round_millis(stream_duration(stream)),
        language: stream_language(stream),
        title: stream_title(stream),
        is_default: disposition_flag(stream, "default"),
        is_forced: disposition_flag(stream, "forced"),
    }
}

fn parse_video(stream: &Value) -> VideoStreamInfo {
    let fps = parse_rate(stream.get("avg_frame_rate"))
        .filter(|fps| *fps > 0.0)
        .or_else(|| parse_rate(stream.get("r_frame_rate")))
        .filter(|fps| *fps > 0.0)
        .unwrap_or(30.0);
    let bit_depth = as_u32(stream.get("bits_per_raw_sample"))
        .filter(|bits| *bits > 0)
        .or_else(|| as_u32(stream.get("bits_per_sample")).filter(|bits| *bits > 0));
    VideoStreamInfo {
        index: stream_index(stream),
        codec: as_str(stream.get("codec_name")),
        codec_long: as_str(stream.get("codec_long_name")),
        profile: as_str(stream.get("profile")),
        width: as_u32(stream.get("width")).unwrap_or(0),
        height: as_u32(stream.get("height")).unwrap_or(0),
        sample_aspect_ratio: as_str(stream.get("sample_aspect_ratio")),
        display_aspect_ratio: as_str(stream.get("display_aspect_ratio")),
        fps,
        bit_rate: as_u64(stream.get("bit_rate")),
        pix_fmt: as_str(stream.get("pix_fmt")),
        bit_depth,
        color_range: as_str(stream.get("color_range")),
        color_space: as_str(stream.get("color_space")),
        color_primaries: as_str(stream.get("color_primaries")),
        color_transfer: as_str(stream.get("color_transfer")),
        chroma_location: as_str(stream.get("chroma_location")),
        field_order: as_str(stream.get("field_order")),
        level: as_i32(stream.get("level")).filter(|level| *level > 0),
        duration: round_millis(stream_duration(stream)),
        rotation: parse_rotation(stream),
        language: stream_language(stream),
        title: stream_title(stream),
        is_default: disposition_flag(stream, "default"),
        is_forced: disposition_flag(stream, "forced"),
    }
}

fn parse_subtitle(stream: &Value) -> SubtitleStreamInfo {
    SubtitleStreamInfo {
        index: stream_index(stream),
        codec: as_str(stream.get("codec_name")),
        codec_long: as_str(stream.get("codec_long_name")),
        profile: as_str(stream.get("profile")),
        language: stream_language(stream),
        title: stream_title(stream),
        is_default: disposition_flag(stream, "default"),
        is_forced: disposition_flag(stream, "forced"),
    }
}

fn parse_cover_art(stream: &Value) -> CoverArtStreamInfo {
    CoverArtStreamInfo {
        index: stream_index(stream),
        codec: as_str(stream.get("codec_name")),
        codec_long: as_str(stream.get("codec_long_name")),
        width: as_u32(stream.get("width")).unwrap_or(0),
        height: as_u32(stream.get("height")).unwrap_or(0),
        language: stream_language(stream),
        title: stream_title(stream),
    }
}

fn parse_attachment(stream: &Value) -> AttachmentStreamInfo {
    AttachmentStreamInfo {
        index: stream_index(stream),
        codec: as_str(stream.get("codec_name")),
        codec_long: as_str(stream.get("codec_long_name")),
        filename: stream_tag(stream, "filename"),
        mime_type: stream_tag(stream, "mimetype").or_else(|| stream_tag(stream, "mime_type")),
        language: stream_language(stream),
        title: stream_title(stream),
    }
}

fn parse_data(stream: &Value, kind: &str) -> DataStreamInfo {
    DataStreamInfo {
        index: stream_index(stream),
        codec: as_str(stream.get("codec_name")),
        codec_long: as_str(stream.get("codec_long_name")),
        codec_type: kind.to_string(),
        profile: as_str(stream.get("profile")),
        language: stream_language(stream),
        title: stream_title(stream),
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
    disposition_flag(stream, "attached_pic")
}

fn stream_index(stream: &Value) -> usize {
    as_u32(stream.get("index")).unwrap_or(0) as usize
}

fn stream_language(stream: &Value) -> Option<String> {
    stream_tag(stream, "language").or_else(|| stream_tag(stream, "lang"))
}

fn stream_title(stream: &Value) -> Option<String> {
    stream_tag(stream, "title")
}

fn stream_tag(stream: &Value, wanted: &str) -> Option<String> {
    let tags = stream.get("tags")?.as_object()?;
    tags.iter().find_map(|(key, value)| {
        key.eq_ignore_ascii_case(wanted)
            .then(|| normalize_tag(value))
            .flatten()
    })
}

fn stream_duration(stream: &Value) -> f64 {
    let direct = as_f64(stream.get("duration"));
    if direct > 0.0 {
        return direct;
    }
    stream_tag(stream, "duration")
        .and_then(|text| parse_clock_duration(&text))
        .unwrap_or(0.0)
}

fn parse_clock_duration(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let mut seconds = 0.0;
    for (index, part) in parts.iter().enumerate() {
        let value: f64 = part.trim().replace(',', ".").parse().ok()?;
        if !value.is_finite() || value < 0.0 {
            return None;
        }
        let factor = if index + 1 == parts.len() {
            1.0
        } else if index + 2 == parts.len() {
            60.0
        } else {
            3600.0
        };
        seconds += value * factor;
    }
    (seconds > 0.0).then_some(seconds)
}

fn disposition_flag(stream: &Value, wanted: &str) -> bool {
    let Some(disposition) = stream.get("disposition").and_then(Value::as_object) else {
        return false;
    };
    match disposition.get(wanted) {
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(number)) => number.as_i64() == Some(1),
        Some(Value::String(text)) => text == "1" || text.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn normalize_tag(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => text.trim().to_string(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

fn collect_tags(target: &mut Vec<MediaTag>, source: &Map<String, Value>) {
    for (key, value) in source {
        let Some(value) = normalize_tag(value) else {
            continue;
        };
        if target.iter().any(|tag| tag.key.eq_ignore_ascii_case(key)) {
            continue;
        }
        target.push(MediaTag {
            key: key.clone(),
            value,
        });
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

fn as_optional_f64(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(number)) => number.as_f64().filter(|n| n.is_finite()),
        Some(Value::String(text)) => text.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
        _ => None,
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
