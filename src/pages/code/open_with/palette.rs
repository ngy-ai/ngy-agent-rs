//! 资源管理器右键「打开方式…」的命令面板（ADR-289）：复用 gpui-kit 的
//! `Command` 组件列出该文件真实可用的编辑器，确认后打开文件并切到所选读法。
//!
//! 面板挂在窗口根对话框层（`WindowExt::open_dialog`），由 Dialog 负责遮罩、
//! Esc 关闭、焦点陷阱与关闭后的焦点归还；这里只负责条目、当前勾选与确认后的
//! 打开动作。

use std::cell::Cell;

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::command::{Command, CommandItem, CommandState};

use super::{CodeOpenMode, code_open_modes_for_path_with, code_open_with_checked_mode};
use crate::*;

/// 命令面板里每种打开方式的图标。
pub(crate) fn code_open_mode_icon(mode: CodeOpenMode) -> IconName {
    match mode {
        CodeOpenMode::Text => IconName::FileText,
        CodeOpenMode::HtmlPreview | CodeOpenMode::MarkdownPreview => IconName::Eye,
        CodeOpenMode::LivePreview => IconName::Globe,
        CodeOpenMode::MarkdownSplit => IconName::Columns2,
        CodeOpenMode::ImageViewer => IconName::Image,
    }
}

impl Shell {
    /// 资源管理器右键「打开方式…」：弹出 `Command` 命令面板列出该文件可用的
    /// 编辑器（HTML 为文本编辑器 / HTML 预览 / 实时预览，Markdown / SVG 同理），
    /// 选中后打开或激活该文件并切到所选读法，不改默认编辑器（ADR-289）。
    pub(crate) fn open_code_open_with_palette(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.code.root.is_none() {
            return;
        }
        let modes = code_open_modes_for_path_with(path, &self.open_with_suffixes);
        if modes.is_empty() {
            return;
        }
        let open_tab_mode = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.key == path && matches!(tab.content, CodeTabContent::Text { .. }))
            .map(|tab| tab.open_mode);
        let default_mode = self.default_code_open_mode(path);
        let checked = code_open_with_checked_mode(open_tab_mode, default_mode, modes);
        let lang = self.lang;
        let state = cx.new(|cx| CommandState::new(window, cx));
        let initial_focus = Cell::new(true);
        let weak = cx.weak_entity();
        let palette_path = path.to_string();
        let file_name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        let title = tr(lang, "codeOpenWith").to_string();
        let placeholder = tr(lang, "codeOpenWithSearch").to_string();
        let aria_label = tr(lang, "codeOpenWith").to_string();
        let empty_text = tr(lang, "codeOpenWithEmpty").to_string();
        let modes: Vec<CodeOpenMode> = modes.to_vec();
        self.code.open_with_palette_open = true;
        cx.notify();
        let _ = window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                state.update(cx, |state, cx| state.focus(window, cx));
            }
            let content_state = state.clone();
            let content_modes = modes.clone();
            let confirm_modes = modes.clone();
            let content_target = weak.clone();
            let content_path = palette_path.clone();
            let close_target = weak.clone();
            let close_title = title.clone();
            let close_name = file_name.clone();
            let close_placeholder = placeholder.clone();
            let close_aria = aria_label.clone();
            let close_empty = empty_text.clone();
            dialog
                .close_button(false)
                .p_0()
                .on_close(move |_, _, cx| {
                    let target = close_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.finish_code_open_with_palette(cx);
                    });
                })
                .content(move |content, _, cx| {
                    let items = content_modes
                        .iter()
                        .map(|mode| {
                            CommandItem::new()
                                .label(tr(lang, mode.label_key()).to_string())
                                .icon(Icon::new(code_open_mode_icon(*mode)))
                                .keywords([mode.saved()])
                                .checked(checked == Some(*mode))
                        })
                        .collect::<Vec<_>>();
                    let confirm_modes = confirm_modes.clone();
                    let confirm_target = content_target.clone();
                    let confirm_path = content_path.clone();
                    let header_title = close_title.clone();
                    let header_name = close_name.clone();
                    let empty_copy = close_empty.clone();
                    content.child(
                        Command::new(&content_state)
                            .large()
                            .bordered(false)
                            .rounded(cx.theme().radius_lg)
                            .placeholder(close_placeholder.clone())
                            .aria_label(close_aria.clone())
                            .items(items)
                            .header(move |_, _, cx| {
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .px_3()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(header_title.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .text_right()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(header_name.clone()),
                                    )
                            })
                            .empty(move |_, _, cx| {
                                div()
                                    .py_6()
                                    .w_full()
                                    .text_center()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(empty_copy.clone())
                            })
                            .on_confirm(move |index, window, cx| {
                                if index.section != 0 {
                                    return;
                                }
                                let Some(mode) = confirm_modes.get(index.row).copied() else {
                                    return;
                                };
                                window.close_dialog(cx);
                                let target = confirm_target.clone();
                                let path = confirm_path.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.finish_code_open_with_palette(cx);
                                    this.open_code_file(&path, window, cx);
                                    this.set_code_open_mode(&path, mode, window, cx);
                                });
                            }),
                    )
                })
        });
    }

    /// 命令面板已关闭：恢复 HTML / 实时预览的原生子窗口让位状态（ADR-289）。
    pub(crate) fn finish_code_open_with_palette(&mut self, cx: &mut Context<Self>) {
        if self.code.open_with_palette_open {
            self.code.open_with_palette_open = false;
            cx.notify();
        }
    }
}
