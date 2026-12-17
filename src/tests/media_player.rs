//! 原生音视频播放器的纯逻辑与接线检查（ADR-184）。
//!
//! 实际解码、播放与 seek 由 `crates/media-rs` 的真实 ffmpeg 用例覆盖；这里
//! 盯住扩展名分类、探测后的形态切换、BGRA 像素顺序，以及媒体路径不会退回
//! WebView 子窗口。

use crate::i18n::{self, Lang};
use crate::pages::code::media_control::code_media_render_image;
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
    let control = include_str!("../pages/code/media_control.rs");
    let preview = include_str!("../pages/code/preview.rs");
    for (name, source) in [
        ("media_player.rs", player),
        ("media_control.rs", control),
        ("preview.rs", preview),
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
    assert!(player.contains("Slider::new(&session.seek_slider)"));
    assert!(player.contains("Slider::new(&session.volume_slider)"));
    assert!(player.contains("img(image.clone())"));
    assert!(player.contains("ObjectFit::Contain"));
    assert!(player.contains("IconName::Music"));
    assert!(player.contains("IconName::Film"));
    assert!(player.contains("IconName::Volume2"));
    assert!(player.contains("IconName::VolumeX"));
    assert!(control.contains("media_rs::probe"));
    assert!(control.contains("media_rs::MediaPlayer::new"));
    assert!(control.contains("RenderImage::new"));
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
