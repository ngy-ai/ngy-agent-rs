//! Media bridge checks. The real-file cases use the fixtures in the sibling
//! audio-player workspace and skip themselves when it is not checked out.

use std::path::{Path, PathBuf};

use code_rs::media::{MediaInfo, binary, is_direct_playable, plan_conversion, prepare, probe};

fn testdata() -> Option<PathBuf> {
    let path = PathBuf::from("E:/projects/ngy-audio-player/testdata");
    path.is_dir().then_some(path)
}

#[test]
fn direct_playable_matches_the_browser_rules() {
    let mp3 = MediaInfo {
        duration: 1.,
        has_audio: true,
        audio_codec: "mp3".into(),
        ..MediaInfo::default()
    };
    assert!(is_direct_playable("mp3", &mp3));
    assert!(is_direct_playable("MP3", &mp3));
    assert!(!is_direct_playable("ape", &mp3));
    let hevc = MediaInfo {
        has_video: true,
        video_codec: "hevc".into(),
        audio_codec: "aac".into(),
        ..MediaInfo::default()
    };
    assert!(!is_direct_playable("mp4", &hevc));
    assert_eq!(plan_conversion(&hevc).mode, "video");
    assert_eq!(plan_conversion(&mp3).mode, "audio");
}

#[test]
fn probe_reads_a_real_mp3() {
    let Some(dir) = testdata() else {
        return;
    };
    if binary("ffprobe").is_none() {
        return;
    }
    let info = probe(&dir.join("demo.mp3")).expect("ffprobe must read demo.mp3");
    assert!(info.has_audio);
    assert!(!info.has_video, "album art must not count as a video track");
    assert!(info.duration > 0.);
    assert!(!info.audio_codec.is_empty());
}

#[test]
fn prepare_converts_an_unsupported_format() {
    let Some(dir) = testdata() else {
        return;
    };
    if binary("ffmpeg").is_none() || binary("ffprobe").is_none() {
        return;
    }
    let temp = std::env::temp_dir().join(format!(
        "ngy-code-media-test-{}",
        std::process::id()
    ));
    unsafe { std::env::set_var("CODE_MEDIA_CACHE_DIR", &temp) };
    let last = std::sync::atomic::AtomicU32::new(0);
    let prepared = prepare(&dir, "luckynight.ape", |value| {
        last.store((value * 10.) as u32, std::sync::atomic::Ordering::SeqCst)
    })
    .expect("ape must be converted to mp3");
    assert!(prepared.converted);
    assert_eq!(prepared.mime, "audio/mpeg");
    assert!(prepared.play_path.is_file());
    assert!(last.load(std::sync::atomic::Ordering::SeqCst) >= 1000);
    let _ = std::fs::remove_dir_all(&temp);
}

#[test]
fn prepare_returns_a_clear_error_for_a_missing_file() {
    let root = Path::new("E:/projects/ngy-audio-player");
    let error = prepare(root, "testdata/no-such-file.mp3", |_| {}).unwrap_err();
    assert_eq!(error.status, 404);
}
