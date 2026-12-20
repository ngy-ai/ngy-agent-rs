//! 原生媒体页签的控制流（ADR-184）：后台 ffprobe 探测、播放器生命周期、
//! 进度轮询与视频帧转换。界面绘制在 `media_player.rs` 与 `preview.rs`。
//!
//! 一次只保留活动页签的媒体会话：切页签、关文件、离开代码上下文都停止
//! 播放并丢弃播放器；播放器在第一次点播放时才创建，打开页签只读元数据。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::RenderImage;
use gpui_kit::component::slider::{SliderEvent, SliderState};

use crate::*;

impl Shell {
    /// 页签路径对应的磁盘绝对路径（工作区外页签本身就是绝对路径）。
    pub(crate) fn code_media_abs_path(&self, path: &str) -> Option<PathBuf> {
        if code_path_is_outside(path) {
            Some(PathBuf::from(path))
        } else {
            self.code.root.as_ref().map(|root| root.join(path))
        }
    }

    /// 让媒体会话跟上当前活动页签：音频 / 视频页签启动探测，其余页签停止播放。
    pub(crate) fn sync_code_media_for_active_tab(&mut self, cx: &mut Context<Self>) {
        let target = self.code.active_tab.as_deref().and_then(|active| {
            self.code
                .tabs
                .iter()
                .find(|tab| tab.key == active)
                .and_then(|tab| match &tab.content {
                    CodeTabContent::Media(kind) => Some((tab.path.clone(), *kind)),
                    _ => None,
                })
        });
        match target {
            Some((path, CodeMediaKind::Image)) => {
                self.stop_code_media_session();
                self.start_code_image_session(&path, cx);
            }
            Some((path, kind)) => {
                self.stop_code_image_session();
                self.start_code_media_session(&path, kind, cx);
            }
            None => {
                self.stop_code_media_session();
                self.stop_code_image_session();
            }
        }
    }

