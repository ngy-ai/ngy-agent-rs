//! Atomics shared between the controller, audio callback and UI snapshots.
//!
//! The audio device callback only touches atomics and the lock-free ring; the
//! mutexes here are read/written by worker threads and snapshots, never by the
//! realtime callback.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use super::video::VideoFrame;

pub(crate) const STATE_PAUSED: u8 = 0;
pub(crate) const STATE_PLAYING: u8 = 1;
pub(crate) const STATE_ENDED: u8 = 2;
pub(crate) const STATE_FAILED: u8 = 3;

pub(crate) struct Shared {
    pub(crate) state: AtomicU8,
    pub(crate) position_ms: AtomicU64,
    pub(crate) volume_bits: AtomicU32,
    pub(crate) muted: AtomicBool,
    pub(crate) error: Mutex<Option<String>>,
    // Audio clock and status. `audio_read_frames` counts stereo frames the
    // device callback actually popped from the ring; seeking resets it.
    pub(crate) audio_base_ms: AtomicU64,
    pub(crate) audio_read_frames: AtomicU64,
    pub(crate) audio_rate: AtomicU32,
    pub(crate) audio_paused: AtomicBool,
    pub(crate) audio_finished: AtomicBool,
    pub(crate) audio_error: Mutex<Option<String>>,
    pub(crate) flush_epoch: AtomicU64,
    pub(crate) flush_done: AtomicU64,
    // Latest published video frame.
    pub(crate) frame_serial: AtomicU64,
    pub(crate) frame: Mutex<Option<(u64, Arc<VideoFrame>)>>,
}

impl Shared {
    pub(crate) fn new() -> Self {
        Self {
            state: AtomicU8::new(STATE_PAUSED),
            position_ms: AtomicU64::new(0),
            volume_bits: AtomicU32::new(1.0f32.to_bits()),
            muted: AtomicBool::new(false),
            error: Mutex::new(None),
            audio_base_ms: AtomicU64::new(0),
            audio_read_frames: AtomicU64::new(0),
            audio_rate: AtomicU32::new(48_000),
            audio_paused: AtomicBool::new(true),
            audio_finished: AtomicBool::new(false),
            audio_error: Mutex::new(None),
            flush_epoch: AtomicU64::new(0),
            flush_done: AtomicU64::new(0),
            frame_serial: AtomicU64::new(0),
            frame: Mutex::new(None),
        }
    }

    pub(crate) fn set_state(&self, state: u8) {
        self.state.store(state, Ordering::Release);
    }

    pub(crate) fn position_secs(&self) -> f64 {
        self.position_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    pub(crate) fn set_position_secs(&self, seconds: f64) {
        let ms = (seconds.max(0.0) * 1000.0).round() as u64;
        self.position_ms.store(ms, Ordering::Relaxed);
    }

    pub(crate) fn audio_position_secs(&self) -> f64 {
        let base = self.audio_base_ms.load(Ordering::Relaxed) as f64 / 1000.0;
        let frames = self.audio_read_frames.load(Ordering::Relaxed) as f64;
        let rate = self.audio_rate.load(Ordering::Relaxed) as f64;
        if rate > 0.0 {
            base + frames / rate
        } else {
            base
        }
    }

    pub(crate) fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    pub(crate) fn set_volume(&self, volume: f32) {
        let value = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.volume_bits.store(value.to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub(crate) fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    pub(crate) fn set_error(&self, message: impl Into<String>) {
        if let Ok(mut slot) = self.error.lock() {
            *slot = Some(message.into());
        }
    }

    pub(crate) fn clear_error(&self) {
        if let Ok(mut slot) = self.error.lock() {
            *slot = None;
        }
    }

    pub(crate) fn snapshot_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|slot| slot.clone())
    }

    pub(crate) fn set_audio_error(&self, message: impl Into<String>) {
        if let Ok(mut slot) = self.audio_error.lock()
            && slot.is_none()
        {
            *slot = Some(message.into());
        }
    }

    pub(crate) fn take_audio_error(&self) -> Option<String> {
        self.audio_error
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }
}
