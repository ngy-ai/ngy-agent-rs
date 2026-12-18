//! 编辑区面包屑右端的「打开方式」：每个文本页签记住自己当前的读法，并按文件
//! 类型列出真实可用的方式（ADR-199）。
//!
//! - HTML：文本编辑器、HTML 预览、实时预览；
//! - Markdown：文本编辑器、MD 预览、MD 混合（左侧编辑器、右侧预览）；
//! - SVG：文本编辑器、图片查看器。
//!
//! 菜单沿用 gpui-kit 的 `PopupMenu`，当前方式带勾选；HTML 另有一条分隔后的
//! 「在新标签页中打开预览」，把原来页签条右端的浏览器预览入口也收进这里。
//! 菜单底部还能按文件类别设置默认编辑器（ADR-218 / 229），偏好写进 `ui.json`；
//! 侧栏「文件编辑器配置」页读写的是同一份偏好。
//! 打开方式保存在 `CodeTab` 上，切到别的页签再回来不会丢，也不会把同一份
//! 文件重新读一遍、冲掉编辑器撤销栈。

use std::collections::BTreeMap;

use super::file_kind::code_is_svg_path;
use super::{code_preview_kind_for_path, CodePreviewKind, CodeTab, CodeTabContent};
use crate::*;
use gpui_kit::component::Sizable as _;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CodeOpenMode {
    #[default]
    Text,
    HtmlPreview,
    LivePreview,
    MarkdownPreview,
    MarkdownSplit,
    ImageViewer,
}

impl CodeOpenMode {
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            CodeOpenMode::Text => "codeTabOpenWithText",
            CodeOpenMode::HtmlPreview => "codeOpenWithHtmlPreview",
            CodeOpenMode::LivePreview => "codeLivePreview",
            CodeOpenMode::MarkdownPreview => "codeOpenWithMarkdownPreview",
            CodeOpenMode::MarkdownSplit => "codeOpenWithMarkdownSplit",
            CodeOpenMode::ImageViewer => "codeTabOpenWithImage",
        }
    }

    /// 整块预览的文档种类；MD 混合与图片查看器不算整块文档预览。
    pub(crate) fn preview_kind(self) -> Option<CodePreviewKind> {
        match self {
            CodeOpenMode::HtmlPreview | CodeOpenMode::LivePreview => Some(CodePreviewKind::Html),
            CodeOpenMode::MarkdownPreview => Some(CodePreviewKind::Markdown),
            _ => None,
        }
    }

    /// 写进 `ui.json` 的英文词；改变体名不应该读不回用户上次保存的默认值。
    pub(crate) fn saved(self) -> &'static str {
        match self {
            CodeOpenMode::Text => "text",
            CodeOpenMode::HtmlPreview => "html-preview",
            CodeOpenMode::LivePreview => "live-preview",
            CodeOpenMode::MarkdownPreview => "markdown-preview",
            CodeOpenMode::MarkdownSplit => "markdown-split",
            CodeOpenMode::ImageViewer => "image-viewer",
        }
    }

    pub(crate) fn from_saved(text: &str) -> Option<Self> {
        match text {
            "text" => Some(CodeOpenMode::Text),
            "html-preview" => Some(CodeOpenMode::HtmlPreview),
            "live-preview" => Some(CodeOpenMode::LivePreview),
            "markdown-preview" => Some(CodeOpenMode::MarkdownPreview),
            "markdown-split" => Some(CodeOpenMode::MarkdownSplit),
            "image-viewer" => Some(CodeOpenMode::ImageViewer),
            _ => None,
        }
    }
}

/// 可设置默认编辑器的文件类别。同一类别的后缀共用一份默认值，与 VS Code
/// 图 2 的 `*.{...}` 分组相同（ADR-218）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CodeOpenFamily {
    Html,
    Markdown,
    Svg,
}

impl CodeOpenFamily {
    /// 配置页按这一顺序列出所有可设置默认编辑器的文件类别。
    pub(crate) const ALL: [Self; 3] = [Self::Html, Self::Markdown, Self::Svg];

    pub(crate) fn for_path(path: &str) -> Option<Self> {
        match code_preview_kind_for_path(path) {
            Some(CodePreviewKind::Html) => Some(Self::Html),
            Some(CodePreviewKind::Markdown) => Some(Self::Markdown),
            None if code_is_svg_path(path) => Some(Self::Svg),
            None => None,
        }
    }

