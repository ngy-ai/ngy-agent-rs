//! 原生音频 / 视频播放器界面（ADR-184）。
//!
//! 音频页签上方是文件与音频信息，下方是原生播放器；视频页签是紧凑信息头 +
//! 原生画面舞台 + 同一套播放器控制条。画面来自 ffmpeg 解码的 BGRA 帧，经
//! GPUI 的 `RenderImage` 直接绘制，不创建 WebView 子窗口。

mod audio;
mod controls;
mod info;

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::{ObjectFit, StyledImage as _, img};

use crate::*;

use controls::video_summary;

#[cfg(test)]
pub(crate) use info::{code_media_info_tabs, code_media_info_title_key};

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
            .child(self.code_video_info_button(cx, session))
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
}

use controls::{code_media_error_box, code_media_error_text};
