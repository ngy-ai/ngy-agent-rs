//! 原生音频 / 视频播放器界面（ADR-184）。
//!
//! 音频页签上方是文件与音频信息，下方是原生播放器；视频页签是紧凑信息头 +
//! 原生画面舞台 + 同一套播放器控制条。画面来自 ffmpeg 解码的 BGRA 帧，经
//! GPUI 的 `RenderImage` 直接绘制，不创建 WebView 子窗口。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::slider::Slider;
use gpui_kit::{ObjectFit, StyledImage as _, img};
use media_rs::{
    PlaybackState, format_bitrate, format_channels, format_duration, format_fps, format_sample_rate,
};

use crate::*;

impl Shell {
    pub(crate) fn code_audio_view(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        session: &CodeMediaSession,
    ) -> AnyElement {
        v_flex()
            .id("code-audio-view")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .child(self.code_audio_info_panel(cx, theme, tab, session))
            .child(self.code_media_controls(cx, theme, session))
            .into_any_element()
    }

    pub(crate) fn code_video_view(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        session: &CodeMediaSession,
    ) -> AnyElement {
        let mut view = v_flex()
            .id("code-video-view")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .child(self.code_video_header(cx, theme, tab, session));
        if let Some(error) = code_media_error_text(self.lang, session) {
            view = view.child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .px_3()
                    .py_2()
                    .child(code_media_error_box(theme, error)),
            );
        }
        view.child(self.code_video_stage(theme, tab, session))
            .child(self.code_media_controls(cx, theme, session))
            .into_any_element()
    }

    fn code_audio_info_panel(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        session: &CodeMediaSession,
    ) -> AnyElement {
        let lang = self.lang;
        let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
        let mut facts: Vec<(&'static str, String)> = Vec::new();
        if let Some(metadata) = &session.metadata {
            if metadata.duration > 0.0 {
                facts.push(("codeMediaInfoDuration", format_duration(metadata.duration)));
            }
            let format = metadata.format_label();
            if !format.is_empty() {
                facts.push(("codeMediaInfoFormat", format));
            }
            if let Some(audio) = &metadata.audio {
                let codec = if audio.codec_long.trim().is_empty() {
                    audio.codec.clone()
                } else {
                    audio.codec_long.clone()
                };
                if !codec.is_empty() {
                    facts.push(("codeMediaInfoCodec", codec));
                }
                if let Some(rate) = format_bitrate(metadata.bit_rate.or(audio.bit_rate)) {
                    facts.push(("codeMediaInfoBitrate", rate));
                }
                if let Some(rate) = format_sample_rate(audio.sample_rate) {
                    facts.push(("codeMediaInfoSampleRate", rate));
                }
                if let Some(channels) = format_channels(audio.channels, &audio.channel_layout) {
                    facts.push(("codeMediaInfoChannels", channels));
                }
                if let Some(bits) = audio.bits_per_sample {
                    facts.push(("codeMediaInfoBitDepth", format!("{bits} bit")));
                }
            }
            let tags = &metadata.tags;
            for (key, value) in [
                ("codeMediaInfoTitle", &tags.title),
                ("codeMediaInfoArtist", &tags.artist),
                ("codeMediaInfoAlbum", &tags.album),
                ("codeMediaInfoAlbumArtist", &tags.album_artist),
                ("codeMediaInfoGenre", &tags.genre),
                ("codeMediaInfoYear", &tags.year),
                ("codeMediaInfoTrack", &tags.track),
                ("codeMediaInfoComment", &tags.comment),
            ] {
                if let Some(value) = value
                    && !value.trim().is_empty()
                {
                    facts.push((key, value.clone()));
                }
            }
        }
        let bytes = if tab.size > 0 {
            tab.size
        } else {
            session
                .metadata
                .as_ref()
                .map(|metadata| metadata.file_size)
                .unwrap_or(0)
        };
        facts.push(("codeMediaInfoBytes", code_format_bytes(bytes)));
        facts.push(("codeBlockedType", code_mime_for_path(&tab.path).to_string()));

        let mut grid = h_flex().w_full().flex_wrap().gap_x_6().gap_y_3();
        for (key, value) in facts {
            grid = grid.child(
                v_flex()
                    .min_w(px(118.))
                    .max_w(px(320.))
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, key)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(value),
                    ),
            );
        }

        let mut panel = v_flex()
            .id("code-audio-info")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .overflow_y_scroll()
            .p_4()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_3()
                    .child(
                        Icon::new(IconName::Music)
                            .size(px(22.))
                            .text_color(theme.primary),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(session_subtitle(tab, session)),
                            ),
                    )
                    .child(self.code_media_reveal_button(cx, tab)),
            )
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeAudioInfoTitle")),
            );

        if session.phase == CodeMediaPhase::Loading {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeMediaProbing")),
            );
        }
        if let Some(error) = code_media_error_text(self.lang, session) {
            panel = panel.child(code_media_error_box(theme, error));
        }

        panel
            .child(grid)
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "codeMediaInfoPath")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(tab.path.clone()),
                    ),
            )
            .into_any_element()
    }

    fn code_video_header(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        session: &CodeMediaSession,
    ) -> AnyElement {
        let lang = self.lang;
        let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
        h_flex()
            .id("code-video-header")
            .flex_shrink_0()
            .w_full()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                Icon::new(IconName::Film)
                    .size(px(16.))
                    .text_color(theme.primary),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(name),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(video_summary(lang, session)),
                    ),
            )
            .child(self.code_media_reveal_button(cx, tab))
            .into_any_element()
    }

    fn code_video_stage(
        &self,
        theme: &Theme,
        tab: &CodeTab,
        session: &CodeMediaSession,
    ) -> AnyElement {
        let lang = self.lang;
        let stage = div()
            .id("code-video-stage")
            .relative()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .overflow_hidden()
            .bg(theme.muted)
            .flex()
            .items_center()
            .justify_center();

        let stage = if let Some(image) = &session.image {
            stage.child(
                img(image.clone())
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Contain),
            )
        } else {
            let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
            let hint = if session.phase == CodeMediaPhase::Loading {
                tr(lang, "codeMediaProbing").to_string()
            } else if session.unsupported || session.error.is_some() {
                String::new()
            } else {
                tr(lang, "codeMediaPlay").to_string()
            };
            let mut placeholder = v_flex()
                .items_center()
                .gap_2()
                .px_4()
                .child(
                    Icon::new(IconName::Film)
                        .size(px(40.))
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(name),
                );
            if !hint.is_empty() {
                placeholder = placeholder.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(hint),
                );
            }
            stage.child(placeholder)
        };
        stage.into_any_element()
    }

    fn code_media_reveal_button(&self, cx: &mut Context<Self>, tab: &CodeTab) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let path = tab.path.clone();
        Button::new("code-media-reveal")
            .ghost()
            .small()
            .icon(IconName::ExternalLink)
            .tooltip(tr(lang, "codeMenuRevealSystem"))
            .on_click(move |_, _, app| {
                let target = weak.clone();
                let path = path.clone();
                let _ = target.update(app, |this, cx| {
                    this.reveal_code_path(&path);
                    cx.notify();
                });
            })
            .into_any_element()
    }

    fn code_media_controls(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        session: &CodeMediaSession,
    ) -> AnyElement {
        let lang = self.lang;
        let duration = session.duration.max(0.0);
        let position = if duration > 0.0 {
            session.position.clamp(0.0, duration)
        } else {
            session.position.max(0.0)
        };
        let ready = session.phase == CodeMediaPhase::Ready && !session.unsupported;
        let playing = session.state == PlaybackState::Playing;
        let can_seek = ready && duration > 0.0;
        let has_audio = session.has_audio();
        let effective_muted = session.muted || session.volume <= 0.0;
        let weak = cx.weak_entity();
        let play_target = weak.clone();
        let mute_target = weak;

        let play_button = Button::new("code-media-play")
            .small()
            .icon(if playing {
                IconName::Pause
            } else {
                IconName::Play
            })
            .label(tr(
                lang,
                if playing {
                    "codeMediaPause"
                } else {
                    "codeMediaPlay"
                },
            ))
            .disabled(!ready)
            .on_click(move |_, window, app| {
                let target = play_target.clone();
                let _ = target.update(app, |this, cx| {
                    this.toggle_code_media_play(window, cx);
                });
            });

        let mut row = h_flex().w_full().items_center().gap_2().child(play_button);
        if has_audio {
            row = row.child(
                Button::new("code-media-mute")
                    .ghost()
                    .small()
                    .icon(if effective_muted {
                        IconName::VolumeX
                    } else {
                        IconName::Volume2
                    })
                    .tooltip(tr(
                        lang,
                        if effective_muted {
                            "codeMediaUnmute"
                        } else {
                            "codeMediaMute"
                        },
                    ))
                    .on_click(move |_, window, app| {
                        let target = mute_target.clone();
                        let _ = target.update(app, |this, cx| {
                            this.toggle_code_media_mute(window, cx);
                        });
                    }),
            );
            row = row.child(
                Slider::new(&session.volume_slider)
                    .w(px(84.))
                    .accessibility_label(tr(lang, "codeMediaVolume")),
            );
        }

        v_flex()
            .id("code-media-controls")
            .flex_shrink_0()
            .w_full()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format_duration(position)),
                    )
                    .child(
                        Slider::new(&session.seek_slider)
                            .flex_1()
                            .min_w(px(0.))
                            .disabled(!can_seek)
                            .accessibility_label(tr(lang, "codeMediaSeek")),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format_duration(duration)),
                    ),
            )
            .child(row)
            .into_any_element()
    }
}

