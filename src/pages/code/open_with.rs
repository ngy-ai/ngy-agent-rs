//! 编辑区面包屑右端的「打开方式」：每个文本页签记住自己当前的读法，并按文件
//! 类型列出真实可用的方式（ADR-199）。
//!
//! - HTML：文本编辑器、HTML 预览；
//! - Markdown：文本编辑器、MD 预览、MD 混合（左侧编辑器、右侧预览）；
//! - SVG：文本编辑器、图片查看器。
//!
//! 菜单沿用 gpui-kit 的 `PopupMenu`，当前方式带勾选；HTML 另有一条分隔后的
//! 「在新标签页中打开预览」，把原来页签条右端的浏览器预览入口也收进这里。
//! 打开方式保存在 `CodeTab` 上，切到别的页签再回来不会丢，也不会把同一份
//! 文件重新读一遍、冲掉编辑器撤销栈。

use super::file_kind::code_is_svg_path;
use super::{code_preview_kind_for_path, CodePreviewKind, CodeTab, CodeTabContent};
use crate::*;
use gpui_kit::component::Sizable as _;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CodeOpenMode {
    #[default]
    Text,
    HtmlPreview,
    MarkdownPreview,
    MarkdownSplit,
    ImageViewer,
}

impl CodeOpenMode {
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            CodeOpenMode::Text => "codeTabOpenWithText",
            CodeOpenMode::HtmlPreview => "codeOpenWithHtmlPreview",
            CodeOpenMode::MarkdownPreview => "codeOpenWithMarkdownPreview",
            CodeOpenMode::MarkdownSplit => "codeOpenWithMarkdownSplit",
            CodeOpenMode::ImageViewer => "codeTabOpenWithImage",
        }
    }

    /// 整块预览的文档种类；MD 混合与图片查看器不算整块文档预览。
    pub(crate) fn preview_kind(self) -> Option<CodePreviewKind> {
        match self {
            CodeOpenMode::HtmlPreview => Some(CodePreviewKind::Html),
            CodeOpenMode::MarkdownPreview => Some(CodePreviewKind::Markdown),
            _ => None,
        }
    }
}

const TEXT_ONLY: [CodeOpenMode; 1] = [CodeOpenMode::Text];
const HTML_MODES: [CodeOpenMode; 2] = [CodeOpenMode::Text, CodeOpenMode::HtmlPreview];
const MARKDOWN_MODES: [CodeOpenMode; 3] = [
    CodeOpenMode::Text,
    CodeOpenMode::MarkdownPreview,
    CodeOpenMode::MarkdownSplit,
];
const SVG_MODES: [CodeOpenMode; 2] = [CodeOpenMode::Text, CodeOpenMode::ImageViewer];

/// 一个文件在「打开方式」里真实可用的方式；顺序就是菜单顺序。
pub(crate) fn code_open_modes_for_path(path: &str) -> &'static [CodeOpenMode] {
    match code_preview_kind_for_path(path) {
        Some(CodePreviewKind::Html) => &HTML_MODES,
        Some(CodePreviewKind::Markdown) => &MARKDOWN_MODES,
        None if code_is_svg_path(path) => &SVG_MODES,
        None => &TEXT_ONLY,
    }
}

pub(crate) fn code_open_mode_available(path: &str, mode: CodeOpenMode) -> bool {
    code_open_modes_for_path(path).contains(&mode)
}

/// 从预览里点相对链接跳到另一份文档时，沿用源 `navigatePreview`：目标能预览
/// 就继续用预览读，否则按默认文本方式打开。
pub(crate) fn code_default_preview_mode(path: &str) -> Option<CodeOpenMode> {
    match code_preview_kind_for_path(path) {
        Some(CodePreviewKind::Html) => Some(CodeOpenMode::HtmlPreview),
        Some(CodePreviewKind::Markdown) => Some(CodeOpenMode::MarkdownPreview),
        None => None,
    }
}

