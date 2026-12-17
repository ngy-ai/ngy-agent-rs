//! Video decoding through an ffmpeg child process.
//!
//! Frames leave ffmpeg as raw BGRA (the byte order GPUI's `RenderImage` and
//! D3D11 atlas expect) together with their presentation timestamp, so the
//! controller can publish the frame that belongs to the audio clock.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::binary::{ffmpeg_path, no_window};
use crate::probe::{MediaError, VideoStreamInfo};

pub const MAX_VIDEO_WIDTH: u32 = 1920;
pub const MAX_VIDEO_HEIGHT: u32 = 1080;

/// How far ahead the frame channel may buffer. Three frames keep decode
/// latency low and make seeks feel immediate.
const FRAME_BUFFER: usize = 3;

#[derive(Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    /// BGRA pixels, row-major, four bytes per pixel.
    pub pixels: Vec<u8>,
    /// Presentation timestamp in seconds from the start of the file.
    pub pts: f64,
    pub serial: u64,
}

impl std::fmt::Debug for VideoFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoFrame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.pixels.len())
            .field("pts", &self.pts)
            .field("serial", &self.serial)
            .finish()
    }
}

/// Fit `width × height` into `max_width × max_height` without upscaling.
/// Dimensions are rounded up to even numbers so scaled YUV sources stay legal.
pub fn scaled_dimensions(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (2, 2);
    }
    let scale = (max_width as f64 / width as f64)
        .min(max_height as f64 / height as f64)
        .min(1.0);
    let scaled_width = ((width as f64 * scale).round() as u32).max(2);
    let scaled_height = ((height as f64 * scale).round() as u32).max(2);
    (make_even(scaled_width), make_even(scaled_height))
}

fn make_even(value: u32) -> u32 {
    if value.is_multiple_of(2) {
        value.max(2)
    } else {
        (value + 1).max(2)
    }
}

fn playback_fps(video: &VideoStreamInfo) -> f64 {
    if video.fps.is_finite() && video.fps > 0.0 {
        video.fps.clamp(1.0, 60.0)
    } else {
        30.0
    }
}

fn target_size(video: &VideoStreamInfo, max_width: u32, max_height: u32) -> (u32, u32) {
    let (width, height) = video.display_size();
    scaled_dimensions(width, height, max_width, max_height)
}

