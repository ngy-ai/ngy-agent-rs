//! 视频详情层各页签的内容：概览、视频、音频、字幕与其他流。

use media_rs::{
    MediaMetadata, format_bitrate, format_channels, format_duration, format_fps, format_sample_rate,
};

use crate::*;

use super::super::controls::{code_media_error_box, code_media_error_text};

const CODE_MEDIA_INFO_LABEL_WIDTH: f32 = 132.;

pub(super) fn media_info_general(
    theme: &Theme,
    lang: Lang,
    tab: &CodeTab,
    session: &CodeMediaSession,
) -> AnyElement {
    let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
    let mut facts = Vec::new();
    push_fact(&mut facts, tr(lang, "codeMediaInfoFilename"), Some(name));
    push_fact(
        &mut facts,
        tr(lang, "codeMediaInfoPath"),
        Some(tab.path.clone()),
    );
    let bytes = if tab.size > 0 {
        tab.size
    } else {
        session
            .metadata
            .as_ref()
            .map(|metadata| metadata.file_size)
            .unwrap_or(0)
    };
    push_fact(
        &mut facts,
        tr(lang, "codeMediaInfoBytes"),
        Some(code_format_bytes(bytes)),
    );
    push_fact(
        &mut facts,
        tr(lang, "codeMediaInfoMimeType"),
        Some(code_mime_for_path(&tab.path).to_string()),
    );
    if let Some(metadata) = &session.metadata {
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoFormat"),
            Some(metadata.format_label()),
        );
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoFormatId"),
            &metadata.format_name,
        );
        if metadata.duration > 0.0 {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoDuration"),
                Some(format_duration(metadata.duration)),
            );
        }
        if let Some(rate) = format_bitrate(metadata.bit_rate) {
            push_fact(&mut facts, tr(lang, "codeMediaInfoBitrate"), Some(rate));
        }
        if let Some(start) = metadata.start_time {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoStartTime"),
                Some(format_duration(start)),
            );
        }
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoStreamCount"),
            Some(metadata.stream_count.to_string()),
        );
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoVideoTracks"),
            Some(video_tracks(metadata).len().to_string()),
        );
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoAudioTracks"),
            Some(audio_tracks(metadata).len().to_string()),
        );
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoSubtitleTracks"),
            Some(metadata.subtitle_streams.len().to_string()),
        );
        if !metadata.attachment_streams.is_empty() {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoAttachments"),
                Some(metadata.attachment_streams.len().to_string()),
            );
        }
        if !metadata.cover_art_streams.is_empty() {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoCoverArt"),
                Some(metadata.cover_art_streams.len().to_string()),
            );
        }
        if !metadata.data_streams.is_empty() {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoDataStreams"),
                Some(metadata.data_streams.len().to_string()),
            );
        }
    }

    let mut body = v_flex().w_full().gap_3();
    if session.phase == CodeMediaPhase::Loading {
        body = body.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "codeMediaProbing")),
        );
    }
    if let Some(error) = code_media_error_text(lang, session) {
        body = body.child(code_media_error_box(theme, error));
    }
    body = body.child(media_info_group(theme, None, facts));
    if let Some(metadata) = &session.metadata
        && !metadata.all_tags.is_empty()
    {
        let tags = metadata
            .all_tags
            .iter()
            .map(|tag| (tag.key.clone(), tag.value.clone()))
            .collect();
        body = body.child(media_info_group(
            theme,
            Some(tr(lang, "codeMediaInfoTags").to_string()),
            tags,
        ));
    }
    body.into_any_element()
}

