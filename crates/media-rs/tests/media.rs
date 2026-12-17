//! Real ffmpeg / ffprobe evidence for the native player.
//!
//! The format sweep uses the sibling audio-player fixtures when they are
//! checked out and skips itself otherwise; generated media cases need ffmpeg.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use media_rs::binary::{ffmpeg_path, ffprobe_path};
use media_rs::{
    MediaPlayer, PlaybackState, decode_audio_prefix, extract_poster, probe, scaled_dimensions,
};

fn testdata() -> Option<PathBuf> {
    let path = PathBuf::from("E:/projects/ngy-audio-player/testdata");
    path.is_dir().then_some(path)
}

fn have_ffmpeg() -> bool {
    ffmpeg_path().is_some() && ffprobe_path().is_some()
}

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let serial = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "ngy-media-rs-{tag}-{}-{serial}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp media dir");
    dir
}

fn run_ffmpeg(args: &[&str]) {
    let ffmpeg = ffmpeg_path().expect("ffmpeg");
    let status = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args)
        .status()
        .expect("run ffmpeg");
    assert!(status.success(), "ffmpeg fixture command failed: {args:?}");
}

#[test]
fn probe_reads_real_mp3_and_ignores_album_art() {
    let Some(dir) = testdata() else { return };
    if !have_ffmpeg() {
        return;
    }
    let metadata = probe(&dir.join("demo.mp3")).expect("probe demo.mp3");
    assert!(metadata.has_audio());
    assert!(
        !metadata.has_video(),
        "album art must not become a video track"
    );
    assert!(metadata.has_cover_art);
    assert!((metadata.duration - 95.0).abs() < 0.5);
    let audio = metadata.audio.expect("audio stream");
    assert_eq!(audio.codec, "mp3");
    assert_eq!(audio.channels, 2);
    assert!(audio.sample_rate >= 44_100);
    assert!(metadata.bit_rate.unwrap_or(0) > 0);
}

#[test]
fn every_known_audio_fixture_probes_and_decodes() {
    let Some(dir) = testdata() else { return };
    if !have_ffmpeg() {
        return;
    }
    let fixtures = [
        "demo.mp3",
        "luckynight.ape",
        "tone.3gp",
        "tone.aac",
        "tone.ac3",
        "tone.aiff",
        "tone.amr",
        "tone.au",
        "tone.caf",
        "tone.flac",
        "tone.m4a",
        "tone.mka",
        "tone.mp3",
        "tone.ogg",
        "tone.opus",
        "tone.spx",
        "tone.tta",
        "tone.w64",
        "tone.wav",
        "tone.wma",
        "tone.wv",
        "tone_alac.m4a",
    ];
    for name in fixtures {
        let path = dir.join(name);
        if !path.is_file() {
            continue;
        }
        let metadata = probe(&path).unwrap_or_else(|error| panic!("{name}: probe failed: {error}"));
        assert!(metadata.has_audio(), "{name}: no audio stream");
        let audio = metadata.audio.expect("audio stream");
        assert!(!audio.codec.is_empty(), "{name}: empty codec");
        assert!(metadata.duration > 0.0, "{name}: zero duration");

        let samples = decode_audio_prefix(&path, 0.2, 48_000)
            .unwrap_or_else(|error| panic!("{name}: ffmpeg decode failed: {error}"));
        assert!(!samples.is_empty(), "{name}: decoded no samples");
        assert_eq!(samples.len() % 2, 0, "{name}: stereo frames must be even");
        assert!(
            samples.iter().all(|sample| sample.is_finite()),
            "{name}: non-finite sample"
        );
    }
}

