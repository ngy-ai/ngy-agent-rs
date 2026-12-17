//! 原生音视频播放器的纯逻辑与接线检查（ADR-184）。
//!
//! 实际解码、播放与 seek 由 `crates/media-rs` 的真实 ffmpeg 用例覆盖；这里
//! 盯住扩展名分类、探测后的形态切换、BGRA 像素顺序，以及媒体路径不会退回
//! WebView 子窗口。

use crate::i18n::{self, Lang};
use crate::pages::code::CodeMediaInfoTab;
use crate::pages::code::media_control::code_media_render_image;
use crate::pages::code::media_player::{code_media_info_tabs, code_media_info_title_key};
use crate::pages::code::model::{
    CodeMediaKind, code_effective_media_kind, code_media_kind_for_path,
};

#[test]
fn known_audio_extensions_are_classified_as_audio() {
    for path in [
        "a.mp3", "a.mp2", "a.mpa", "a.wav", "a.flac", "a.ape", "a.opus", "a.wma", "a.aac", "a.m4a",
        "a.alac", "a.w64", "a.wv", "a.tta", "a.tak", "a.mpc", "a.dsf", "a.dff", "a.amr", "a.ac3",
        "a.mka", "a.caf", "a.mid", "a.midi", "a.mod", "a.xm", "a.s3m", "a.spx",
    ] {
        assert_eq!(
            code_media_kind_for_path(path),
            Some(CodeMediaKind::Audio),
            "{path}"
        );
    }
    for path in [
        "clip.mp4",
        "clip.mkv",
        "clip.webm",
        "clip.mov",
        "clip.avi",
        "clip.3gp",
        "clip.wmv",
    ] {
        assert_eq!(
            code_media_kind_for_path(path),
            Some(CodeMediaKind::Video),
            "{path}"
        );
    }
    assert_eq!(code_media_kind_for_path("src/app.ts"), None);
    assert_eq!(code_media_kind_for_path("icon.svg"), None);
}

#[test]
fn effective_kind_follows_probed_streams() {
    assert_eq!(
        code_effective_media_kind(CodeMediaKind::Video, true, false),
        CodeMediaKind::Audio,
        "纯音频的 .mp4 / .3gp 应按音频展示"
    );
    assert_eq!(
        code_effective_media_kind(CodeMediaKind::Audio, true, true),
        CodeMediaKind::Video
    );
    assert_eq!(
        code_effective_media_kind(CodeMediaKind::Video, true, true),
        CodeMediaKind::Video
    );
    assert_eq!(
        code_effective_media_kind(CodeMediaKind::Audio, false, false),
        CodeMediaKind::Audio
    );
}

#[test]
fn bgra_video_frames_keep_their_byte_order_for_render_image() {
    let frame = media_rs::VideoFrame {
        width: 1,
        height: 1,
        pixels: vec![10, 20, 30, 255],
        pts: 0.0,
        serial: 1,
    };
    let image = code_media_render_image(&frame).expect("render image");
    assert_eq!(image.size(0).width.0, 1);
    assert_eq!(image.size(0).height.0, 1);
    assert_eq!(image.as_bytes(0), Some(&[10, 20, 30, 255][..]));
}

#[test]
fn media_surfaces_use_native_gpui_controls_without_webview() {
    let player = include_str!("../pages/code/media_player.rs");
    let audio = include_str!("../pages/code/media_player/audio.rs");
    let controls = include_str!("../pages/code/media_player/controls.rs");
    let control = include_str!("../pages/code/media_control.rs");
    let preview = include_str!("../pages/code/preview.rs");
    let info = include_str!("../pages/code/media_player/info.rs");
    let sections = include_str!("../pages/code/media_player/info/sections.rs");
    for (name, source) in [
        ("media_player.rs", player),
        ("media_player/audio.rs", audio),
        ("media_player/controls.rs", controls),
        ("media_control.rs", control),
        ("preview.rs", preview),
        ("info.rs", info),
        ("info/sections.rs", sections),
    ] {
        assert!(!source.contains("wry::"), "{name} 不能嵌入 wry");
        assert!(
            !source.contains("WebViewBuilder"),
            "{name} 不能创建 WebView 子窗口"
        );
        assert!(
            !source.contains("ngymedia"),
            "{name} 不能保留自定义媒体协议"
        );
        assert!(
            !source.contains("CodeMediaPlayerElement"),
            "{name} 不能保留子窗口元素"
        );
    }
    assert!(controls.contains("Slider::new(&session.seek_slider)"));
    assert!(controls.contains("Slider::new(&session.volume_slider)"));
    assert!(player.contains("img(image.clone())"));
    assert!(player.contains("ObjectFit::Contain"));
    assert!(audio.contains("IconName::Music"));
    assert!(player.contains("IconName::Film"));
    assert!(controls.contains("IconName::Volume2"));
    assert!(controls.contains("IconName::VolumeX"));
    assert!(player.contains("code_video_info_button"));
    assert!(audio.contains("code_audio_info_button"));
    assert!(info.contains("\"code-video-info\""));
    assert!(info.contains("\"code-audio-info\""));
    assert!(info.contains("IconName::Info"));
    assert!(info.contains("TabBar::new(\"code-media-info-tabs\")"));
    assert!(info.contains(".segmented()"));
    assert!(info.contains("focus_trap"));
    assert!(info.contains("code_media_info_modal"));
    assert!(control.contains("media_rs::probe"));
    assert!(control.contains("media_rs::MediaPlayer::new"));
    assert!(control.contains("RenderImage::new"));
}