    pub(crate) fn modes(self) -> &'static [CodeOpenMode] {
        match self {
            Self::Html => &HTML_MODES,
            Self::Markdown => &MARKDOWN_MODES,
            Self::Svg => &SVG_MODES,
        }
    }

    /// 菜单里显示的后缀范围，也就是这条默认值实际覆盖的文件。
    pub(crate) fn pattern(self) -> &'static str {
        match self {
            Self::Html => "*.{html,htm}",
            Self::Markdown => "*.{md,markdown}",
            Self::Svg => "*.svg",
        }
    }

    /// 配置页「文件类型」一列的文字。
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::Html => "guiFileEditorKindHtml",
            Self::Markdown => "guiFileEditorKindMarkdown",
            Self::Svg => "guiFileEditorKindSvg",
        }
    }

    pub(crate) fn saved(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Markdown => "markdown",
            Self::Svg => "svg",
        }
    }

    pub(crate) fn from_saved(text: &str) -> Option<Self> {
        match text {
            "html" => Some(Self::Html),
            "markdown" => Some(Self::Markdown),
            "svg" => Some(Self::Svg),
            _ => None,
        }
    }
}

const TEXT_ONLY: [CodeOpenMode; 1] = [CodeOpenMode::Text];
const HTML_MODES: [CodeOpenMode; 3] = [
    CodeOpenMode::Text,
    CodeOpenMode::HtmlPreview,
    CodeOpenMode::LivePreview,
];
const MARKDOWN_MODES: [CodeOpenMode; 3] = [
    CodeOpenMode::Text,
    CodeOpenMode::MarkdownPreview,
    CodeOpenMode::MarkdownSplit,
];
const SVG_MODES: [CodeOpenMode; 2] = [CodeOpenMode::Text, CodeOpenMode::ImageViewer];

/// 一个文件在「打开方式」里真实可用的方式；顺序就是菜单顺序。
pub(crate) fn code_open_modes_for_path(path: &str) -> &'static [CodeOpenMode] {
    CodeOpenFamily::for_path(path)
        .map(CodeOpenFamily::modes)
        .unwrap_or(&TEXT_ONLY)
}

pub(crate) fn code_open_mode_available(path: &str, mode: CodeOpenMode) -> bool {
    code_open_modes_for_path(path).contains(&mode)
}

/// 这个文件按当前偏好应该用哪种方式打开：没有设置、或者保存的方式对这个
/// 类别不可用（手改 / 过期的 `ui.json`）都回退到文本编辑器。
pub(crate) fn code_default_open_mode_for_family(
    family: CodeOpenFamily,
    defaults: &BTreeMap<CodeOpenFamily, CodeOpenMode>,
) -> CodeOpenMode {
    defaults
        .get(&family)
        .copied()
        .filter(|mode| family.modes().contains(mode))
        .unwrap_or(CodeOpenMode::Text)
}

pub(crate) fn code_default_open_mode_for(
    path: &str,
    defaults: &BTreeMap<CodeOpenFamily, CodeOpenMode>,
) -> CodeOpenMode {
    CodeOpenFamily::for_path(path)
        .map(|family| code_default_open_mode_for_family(family, defaults))
        .unwrap_or(CodeOpenMode::Text)
}

/// 写入一个类别的默认编辑器；方式对该类别不可用时拒绝。配置页直接用它，
/// 打开方式子菜单经 `code_set_default_open_mode` 复用同一校验。
pub(crate) fn code_set_default_open_mode_for_family(
    defaults: &mut BTreeMap<CodeOpenFamily, CodeOpenMode>,
    family: CodeOpenFamily,
    mode: CodeOpenMode,
) -> bool {
    if !family.modes().contains(&mode) {
        return false;
    }
    defaults.insert(family, mode);
    true
}

