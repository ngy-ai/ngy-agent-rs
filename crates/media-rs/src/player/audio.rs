//! Native audio output: ffmpeg decodes any known format to stereo `f32le`,
//! a worker fans chunks into a lock-free ring, and the cpal device callback
//! drains that ring into the system's default output device.
//!
//! The cpal stream stays running for the whole session (paused means the
//! callback emits silence without popping from the ring), so seeking while
//! paused can still flush the old buffer through the same callback.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer as _, Observer as _, Producer as _};

use crate::binary::{ffmpeg_path, no_window};

use super::shared::Shared;

/// Two seconds of stereo f32 frames: enough to absorb decode jitter without
/// making seeks feel laggy.
const RING_SECONDS: usize = 2;
/// Bounded chunk queue between ffmpeg stdout and the ring. When paused the
/// reader blocks here after a few hundred milliseconds, so ffmpeg stops
/// advancing instead of filling memory.
const CHUNK_QUEUE: usize = 8;

enum AudioCommand {
    Play,
    Pause,
    Seek(f64),
    Stop,
}

pub(crate) struct AudioControl {
    tx: Sender<AudioCommand>,
}

impl AudioControl {
    pub(crate) fn play(&self) {
        let _ = self.tx.send(AudioCommand::Play);
    }

    pub(crate) fn pause(&self) {
        let _ = self.tx.send(AudioCommand::Pause);
    }

    pub(crate) fn seek(&self, seconds: f64) {
        let _ = self.tx.send(AudioCommand::Seek(seconds));
    }

    pub(crate) fn stop(&self) {
        let _ = self.tx.send(AudioCommand::Stop);
    }
}

pub(crate) fn spawn(shared: Arc<Shared>, path: PathBuf) -> AudioControl {
    let (tx, rx) = mpsc::channel();
    let thread_shared = shared.clone();
    if let Err(error) = thread::Builder::new()
        .name("ngy-media-audio".into())
        .spawn(move || {
            if let Err(message) = run(thread_shared.clone(), path, rx) {
                thread_shared.set_audio_error(message);
            }
        })
    {
        shared.set_audio_error(format!("Cannot start audio thread: {error}"));
    }
    AudioControl { tx }
}

