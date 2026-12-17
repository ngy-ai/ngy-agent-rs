//! 文件列里的非文本内容：图片预览、音视频播放入口、被拒绝文件的文件信息卡。
//!
//! 源页面用 `<img>` / `<audio>` / `<video>` 内嵌预览；gpui 有图片元素，没有
//! 音视频解码管线，所以图片直接渲染，音视频走 ffmpeg 备源 + WebView2 内嵌
//! 播放器（ADR-175）。准备期间这张卡片显示探测 / 转码进度。

use gpui_kit::{ObjectFit, StyledImage as _, img};

use crate::*;

use super::MediaPreparePhase;

impl Shell {
    /// 媒体页签的主体：图片自己显示，音频 / 视频交给播放器控制流——没准备好
    /// 时是带进度的文件卡片，准备好后是内嵌的 WebView2 播放器。
    pub(crate) fn code_media_view(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        kind: CodeMediaKind,
    ) -> AnyElement {
        match kind {
            CodeMediaKind::Image => self.code_image_view(theme, tab),
            CodeMediaKind::Audio | CodeMediaKind::Video => {
                self.code_media_player_body(cx, theme, tab)
            }
        }
    }

    /// 图片：一张按比例缩放进文件列的图层，下方一行文件事实条。
    fn code_image_view(&self, theme: &Theme, tab: &CodeTab) -> AnyElement {
        let lang = self.lang;
        let stage: AnyElement = match &self.code.root {
            Some(root) => {
                let color = theme.red;
                let fallback_lang = lang;
                // 工作区外页签的路径本来就是绝对路径（ADR-181），不再拼工作区根。
                let image_path = if code_path_is_outside(&tab.path) {
                    PathBuf::from(&tab.path)
                } else {
                    root.join(&tab.path)
                };
                img(image_path)
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Contain)
                    .with_fallback(move || {
                        div()
                            .text_xs()
                            .text_color(color)
                            .child(tr(fallback_lang, "codeFileOpenFailed"))
                            .into_any_element()
                    })
                    .into_any_element()
            }
            None => div()
                .text_xs()
                .text_color(theme.red)
                .child(tr(lang, "codeFileOpenFailed"))
                .into_any_element(),
        };
        v_flex()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .child(
                div()
                    .id("code-image-stage")
                    .flex_1()
                    .min_h(px(0.))
                    .min_w(px(0.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_2()
                    .child(stage),
            )
            .child(self.code_file_info_strip(theme, tab))
            .into_any_element()
    }

    /// 音频 / 视频卡片：文件事实、准备进度与两枚按钮——在文件管理器中显示、
    /// 播放（ffmpeg 备好后内嵌播放）。播放器就绪时这张卡片让位给子窗口。
    pub(crate) fn code_player_card(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
    ) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let reveal_target = weak.clone();
        let play_target = weak;
        let reveal_path = tab.path.clone();
        let play_path = tab.path.clone();
        let name = tab
            .path
            .rsplit('/')
            .next()
            .unwrap_or(&tab.path)
            .to_string();
        let reveal_button = action_button(theme, tr(lang, "codeMenuRevealSystem"), false)
            .id("code-media-reveal")
            .click(theme, move |_, _, app| {
                let target = reveal_target.clone();
                let path = reveal_path.clone();
                let _ = target.update(app, |this, cx| {
                    this.reveal_code_path(&path);
                    cx.notify();
                });
            });
        let play_button = action_button(theme, tr(lang, "codeMediaPlay"), false)
            .id("code-media-play")
            .click(theme, move |_, window, app| {
                let target = play_target.clone();
                let path = play_path.clone();
                let _ = target.update(app, |this, cx| {
                    this.play_code_media(&path, window, cx);
                });
            });
        let prepare = self
            .code
            .media_prepare
            .as_ref()
            .filter(|state| state.path == tab.path)
            .cloned();
        let mut card = v_flex()
            .w_full()
            .max_w(px(380.))
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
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
                    .child(code_mime_for_path(&tab.path)),
            )
            .child(self.code_file_facts(theme, tab));
        if let Some(state) = prepare {
            let (label, detail): (&str, Option<String>) = match state.phase {
                MediaPreparePhase::Probing => (tr(lang, "codeMediaProbing"), None),
                MediaPreparePhase::Preparing => (
                    tr(lang, "codeMediaPreparing"),
                    Some(tr(lang, "codeMediaPreparingHint").to_string()),
                ),
                MediaPreparePhase::Failed => (
                    tr(lang, "codeMediaPrepareFailed"),
                    state.error.clone(),
                ),
                MediaPreparePhase::Ready => (tr(lang, "codeLoading"), None),
            };
            card = card.child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            );
            if matches!(
                state.phase,
                MediaPreparePhase::Probing | MediaPreparePhase::Preparing
            ) {
                let percent = if state.phase == MediaPreparePhase::Probing {
                    5.
                } else {
                    state.progress
                };
                card = card.child(
                    div()
                        .h(px(6.))
                        .w_full()
                        .rounded_full()
                        .bg(theme.border)
                        .child(
                            div()
                                .h_full()
                                .w(px((percent.clamp(0., 100.) * 3.8) as f32))
                                .max_w_full()
                                .rounded_full()
                                .bg(theme.accent),
                        ),
                );
            }
            if let Some(detail) = detail {
                card = card.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(detail),
                );
            }
        }
        v_flex()
            .id("code-player-card-wrap")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .items_center()
            .justify_center()
            .p_3()
            .child(card.child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(reveal_button)
                    .child(play_button),
            ))
            .into_any_element()
    }

    /// 编辑区拒绝打开的页签：原因与提示在上，文件事实上中下，底部一枚
    /// 「在文件资源管理器中打开」（源 `BlockedPreview`）。
    pub(crate) fn code_blocked_view(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        reason: CodeBlockedReason,
    ) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let reveal_target = weak;
        let reveal_path = tab.path.clone();
        let title = match reason {
            CodeBlockedReason::Binary => tr(lang, "codeBlockedBinary"),
            CodeBlockedReason::TooLarge => tr(lang, "codeBlockedTooLarge"),
        };
        let reveal_button = action_button(theme, tr(lang, "codeMenuRevealSystem"), false)
            .id("code-blocked-reveal")
            .click(theme, move |_, _, app| {
                let target = reveal_target.clone();
                let path = reveal_path.clone();
                let _ = target.update(app, |this, cx| {
                    this.reveal_code_path(&path);
                    cx.notify();
                });
            });
        v_flex()
            .id("code-blocked")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .p_3()
            .gap_3()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.danger)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.red)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "codeBlockedHint")),
                    ),
            )
            .child(self.code_file_facts(theme, tab))
            .child(h_flex().child(reveal_button))
            .into_any_element()
    }

    /// 媒体 / 被拒绝页签共享的三行文件事实：路径、字节数、类型。
    fn code_file_facts(&self, theme: &Theme, tab: &CodeTab) -> AnyElement {
        let lang = self.lang;
        let mut facts = v_flex().w_full().gap_2();
        for (key, value) in [
            ("codeMediaInfoPath", tab.path.clone()),
            ("codeMediaInfoBytes", code_format_bytes(tab.size)),
            (
                "codeBlockedType",
                code_mime_for_path(&tab.path).to_string(),
            ),
        ] {
            facts = facts.child(fact(theme, tr(lang, key), value));
        }
        facts.into_any_element()
    }

    /// 图片预览底部的一行摘要：路径在左，类型与字节数在右。
    fn code_file_info_strip(&self, theme: &Theme, tab: &CodeTab) -> AnyElement {
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .border_t_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(tab.path.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .child(format!(
                        "{} \u{00b7} {}",
                        code_mime_for_path(&tab.path),
                        code_format_bytes(tab.size)
                    )),
            )
            .into_any_element()
    }
}
