//! The playback controller: one worker thread owns the state machine, an
//! optional audio worker, and an optional video decoder.
//!
//! The window never blocks on ffmpeg or cpal: it sends commands and polls
//! [`PlaybackSnapshot`]. Audio position comes from stereo frames the cpal
//! callback actually consumed; a video-only file uses a wall clock. Video
//! frames are published against that same clock so picture stays in sync.

mod audio;
mod shared;
mod video;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use crate::probe::{MediaError, MediaMetadata};

use audio::AudioControl;
use shared::{STATE_ENDED, STATE_FAILED, STATE_PAUSED, STATE_PLAYING, Shared};
use video::VideoDecoder;

pub use video::{MAX_VIDEO_HEIGHT, MAX_VIDEO_WIDTH, VideoFrame, extract_poster, scaled_dimensions};

/// How far ahead of the clock a frame may be shown; one 60 fps frame is
/// 16.7 ms, so 50 ms keeps the picture from stuttering on modest jitter.
const FRAME_LEAD_SECONDS: f64 = 0.05;
/// Frames further behind than this are skipped rather than replayed late.
const FRAME_DROP_SECONDS: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackState {
    Paused,
    Playing,
    Ended,
    Failed,
}

impl PlaybackState {
    fn from_code(code: u8) -> Self {
        match code {
            STATE_PLAYING => Self::Playing,
            STATE_ENDED => Self::Ended,
            STATE_FAILED => Self::Failed,
            _ => Self::Paused,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlaybackSnapshot {
    pub state: PlaybackState,
    pub position: f64,
    pub duration: f64,
    pub volume: f32,
    pub muted: bool,
    pub has_audio: bool,
    pub has_video: bool,
    pub error: Option<String>,
    pub frame_serial: u64,
}

enum Command {
    Play,
    Pause,
    Seek(f64),
    Stop,
}

/// A live playback session. Dropping it stops the worker and its ffmpeg
/// children.
pub struct MediaPlayer {
    shared: Arc<Shared>,
    tx: Sender<Command>,
    duration: f64,
    has_audio: bool,
    has_video: bool,
}

impl MediaPlayer {
    pub fn new(path: PathBuf, metadata: MediaMetadata) -> Self {
        let shared = Arc::new(Shared::new());
        let has_audio = metadata.has_audio();
        let has_video = metadata.has_video();
        let duration = metadata.duration.max(0.0);
        let (tx, rx) = mpsc::channel();
        let audio = if has_audio {
            Some(audio::spawn(shared.clone(), path.clone()))
        } else {
            None
        };
        let thread_shared = shared.clone();
        if let Err(error) = thread::Builder::new()
            .name("ngy-media-controller".into())
            .spawn(move || run(thread_shared, path, metadata, rx, audio))
        {
            shared.set_error(format!("Cannot start media thread: {error}"));
            shared.set_state(STATE_FAILED);
        }
        Self {
            shared,
            tx,
            duration,
            has_audio,
            has_video,
        }
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        let state = PlaybackState::from_code(self.shared.state.load(Ordering::Acquire));
        let position = self.shared.position_secs();
        let position = if self.duration > 0.0 {
            position.clamp(0.0, self.duration)
        } else {
            position.max(0.0)
        };
        PlaybackSnapshot {
            state,
            position,
            duration: self.duration,
            volume: self.shared.volume(),
            muted: self.shared.muted(),
            has_audio: self.has_audio,
            has_video: self.has_video,
            error: self.shared.snapshot_error(),
            frame_serial: self.shared.frame_serial.load(Ordering::Acquire),
        }
    }

    pub fn play(&self) {
        let _ = self.tx.send(Command::Play);
    }

    pub fn pause(&self) {
        let _ = self.tx.send(Command::Pause);
    }

    pub fn toggle(&self) {
        if self.snapshot().state == PlaybackState::Playing {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn seek(&self, seconds: f64) {
        let _ = self.tx.send(Command::Seek(seconds));
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared.set_volume(volume);
    }

    pub fn set_muted(&self, muted: bool) {
        self.shared.set_muted(muted);
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Command::Stop);
    }

    /// Return the newest frame when it is newer than `after_serial`.
    pub fn latest_frame(&self, after_serial: u64) -> Option<(u64, Arc<VideoFrame>)> {
        let serial = self.shared.frame_serial.load(Ordering::Acquire);
        if serial <= after_serial {
            return None;
        }
        let guard = self.shared.frame.lock().ok()?;
        let (stored_serial, frame) = guard.as_ref()?;
        (*stored_serial > after_serial).then(|| (*stored_serial, frame.clone()))
    }
}

impl Drop for MediaPlayer {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
    }
}

struct VideoSession {
    decoder: VideoDecoder,
    pending: Option<VideoFrame>,
    poster_pending: bool,
    drained: bool,
}

struct Controller {
    shared: Arc<Shared>,
    path: PathBuf,
    metadata: MediaMetadata,
    audio: Option<AudioControl>,
    video: Option<VideoSession>,
    state: PlaybackState,
    wall_base: f64,
    wall_started: Option<Instant>,
    next_serial: u64,
}

impl Controller {
    fn new(
        shared: Arc<Shared>,
        path: PathBuf,
        metadata: MediaMetadata,
        audio: Option<AudioControl>,
    ) -> Self {
        Self {
            shared,
            path,
            metadata,
            audio,
            video: None,
            state: PlaybackState::Paused,
            wall_base: 0.0,
            wall_started: None,
            next_serial: 0,
        }
    }

    fn duration(&self) -> f64 {
        self.metadata.duration.max(0.0)
    }

    fn has_audio(&self) -> bool {
        self.metadata.has_audio()
    }

    fn has_video(&self) -> bool {
        self.metadata.has_video()
    }

    fn clamp_position(&self, position: f64) -> f64 {
        let duration = self.duration();
        if duration > 0.0 {
            position.clamp(0.0, duration)
        } else {
            position.max(0.0)
        }
    }

    fn current_position(&self) -> f64 {
        if self.has_audio() {
            self.clamp_position(self.shared.audio_position_secs())
        } else {
            let elapsed = self
                .wall_started
                .map(|started| started.elapsed().as_secs_f64())
                .unwrap_or(0.0);
            self.clamp_position(self.wall_base + elapsed)
        }
    }

    fn handle(&mut self, command: Command) -> bool {
        match command {
            Command::Play => self.play(),
            Command::Pause => self.pause(),
            Command::Seek(seconds) => self.seek(seconds),
            Command::Stop => return false,
        }
        true
    }

    fn play(&mut self) {
        if matches!(self.state, PlaybackState::Ended | PlaybackState::Failed) {
            self.shared.clear_error();
            self.seek(0.0);
            if self.state == PlaybackState::Failed {
                return;
            }
        }
        if self.state == PlaybackState::Playing {
            return;
        }
        self.state = PlaybackState::Playing;
        self.shared.set_state(STATE_PLAYING);
        if let Some(audio) = &self.audio {
            audio.play();
        }
        if self.has_video() && self.video.is_none() {
            let start = self.shared.position_secs();
            self.start_video(start, false);
        }
        if !self.has_audio() {
            self.wall_base = self.shared.position_secs();
            self.wall_started = Some(Instant::now());
        }
    }

    fn pause(&mut self) {
        if self.state != PlaybackState::Playing {
            return;
        }
        if !self.has_audio() {
            let position = self.current_position();
            self.wall_base = position;
            self.wall_started = None;
            self.shared.set_position_secs(position);
        }
        self.state = PlaybackState::Paused;
        self.shared.set_state(STATE_PAUSED);
        if let Some(audio) = &self.audio {
            audio.pause();
        }
    }

    fn seek(&mut self, seconds: f64) {
        let position = self.clamp_position(seconds);
        self.shared.set_position_secs(position);
        if let Some(audio) = &self.audio {
            audio.seek(position);
        }
        if self.has_video() {
            let poster = self.state != PlaybackState::Playing;
            self.start_video(position, poster);
        }
        if !self.has_audio() {
            self.wall_base = position;
            if self.state == PlaybackState::Playing {
                self.wall_started = Some(Instant::now());
            } else {
                self.wall_started = None;
            }
        }
        if self.state == PlaybackState::Ended {
            self.state = PlaybackState::Paused;
            self.shared.set_state(STATE_PAUSED);
        }
    }

    fn enter_ended(&mut self) {
        self.state = PlaybackState::Ended;
        self.shared.set_state(STATE_ENDED);
        self.wall_started = None;
        if let Some(audio) = &self.audio {
            audio.pause();
        }
        if let Some(mut video) = self.video.take() {
            video.decoder.kill();
        }
    }

    fn fail(&mut self, message: String) {
        self.state = PlaybackState::Failed;
        self.shared.set_error(message);
        self.shared.set_state(STATE_FAILED);
        self.wall_started = None;
        if let Some(audio) = &self.audio {
            audio.pause();
        }
        if let Some(mut video) = self.video.take() {
            video.decoder.kill();
        }
    }

    fn start_video(&mut self, start: f64, poster_pending: bool) {
        if let Some(mut old) = self.video.take() {
            old.decoder.kill();
        }
        let Some(video) = self.metadata.video.as_ref() else {
            return;
        };
        self.next_serial = self.next_serial.wrapping_add(1);
        let serial = self.next_serial;
        match video::spawn_decoder(&self.path, video, start, serial) {
            Ok(decoder) => {
                self.video = Some(VideoSession {
                    decoder,
                    pending: None,
                    poster_pending,
                    drained: false,
                });
            }
            Err(MediaError { message }) => self.fail(message),
        }
    }

    fn tick(&mut self) {
        if let Some(error) = self.shared.take_audio_error() {
            self.fail(error);
            return;
        }
        if let Some(video) = self.video.as_ref()
            && let Some(error) = video.decoder.take_error()
        {
            self.fail(error);
            return;
        }

        let mut position = self.shared.position_secs();
        if self.state == PlaybackState::Playing {
            if self.has_audio() {
                if self.shared.audio_finished.load(Ordering::Acquire) {
                    position = self.duration();
                    self.shared.set_position_secs(position);
                    self.enter_ended();
                } else {
                    position = self.current_position();
                    self.shared.set_position_secs(position);
                }
            } else {
                position = self.current_position();
                self.shared.set_position_secs(position);
                let duration = self.duration();
                let ended = if duration > 0.0 {
                    position >= duration
                } else {
                    self.video.as_ref().is_some_and(|video| video.drained)
                };
                if ended {
                    self.enter_ended();
                }
            }
        }

        if self.state == PlaybackState::Playing {
            self.pump_video(position, false);
        } else if self.state == PlaybackState::Paused {
            self.pump_video(position, true);
        }
    }

    fn pump_video(&mut self, position: f64, paused: bool) {
        let shared = self.shared.clone();
        let next_serial = &mut self.next_serial;
        let Some(video) = self.video.as_mut() else {
            return;
        };

        if paused {
            if !video.poster_pending {
                return;
            }
            if video.pending.is_none() {
                match video.decoder.rx.try_recv() {
                    Ok(frame) => video.pending = Some(frame),
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => {
                        video.drained = true;
                        return;
                    }
                }
            }
            if let Some(frame) = video.pending.take() {
                publish_frame(&shared, next_serial, frame);
            }
            video.poster_pending = false;
            return;
        }

        loop {
            if video.pending.is_none() {
                match video.decoder.rx.try_recv() {
                    Ok(frame) => video.pending = Some(frame),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        video.drained = true;
                        break;
                    }
                }
            }
            let Some(frame) = video.pending.as_ref() else {
                break;
            };
            if frame.pts > position + FRAME_LEAD_SECONDS {
                break;
            }
            let frame = video.pending.take().expect("pending video frame");
            if frame.pts < position - FRAME_DROP_SECONDS {
                continue;
            }
            publish_frame(&shared, next_serial, frame);
        }
    }
}

fn publish_frame(shared: &Shared, next_serial: &mut u64, mut frame: VideoFrame) {
    *next_serial = next_serial.wrapping_add(1);
    let serial = *next_serial;
    frame.serial = serial;
    let frame = Arc::new(frame);
    if let Ok(mut slot) = shared.frame.lock() {
        *slot = Some((serial, frame));
    }
    shared.frame_serial.store(serial, Ordering::Release);
}

fn run(
    shared: Arc<Shared>,
    path: PathBuf,
    metadata: MediaMetadata,
    commands: Receiver<Command>,
    audio: Option<AudioControl>,
) {
    let mut controller = Controller::new(shared, path, metadata, audio);
    loop {
        let timeout = if controller.state == PlaybackState::Playing {
            Duration::from_millis(4)
        } else {
            Duration::from_millis(12)
        };
        match commands.recv_timeout(timeout) {
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(command) => {
                if !controller.handle(command) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        while let Ok(command) = commands.try_recv() {
            if !controller.handle(command) {
                if let Some(audio) = &controller.audio {
                    audio.stop();
                }
                if let Some(mut video) = controller.video.take() {
                    video.decoder.kill();
                }
                return;
            }
        }
        controller.tick();
    }
    if let Some(mut video) = controller.video.take() {
        video.decoder.kill();
    }
    if let Some(audio) = &controller.audio {
        audio.stop();
    }
}

/// Decode a short audio prefix to stereo f32 at `sample_rate`. This is the
/// same ffmpeg path the player uses, exposed for diagnostics and format tests.
pub fn decode_audio_prefix(
    path: &Path,
    seconds: f64,
    sample_rate: u32,
) -> Result<Vec<f32>, MediaError> {
    let ffmpeg = crate::binary::ffmpeg_path()
        .ok_or_else(|| MediaError::new("ffmpeg is not installed; media files cannot be played."))?;
    let mut command = std::process::Command::new(ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    command
        .arg("-i")
        .arg(path)
        .args(["-map", "0:a:0", "-vn", "-sn", "-dn"])
        .args(["-ac", "2"])
        .arg("-ar")
        .arg(sample_rate.to_string());
    if seconds.is_finite() && seconds > 0.0 {
        command.arg("-t").arg(format!("{seconds:.3}"));
    }
    command
        .args(["-f", "f32le", "-acodec", "pcm_f32le", "pipe:1"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    crate::binary::no_window(&mut command);
    let output = command
        .output()
        .map_err(|error| MediaError::new(format!("Cannot run ffmpeg: {error}")))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr)
            .lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .unwrap_or("ffmpeg could not decode this file.")
            .to_string();
        return Err(MediaError::new(detail));
    }
    let samples = output
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        .collect();
    Ok(samples)
}
