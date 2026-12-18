//! 编辑区的页签条：gpui-kit `TabBar`、保存按钮、页签溢出菜单与右键菜单接线，
//! 以及差异页签的「并排 / 单栏」切换（ADR-226）。
//!
//! 从 `editor.rs` 拆出（守住单文件行数）：文件打开 / 关闭 / 保存状态仍住在
//! `editor.rs`，这里只负责把页签画出来并把点击送回 `Shell`（ADR-222）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::diff::DiffMode;
use gpui_kit::component::tab::{Tab as StyledTab, TabBar};

use super::task_diff::task_diff_has_text_changes;
use crate::*;

impl Shell {
    pub(crate) fn code_editor_tabs(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        // 页签条用 gpui-kit 的 TabBar（TabVariant::Tab，ADR-141）：组件自带
        // 单行横向滚动、当前页签聚焦与方向键切换、右键菜单按页签索引分发；
        // 外层仍覆写细横向滚动条，与既有观感一致。
        let active_index = self
            .code
            .active_tab
            .as_deref()
            .and_then(|active| self.code.tabs.iter().position(|tab| tab.key == active))
            .unwrap_or(0);
        let menu_states = std::rc::Rc::new(
            self.code
                .tabs
                .iter()
                .map(|tab| crate::pages::code::tab_menu::CodeTabMenuState::collect(self, cx, tab))
                .collect::<Vec<_>>(),
        );
        let menu_weak = cx.weak_entity();
        let mut tab_bar = TabBar::new("code-tabs-strip")
            .flex_1()
            .min_w(px(0.))
            .selected_index(active_index)
            .track_scroll(&self.code.tabs_scroll)
            .context_menu(move |ix, menu, window, cx| {
                let Some(state) = menu_states.get(ix).cloned() else {
                    return menu;
                };
                crate::pages::code::tab_menu::fill_code_tab_menu(
                    menu,
                    window,
                    cx,
                    menu_weak.clone(),
                    state,
                )
            });
        for tab in &self.code.tabs {
            tab_bar = tab_bar.child(self.code_editor_tab(cx, theme, tab));
        }
        let tabs = h_flex()
            .relative()
            .flex_1()
            .min_w(px(0.))
            .overflow_x_hidden()
            .child(tab_bar)
            .child(
                Scrollbar::horizontal(&self.code.tabs_scroll)
                    .mode(ScrollbarMode::Always)
                    .styles(|styles| {
                        styles
                            .thumb(|thumb| thumb.width(px(3.)).inset(px(1.)).radius(px(2.)))
                            .thumb_hover(|thumb| thumb.width(px(4.)).inset(px(1.)).radius(px(2.)))
                            .thumb_active(|thumb| thumb.width(px(4.)).inset(px(1.)).radius(px(2.)))
                    }),
            );
        let mut bar = h_flex()
            .items_center()
            .gap_0()
            .px_1()
            .pt_1()
            .w_full()
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.tab_bar)
            .child(tabs);
        let save_target = cx.weak_entity();
        let active_text = self.active_tab_ref().and_then(|tab| match &tab.content {
            CodeTabContent::Text { editor } if !tab.read_only => {
                Some(code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved))
            }
            _ => None,
        });
        if let Some(dirty) = active_text {
            bar = bar.child(
                Button::new("code-editor-save")
                    .ghost()
                    .small()
                    .icon(IconName::Save)
                    .tooltip(tr(lang, "codeSaveShortcut"))
                    .when(dirty, |button| button.primary())
                    .on_click(move |_, window, cx| {
                        let target = save_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.save_active_code_tab(window, cx);
                        });
                    }),
            );
        }
        if let Some((state, split)) = self.active_tab_ref().and_then(|tab| match &tab.content {
            CodeTabContent::Diff { state, .. } if task_diff_has_text_changes(state.read(cx)) => {
                Some((state.clone(), state.read(cx).mode() == DiffMode::Split))
            }
            _ => None,
        }) {
            let toggle_target = cx.weak_entity();
            let tooltip = if split {
                tr(lang, "codeDiffSwitchUnified")
            } else {
                tr(lang, "codeDiffSwitchSplit")
            };
            bar = bar.child(
                Button::new("code-editor-diff-layout")
                    .ghost()
                    .small()
                    .icon(if split {
                        IconName::Columns2
                    } else {
                        IconName::Rows2
                    })
                    .tooltip(tooltip)
                    .accessibility_label(tr(lang, "codeDiffSideBySide"))
                    .toggled(split)
                    .selected(split)
                    .on_click(move |_, _, cx| {
                        let target = toggle_target.clone();
                        let state = state.clone();
                        let mode = if split {
                            DiffMode::Unified
                        } else {
                            DiffMode::Split
                        };
                        let _ = target.update(cx, |_, cx| {
                            state.update(cx, |state, cx| state.set_mode(mode, cx));
                            cx.notify();
                        });
                    }),
            );
        }
        let others: Vec<(String, String)> = {
            let active = self.code.active_tab.as_deref();
            self.code
                .tabs
                .iter()
                .filter(|tab| Some(tab.key.as_str()) != active)
                .map(|tab| (tab.key.clone(), code_tab_display_name(tab, lang)))
                .collect()
        };
        if !others.is_empty() {
            // 页签窄到省略后靠这枚菜单列出其它页签直接切换；只列出非当前页签。
            let others = std::rc::Rc::new(others);
            let menu_target = cx.weak_entity();
            bar = bar.child(
                Button::new("code-editor-tabs-menu")
                    .ghost()
                    .small()
                    .icon(IconName::Ellipsis)
                    .tooltip(tr(lang, "codeEditorTabs"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let mut menu = menu.min_w(px(180.)).max_h(px(320.)).scrollable(true);
                        for (key, name) in others.iter() {
                            let target = menu_target.clone();
                            let key = key.clone();
                            menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                                move |_, _, cx| {
                                    let target = target.clone();
                                    let key = key.clone();
                                    let _ = target.update(cx, |this, cx| {
                                        this.code.active_tab = Some(key);
                                        this.reveal_active_code_tab();
                                        this.sync_code_media_for_active_tab(cx);
                                        cx.notify();
                                    });
                                },
                            ));
                        }
                        menu
                    }),
            );
        }
        bar.into_any_element()
    }

    fn code_editor_tab(&self, cx: &mut Context<Self>, theme: &Theme, tab: &CodeTab) -> StyledTab {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let active = self.code.active_tab.as_deref() == Some(tab.key.as_str());
        let dirty = match &tab.content {
            CodeTabContent::Text { editor } if !tab.read_only => {
                code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved)
            }
            _ => false,
        };
        let name = code_tab_file_name(tab, lang);
        let is_diff = matches!(tab.content, CodeTabContent::Diff { .. });
        let is_web = code_tab_is_web(tab);
        let label = if is_diff {
            format!("{name} \u{00b7} {}", tr(lang, "revertPreview"))
        } else if tab.read_only {
            format!("{name} \u{00b7} {}", tr(lang, "codeFileReadOnly"))
        } else {
            name.clone()
        };
        let select_target = weak.clone();
        let select_key = tab.key.clone();
        let close_target = weak;
        let close_key = tab.key.clone();
        StyledTab::new()
            .flex_shrink_0()
            .max_w(gpui_kit::relative(1.))
            .aria_label(label)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .min_w(px(0.))
                    .child(
                        Icon::new(if is_diff {
                            IconName::FileDiff
                        } else if is_web {
                            IconName::Globe
                        } else {
                            IconName::FileText
                        })
                        .size(px(12.))
                        .text_color(if active {
                            theme.tab_active_foreground
                        } else {
                            theme.muted_foreground
                        }),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .text_xs()
                            .when(active, |el| el.font_weight(FontWeight::SEMIBOLD))
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(name),
                    )
                    .when(tab.pinned, |el| {
                        el.child(
                            Icon::new(IconName::Pin)
                                .size(px(11.))
                                .text_color(theme.muted_foreground),
                        )
                    })
                    .when(dirty, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("\u{25cf}"),
                        )
                    })
                    .child(
                        Button::new(SharedString::from(format!("code-tab-close-{}", tab.key)))
                            .ghost()
                            .small()
                            .icon(IconName::X)
                            .tooltip(tr(lang, "codeTabClose"))
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                let target = close_target.clone();
                                let key = close_key.clone();
                                let _ = target.update(cx, |this, cx| {
                                    let was_active =
                                        this.code.active_tab.as_deref() == Some(key.as_str());
                                    this.close_code_tab_path(&key, cx);
                                    if was_active {
                                        this.focus_active_code_editor(window, cx);
                                    }
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .on_click(move |_, _, app| {
                let target = select_target.clone();
                let key = select_key.clone();
                let _ = target.update(app, |this, cx| {
                    this.code.active_tab = Some(key);
                    this.reveal_active_code_tab();
                    this.sync_code_media_for_active_tab(cx);
                    cx.notify();
                });
            })
    }
}

fn code_tab_display_name(tab: &CodeTab, lang: Lang) -> String {
    let name = code_tab_file_name(tab, lang);
    if matches!(tab.content, CodeTabContent::Diff { .. }) {
        format!("{name} ({})", tr(lang, "revertPreview"))
    } else {
        name
    }
}