pub(super) fn media_info_video(
    theme: &Theme,
    lang: Lang,
    metadata: Option<&MediaMetadata>,
) -> AnyElement {
    let Some(metadata) = metadata else {
        return div().into_any_element();
    };
    let mut body = v_flex().w_full().gap_3();
    for (position, stream) in video_tracks(metadata).into_iter().enumerate() {
        let mut facts = Vec::new();
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoStreamIndex"),
            Some(format!("#{}", stream.index)),
        );
        push_codec(&mut facts, lang, &stream.codec, &stream.codec_long);
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoProfile"),
            &stream.profile,
        );
        if let Some(level) = stream.level {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoLevel"),
                Some(level.to_string()),
            );
        }
        if stream.width > 0 || stream.height > 0 {
            let (width, height) = stream.display_size();
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoResolution"),
                Some(format!("{width}×{height}")),
            );
        }
        if let Some(fps) = format_fps(stream.fps) {
            push_fact(&mut facts, tr(lang, "codeMediaInfoFrameRate"), Some(fps));
        }
        if let Some(rate) = format_bitrate(stream.bit_rate) {
            push_fact(&mut facts, tr(lang, "codeMediaInfoBitrate"), Some(rate));
        }
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoPixelFormat"),
            &stream.pix_fmt,
        );
        if let Some(bits) = stream.bit_depth {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoBitDepth"),
                Some(format!("{bits} bit")),
            );
        }
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoAspectRatio"),
            &stream.display_aspect_ratio,
        );
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoSampleAspectRatio"),
            &stream.sample_aspect_ratio,
        );
        if stream.rotation != 0 {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoRotation"),
                Some(format!("{}°", stream.rotation)),
            );
        }
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoColorRange"),
            &stream.color_range,
        );
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoColorSpace"),
            &stream.color_space,
        );
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoColorPrimaries"),
            &stream.color_primaries,
        );
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoColorTransfer"),
            &stream.color_transfer,
        );
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoChromaLocation"),
            &stream.chroma_location,
        );
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoFieldOrder"),
            &stream.field_order,
        );
        if stream.duration > 0.0 {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoDuration"),
                Some(format_duration(stream.duration)),
            );
        }
        push_optional(
            &mut facts,
            tr(lang, "codeMediaInfoLanguage"),
            &stream.language,
        );
        push_optional(&mut facts, tr(lang, "codeMediaInfoTitle"), &stream.title);
        push_flag(&mut facts, lang, "codeMediaInfoDefault", stream.is_default);
        push_flag(&mut facts, lang, "codeMediaInfoForced", stream.is_forced);
        body = body.child(media_info_group(
            theme,
            Some(format!(
                "{} {}",
                tr(lang, "codeMediaInfoVideoTrack"),
                position + 1
            )),
            facts,
        ));
    }
    body.into_any_element()
}

pub(super) fn media_info_audio(
    theme: &Theme,
    lang: Lang,
    metadata: Option<&MediaMetadata>,
) -> AnyElement {
    let Some(metadata) = metadata else {
        return div().into_any_element();
    };
    let mut body = v_flex().w_full().gap_3();
    for (position, stream) in audio_tracks(metadata).into_iter().enumerate() {
        let mut facts = Vec::new();
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoStreamIndex"),
            Some(format!("#{}", stream.index)),
        );
        push_codec(&mut facts, lang, &stream.codec, &stream.codec_long);
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoProfile"),
            &stream.profile,
        );
        if let Some(rate) = format_sample_rate(stream.sample_rate) {
            push_fact(&mut facts, tr(lang, "codeMediaInfoSampleRate"), Some(rate));
        }
        if let Some(channels) = format_channels(stream.channels, &stream.channel_layout) {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoChannels"),
                Some(channels),
            );
        }
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoSampleFormat"),
            &stream.sample_fmt,
        );
        if let Some(rate) = format_bitrate(stream.bit_rate) {
            push_fact(&mut facts, tr(lang, "codeMediaInfoBitrate"), Some(rate));
        }
        if let Some(bits) = stream.bits_per_sample {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoBitDepth"),
                Some(format!("{bits} bit")),
            );
        }
        if stream.duration > 0.0 {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoDuration"),
                Some(format_duration(stream.duration)),
            );
        }
        push_optional(
            &mut facts,
            tr(lang, "codeMediaInfoLanguage"),
            &stream.language,
        );
        push_optional(&mut facts, tr(lang, "codeMediaInfoTitle"), &stream.title);
        push_flag(&mut facts, lang, "codeMediaInfoDefault", stream.is_default);
        push_flag(&mut facts, lang, "codeMediaInfoForced", stream.is_forced);
        body = body.child(media_info_group(
            theme,
            Some(format!(
                "{} {}",
                tr(lang, "codeMediaInfoAudioTrack"),
                position + 1
            )),
            facts,
        ));
    }
    body.into_any_element()
}