struct DecoderState {
    child: Arc<Mutex<Option<Child>>>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Vec<f32>>,
    eof: bool,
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

fn spawn_decoder(
    path: &Path,
    start_secs: f64,
    rate: u32,
    shared: Arc<Shared>,
) -> Result<DecoderState, String> {
    let ffmpeg = ffmpeg_path()
        .ok_or_else(|| "ffmpeg is not installed; media files cannot be played.".to_string())?;
    let mut command = Command::new(ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    let start = start_secs.max(0.0);
    if start > 0.001 {
        command.arg("-ss").arg(format!("{start:.3}"));
    }
    command
        .arg("-i")
        .arg(path)
        .args(["-map", "0:a:0", "-vn", "-sn", "-dn"])
        .args(["-ac", "2"])
        .arg("-ar")
        .arg(rate.to_string())
        .args(["-f", "f32le", "-acodec", "pcm_f32le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Cannot run ffmpeg: {error}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ffmpeg did not provide an audio pipe.".to_string())?;
    let stderr_pipe = child.stderr.take();

    let cancel = Arc::new(AtomicBool::new(false));
    let stderr = Arc::new(Mutex::new(String::new()));
    let child_slot = Arc::new(Mutex::new(Some(child)));
    let (tx, rx): (SyncSender<Vec<f32>>, Receiver<Vec<f32>>) = sync_channel(CHUNK_QUEUE);

    if let Some(stderr_pipe) = stderr_pipe {
        let stderr_slot = stderr.clone();
        let cancel_flag = cancel.clone();
        thread::Builder::new()
            .name("ngy-media-audio-stderr".into())
            .spawn(move || {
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
    let reader_shared = shared.clone();
    thread::Builder::new()
        .name("ngy-media-audio-reader".into())
        .spawn(move || {
            let mut stdout = stdout;
            let mut buf = vec![0u8; 16 * 1024];
            let mut carry: Vec<u8> = Vec::new();
            let mut sent_any = false;
            loop {
                let count = match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(count) => count,
                    Err(_) => break,
                };
                if reader_cancel.load(Ordering::Relaxed) {
                    break;
                }
                carry.extend_from_slice(&buf[..count]);
                // Keep stereo frame alignment: one frame is two f32 samples
                // (8 bytes). Incomplete trailing bytes wait for the next read.
                let complete = carry.len() / 8 * 8;
                if complete > 0 {
                    let mut samples = Vec::with_capacity(complete / 4);
                    for bytes in carry[..complete].as_chunks::<4>().0 {
                        samples.push(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
                    }
                    carry.drain(..complete);
                    sent_any = true;
                    if tx.send(samples).is_err() {
                        break;
                    }
                }
            }
            if !reader_cancel.load(Ordering::Relaxed) && !sent_any {
                let detail = reader_stderr
                    .lock()
                    .ok()
                    .map(|slot| slot.trim().to_string())
                    .unwrap_or_default();
                if !detail.is_empty() {
                    reader_shared.set_audio_error(detail);
                }
            }
        })
        .map_err(|error| format!("Cannot spawn audio reader: {error}"))?;

    Ok(DecoderState {
        child: child_slot,
        cancel,
        rx,
        eof: false,
    })
}

fn run(shared: Arc<Shared>, path: PathBuf, commands: Receiver<AudioCommand>) -> Result<(), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "No audio output device is available.".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|error| format!("No audio output configuration: {error}"))?;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let rate = config.sample_rate;
    shared.audio_rate.store(rate, Ordering::SeqCst);

    let capacity = (rate as usize * 2 * RING_SECONDS).max(4096);
    let ring = Arc::new(HeapRb::<f32>::new(capacity));
    let mut producer = ringbuf::Prod::new(ring.clone());
    let consumer = ringbuf::Cons::new(ring);
    let stream = build_stream(&device, config, shared.clone(), consumer, sample_format)?;
    stream
        .play()
        .map_err(|error| format!("Cannot start audio output: {error}"))?;
    let _stream = stream;

    let mut started = false;
    let mut paused = true;
    let mut current_pos = 0.0f64;
    let mut decoder: Option<DecoderState> = None;
    let mut current_chunk: Option<(Vec<f32>, usize)> = None;

    loop {
        loop {
            match commands.try_recv() {
                Ok(AudioCommand::Play) => {
                    let finished = shared.audio_finished.load(Ordering::Acquire);
                    if !started || finished || decoder.is_none() {
                        if finished {
                            current_pos = 0.0;
                            reset_position(&shared, 0.0);
                        }
                        if let Some(mut old) = decoder.take() {
                            old.kill();
                        }
                        current_chunk = None;
                        match spawn_decoder(&path, current_pos, rate, shared.clone()) {
                            Ok(next) => decoder = Some(next),
                            Err(error) => {
                                shared.set_audio_error(error);
                                paused = true;
                                shared.audio_paused.store(true, Ordering::Relaxed);
                                continue;
                            }
                        }
                        started = true;
                    }
                    paused = false;
                    shared.audio_paused.store(false, Ordering::Relaxed);
                }
                Ok(AudioCommand::Pause) => {
                    paused = true;
                    shared.audio_paused.store(true, Ordering::Relaxed);
                }
                Ok(AudioCommand::Seek(seconds)) => {
                    let pos = seconds.max(0.0);
                    current_pos = pos;
                    if let Some(mut old) = decoder.take() {
                        old.kill();
                    }
                    current_chunk = None;
                    reset_position(&shared, pos);
                    if started {
                        match spawn_decoder(&path, pos, rate, shared.clone()) {
                            Ok(next) => decoder = Some(next),
                            Err(error) => shared.set_audio_error(error),
                        }
                    }
                }
                Ok(AudioCommand::Stop) => {
                    if let Some(mut old) = decoder.take() {
                        old.kill();
                    }
                    return Ok(());
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if let Some(mut old) = decoder.take() {
                        old.kill();
                    }
                    return Ok(());
                }
            }
        }

        if let Some(active) = decoder.as_mut()
            && !paused
        {
            while !producer.is_full() {
                if current_chunk.is_none() {
                    match active.rx.try_recv() {
                        Ok(chunk) => {
                            if !chunk.is_empty() {
                                current_chunk = Some((chunk, 0));
                            }
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            active.eof = true;
                            break;
                        }
                    }
                }
                let Some((chunk, offset)) = current_chunk.as_mut() else {
                    break;
                };
                let pushed = producer.push_slice(&chunk[*offset..]);
                *offset += pushed;
                if *offset >= chunk.len() {
                    current_chunk = None;
                }
                if pushed == 0 {
                    break;
                }
            }
            if active.eof && current_chunk.is_none() && producer.is_empty() {
                shared.audio_finished.store(true, Ordering::Release);
            }
        }

        let sleep_ms = if paused {
            8
        } else if producer.is_full() {
            4
        } else {
            2
        };
        thread::sleep(Duration::from_millis(sleep_ms));
    }
}

/// Clear the ring through the device callback and re-anchor the clock.
fn reset_position(shared: &Shared, pos: f64) {
    let epoch = shared.flush_epoch.fetch_add(1, Ordering::SeqCst) + 1;
    let deadline = Instant::now() + Duration::from_millis(100);
    while shared.flush_done.load(Ordering::SeqCst) < epoch && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    shared
        .audio_base_ms
        .store((pos.max(0.0) * 1000.0).round() as u64, Ordering::Relaxed);
    shared.audio_read_frames.store(0, Ordering::SeqCst);
    shared.audio_finished.store(false, Ordering::Release);
}

type Consumer = ringbuf::Cons<Arc<HeapRb<f32>>>;

fn build_stream(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    shared: Arc<Shared>,
    consumer: Consumer,
    sample_format: SampleFormat,
) -> Result<cpal::Stream, String> {
    match sample_format {
        SampleFormat::F32 => build::<f32>(device, config, shared, consumer),
        SampleFormat::F64 => build::<f64>(device, config, shared, consumer),
        SampleFormat::I16 => build::<i16>(device, config, shared, consumer),
        SampleFormat::U16 => build::<u16>(device, config, shared, consumer),
        SampleFormat::I32 => build::<i32>(device, config, shared, consumer),
        SampleFormat::U32 => build::<u32>(device, config, shared, consumer),
        SampleFormat::I64 => build::<i64>(device, config, shared, consumer),
        SampleFormat::U64 => build::<u64>(device, config, shared, consumer),
        SampleFormat::I8 => build::<i8>(device, config, shared, consumer),
        SampleFormat::U8 => build::<u8>(device, config, shared, consumer),
        SampleFormat::I24 => build::<cpal::I24>(device, config, shared, consumer),
        SampleFormat::U24 => build::<cpal::U24>(device, config, shared, consumer),
        other => Err(format!("Unsupported audio sample format: {other:?}")),
    }
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    shared: Arc<Shared>,
    mut consumer: Consumer,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32> + 'static,
{
    let out_channels = config.channels as usize;
    let mut scratch = vec![0.0f32; 4096 * 2];
    let error_shared = shared.clone();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let frames = data.len() / out_channels.max(1);
                if frames == 0 {
                    return;
                }
                let epoch = shared.flush_epoch.load(Ordering::SeqCst);
                if shared.flush_done.load(Ordering::SeqCst) != epoch {
                    let mut sink = [0.0f32; 1024];
                    while consumer.pop_slice(&mut sink) > 0 {}
                    shared.audio_read_frames.store(0, Ordering::SeqCst);
                    shared.flush_done.store(epoch, Ordering::SeqCst);
                }
                if shared.audio_paused.load(Ordering::Relaxed) {
                    data.fill(T::EQUILIBRIUM);
                    return;
                }
                let volume = if shared.muted.load(Ordering::Relaxed) {
                    0.0
                } else {
                    shared.volume()
                };
                let mut produced = 0usize;
                let max_chunk = scratch.len() / 2;
                while produced < frames {
                    let chunk = (frames - produced).min(max_chunk);
                    let got = consumer.pop_slice(&mut scratch[..chunk * 2]);
                    let got_frames = (got / 2).min(chunk);
                    for index in 0..chunk {
                        let (left, right) = if index < got_frames {
                            (scratch[index * 2] * volume, scratch[index * 2 + 1] * volume)
                        } else {
                            (0.0, 0.0)
                        };
                        let base = (produced + index) * out_channels;
                        if out_channels == 1 {
                            data[base] = T::from_sample((left + right) * 0.5);
                        } else {
                            data[base] = T::from_sample(left);
                            data[base + 1] = T::from_sample(right);
                            for channel in 2..out_channels {
                                data[base + channel] = T::EQUILIBRIUM;
                            }
                        }
                    }
                    shared
                        .audio_read_frames
                        .fetch_add(got_frames as u64, Ordering::Relaxed);
                    produced += chunk;
                    if got_frames < chunk {
                        break;
                    }
                }
                if produced < frames {
                    let start = produced * out_channels;
                    data[start..frames * out_channels].fill(T::EQUILIBRIUM);
                }
            },
            move |error| {
                eprintln!("[media] audio output error: {error}");
                error_shared.set_audio_error(format!("Audio output error: {error}"));
            },
            None,
        )
        .map_err(|error| format!("Cannot create audio output stream: {error}"))
}
