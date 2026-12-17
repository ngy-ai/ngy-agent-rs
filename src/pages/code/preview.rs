//! 文件列里的非文本内容：图片预览、原生音视频播放器与二进制文件信息卡。
//!
//! 图片直接渲染；音频 / 视频走 `media-rs` 解码与 GPUI 原生控件（ADR-184），
//! 不再创建 WebView 子窗口。二进制 / 非 UTF-8 文件不把字节有损解码成乱码，
//! 改为文件信息与无法在文本编辑器显示的提示（ADR-201）。

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::{ObjectFit, StyledImage as _, img};

use super::file_kind::code_binary_facts;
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
        self.code_image_frame(theme, tab, "code-image-stage", stage)
    }

    /// SVG 的图片查看器按编辑器缓冲区里的当前文本渲染，未保存的修改也能立刻
    /// 在图片视图里看到；文件读不回来时仍由 `with_fallback` 给出错误文案。
    pub(crate) fn code_svg_image_view(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        editor: &Entity<EditorState>,
    ) -> AnyElement {
        let svg = editor.read(cx).value().to_string();
        let image = Arc::new(gpui_kit::Image::from_bytes(
            ImageFormat::Svg,
            svg.into_bytes(),
        ));
        let color = theme.red;
        let lang = self.lang;
        let stage = img(image)
            .w_full()
            .h_full()
            .object_fit(ObjectFit::Contain)
            .with_fallback(move || {
                div()
                    .text_xs()
                    .text_color(color)
                    .child(tr(lang, "codeFileOpenFailed"))
                    .into_any_element()
            })
            .into_any_element();
        self.code_image_frame(theme, tab, "code-svg-image-stage", stage)
    }

    fn code_image_frame(
        &self,
        theme: &Theme,
        tab: &CodeTab,
        stage_id: &'static str,
        stage: AnyElement,
    ) -> AnyElement {
        v_flex()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .child(
                div()
                    .id(stage_id)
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

    /// 二进制 / 非 UTF-8 文件：文件信息、说明与两个真实可用的出口（ADR-201）。
    /// 不复用编辑器，也不会出现乱码或被保存写回。
    pub(crate) fn code_binary_view(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
    ) -> AnyElement {
        let lang = self.lang;
        let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
        let open_target = cx.weak_entity();
        let open_path = tab.path.clone();
        let open_button = action_button(theme, tr(lang, "codeBinaryOpenSystem"), false)
            .id("code-binary-open-system")
            .click(theme, move |_, _, app| {
                let target = open_target.clone();
                let path = open_path.clone();
                let _ = target.update(app, |this, cx| {
                    let Some(root) = this.code.root.clone() else {
                        return;
                    };
                    match code_open_default(&root, &path) {
                        Ok(()) => {
                            this.code.file_error = None;
                        }
                        Err(error) => {
                            eprintln!(
                                "[code] open binary {path} with system app failed: {}",
                                error.detail
                            );
                            this.code.file_error = Some(error.detail);
                        }
                    }
                    cx.notify();
                });
            });
        let reveal_target = cx.weak_entity();
        let reveal_path = tab.path.clone();
        let reveal_button = action_button(theme, tr(lang, "codeMenuRevealSystem"), false)
            .id("code-binary-reveal")
            .click(theme, move |_, _, app| {
                let target = reveal_target.clone();
                let path = reveal_path.clone();
                let _ = target.update(app, |this, cx| {
                    this.reveal_code_path(&path);
                    cx.notify();
                });
            });
        let mut facts = v_flex().w_full().gap_3();
        for (key, value) in code_binary_facts(&tab.path, tab.size) {
            facts = facts.child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, key)),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.))
                            .text_sm()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(value),
                    ),
            );
        }
        v_flex()
            .id("code-binary-view")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .overflow_y_scroll()
            .p_4()
            .items_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(560.))
                    .gap_4()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::FileText)
                                    .size(px(18.))
                                    .flex_shrink_0()
                                    .text_color(theme.muted_foreground),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(name),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .p_3()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.muted)
                            .text_sm()
                            .whitespace_normal()
                            .child(tr(lang, "codeBinaryUnsupported")),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child(tr(lang, "codeBinaryInfoTitle")),
                            )
                            .child(facts),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap_2()
                            .child(open_button)
                            .child(reveal_button),
                    ),
            )
            .into_any_element()
    }
}