pub(super) fn media_info_subtitles(
    theme: &Theme,
    lang: Lang,
    metadata: Option<&MediaMetadata>,
) -> AnyElement {
    let Some(metadata) = metadata else {
        return div().into_any_element();
    };
    let mut body = v_flex().w_full().gap_3();
    for (position, stream) in metadata.subtitle_streams.iter().enumerate() {
        let mut facts = Vec::new();
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoStreamIndex"),
            Some(format!("#{}", stream.index)),
        );
        push_codec(&mut facts, lang, &stream.codec, &stream.codec_long);
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoProfile"),
            &stream.profile,
        );
        push_optional(
            &mut facts,
            tr(lang, "codeMediaInfoLanguage"),
            &stream.language,
        );
        push_optional(&mut facts, tr(lang, "codeMediaInfoTitle"), &stream.title);
        push_flag(&mut facts, lang, "codeMediaInfoDefault", stream.is_default);
        push_flag(&mut facts, lang, "codeMediaInfoForced", stream.is_forced);
        body = body.child(media_info_group(
            theme,
            Some(format!(
                "{} {}",
                tr(lang, "codeMediaInfoSubtitleTrack"),
                position + 1
            )),
            facts,
        ));
    }
    body.into_any_element()
}

pub(super) fn media_info_other(
    theme: &Theme,
    lang: Lang,
    metadata: Option<&MediaMetadata>,
) -> AnyElement {
    let Some(metadata) = metadata else {
        return div().into_any_element();
    };
    let mut body = v_flex().w_full().gap_3();
    for (position, stream) in metadata.cover_art_streams.iter().enumerate() {
        let mut facts = Vec::new();
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoStreamIndex"),
            Some(format!("#{}", stream.index)),
        );
        push_codec(&mut facts, lang, &stream.codec, &stream.codec_long);
        if stream.width > 0 || stream.height > 0 {
            push_fact(
                &mut facts,
                tr(lang, "codeMediaInfoResolution"),
                Some(format!("{}×{}", stream.width, stream.height)),
            );
        }
        push_optional(
            &mut facts,
            tr(lang, "codeMediaInfoLanguage"),
            &stream.language,
        );
        push_optional(&mut facts, tr(lang, "codeMediaInfoTitle"), &stream.title);
        body = body.child(media_info_group(
            theme,
            Some(format!(
                "{} {}",
                tr(lang, "codeMediaInfoCoverArt"),
                position + 1
            )),
            facts,
        ));
    }
    for (position, stream) in metadata.attachment_streams.iter().enumerate() {
        let mut facts = Vec::new();
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoStreamIndex"),
            Some(format!("#{}", stream.index)),
        );
        push_codec(&mut facts, lang, &stream.codec, &stream.codec_long);
        push_optional(
            &mut facts,
            tr(lang, "codeMediaInfoFilename"),
            &stream.filename,
        );
        push_optional(
            &mut facts,
            tr(lang, "codeMediaInfoMimeType"),
            &stream.mime_type,
        );
        push_optional(
            &mut facts,
            tr(lang, "codeMediaInfoLanguage"),
            &stream.language,
        );
        push_optional(&mut facts, tr(lang, "codeMediaInfoTitle"), &stream.title);
        body = body.child(media_info_group(
            theme,
            Some(format!(
                "{} {}",
                tr(lang, "codeMediaInfoAttachment"),
                position + 1
            )),
            facts,
        ));
    }
    for (position, stream) in metadata.data_streams.iter().enumerate() {
        let mut facts = Vec::new();
        push_fact(
            &mut facts,
            tr(lang, "codeMediaInfoStreamIndex"),
            Some(format!("#{}", stream.index)),
        );
        push_codec(&mut facts, lang, &stream.codec, &stream.codec_long);
        push_text(&mut facts, tr(lang, "codeBlockedType"), &stream.codec_type);
        push_text(
            &mut facts,
            tr(lang, "codeMediaInfoProfile"),
            &stream.profile,
        );
        push_optional(
            &mut facts,
            tr(lang, "codeMediaInfoLanguage"),
            &stream.language,
        );
        push_optional(&mut facts, tr(lang, "codeMediaInfoTitle"), &stream.title);
        body = body.child(media_info_group(
            theme,
            Some(format!(
                "{} {}",
                tr(lang, "codeMediaInfoDataStream"),
                position + 1
            )),
            facts,
        ));
    }
    body.into_any_element()
}