/// 写入一个类别的默认编辑器；文件没有可选类别、或方式对该类别不可用时拒绝。
pub(crate) fn code_set_default_open_mode(
    defaults: &mut BTreeMap<CodeOpenFamily, CodeOpenMode>,
    path: &str,
    mode: CodeOpenMode,
) -> bool {
    let Some(family) = CodeOpenFamily::for_path(path) else {
        return false;
    };
    code_set_default_open_mode_for_family(defaults, family, mode)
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
    /// 打开文件时的初始读法：按 `ui.json` 里记住的类别默认值。
    pub(crate) fn default_code_open_mode(&self, path: &str) -> CodeOpenMode {
        code_default_open_mode_for(path, &self.open_with_defaults)
    }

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
        let default_mode = self.default_code_open_mode(&path);
        let pattern = CodeOpenFamily::for_path(&path)
            .map(CodeOpenFamily::pattern)
            .unwrap_or("");
        let weak = cx.weak_entity();
        let menu_target = weak.clone();
        let menu_path = path.clone();
        let set_default_target = weak.clone();
        let set_default_path = path.clone();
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
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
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
                    let submenu_target = set_default_target.clone();
                    let submenu_path = set_default_path.clone();
                    menu = menu.separator().submenu(
                        trf(lang, "codeOpenWithSetDefault", &[pattern]),
                        window,
                        cx,
                        move |submenu, _, _| {
                            let mut submenu = submenu.min_w(px(190.));
                            for mode in modes.iter().copied() {
                                let target = submenu_target.clone();
                                let item_path = submenu_path.clone();
                                submenu = submenu.item(
                                    PopupMenuItem::new(tr(lang, mode.label_key()).to_string())
                                        .checked(mode == default_mode)
                                        .on_click(move |_, window, cx| {
                                            let target = target.clone();
                                            let item_path = item_path.clone();
                                            let _ = target.update(cx, |this, cx| {
                                                this.set_code_default_open_mode(
                                                    &item_path, mode, window, cx,
                                                );
                                            });
                                        }),
                                );
                            }
                            submenu
                        },
                    );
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
        let Some(tab) = self.code.tabs.iter().find(|tab| tab.key == path) else {
            return;
        };
        if !matches!(tab.content, CodeTabContent::Text { .. }) {
            return;
        }
        if mode == CodeOpenMode::LivePreview {
            if code_path_is_outside(path) {
                self.code.file_error =
                    Some(tr(self.lang, "codeLivePreviewWorkspaceOnly").to_string());
                cx.notify();
                return;
            }
            let Some(root) = self.code.root.clone() else {
                return;
            };
            if let Err(error) = self.ensure_code_live_preview_watch(&root, cx) {
                self.code.file_error =
                    Some(trf(self.lang, "codeLivePreviewFailed", &[&error]));
                cx.notify();
                return;
            }
        }
        let Some(tab) = self.code.tabs.iter_mut().find(|tab| tab.key == path) else {
            return;
        };
        tab.open_mode = mode;
        self.code.active_tab = Some(path.to_string());
        self.code.file_error = None;
        if mode == CodeOpenMode::HtmlPreview || mode == CodeOpenMode::LivePreview {
            self.ensure_code_html_preview(window, cx);
        }
        if mode == CodeOpenMode::LivePreview
            && let Some(preview) = &self.code.html_preview
        {
            preview.clear_loaded_url();
        }
        self.stop_code_live_preview_if_unused();
        cx.notify();
    }

    /// 把当前文件所属类别的默认编辑器设为 `mode`（ADR-218）：写 `ui.json`，
    /// 并立刻用该方式重读当前页签作为即时反馈；其它已打开页签保留各自读法。
    pub(crate) fn set_code_default_open_mode(
        &mut self,
        path: &str,
        mode: CodeOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !code_set_default_open_mode(&mut self.open_with_defaults, path, mode) {
            return;
        }
        self.persist_code_default_open_mode(cx);
        self.set_code_open_mode(path, mode, window, cx);
    }

    /// 记住一类文件的默认编辑器并立刻写盘（ADR-218 / 229）：本次运行后续
    /// 打开同类文件直接读 `open_with_defaults`，下次启动从 `ui.json` 读回。
    /// 只改默认值，不触碰已打开页签的当前读法。
    pub(crate) fn remember_code_default_open_mode(
        &mut self,
        family: CodeOpenFamily,
        mode: CodeOpenMode,
        cx: &mut Context<Self>,
    ) -> bool {
        if !code_set_default_open_mode_for_family(&mut self.open_with_defaults, family, mode) {
            return false;
        }
        self.persist_code_default_open_mode(cx);
        true
    }

    fn persist_code_default_open_mode(&mut self, cx: &mut Context<Self>) {
        save_ui_prefs(&self.ui_prefs());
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
            CodeOpenMode::Text => code_editor_widget(editor, tab.read_only),
            CodeOpenMode::HtmlPreview
            | CodeOpenMode::LivePreview
            | CodeOpenMode::MarkdownPreview => self
                .code_doc_preview_body(cx, theme, tab)
                .unwrap_or_else(|| code_editor_widget(editor, tab.read_only)),
            CodeOpenMode::MarkdownSplit => {
                self.code_markdown_split_body(cx, theme, editor, tab.read_only)
            }
            CodeOpenMode::ImageViewer => self.code_svg_image_view(cx, theme, tab, editor),
        }
    }

    /// MD 混合：左半边是可编辑的原文，右半边是按当前缓冲区实时重画的 Markdown。
    /// 编辑器订阅 `InputEvent::Change` 后通知 `Shell`，右侧预览随输入更新。
    fn code_markdown_split_body(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        editor: &Entity<EditorState>,
        read_only: bool,
    ) -> AnyElement {
        let text = editor.read(cx).value().to_string();
        h_flex()
            .id("code-markdown-split")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .items_stretch()
            .child(code_editor_widget(editor, read_only))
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

fn code_editor_widget(editor: &Entity<EditorState>, read_only: bool) -> AnyElement {
    div()
        .flex_1()
        .min_h(px(0.))
        .min_w(px(0.))
        .w_full()
        .h_full()
        .child(Editor::new(editor).readonly(read_only).w_full().h_full())
        .into_any_element()
}