#[test]
fn media_info_title_matches_the_media_kind() {
    assert_eq!(
        code_media_info_title_key(CodeMediaKind::Audio),
        "codeAudioDetailsTitle"
    );
    assert_eq!(
        code_media_info_title_key(CodeMediaKind::Video),
        "codeVideoInfoTitle"
    );
}

#[test]
fn video_info_tabs_only_list_available_track_types() {
    use media_rs::{
        AttachmentStreamInfo, AudioStreamInfo, CoverArtStreamInfo, DataStreamInfo, MediaMetadata,
        SubtitleStreamInfo, VideoStreamInfo,
    };

    let empty = MediaMetadata::default();
    assert_eq!(code_media_info_tabs(None), vec![CodeMediaInfoTab::General]);
    assert_eq!(
        code_media_info_tabs(Some(&empty)),
        vec![CodeMediaInfoTab::General]
    );

    let mut metadata = MediaMetadata {
        video_streams: vec![VideoStreamInfo::default()],
        ..MediaMetadata::default()
    };
    assert_eq!(
        code_media_info_tabs(Some(&metadata)),
        vec![CodeMediaInfoTab::General, CodeMediaInfoTab::Video]
    );

    metadata.audio_streams = vec![AudioStreamInfo::default(), AudioStreamInfo::default()];
    metadata.subtitle_streams = vec![SubtitleStreamInfo::default()];
    metadata.cover_art_streams = vec![CoverArtStreamInfo::default()];
    metadata.attachment_streams = vec![AttachmentStreamInfo::default()];
    metadata.data_streams = vec![DataStreamInfo::default()];
    assert_eq!(
        code_media_info_tabs(Some(&metadata)),
        vec![
            CodeMediaInfoTab::General,
            CodeMediaInfoTab::Video,
            CodeMediaInfoTab::Audio,
            CodeMediaInfoTab::Subtitles,
            CodeMediaInfoTab::Other,
        ]
    );

    let other_only = MediaMetadata {
        cover_art_streams: vec![CoverArtStreamInfo::default()],
        ..MediaMetadata::default()
    };
    assert_eq!(
        code_media_info_tabs(Some(&other_only)),
        vec![CodeMediaInfoTab::General, CodeMediaInfoTab::Other]
    );
}

#[test]
fn media_info_keys_exist_in_every_language() {
    let keys = [
        "codeAudioInfoTitle",
        "codeMediaInfo",
        "codeMediaInfoPath",
        "codeMediaInfoBytes",
        "codeBlockedType",
        "codeMediaInfoDuration",
        "codeMediaInfoFormat",
        "codeMediaInfoCodec",
        "codeMediaInfoBitrate",
        "codeMediaInfoSampleRate",
        "codeMediaInfoChannels",
        "codeMediaInfoBitDepth",
        "codeMediaInfoTitle",
        "codeMediaInfoArtist",
        "codeMediaInfoAlbum",
        "codeMediaInfoAlbumArtist",
        "codeMediaInfoGenre",
        "codeMediaInfoYear",
        "codeMediaInfoTrack",
        "codeMediaInfoComment",
        "codeMediaDecodeFailed",
        "codeMediaNoPlayableStream",
        "codeMediaPlay",
        "codeMediaPause",
        "codeMediaSeek",
        "codeMediaVolume",
        "codeMediaMute",
        "codeMediaUnmute",
        "codeMediaProbing",
        "codeMenuRevealSystem",
        "codeAudioDetailsTitle",
        "codeVideoInfoTitle",
        "codeMediaInfoTabGeneral",
        "codeMediaInfoTabVideo",
        "codeMediaInfoTabAudio",
        "codeMediaInfoTabSubtitles",
        "codeMediaInfoTabOther",
        "codeMediaInfoFilename",
        "codeMediaInfoFormatId",
        "codeMediaInfoMimeType",
        "codeMediaInfoStartTime",
        "codeMediaInfoStreamCount",
        "codeMediaInfoVideoTracks",
        "codeMediaInfoAudioTracks",
        "codeMediaInfoSubtitleTracks",
        "codeMediaInfoAttachments",
        "codeMediaInfoCoverArt",
        "codeMediaInfoDataStreams",
        "codeMediaInfoTags",
        "codeMediaInfoStreamIndex",
        "codeMediaInfoCodecId",
        "codeMediaInfoProfile",
        "codeMediaInfoLevel",
        "codeMediaInfoResolution",
        "codeMediaInfoFrameRate",
        "codeMediaInfoAspectRatio",
        "codeMediaInfoSampleAspectRatio",
        "codeMediaInfoPixelFormat",
        "codeMediaInfoColorRange",
        "codeMediaInfoColorSpace",
        "codeMediaInfoColorPrimaries",
        "codeMediaInfoColorTransfer",
        "codeMediaInfoChromaLocation",
        "codeMediaInfoFieldOrder",
        "codeMediaInfoRotation",
        "codeMediaInfoSampleFormat",
        "codeMediaInfoLanguage",
        "codeMediaInfoDefault",
        "codeMediaInfoForced",
        "codeMediaInfoYes",
        "codeMediaInfoNo",
        "codeMediaInfoVideoTrack",
        "codeMediaInfoAudioTrack",
        "codeMediaInfoSubtitleTrack",
        "codeMediaInfoAttachment",
        "codeMediaInfoDataStream",
    ];
    for lang in [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ] {
        for key in keys {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺媒体文案键 {key}");
        }
    }
}