#[test]
fn generated_video_probes_and_yields_a_poster() {
    if !have_ffmpeg() {
        return;
    }
    let dir = temp_dir("video");
    let video = dir.join("sample.mp4");
    run_ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=160x120:rate=25:duration=1.2",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000:duration=1.2",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-shortest",
        video.to_str().unwrap(),
    ]);

    let metadata = probe(&video).expect("probe generated video");
    let info = metadata.video.clone().expect("video stream");
    assert_eq!((info.width, info.height), (160, 120));
    assert!((info.fps - 25.0).abs() < 0.5);
    assert!(metadata.has_audio());
    assert!((metadata.duration - 1.2).abs() < 0.3);

    let poster = extract_poster(&video, &info).expect("first frame");
    assert_eq!((poster.width, poster.height), (160, 120));
    assert_eq!(poster.pixels.len(), 160 * 120 * 4);
    assert!(
        poster
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[..3] != [0, 0, 0]),
        "poster frame should not be all black"
    );
    let samples = decode_audio_prefix(&video, 0.2, 48_000).expect("video audio");
    assert!(!samples.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scaled_dimensions_fit_the_player_without_upscaling() {
    assert_eq!(scaled_dimensions(320, 240, 1920, 1080), (320, 240));
    assert_eq!(scaled_dimensions(3840, 2160, 1920, 1080), (1920, 1080));
    assert_eq!(scaled_dimensions(1080, 1920, 1920, 1080), (608, 1080));
}

#[test]
fn video_only_player_plays_pauses_and_seeks_without_audio_device() {
    if !have_ffmpeg() {
        return;
    }
    let dir = temp_dir("player");
    let video = dir.join("silent.mp4");
    run_ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=160x120:rate=25:duration=1.2",
        "-an",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        video.to_str().unwrap(),
    ]);
    let metadata = probe(&video).expect("probe silent video");
    assert!(!metadata.has_audio(), "fixture must be video-only");

    let player = MediaPlayer::new(video, metadata);
    player.play();
    wait_until(Duration::from_secs(5), || {
        let snapshot = player.snapshot();
        snapshot.state == PlaybackState::Playing
            && snapshot.position > 0.08
            && player.latest_frame(0).is_some()
    });
    assert!(player.latest_frame(0).is_some(), "video frame must arrive");

    player.pause();
    wait_until(Duration::from_secs(2), || {
        player.snapshot().state == PlaybackState::Paused
    });
    let paused_at = player.snapshot().position;
    std::thread::sleep(Duration::from_millis(150));
    let still_at = player.snapshot().position;
    assert!(
        (still_at - paused_at).abs() < 0.05,
        "paused position drifted: {paused_at} -> {still_at}"
    );

    player.seek(0.5);
    wait_until(Duration::from_secs(2), || {
        let position = player.snapshot().position;
        (position - 0.5).abs() < 0.08
    });
    player.play();
    wait_until(Duration::from_secs(5), || player.snapshot().position > 0.6);
    player.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_file_probe_reports_an_error() {
    let root = Path::new("E:/projects/ngy-audio-player");
    let error = probe(&root.join("testdata/no-such-file.mp3")).unwrap_err();
    assert!(error.message.contains("File not found"));
}

#[test]
fn audio_player_plays_pauses_and_seeks_when_an_output_device_exists() {
    let Some(dir) = testdata() else { return };
    if !have_ffmpeg() {
        return;
    }
    let path = dir.join("long.mp3");
    if !path.is_file() {
        return;
    }
    let metadata = probe(&path).expect("probe long.mp3");
    let player = MediaPlayer::new(path, metadata);
    player.play();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let snapshot = player.snapshot();
        if snapshot.state == PlaybackState::Failed {
            let message = snapshot.error.unwrap_or_default().to_lowercase();
            if message.contains("audio output") || message.contains("output device") {
                return;
            }
            panic!("audio playback failed: {message}");
        }
        if snapshot.state == PlaybackState::Playing && snapshot.position > 0.05 {
            break;
        }
        if Instant::now() >= deadline {
            panic!("audio playback did not advance: {snapshot:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    player.pause();
    wait_until(Duration::from_secs(2), || {
        player.snapshot().state == PlaybackState::Paused
    });
    let paused_at = player.snapshot().position;
    std::thread::sleep(Duration::from_millis(150));
    let still_at = player.snapshot().position;
    assert!(
        (still_at - paused_at).abs() < 0.05,
        "paused audio drifted: {paused_at} -> {still_at}"
    );

    player.seek(2.0);
    player.play();
    wait_until(Duration::from_secs(5), || {
        let snapshot = player.snapshot();
        snapshot.state == PlaybackState::Playing && snapshot.position > 2.05
    });
    player.stop();
}

fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("condition not reached within {timeout:?}");
}
