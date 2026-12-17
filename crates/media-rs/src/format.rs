//! Pure display formatting shared by the audio information panel and player.

/// `m:ss` or `h:mm:ss`; invalid or negative durations read as `0:00`.
pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "0:00".to_string();
    }
    let total = seconds.floor() as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

pub fn format_bitrate(bits_per_second: Option<u64>) -> Option<String> {
    let rate = bits_per_second.filter(|rate| *rate > 0)?;
    if rate >= 1_000_000 {
        Some(format!("{:.1} Mbps", rate as f64 / 1_000_000.0))
    } else if rate >= 1_000 {
        Some(format!("{} kbps", (rate as f64 / 1_000.0).round() as u64))
    } else {
        Some(format!("{rate} bps"))
    }
}

pub fn format_sample_rate(hertz: u32) -> Option<String> {
    if hertz == 0 {
        return None;
    }
    if hertz.is_multiple_of(1000) {
        Some(format!("{} kHz", hertz / 1000))
    } else {
        Some(format!("{:.1} kHz", hertz as f64 / 1000.0))
    }
}

/// ``2 (stereo)`` / ``1 (mono)``; zero channels means the stream did not say.
pub fn format_channels(channels: u16, layout: &str) -> Option<String> {
    if channels == 0 {
        return None;
    }
    let layout = layout.trim();
    if layout.is_empty() {
        Some(channels.to_string())
    } else {
        Some(format!("{channels} ({layout})"))
    }
}

pub fn format_fps(frames_per_second: f64) -> Option<String> {
    if !frames_per_second.is_finite() || frames_per_second <= 0.0 {
        return None;
    }
    let rounded = frames_per_second.round();
    if (frames_per_second - rounded).abs() < 0.01 {
        Some(format!("{} fps", rounded as u64))
    } else {
        Some(format!("{frames_per_second:.2} fps"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_cover_seconds_minutes_and_hours() {
        assert_eq!(format_duration(0.0), "0:00");
        assert_eq!(format_duration(-1.0), "0:00");
        assert_eq!(format_duration(f64::NAN), "0:00");
        assert_eq!(format_duration(3.9), "0:03");
        assert_eq!(format_duration(65.0), "1:05");
        assert_eq!(format_duration(3661.0), "1:01:01");
    }

    #[test]
    fn bitrate_sample_rate_channels_and_fps_read_naturally() {
        assert_eq!(format_bitrate(Some(128_000)), Some("128 kbps".into()));
        assert_eq!(format_bitrate(Some(1_411_200)), Some("1.4 Mbps".into()));
        assert_eq!(format_bitrate(Some(0)), None);
        assert_eq!(format_sample_rate(44_100), Some("44.1 kHz".into()));
        assert_eq!(format_sample_rate(48_000), Some("48 kHz".into()));
        assert_eq!(format_sample_rate(0), None);
        assert_eq!(format_channels(2, "stereo"), Some("2 (stereo)".into()));
        assert_eq!(format_channels(1, ""), Some("1".into()));
        assert_eq!(format_channels(0, "stereo"), None);
        assert_eq!(format_fps(30.0), Some("30 fps".into()));
        assert_eq!(format_fps(29.97), Some("29.97 fps".into()));
        assert_eq!(format_fps(0.0), None);
    }
}