fn media_info_group(
    theme: &Theme,
    heading: Option<String>,
    facts: Vec<(String, String)>,
) -> AnyElement {
    let mut group = v_flex()
        .w_full()
        .gap_2()
        .p_3()
        .rounded_md()
        .bg(theme.muted.opacity(0.35));
    if let Some(heading) = heading {
        group = group.child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .child(heading),
        );
    }
    let mut rows = v_flex().w_full().gap_2();
    for (label, value) in facts {
        rows = rows.child(
            h_flex()
                .w_full()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .w(px(CODE_MEDIA_INFO_LABEL_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_sm()
                        .whitespace_normal()
                        .child(value),
                ),
        );
    }
    group.child(rows).into_any_element()
}

fn video_tracks(metadata: &MediaMetadata) -> Vec<&media_rs::VideoStreamInfo> {
    if metadata.video_streams.is_empty() {
        metadata.video.iter().collect()
    } else {
        metadata.video_streams.iter().collect()
    }
}

fn audio_tracks(metadata: &MediaMetadata) -> Vec<&media_rs::AudioStreamInfo> {
    if metadata.audio_streams.is_empty() {
        metadata.audio.iter().collect()
    } else {
        metadata.audio_streams.iter().collect()
    }
}

fn push_fact(rows: &mut Vec<(String, String)>, label: &str, value: Option<String>) {
    if let Some(value) = value.filter(|value| !value.trim().is_empty()) {
        rows.push((label.to_string(), value));
    }
}

fn push_text(rows: &mut Vec<(String, String)>, label: &str, value: &str) {
    let value = value.trim();
    if !value.is_empty() {
        rows.push((label.to_string(), value.to_string()));
    }
}

fn push_optional(rows: &mut Vec<(String, String)>, label: &str, value: &Option<String>) {
    if let Some(value) = value {
        push_text(rows, label, value);
    }
}

fn push_flag(rows: &mut Vec<(String, String)>, lang: Lang, label_key: &'static str, value: bool) {
    push_fact(
        rows,
        tr(lang, label_key),
        Some(
            tr(
                lang,
                if value {
                    "codeMediaInfoYes"
                } else {
                    "codeMediaInfoNo"
                },
            )
            .to_string(),
        ),
    );
}

fn push_codec(rows: &mut Vec<(String, String)>, lang: Lang, codec: &str, codec_long: &str) {
    let codec = codec.trim();
    let long = codec_long.trim();
    if !long.is_empty() {
        push_fact(rows, tr(lang, "codeMediaInfoCodec"), Some(long.to_string()));
    } else if !codec.is_empty() {
        push_fact(
            rows,
            tr(lang, "codeMediaInfoCodec"),
            Some(codec.to_ascii_uppercase()),
        );
    }
    if !codec.is_empty() && !long.is_empty() {
        push_fact(
            rows,
            tr(lang, "codeMediaInfoCodecId"),
            Some(codec.to_string()),
        );
    }
}
