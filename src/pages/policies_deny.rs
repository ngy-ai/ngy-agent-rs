//! 黑名单页与确认层（从 `policies.rs` 拆出，保持原行为）。

use crate::*;

impl Shell {
    /// 标题行右端的「刷新 → 新增规则」。
    ///
    /// 形状照提供商页与模型页（ADR-066）：标题与说明由壳层画，动作按钮挂标题行右端；
    /// 留在页面内容里会掉到标题下方、并且从左边排起。刷新是源 `panel-titlebar`
    /// 本来就有的按钮；新增是桌面扩展，表单开着时收起来，免得叠出第二张表单。
    pub(crate) fn denylist_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let refresh_target = weak.clone();
        let create_target = weak;
        let mut actions = h_flex().items_center().gap_3().child(
            action_button(theme, tr(self.lang, "sidebarQuickRefreshDenyList"), false)
                .id("refresh-deny-list")
                .click(theme, move |_, _, app| {
                    let _ = refresh_target.update(app, |this, cx| {
                        this.deny_write_error = this.reload_policies().err();
                        this.deny_delete_pending = None;
                        cx.notify();
                    });
                }),
        );
        if !self.deny_form_open {
            actions = actions.child(
                action_button(theme, tr(self.lang, "denyListAddTitle"), false)
                    .id("new-deny-rule")
                    .click(theme, move |_, window, app| {
                        let _ = create_target.update(app, |this, cx| {
                            this.open_deny_form(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        actions.into_any_element()
    }

    /// The blacklist: tool calls that never run and never ask. The source page
    /// leads with the entries that failed to parse, and so does this one — those
    /// are the rules the user thinks are enforced but which the tasks ignore.
    ///
    /// 表单是窗口级模态层（ADR-075），由标题行打开；规则是 ADR-102 的五列表格。
    /// 两个选择器（工具、参数名）是下拉（ADR-078/095），读的是与源相同的注册表
    /// 与工具 schema。
    pub(crate) fn denylist_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;
        let weak: WeakEntity<Self> = cx.weak_entity();

        let mut content = v_flex().gap_4();

        if !data.deny_problems.is_empty() {
            let mut list = v_flex().gap_1();
            for problem in &data.deny_problems {
                list = list.child(
                    div()
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .child(problem.clone()),
                );
            }
            content = content.child(
                v_flex()
                    .gap_2()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.danger)
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.red)
                            .child(tr(self.lang, "denyListProblems")),
                    )
                    .child(list),
            );
        }

        // 表单与删除确认都是窗口级模态层（ADR-075），页内只剩拒绝的那句话——删除
        // 失败时对话框已经收起，消息要留在页面上；模态开着时错误画在模态里，
        // 页内再画一遍只会隔着遮罩重复（ADR-353）。
        if !self.window_modal_open()
            && let Some(error) = &self.deny_write_error
        {
            content = content.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        if data.deny_rules.is_empty() {
            content = content.child(empty_note(theme, tr(self.lang, "denyListEmpty")));
        } else {
            let mut rows = v_flex();
            for rule in &data.deny_rules {
                let edit_id = rule.id.clone();
                let delete_id = rule.id.clone();
                let edit_target = weak.clone();
                let delete_target = weak.clone();
                // 编辑与移除并排，形状照白名单（`permission_row_actions`）：删除是
                // 源 `btn-danger` 的红字红框，不再行内两击，确认是另一层并带工具
                // 匹配器一句话（ADR-075）。
                let action = Some(deny_row_actions(
                    theme,
                    self.lang,
                    &rule.id,
                    DENY_ACTIONS_WIDTH,
                    move |window, app| {
                        let _ = edit_target.update(app, |this, cx| {
                            this.open_deny_editor(edit_id.clone(), window, cx);
                            cx.notify();
                        });
                    },
                    move |_, app| {
                        let _ = delete_target.update(app, |this, cx| {
                            this.open_deny_delete(delete_id.clone());
                            cx.notify();
                        });
                    },
                ));
                rows = rows.child(deny_rule_row(theme, rule, action, self.lang));
            }
            content = content.child(
                table_frame(theme)
                    .child(deny_header(theme, self.lang))
                    .child(rows),
            );
        }

        content = content.child(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(self.lang, "denyListHint")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(self.lang, "guiDenyListWriteHint")),
                ),
        );

        v_flex()
            .id("denylist-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.denylist_scroll)
            .child(content)
            .into_any_element()
    }

    /// 新建 / 编辑黑名单规则的模态层（ADR-075）。
    ///
    /// 与提供商表单同一个形状（ADR-068/091）：挂在窗口根上、整窗遮罩、遮罩点一下就收；
    /// 遮罩是卡片的兄弟节点，卡片自己 `occlude`。参数条件是逐块编辑的，所以卡片
    /// 比提供商的 640 宽一些（720），并且自己可滚——最小窗口 1009×600 下也要能滚到
    /// 「保存」。
    pub(crate) fn deny_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        div()
            .id("deny-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("deny-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_deny_form();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id("deny-modal-card")
                            .occlude()
                            .w(px(DENY_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(self.deny_form(theme, weak, cx)),
                    ),
            )
            .into_any_element()
    }

    /// 删除确认的模态层（ADR-075）。
    ///
    /// 问句带工具匹配器：`确认删除这条规则？ (exec_command)`。行内「移除 → 确认」只
    /// 差一圈红边框，而这一行现在还有「编辑」并排——两个动作长得像一次点击就会点错，
    /// 所以确认单独成层，遮罩挡住整页（与 ADR-070 同一个理由）。
    pub(crate) fn deny_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some((_, label)) = &self.deny_delete_pending else {
            // `render` 只在 `Some` 时挂这一层；留一个空元素而不是 panic。
            return div().into_any_element();
        };
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        // 遮罩与卡片是兄弟节点（ADR-091）：遮罩可点、点掉即取消，卡片自己 `occlude`
        // 让命中停在卡片这一层。
        div()
            .id("deny-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("deny-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_deny_delete();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        v_flex()
                            .id("deny-delete-card")
                            .occlude()
                            .w(px(DENY_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(format!(
                                "{} ({label})",
                                tr(self.lang, "guiDenyDeleteConfirm")
                            )))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "modelFormCancel"),
                                            false,
                                        )
                                        .id("cancel-deny-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_deny_delete();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "guiConfirmDelete"),
                                            true,
                                        )
                                        .id("confirm-deny-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_deny_delete();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// 黑名单行末的「编辑 / 移除」：源删除按钮是 `btn-danger` 红字红框；编辑是桌面
/// 扩展（ADR-075），保留在左，删除在右并继续走确认层。
fn deny_row_actions(
    theme: &Theme,
    lang: Lang,
    row_id: &str,
    width: f32,
    on_edit: impl Fn(&mut Window, &mut App) + 'static,
    on_delete: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    h_flex()
        .w(px(width))
        .flex_shrink_0()
        .gap_2()
        .items_center()
        .justify_end()
        .child(
            row_action_chip(
                theme,
                "edit",
                "deny",
                row_id,
                tr(lang, "modelEdit"),
                false,
                false,
            )
            .click(theme, move |_, window, app| on_edit(window, app)),
        )
        .child(
            div()
                .id(SharedString::from(format!("delete-deny-{row_id}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.danger)
                .text_xs()
                .text_color(theme.red)
                .cursor_pointer()
                .child(tr(lang, "denyListRemove"))
                .click(theme, move |_, window, app| on_delete(window, app)),
        )
        .into_any_element()
}