fn read_last_stderr(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Decode the first frame as a poster for the paused view.
pub fn extract_poster(path: &Path, video: &VideoStreamInfo) -> Result<VideoFrame, MediaError> {
    let (width, height) = target_size(video, MAX_VIDEO_WIDTH, MAX_VIDEO_HEIGHT);
    let ffmpeg = ffmpeg_path()
        .ok_or_else(|| MediaError::new("ffmpeg is not installed; media files cannot be played."))?;
    let mut command = Command::new(ffmpeg);
    command
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-an", "-sn", "-dn", "-frames:v", "1"])
        .arg("-vf")
        .arg(format!("scale={width}:{height}:flags=bilinear"))
        .args(["-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut command);
    let output = command
        .output()
        .map_err(|error| MediaError::new(format!("Cannot run ffmpeg: {error}")))?;
    if !output.status.success() {
        let detail = read_last_stderr(&output.stderr);
        return Err(MediaError::new(if detail.is_empty() {
            "ffmpeg could not decode this video.".to_string()
        } else {
            detail
        }));
    }
    let frame_bytes = width as usize * height as usize * 4;
    if output.stdout.len() < frame_bytes {
        return Err(MediaError::new(
            "ffmpeg returned an incomplete video frame.",
        ));
    }
    Ok(VideoFrame {
        width,
        height,
        pixels: output.stdout[..frame_bytes].to_vec(),
        pts: 0.0,
        serial: 0,
    })
}

struct DecoderState {
    child: Arc<Mutex<Option<Child>>>,
    cancel: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
}

impl DecoderState {
    fn kill(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Ok(mut slot) = self.child.lock()
            && let Some(mut child) = slot.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for DecoderState {
    fn drop(&mut self) {
        self.kill();
    }
}

pub(crate) struct VideoDecoder {
    state: DecoderState,
    pub(crate) rx: Receiver<VideoFrame>,
}

impl VideoDecoder {
    pub(crate) fn take_error(&self) -> Option<String> {
        self.state
            .error
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }

    pub(crate) fn kill(&mut self) {
        self.state.kill();
    }
}

pub(crate) fn spawn_decoder(
    path: &Path,
    video: &VideoStreamInfo,
    start_secs: f64,
    serial: u64,
) -> Result<VideoDecoder, MediaError> {
    let (width, height) = target_size(video, MAX_VIDEO_WIDTH, MAX_VIDEO_HEIGHT);
    let fps = playback_fps(video);
    let ffmpeg = ffmpeg_path()
        .ok_or_else(|| MediaError::new("ffmpeg is not installed; media files cannot be played."))?;
    let mut command = Command::new(ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    let start = start_secs.max(0.0);
    if start > 0.001 {
        command.arg("-ss").arg(format!("{start:.3}"));
    }
    command
        .arg("-i")
        .arg(path)
        .args(["-map", "0:v:0", "-an", "-sn", "-dn"])
        .arg("-vf")
        .arg(format!(
            "fps={fps:.6},scale={width}:{height}:flags=bilinear"
        ))
        .args(["-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| MediaError::new(format!("Cannot run ffmpeg: {error}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| MediaError::new("ffmpeg did not provide a video pipe."))?;
    let stderr_pipe = child.stderr.take();

    let cancel = Arc::new(AtomicBool::new(false));
    let stderr = Arc::new(Mutex::new(String::new()));
    let error = Arc::new(Mutex::new(None));
    let child_slot = Arc::new(Mutex::new(Some(child)));
    let (tx, rx): (SyncSender<VideoFrame>, Receiver<VideoFrame>) = sync_channel(FRAME_BUFFER);

    if let Some(stderr_pipe) = stderr_pipe {
        let stderr_slot = stderr.clone();
        let cancel_flag = cancel.clone();
        thread::Builder::new()
            .name("ngy-media-video-stderr".into())
            .spawn(move || {
                use std::io::{BufRead, BufReader};
                for line in BufReader::new(stderr_pipe).lines().map_while(Result::ok) {
                    let line = line.trim();
                    if !line.is_empty()
                        && !cancel_flag.load(Ordering::Relaxed)
                        && let Ok(mut slot) = stderr_slot.lock()
                    {
                        *slot = line.to_string();
                    }
                }
            })
            .ok();
    }

    let reader_cancel = cancel.clone();
    let reader_stderr = stderr.clone();
    let reader_error = error.clone();
    thread::Builder::new()
        .name("ngy-media-video-reader".into())
        .spawn(move || {
            let frame_bytes = width as usize * height as usize * 4;
            let mut stdout = stdout;
            let mut index = 0u64;
            loop {
                if reader_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let mut pixels = vec![0u8; frame_bytes];
                if stdout.read_exact(&mut pixels).is_err() {
                    break;
                }
                let pts = start + index as f64 / fps;
                let frame = VideoFrame {
                    width,
                    height,
                    pixels,
                    pts,
                    serial,
                };
                if tx.send(frame).is_err() {
                    break;
                }
                index += 1;
            }
            if !reader_cancel.load(Ordering::Relaxed) && index == 0 {
                let detail = reader_stderr
                    .lock()
                    .ok()
                    .map(|slot| slot.trim().to_string())
                    .unwrap_or_default();
                if !detail.is_empty()
                    && let Ok(mut slot) = reader_error.lock()
                {
                    *slot = Some(detail);
                }
            }
        })
        .map_err(|error| MediaError::new(format!("Cannot spawn video reader: {error}")))?;

    Ok(VideoDecoder {
        state: DecoderState {
            child: child_slot,
            cancel,
            error,
        },
        rx,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::probe;
    use std::time::Duration;

    #[test]
    fn scaled_dimensions_never_upscale_and_stay_even() {
        assert_eq!(scaled_dimensions(320, 240, 1920, 1080), (320, 240));
        assert_eq!(scaled_dimensions(3840, 2160, 1920, 1080), (1920, 1080));
        assert_eq!(scaled_dimensions(1080, 1920, 1920, 1080), (608, 1080));
        assert_eq!(scaled_dimensions(321, 241, 1920, 1080), (322, 242));
        assert_eq!(scaled_dimensions(0, 0, 1920, 1080), (2, 2));
    }

    #[test]
    fn decoder_starts_at_the_seek_target() {
        let Some(ffmpeg) = ffmpeg_path() else { return };
        let dir = std::env::temp_dir().join(format!("ngy-media-video-seek-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("two-colors.mp4");
        let status = Command::new(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=64x48:d=1:r=25",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=64x48:d=1:r=25",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1:a=0",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&path)
            .status()
            .expect("run ffmpeg");
        assert!(status.success(), "could not generate two-color video");

        let metadata = probe(&path).expect("probe two-color video");
        let info = metadata.video.expect("video stream");
        let mut decoder = spawn_decoder(&path, &info, 1.2, 7).expect("spawn decoder");
        let frame = decoder
            .rx
            .recv_timeout(Duration::from_secs(5))
            .expect("frame after seek");
        assert_eq!((frame.width, frame.height), (64, 48));
        let center = (24 * 64 + 32) * 4;
        let (b, g, r, a) = (
            frame.pixels[center],
            frame.pixels[center + 1],
            frame.pixels[center + 2],
            frame.pixels[center + 3],
        );
        assert!(
            b > 200 && r < 50 && g < 50 && a == 255,
            "expected blue BGRA at 1.2s, got ({b}, {g}, {r}, {a})"
        );
        decoder.kill();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
