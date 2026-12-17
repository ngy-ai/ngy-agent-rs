//! Native media metadata and playback engine: ffprobe + ffmpeg + cpal.
//!
//! This crate has no GPUI dependency. The window asks [`probe`] for metadata,
//! hands a [`MediaMetadata`] to [`MediaPlayer`], and polls [`PlaybackSnapshot`].
//! Audio is decoded by an ffmpeg child into a lock-free ring buffer drained by a
//! cpal callback; video frames are decoded by another ffmpeg child as raw BGRA
//! and published with presentation timestamps so the UI can render them with
//! GPUI's `RenderImage`.

pub mod binary;
pub mod format;
pub mod player;
pub mod probe;

pub use format::{
    format_bitrate, format_channels, format_duration, format_fps, format_sample_rate,
};
pub use player::{
    MediaPlayer, PlaybackSnapshot, PlaybackState, VideoFrame, decode_audio_prefix, extract_poster,
    scaled_dimensions,
};
pub use probe::{
    AttachmentStreamInfo, AudioStreamInfo, CoverArtStreamInfo, DataStreamInfo, MediaError,
    MediaMetadata, MediaTag, MediaTags, SubtitleStreamInfo, VideoStreamInfo, probe,
};
