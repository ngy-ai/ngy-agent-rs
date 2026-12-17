//! 播放器控制条与媒体页签共用的展示辅助。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::slider::Slider;
use media_rs::{PlaybackState, format_duration, format_fps};

use crate::*;

impl Shell {
    pub(super) fn code_media_controls(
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

pub(super) fn session_subtitle(tab: &CodeTab, session: &CodeMediaSession) -> String {
    if let Some(metadata) = &session.metadata {
        let format = metadata.format_label();
        if !format.is_empty() {
            return format;
        }
    }
    code_mime_for_path(&tab.path).to_string()
}

pub(super) fn video_summary(lang: Lang, session: &CodeMediaSession) -> String {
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

pub(super) fn code_media_error_text(lang: Lang, session: &CodeMediaSession) -> Option<String> {
    if session.unsupported {
        return Some(tr(lang, "codeMediaNoPlayableStream").to_string());
    }
    session
        .error
        .as_ref()
        .map(|error| format!("{}: {error}", tr(lang, "codeMediaDecodeFailed")))
}

pub(super) fn code_media_error_box(theme: &Theme, message: String) -> AnyElement {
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
