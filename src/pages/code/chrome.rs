//! 编程模式的顶栏、活动栏与状态栏：围着编辑区的三条框。
//!
//! 从 `mod.rs` 拆出来只为守住单文件体量：整页状态与挂载仍在 `mod.rs`，这里只
//! 有这三条边的画法，读模型留在 `model.rs`。

use gpui_kit::assets::IconName;

use super::model::code_language_for_path;
use super::{CODE_ACTIVITY_WIDTH, CodeView};
use crate::*;

impl Shell {
    pub(crate) fn code_top_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        theme: &Theme,
    ) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let ai_target = weak.clone();
        let back_target = weak.clone();
        let terminal_target = weak.clone();
        let add_workspace_target = weak.clone();
        let workspace_options: Vec<SelectOption> = self
            .data
            .workspaces
            .iter()
            .map(|workspace| {
                let target = weak.clone();
                let workspace_id = workspace.workspace_id.clone();
                SelectOption {
                    label: workspace.name.clone(),
                    active: workspace.workspace_id == self.code.workspace_id,
                    pick: std::rc::Rc::new(move |_, window, app| {
                        let target = target.clone();
                        let workspace_id = workspace_id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.request_switch_code_workspace(&workspace_id, window, cx);
                        });
                    }),
                }
            })
            .collect();
        let fullscreen_label = if window.is_fullscreen() {
            tr(lang, "codeFullscreenExit")
        } else {
            tr(lang, "codeFullscreenEnter")
        };
        h_flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme.border)
            .child(
                Button::new("code-back")
                    .ghost()
                    .compact()
                    .icon(IconName::ChevronLeft)
                    .label(tr(lang, "codeBackShort"))
                    .tooltip(tr(lang, "codeBackToConsole"))
                    .on_click(move |_, _, cx| {
                        let target = back_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.request_close_code_mode(cx);
                            cx.notify();
                        });
                    }),
            )
            .child(div().w(px(1.)).h(px(18.)).bg(theme.border))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .flex_shrink_0()
                    .child(tr(lang, "codeWorkspaceLabel")),
            )
            .child(dropdown_button(
                "code-workspace-picker",
                self.code.workspace_name.clone(),
                workspace_options,
                Anchor::BottomLeft,
            ))
            .child(
                Button::new("code-workspace-add")
                    .ghost()
                    .compact()
                    .icon(IconName::Plus)
                    .tooltip(tr(lang, "codeWorkspaceAdd"))
                    .on_click(move |_, window, cx| {
                        let target = add_workspace_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.open_workspace_create(window, cx);
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(self.code.root_path.clone()),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(theme.border))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .flex_shrink_0()
                    .child(tr(lang, "codeAiPanelLabel")),
            )
            .child(
                Button::new("code-ai-toggle")
                    .compact()
                    .when(self.code.ai_open, |button| button.primary())
                    .when(!self.code.ai_open, |button| button.ghost())
                    .label(tr(
                        lang,
                        if self.code.ai_open {
                            "codeAiPanelClose"
                        } else {
                            "codeAiPanelExpand"
                        },
                    ))
                    .on_click(move |_, _, cx| {
                        let target = ai_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.code.ai_open = !this.code.ai_open;
                            cx.notify();
                        });
                    }),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(theme.border))
            .child(
                Button::new("code-terminal-toggle")
                    .compact()
                    .when(self.code.terminal_open, |button| button.primary())
                    .when(!self.code.terminal_open, |button| button.ghost())
                    .label(tr(lang, "codeViewTerminal"))
                    .on_click(move |_, window, cx| {
                        let target = terminal_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.toggle_code_terminal(window, cx);
                            cx.notify();
                        });
                    }),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(theme.border))
            .child(
                Button::new("code-fullscreen-toggle")
                    .compact()
                    .when(window.is_fullscreen(), |button| button.primary())
                    .when(!window.is_fullscreen(), |button| button.ghost())
                    .text_xs()
                    .label(fullscreen_label)
                    .tooltip(fullscreen_label)
                    .on_click(move |_, window, _cx| {
                        window.toggle_fullscreen();
                        window.refresh();
                    }),
            )
            .into_any_element()
    }

    fn code_rail_button(
        &self,
        cx: &mut Context<Self>,
        id: &'static str,
        icon: IconName,
        view: CodeView,
        label: &'static str,
    ) -> Button {
        let weak = cx.weak_entity();
        let active = self.code.side_open && self.code.view == view;
        let button = Button::new(id).compact().icon(icon).tooltip(label);
        let button = if active {
            button.primary()
        } else {
            button.ghost()
        };
        button.on_click(move |_, _, cx| {
            let target = weak.clone();
            let _ = target.update(cx, |this, cx| {
                this.select_code_view(view, cx);
            });
        })
    }

    pub(crate) fn code_activity_bar(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let terminal_target = weak;
        let terminal_active = self.code.terminal_open;
        let mut rail = v_flex()
            .w(px(CODE_ACTIVITY_WIDTH))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .py_2()
            .border_r_1()
            .border_color(theme.border)
            .child(self.code_rail_button(
                cx,
                "code-rail-explorer",
                IconName::FolderOpen,
                CodeView::Explorer,
                tr(lang, "codeViewExplorer"),
            ))
            .child(self.code_rail_button(
                cx,
                "code-rail-search",
                IconName::Search,
                CodeView::Search,
                tr(lang, "codeViewSearch"),
            ))
            .child(self.code_rail_button(
                cx,
                "code-rail-source",
                IconName::GitBranch,
                CodeView::Source,
                tr(lang, "codeViewSource"),
            ))
            .child(div().flex_1());
        let terminal_button = Button::new("code-rail-terminal")
            .compact()
            .icon(IconName::SquareTerminal)
            .tooltip(tr(lang, "codeViewTerminal"));
        let terminal_button = if terminal_active {
            terminal_button.primary()
        } else {
            terminal_button.ghost()
        };
        rail = rail.child(terminal_button.on_click(move |_, window, cx| {
            let target = terminal_target.clone();
            let _ = target.update(cx, |this, cx| {
                this.toggle_code_terminal(window, cx);
                cx.notify();
            });
        }));
        rail.into_any_element()
    }

    pub(crate) fn code_status_bar(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let mut bar = h_flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .flex_shrink_0()
            .border_t_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .whitespace_nowrap()
                    .child(self.code.workspace_name.clone()),
            );
        if let Some(tab) = self.active_tab_ref() {
            // 源状态栏第二段是当前页签的完整路径（未命名 / 网页页签没有磁盘
            // 路径，退回显示名）；面包屑里已有分段，这里保留完整路径便于复制核对。
            let path = if code_tab_is_untitled(tab) || code_tab_is_web(tab) {
                code_tab_file_name(tab, lang)
            } else {
                tab.path.clone()
            };
            bar = bar.child(
                div()
                    .min_w(px(0.))
                    .max_w(px(420.))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(path),
            );
            let detail = match &tab.content {
                CodeTabContent::Text { editor } => {
                    if code_tab_is_untitled(tab) {
                        format!(
                            "{} \u{00b7} {}",
                            tr(lang, "codeEditorPlainText"),
                            tr(lang, "codeFileUnsaved")
                        )
                    } else if tab.read_only {
                        let language = code_language_for_path(&tab.path);
                        format!("{language} \u{00b7} {}", tr(lang, "codeFileReadOnly"))
                    } else {
                        let language = code_language_for_path(&tab.path);
                        let dirty = code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved);
                        let state = if dirty {
                            tr(lang, "codeFileUnsaved")
                        } else {
                            tr(lang, "codeFileSaved")
                        };
                        format!("{language} \u{00b7} {state}")
                    }
                }
                CodeTabContent::Media(_) => tr(lang, "codeFileMedia").to_string(),
                CodeTabContent::Archive(_) => tr(lang, "codeFileArchive").to_string(),
                CodeTabContent::Binary => tr(lang, "codeFileBinary").to_string(),
                CodeTabContent::Web(web) => web.url.clone(),
                CodeTabContent::Diff { .. } => format!(
                    "{} \u{00b7} {}",
                    tr(lang, "revertPreview"),
                    tr(lang, "codeFileReadOnly")
                ),
            };
            bar = bar.child(div().flex_shrink_0().whitespace_nowrap().child(detail));
        }
        if let Some(notice) = &self.code.notice {
            bar = bar.child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(theme.red)
                    .child(notice.clone()),
            );
        }
        // 源状态栏右端是「Ctrl+S 保存」快捷键提示，左侧用弹性空白推开。
        bar = bar.child(div().flex_1()).child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .child(tr(lang, "codeSaveShortcut")),
        );
        bar.into_any_element()
    }
}
