//! 文件列里的非文本内容：图片预览、原生音视频播放器、被拒绝文件的文件信息卡。
//!
//! 图片直接渲染；音频 / 视频走 `media-rs` 解码与 GPUI 原生控件（ADR-184），
//! 不再创建 WebView 子窗口。元数据探测期间显示文件标题与「正在检查文件…」。

use gpui_kit::{ObjectFit, StyledImage as _, img};

use crate::*;

impl Shell {
    /// 媒体页签的主体：图片直接显示；音频 / 视频显示原生信息区与播放器。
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
                self.code_media_session_view(cx, theme, tab)
            }
        }
    }

    fn code_media_session_view(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
    ) -> AnyElement {
        let Some(session) = self
            .code
            .media
            .as_ref()
            .filter(|session| session.path == tab.path)
        else {
            let lang = self.lang;
            let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
            return v_flex()
                .flex_1()
                .min_h(px(0.))
                .min_w(px(0.))
                .w_full()
                .items_center()
                .justify_center()
                .gap_2()
                .p_3()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "codeMediaProbing")),
                )
                .into_any_element();
        };
        match session.effective_kind() {
            CodeMediaKind::Video => self.code_video_view(cx, theme, tab, session),
            _ => self.code_audio_view(cx, theme, tab, session),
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
            ("codeBlockedType", code_mime_for_path(&tab.path).to_string()),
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
            .child(div().flex_shrink_0().whitespace_nowrap().child(format!(
                "{} \u{00b7} {}",
                code_mime_for_path(&tab.path),
                code_format_bytes(tab.size)
            )))
            .into_any_element()
    }
}
