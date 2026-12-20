//! 文件列里的非文本内容：图片预览、原生音视频播放器与二进制文件信息卡。
//!
//! 图片直接渲染；音频 / 视频走 `media-rs` 解码与 GPUI 原生控件（ADR-184），
//! 不再创建 WebView 子窗口。二进制 / 非 UTF-8 文件不把字节有损解码成乱码，
//! 改为文件信息与无法在文本编辑器显示的提示（ADR-201）。

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::{ObjectFit, RenderImage, StyledImage as _, img};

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
            CodeMediaKind::Image => self.code_image_view(cx, theme, tab),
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

    /// 图片：工具栏（适应 / 1:1、左转 / 右转、水平 / 垂直翻转、详细信息、删除）
    /// + 舞台 + 底部事实条（源 `ImagePreview.jsx`，ADR-278）。
    fn code_image_view(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
    ) -> AnyElement {
        let view = self.code.image.as_ref().filter(|view| view.path == tab.path);
        let fit = view.map(|view| view.fit).unwrap_or(true);
        let info_open = view.is_some_and(|view| view.info_open);
        let rendered = view.and_then(|view| view.image.clone());
        let display_size = view.and_then(|view| view.display_size);
        let natural = view.and_then(|view| view.natural);
        let error = view.and_then(|view| view.error.clone());
        let absolute = self.code_media_abs_path(&tab.path);
        let mut root = v_flex()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .child(self.code_image_toolbar(cx, theme, tab, fit, info_open));
        if info_open {
            root = root.child(self.code_image_info(theme, tab, natural));
        }
        root.child(self.code_image_stage(
            theme,
            absolute,
            fit,
            rendered,
            display_size,
            error,
        ))
        .child(self.code_file_info_strip(theme, tab))
        .into_any_element()
    }

    fn code_image_toolbar(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        fit: bool,
        info_open: bool,
    ) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let fit_target = weak.clone();
        let actual_target = weak.clone();
        let left_target = weak.clone();
        let right_target = weak.clone();
        let flip_x_target = weak.clone();
        let flip_y_target = weak.clone();
        let info_target = weak.clone();
        let delete_target = weak;
        let path = tab.path.clone();
        let fit_button = Button::new("code-image-fit")
            .compact()
            .label(tr(lang, "codeMediaFit"))
            .when(fit, |button| button.primary())
            .when(!fit, |button| button.ghost())
            .on_click(move |_, _, cx| {
                let target = fit_target.clone();
                let _ = target.update(cx, |this, cx| this.set_code_image_fit(true, cx));
            });
        let actual_button = Button::new("code-image-actual")
            .compact()
            .label(tr(lang, "codeMediaActual"))
            .when(!fit, |button| button.primary())
            .when(fit, |button| button.ghost())
            .on_click(move |_, _, cx| {
                let target = actual_target.clone();
                let _ = target.update(cx, |this, cx| this.set_code_image_fit(false, cx));
            });
        let rotate_left = Button::new("code-image-rotate-left")
            .ghost()
            .compact()
            .label(tr(lang, "codeMediaRotateLeft"))
            .on_click(move |_, _, cx| {
                let target = left_target.clone();
                let _ = target.update(cx, |this, cx| this.rotate_code_image(false, cx));
            });
        let rotate_right = Button::new("code-image-rotate-right")
            .ghost()
            .compact()
            .label(tr(lang, "codeMediaRotateRight"))
            .on_click(move |_, _, cx| {
                let target = right_target.clone();
                let _ = target.update(cx, |this, cx| this.rotate_code_image(true, cx));
            });
        let flip_horizontal = Button::new("code-image-flip-h")
            .ghost()
            .compact()
            .label(tr(lang, "codeMediaFlipHorizontal"))
            .on_click(move |_, _, cx| {
                let target = flip_x_target.clone();
                let _ = target.update(cx, |this, cx| this.flip_code_image(true, cx));
            });
        let flip_vertical = Button::new("code-image-flip-v")
            .ghost()
            .compact()
            .label(tr(lang, "codeMediaFlipVertical"))
            .on_click(move |_, _, cx| {
                let target = flip_y_target.clone();
                let _ = target.update(cx, |this, cx| this.flip_code_image(false, cx));
            });
        let info_button = Button::new("code-image-info")
            .compact()
            .label(tr(lang, "codeMediaInfo"))
            .when(info_open, |button| button.primary())
            .when(!info_open, |button| button.ghost())
            .on_click(move |_, _, cx| {
                let target = info_target.clone();
                let _ = target.update(cx, |this, cx| this.toggle_code_image_info(cx));
            });
        let delete_button = Button::new("code-image-delete")
            .compact()
            .label(tr(lang, "codeMediaDelete"))
            .danger()
            .on_click(move |_, _, cx| {
                let target = delete_target.clone();
                let path = path.clone();
                let _ = target.update(cx, |this, cx| this.delete_code_image(&path, cx));
            });
        h_flex()
            .id("code-image-toolbar")
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(fit_button)
                    .child(actual_button),
            )
            .child(rotate_left)
            .child(rotate_right)
            .child(flip_horizontal)
            .child(flip_vertical)
            .child(div().flex_1())
            .child(info_button)
            .child(delete_button)
            .into_any_element()
    }

    fn code_image_info(
        &self,
        theme: &Theme,
        tab: &CodeTab,
        natural: Option<(u32, u32)>,
    ) -> AnyElement {
        let lang = self.lang;
        let dimensions = natural
            .map(|(width, height)| format!("{width} × {height}"))
            .unwrap_or_else(|| "—".to_string());
        let bytes = if tab.size > 0 {
            code_format_bytes(tab.size)
        } else {
            "—".to_string()
        };
        let fact = |label: &'static str, value: String| {
            h_flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(div().text_xs().child(value))
        };
        h_flex()
            .id("code-image-info-panel")
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_4()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(fact(tr(lang, "codeMediaInfoPath"), tab.path.clone()))
            .child(fact(tr(lang, "codeMediaInfoSize"), dimensions))
            .child(fact(tr(lang, "codeMediaInfoBytes"), bytes))
            .into_any_element()
    }

    fn code_image_stage(
        &self,
        theme: &Theme,
        absolute: Option<PathBuf>,
        fit: bool,
        rendered: Option<Arc<RenderImage>>,
        display_size: Option<(u32, u32)>,
        error: Option<String>,
    ) -> AnyElement {
        let lang = self.lang;
        if let Some(error) = error {
            return div()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .child(div().text_xs().text_color(theme.red).child(error))
                .into_any_element();
        }
        let contain_stage = |image: AnyElement| {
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
                .child(image)
                .into_any_element()
        };
        if let Some(image) = rendered {
            if fit {
                return contain_stage(
                    img(image)
                        .w_full()
                        .h_full()
                        .object_fit(ObjectFit::Contain)
                        .into_any_element(),
                );
            }
            if let Some((width, height)) = display_size {
                return div()
                    .id("code-image-stage")
                    .flex_1()
                    .min_h(px(0.))
                    .min_w(px(0.))
                    .w_full()
                    .overflow_scroll()
                    .child(
                        div()
                            .w_full()
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .p_2()
                            .child(
                                img(image)
                                    .w(px(width as f32))
                                    .h(px(height as f32))
                                    .flex_shrink_0(),
                            ),
                    )
                    .into_any_element();
            }
        }
        let Some(path) = absolute else {
            return div()
                .text_xs()
                .text_color(theme.red)
                .child(tr(lang, "codeFileOpenFailed"))
                .into_any_element();
        };
        let fallback_color = theme.red;
        let fallback_lang = lang;
        let fallback = move || {
            div()
                .text_xs()
                .text_color(fallback_color)
                .child(tr(fallback_lang, "codeFileOpenFailed"))
                .into_any_element()
        };
        if fit {
            return contain_stage(
                img(path)
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Contain)
                    .with_fallback(fallback)
                    .into_any_element(),
            );
        }
        let Some((width, height)) = display_size else {
            return contain_stage(
                img(path)
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Contain)
                    .with_fallback(fallback)
                    .into_any_element(),
            );
        };
        div()
            .id("code-image-stage")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .overflow_scroll()
            .child(
                div()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_2()
                    .child(
                        img(path)
                            .w(px(width as f32))
                            .h(px(height as f32))
                            .flex_shrink_0()
                            .with_fallback(fallback),
                    ),
            )
            .into_any_element()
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