fn session_subtitle(tab: &CodeTab, session: &CodeMediaSession) -> String {
    if let Some(metadata) = &session.metadata {
        let format = metadata.format_label();
        if !format.is_empty() {
            return format;
        }
    }
    code_mime_for_path(&tab.path).to_string()
}

fn video_summary(lang: Lang, session: &CodeMediaSession) -> String {
    let Some(metadata) = &session.metadata else {
        return tr(lang, "codeMediaProbing").to_string();
    };
    let Some(video) = &metadata.video else {
        return metadata.format_label();
    };
    let (width, height) = video.display_size();
    let mut parts = vec![format!("{width}×{height}")];
    if !video.codec.is_empty() {
        parts.push(video.codec.to_ascii_uppercase());
    }
    if let Some(fps) = format_fps(video.fps) {
        parts.push(fps);
    }
    if metadata.duration > 0.0 {
        parts.push(format_duration(metadata.duration));
    }
    parts.join(" · ")
}

fn code_media_error_text(lang: Lang, session: &CodeMediaSession) -> Option<String> {
    if session.unsupported {
        return Some(tr(lang, "codeMediaNoPlayableStream").to_string());
    }
    session
        .error
        .as_ref()
        .map(|error| format!("{}: {error}", tr(lang, "codeMediaDecodeFailed")))
}

fn code_media_error_box(theme: &Theme, message: String) -> AnyElement {
    div()
        .w_full()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.danger)
        .text_xs()
        .text_color(theme.red)
        .child(message)
        .into_any_element()
}