impl Shell {
    /// 面包屑右端的打开方式下拉。只有文本页签且确有多种读法时才出现；
    /// 其余文件继续显示原来的语言模式。
    pub(crate) fn code_open_with_control(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = self.active_tab_ref()?;
        if !matches!(tab.content, CodeTabContent::Text { .. }) {
            return None;
        }
        let modes = code_open_modes_for_path(&tab.path);
        if modes.len() <= 1 {
            return None;
        }
        let lang = self.lang;
        let current = tab.open_mode;
        let path = tab.path.clone();
        let label = tr(lang, current.label_key()).to_string();
        let tooltip = tr(lang, "codeOpenWith").to_string();
        let weak = cx.weak_entity();
        let menu_target = weak.clone();
        let menu_path = path.clone();
        let browser_preview = code_preview_kind_for_path(&path) == Some(CodePreviewKind::Html);
        let browser_target = weak.clone();
        let browser_path = path;
        let menu_open_target = cx.weak_entity();

        Some(
            Button::new("code-open-with")
                .ghost()
                .xsmall()
                .compact()
                .text_xs()
                .label(label)
                .dropdown_caret(true)
                .tooltip(tooltip)
                .accessibility_label(tr(lang, "codeOpenWith").to_string())
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    let mut menu = menu
                        .min_w(px(208.))
                        .accessibility_label(tr(lang, "codeOpenWith").to_string());
                    for mode in modes.iter().copied() {
                        let target = menu_target.clone();
                        let item_path = menu_path.clone();
                        menu = menu.item(
                            PopupMenuItem::new(tr(lang, mode.label_key()).to_string())
                                .checked(mode == current)
                                .on_click(move |_, window, cx| {
                                    let target = target.clone();
                                    let item_path = item_path.clone();
                                    let _ = target.update(cx, |this, cx| {
                                        this.set_code_open_mode(&item_path, mode, window, cx);
                                    });
                                }),
                        );
                    }
                    if browser_preview {
                        let target = browser_target.clone();
                        let item_path = browser_path.clone();
                        menu = menu.separator().item(
                            PopupMenuItem::new(tr(lang, "codeEditorPreviewTab").to_string())
                                .on_click(move |_, _, cx| {
                                    let target = target.clone();
                                    let item_path = item_path.clone();
                                    let _ = target.update(cx, |this, cx| {
                                        this.open_code_html_preview_tab(&item_path, cx);
                                    });
                                }),
                        );
                    }
                    menu
                })
                .on_open_change(move |open, _, cx| {
                    let target = menu_open_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        if this.code.open_with_menu_open != *open {
                            this.code.open_with_menu_open = *open;
                            cx.notify();
                        }
                    });
                })
                .into_any_element(),
        )
    }

    /// 切换当前页签的打开方式。SVG 的图片查看器只换渲染方式，文本页签和编辑器
    /// 实体都留着，切回文本编辑器时未保存内容与撤销栈都还在。
    pub(crate) fn set_code_open_mode(
        &mut self,
        path: &str,
        mode: CodeOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !code_open_mode_available(path, mode) {
            return;
        }
        let Some(tab) = self.code.tabs.iter_mut().find(|tab| tab.path == path) else {
            return;
        };
        if !matches!(tab.content, CodeTabContent::Text { .. }) {
            return;
        }
        tab.open_mode = mode;
        self.code.active_tab = Some(path.to_string());
        if mode == CodeOpenMode::HtmlPreview {
            self.ensure_code_html_preview(window, cx);
        }
        cx.notify();
    }

    /// 文本页签的正文：按当前打开方式选编辑器、文档预览、MD 分栏或 SVG 图片。
    pub(crate) fn code_text_body(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        editor: &Entity<EditorState>,
    ) -> AnyElement {
        match tab.open_mode {
            CodeOpenMode::Text => code_editor_widget(tab, editor),
            CodeOpenMode::HtmlPreview | CodeOpenMode::MarkdownPreview => self
                .code_doc_preview_body(cx, theme, tab)
                .unwrap_or_else(|| code_editor_widget(tab, editor)),
            CodeOpenMode::MarkdownSplit => self.code_markdown_split_body(cx, theme, tab, editor),
            CodeOpenMode::ImageViewer => self.code_svg_image_view(cx, theme, tab, editor),
        }
    }

    /// MD 混合：左半边是可编辑的原文，右半边是按当前缓冲区实时重画的 Markdown。
    /// 编辑器订阅 `InputEvent::Change` 后通知 `Shell`，右侧预览随输入更新。
    fn code_markdown_split_body(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        editor: &Entity<EditorState>,
    ) -> AnyElement {
        let text = editor.read(cx).value().to_string();
        h_flex()
            .id("code-markdown-split")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .items_stretch()
            .child(code_editor_widget(tab, editor))
            .child(div().w(px(1.)).h_full().flex_shrink_0().bg(theme.border))
            .child(
                v_flex()
                    .id("code-markdown-split-preview")
                    .flex_1()
                    .min_h(px(0.))
                    .min_w(px(0.))
                    .h_full()
                    .overflow_y_scroll()
                    .p_3()
                    .child(markdown_view(theme, &text, false)),
            )
            .into_any_element()
    }
}

fn code_editor_widget(tab: &CodeTab, editor: &Entity<EditorState>) -> AnyElement {
    div()
        .flex_1()
        .min_h(px(0.))
        .min_w(px(0.))
        .w_full()
        .h_full()
        .child(
            Editor::new(editor)
                .readonly(tab.read_only)
                .w_full()
                .h_full(),
        )
        .into_any_element()
}