    pub(crate) fn start_code_media_session(
        &mut self,
        path: &str,
        kind: CodeMediaKind,
        cx: &mut Context<Self>,
    ) {
        if matches!(kind, CodeMediaKind::Image) {
            self.stop_code_media_session();
            return;
        }
        if self
            .code
            .media
            .as_ref()
            .is_some_and(|session| session.path == path && session.kind == kind)
        {
            return;
        }
        let (volume, muted) = self
            .code
            .media
            .as_ref()
            .map(|session| (session.volume, session.muted))
            .unwrap_or((1.0, false));
        self.stop_code_media_session();
        let Some(absolute_path) = self.code_media_abs_path(path) else {
            return;
        };
        let generation = self.code.media_generation;
        let seek_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1.0)
                .step(0.001)
                .default_value(0.0)
        });
        let volume_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1.0)
                .step(0.01)
                .default_value(volume)
        });
        let seek_subscription = cx.subscribe(&seek_slider, |this, _, event: &SliderEvent, cx| {
            this.on_code_media_seek_event(event, cx);
        });
        let volume_subscription =
            cx.subscribe(&volume_slider, |this, _, event: &SliderEvent, cx| {
                this.on_code_media_volume_event(event, cx);
            });

        self.code.media = Some(CodeMediaSession {
            path: path.to_string(),
            absolute_path: absolute_path.clone(),
            kind,
            phase: CodeMediaPhase::Loading,
            metadata: None,
            error: None,
            unsupported: false,
            info_open: false,
            info_tab: CodeMediaInfoTab::General,
            info_focus: None,
            info_return_focus: None,
            player: None,
            state: media_rs::PlaybackState::Paused,
            position: 0.0,
            duration: 0.0,
            volume,
            muted,
            seek_slider,
            volume_slider,
            _subscriptions: vec![seek_subscription, volume_subscription],
            seek_dragging: false,
            image: None,
            frame_serial: 0,
            generation,
        });

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { media_rs::probe(&absolute_path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_code_media_probe(generation, result, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_code_media_probe(
        &mut self,
        generation: u64,
        result: Result<media_rs::MediaMetadata, media_rs::MediaError>,
        cx: &mut Context<Self>,
    ) {
        let poster_request = {
            let Some(session) = self.code.media.as_mut() else {
                return;
            };
            if session.generation != generation {
                return;
            }
            match result {
                Ok(metadata) => {
                    let has_audio = metadata.has_audio();
                    let has_video = metadata.has_video();
                    if !has_audio && !has_video {
                        session.phase = CodeMediaPhase::Failed;
                        session.unsupported = true;
                        session.error = None;
                        cx.notify();
                        return;
                    }
                    session.duration = metadata.duration.max(0.0);
                    session.phase = CodeMediaPhase::Ready;
                    session.error = None;
                    session.unsupported = false;
                    let poster = metadata
                        .video
                        .clone()
                        .map(|video| (session.absolute_path.clone(), video));
                    session.metadata = Some(metadata);
                    poster
                }
                Err(error) => {
                    session.phase = CodeMediaPhase::Failed;
                    session.unsupported = false;
                    session.error = Some(error.message);
                    cx.notify();
                    return;
                }
            }
        };
        if let Some((path, video)) = poster_request {
            self.spawn_code_media_poster(generation, path, video, cx);
        }
        cx.notify();
    }

    fn spawn_code_media_poster(
        &mut self,
        generation: u64,
        path: PathBuf,
        video: media_rs::VideoStreamInfo,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { media_rs::extract_poster(&path, &video) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(session) = this.code.media.as_mut() else {
                    return;
                };
                if session.generation != generation {
                    return;
                }
                if session.frame_serial > 0 {
                    return;
                }
                if let Ok(frame) = result
                    && let Some(image) = code_media_render_image(&frame)
                {
                    session.image = Some(image);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 停止当前媒体会话并让迟到的探测 / 轮询结果失效。
    pub(crate) fn stop_code_media_session(&mut self) {
        self.code.media_generation = self.code.media_generation.wrapping_add(1);
        if let Some(session) = self.code.media.take()
            && let Some(player) = &session.player
        {
            player.stop();
        }
    }

    pub(crate) fn toggle_code_media_play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (generation, need_poll) = {
            let Some(session) = self.code.media.as_mut() else {
                return;
            };
            if session.phase != CodeMediaPhase::Ready {
                return;
            }
            if session.player.is_none() {
                let Some(metadata) = session.metadata.clone() else {
                    return;
                };
                let player = media_rs::MediaPlayer::new(session.absolute_path.clone(), metadata);
                player.set_volume(session.volume);
                player.set_muted(session.muted);
                if session.position > 0.001 {
                    player.seek(session.position);
                }
                session.player = Some(player);
                session.state = media_rs::PlaybackState::Paused;
                (session.generation, true)
            } else {
                (session.generation, false)
            }
        };
        if need_poll {
            self.spawn_code_media_poll(generation, window, cx);
        }
        let Some(session) = self.code.media.as_mut() else {
            return;
        };
        if session.generation != generation {
            return;
        }
        let Some(player) = session.player.as_ref() else {
            return;
        };
        if player.snapshot().state == media_rs::PlaybackState::Playing {
            player.pause();
            session.state = media_rs::PlaybackState::Paused;
        } else {
            player.play();
            session.state = media_rs::PlaybackState::Playing;
        }
        cx.notify();
    }

    fn spawn_code_media_poll(
        &mut self,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let mut interval = Duration::from_millis(16);
            loop {
                cx.background_executor().timer(interval).await;
                let state = this.update_in(cx, |this, window, cx| {
                    let Some(session) = this.code.media.as_mut() else {
                        return (false, false);
                    };
                    if session.generation != generation {
                        return (false, false);
                    }
                    let Some(player) = session.player.as_ref() else {
                        return (false, false);
                    };
                    let snapshot = player.snapshot();
                    let mut changed = false;
                    if session.state != snapshot.state
                        || (session.position - snapshot.position).abs() >= 0.001
                        || session.error != snapshot.error
                        || session.muted != snapshot.muted
                        || (session.volume - snapshot.volume).abs() >= 0.001
                    {
                        session.state = snapshot.state;
                        if !session.seek_dragging {
                            session.position = snapshot.position;
                        }
                        session.error = snapshot.error.clone();
                        session.muted = snapshot.muted;
                        session.volume = snapshot.volume;
                        changed = true;
                    }
                    if session.duration <= 0.0 && snapshot.duration > 0.0 {
                        session.duration = snapshot.duration;
                        changed = true;
                    }
                    if snapshot.frame_serial != session.frame_serial
                        && let Some((serial, frame)) = player.latest_frame(session.frame_serial)
                    {
                        if let Some(image) = code_media_render_image(&frame) {
                            session.image = Some(image);
                        }
                        session.frame_serial = serial;
                        changed = true;
                    }
                    if !session.seek_dragging && session.duration > 0.0 {
                        let fraction = (session.position / session.duration).clamp(0.0, 1.0) as f32;
                        let current = session.seek_slider.read(cx).value().end();
                        if (current - fraction).abs() > 0.002 {
                            session.seek_slider.update(cx, |state, cx| {
                                state.set_value(fraction, window, cx);
                            });
                            changed = true;
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                    (true, session.state == media_rs::PlaybackState::Playing)
                });
                match state {
                    Ok((true, playing)) => {
                        interval = if playing {
                            Duration::from_millis(16)
                        } else {
                            Duration::from_millis(40)
                        };
                    }
                    _ => break,
                }
            }
        })
        .detach();
    }

    fn on_code_media_seek_event(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        let Some(session) = self.code.media.as_mut() else {
            return;
        };
        match event {
            SliderEvent::Change(value) => {
                session.seek_dragging = true;
                if session.duration > 0.0 {
                    session.position = (value.end().clamp(0.0, 1.0) as f64 * session.duration)
                        .min(session.duration);
                }
                cx.notify();
            }
            SliderEvent::Release(value) => {
                session.seek_dragging = false;
                if session.duration > 0.0 {
                    let position = (value.end().clamp(0.0, 1.0) as f64 * session.duration)
                        .min(session.duration);
                    session.position = position;
                    if let Some(player) = &session.player {
                        player.seek(position);
                        if session.state == media_rs::PlaybackState::Ended {
                            session.state = media_rs::PlaybackState::Paused;
                        }
                    }
                }
                cx.notify();
            }
        }
    }

    fn on_code_media_volume_event(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        let value = match event {
            SliderEvent::Change(value) | SliderEvent::Release(value) => value.end(),
        };
        self.set_code_media_volume(value, cx);
    }

    fn set_code_media_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        let Some(session) = self.code.media.as_mut() else {
            return;
        };
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let changed = (session.volume - volume).abs() > 0.0005;
        session.volume = volume;
        if changed && volume > 0.0 && session.muted {
            session.muted = false;
            if let Some(player) = &session.player {
                player.set_muted(false);
            }
        }
        if let Some(player) = &session.player {
            player.set_volume(volume);
        }
        cx.notify();
    }

    pub(crate) fn toggle_code_media_mute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.code.media.as_mut() else {
            return;
        };
        let effective_muted = session.muted || session.volume <= 0.001;
        session.muted = !effective_muted;
        if !session.muted && session.volume <= 0.001 {
            session.volume = 0.8;
            session.volume_slider.update(cx, |state, cx| {
                state.set_value(0.8, window, cx);
            });
        }
        if let Some(player) = &session.player {
            player.set_muted(session.muted);
            player.set_volume(session.volume);
        }
        cx.notify();
    }
}

/// ffmpeg 输出 BGRA；GPUI 的 `RenderImage` 也按 BGRA 上传（gpui-pre 解码
/// 静态图片时会把 RGBA 交换成 BGRA）。`RgbaImage` 这里只是四字节像素容器。
pub(crate) fn code_media_render_image(frame: &media_rs::VideoFrame) -> Option<Arc<RenderImage>> {
    let buffer = image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels.clone())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}
