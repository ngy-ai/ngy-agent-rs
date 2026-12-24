//! The whitelist and blacklist pages, and the buttons that write the two policy
//! tables (ADR-205).
//!
//! Both rule lists live in `monitor_tasks.db` now, so the launch-time database
//! backup covers them; a removal still asks first because there is no undo beyond
//! that backup (ADR-034), and since ADR-077 the question is a modal layer rather
//! than a second click on the row.

use std::rc::Rc;

use crate::*;

impl Shell {
    /// The whitelist: approvals the permission gate remembers, one tool plus one
    /// exact target each.
    ///
    /// The source page is a list with a search box, a tool `<select>` and ten rules
    /// per page; this view keeps the search, the dropdown and the pager. The table
    /// header, kind badge, timestamp, edit button and modal delete confirmation are
    /// desktop additions (ADR-077/103) and are recorded as deviations in ADR-353.
    ///
    /// 写操作按路由补（ADR-077）：标题行右端「新增批准」开表单模态层，行尾
    /// 「编辑 / 移除」分别开同一张表单（填回那一对）与确认层。
    pub(crate) fn permissions_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;
        let weak: WeakEntity<Self> = cx.weak_entity();

        let keyword = self.permission_search.read(cx).value();
        // Built once per paint, like the source's `useMemo`: it owns the filtered rows
        // and the page that survived them, so the render below never asks the list a
        // second question with a different answer.
        let view = permission_view(
            &data.permission_rules,
            &keyword,
            self.permission_tool.as_deref(),
            self.permission_page,
        );

        let mut content = v_flex().gap_4();
        // 模态开着时错误画在模态里；页内再画一遍只会隔着遮罩露出半句（ADR-349/351）。
        if !self.window_modal_open()
            && let Some(error) = &self.permission_write_error
        {
            content = content.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        content = content.child(self.permission_toolbar(theme, &view, weak.clone()));

        if view.total == 0 {
            content = content.child(empty_note(theme, tr(self.lang, "permissionRulesEmpty")));
        } else if view.rows.is_empty() {
            // The source's second branch: a list with rows that none of them matched is
            // not an empty list, and saying "暂无" there would send the operator looking
            // for a file problem that does not exist.
            content = content.child(empty_note(theme, tr(self.lang, "managerSearchNoMatch")));
        } else {
            let mut rows = v_flex();
            for (index, rule) in view.rows.iter().enumerate() {
                // 行尾的「编辑 / 移除」与三张管理表同一个组件（ADR-077）。移除只开确认层，
                // 编辑填回一对 `(tool, target)`——文件里没有 id，这一对就是身份。
                let edit_tool = rule.tool.clone();
                let edit_target = rule.target.clone();
                let delete_tool = rule.tool.clone();
                let delete_target = rule.target.clone();
                let edit_weak = weak.clone();
                let delete_weak = weak.clone();
                // 同一页上两行可能同名同目标（手改过的文件里重复的批准），所以 id 里带上
                // 位置：`permission_row_actions` 只拿它拼 id，不影响任何写。
                let row_id = format!("{index}-{}", rule.tool);
                let action = Some(permission_row_actions(
                    theme,
                    self.lang,
                    &row_id,
                    PERMISSION_ACTIONS_WIDTH,
                    move |window, app| {
                        let _ = edit_weak.update(app, |this, cx| {
                            this.open_permission_editor(
                                edit_tool.clone(),
                                edit_target.clone(),
                                window,
                                cx,
                            );
                            cx.notify();
                        });
                    },
                    move |_, app| {
                        let _ = delete_weak.update(app, |this, cx| {
                            this.open_permission_delete(delete_tool.clone(), delete_target.clone());
                            cx.notify();
                        });
                    },
                ));
                rows = rows.child(permission_rule_row(theme, rule, action));
            }
            content = content.child(
                table_frame(theme)
                    .child(permission_header(theme, self.lang))
                    .child(rows),
            );
        }

        if view.total_pages > 1 {
            content = content.child(permission_pager(
                theme,
                weak.clone(),
                view.page,
                view.total_pages,
                self.lang,
            ));
        }
        content = content.child(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(self.lang, "permissionRulesHint")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(self.lang, "guiPermissionRulesHintLong")),
                ),
        );

        v_flex()
            .id("permissions-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.permissions_scroll)
            .child(content)
            .into_any_element()
    }

    /// 白名单工具栏：源 `ManagerSearch` + 工具 `<select>`。
    ///
    /// 搜索框照 `shared.jsx` 带放大镜与 `匹配 m/n`；工具筛选是源页面的下拉，选项
    /// 由整份列表计数并按工具名排序，切换回第 1 页。这里不再使用旧版 chip 行：
    /// 源里没有它，且长语言下 chips 会折成多行。
    fn permission_toolbar(
        &self,
        theme: &Theme,
        view: &PermissionView<'_>,
        weak: WeakEntity<Self>,
    ) -> AnyElement {
        let count = format!(
            "{} {}/{}",
            tr(self.lang, "managerSearchResult"),
            view.matched,
            view.total
        );
        let search = h_flex()
            .flex_1()
            .min_w(px(280.))
            .items_center()
            .gap_2()
            .child(
                div().flex_1().min_w(px(0.)).child(
                    Input::new(&self.permission_search).cleanable(true).prefix(
                        Icon::new(gpui_kit::assets::IconName::Search)
                            .size(px(14.))
                            .text_color(theme.muted_foreground),
                    ),
                ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(count),
            );

        let label = permission_filter_label(
            self.lang,
            self.permission_tool.as_deref(),
            &view.options,
            view.total,
        );
        let mut options = Vec::with_capacity(view.options.len() + 1);
        let all_target = weak.clone();
        options.push(SelectOption {
            label: format!(
                "{} ({})",
                tr(self.lang, "permissionRulesFilterAll"),
                view.total
            ),
            active: self.permission_tool.is_none(),
            pick: Rc::new(move |_, _, cx| {
                let _ = all_target.update(cx, |this, cx| {
                    this.permission_tool = None;
                    this.permission_page = 1;
                    cx.notify();
                });
            }),
        });
        for (tool, count) in &view.options {
            let target = weak.clone();
            let tool_name = (*tool).to_string();
            options.push(SelectOption {
                label: format!("{tool} ({count})"),
                active: self.permission_tool.as_deref() == Some(*tool),
                pick: Rc::new(move |_, _, cx| {
                    let tool_name = tool_name.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.permission_tool = Some(tool_name);
                        this.permission_page = 1;
                        cx.notify();
                    });
                }),
            });
        }

        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .w_full()
            .child(search)
            .child(div().flex_shrink_0().max_w(px(220.)).child(dropdown_button(
                "permission-tool-filter",
                label,
                options,
                Anchor::TopLeft,
            )))
            .into_any_element()
    }

    /// 标题行右端的「刷新 → 新增批准」。
    ///
    /// 与黑名单的「新增规则」同一处、同一个理由（ADR-066/074）：动作按钮挂标题行右端，
    /// 表单开着时先收起来——遮罩盖着按钮，收起来是为了防叠出第二张。
    pub(crate) fn permissions_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let refresh_target = weak.clone();
        let create_target = weak;
        let mut actions = h_flex().items_center().gap_3().child(
            action_button(
                theme,
                tr(self.lang, "sidebarQuickRefreshPermissionRules"),
                false,
            )
            .id("refresh-permission-rules")
            .click(theme, move |_, _, app| {
                let _ = refresh_target.update(app, |this, cx| {
                    this.permission_write_error = this.reload_policies().err();
                    this.permission_delete_pending = None;
                    cx.notify();
                });
            }),
        );
        if !self.permission_form_open {
            actions = actions.child(
                action_button(theme, tr(self.lang, "guiPermissionAddTitle"), false)
                    .id("new-permission-rule")
                    .click(theme, move |_, window, app| {
                        let _ = create_target.update(app, |this, cx| {
                            this.open_permission_form(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        actions.into_any_element()
    }

    /// 新增 / 编辑一条批准的模态层（ADR-077）。
    ///
    /// 与黑名单那张同一个形状（照提供商 / 模型页，ADR-091）：挂在窗口根上、整窗遮罩、
    /// 遮罩点一下就收；遮罩是卡片的**兄弟节点**，卡片自己 `occlude`，点卡片时命中在
    /// 卡片处就断了，不会冒泡到遮罩的监听器。卡片 640 宽：两个字段，最小窗口 1009
    /// 两侧仍有余量。
    pub(crate) fn permission_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        div()
            .id("permission-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("permission-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_permission_form();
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
                            .id("permission-modal-card")
                            .occlude()
                            .w(px(PERMISSION_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(self.permission_form(theme, weak, cx)),
                    ),
            )
            .into_any_element()
    }

    /// 移除确认的模态层（ADR-077）。
    ///
    /// 问句带工具与目标的第一行：`确认移除这条批准？ (exec_command · ls -la)`。理由与
    /// 黑名单那一条相同——行尾现在并排「编辑 / 移除」，行内两击只差一圈红边框，点错的
    /// 那次在截图里发生过（ADR-070/071/075）。
    pub(crate) fn permission_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some((tool, target)) = &self.permission_delete_pending else {
            // `render` 只在 `Some` 时挂这一层；留一个空元素而不是 panic。
            return div().into_any_element();
        };
        let label = permission_rule_label(tool, target);
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        // 遮罩与卡片是兄弟节点：遮罩可点、点掉即取消，卡片自己 `occlude`（ADR-091）。
        div()
            .id("permission-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("permission-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_permission_delete();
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
                            .id("permission-delete-card")
                            .occlude()
                            .w(px(PERMISSION_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(format!(
                                "{} ({label})",
                                tr(self.lang, "guiPermissionDeleteConfirm")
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
                                        .id("cancel-permission-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_permission_delete();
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
                                        .id("confirm-permission-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_permission_delete();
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

    /// Re-read both policy tables after a write.
    ///
    /// Both, not just the one that changed: they are two tables read by one page
    /// pair, and a reload that touched only one would leave the other page showing
    /// rules a write had just removed from the database.
    pub(crate) fn reload_policies(&mut self) -> Result<(), String> {
        let (permission_rules, deny_rules, deny_problems) = {
            let Some(store) = self.store.as_ref() else {
                return Err(trf(
                    self.lang,
                    "guiLoadPoliciesFailed",
                    &["database is not open"],
                ));
            };
            let permission_rules = store
                .list_permission_rules()
                .map_err(|error| trf(self.lang, "guiLoadPoliciesFailed", &[&error.to_string()]))?;
            let (deny_rules, deny_problems) = store
                .list_deny_rules()
                .map_err(|error| trf(self.lang, "guiLoadPoliciesFailed", &[&error.to_string()]))?;
            (permission_rules, deny_rules, deny_problems)
        };
        self.data.permission_rules = permission_rules;
        // A filter that names a tool with no rules left is dropped here rather than
        // kept: the source keeps it and its `<select>` then *displays* "all" while
        // still filtering by the vanished tool (see `prune_permission_tool`).
        self.permission_tool =
            prune_permission_tool(self.permission_tool.as_ref(), &self.data.permission_rules);

        self.data.deny_rules = deny_rules;
        self.data.deny_problems = deny_problems;
        Ok(())
    }
}

/// 白名单行末的「编辑 / 移除」：源删除按钮是 `btn-danger` 红字红框；编辑是桌面
/// 扩展（ADR-077），保留在左，删除在右并继续走确认层。
fn permission_row_actions(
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
                "permission",
                row_id,
                tr(lang, "modelEdit"),
                false,
                false,
            )
            .click(theme, move |_, window, app| on_edit(window, app)),
        )
        .child(
            div()
                .id(SharedString::from(format!("delete-permission-{row_id}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.danger)
                .text_xs()
                .text_color(theme.red)
                .cursor_pointer()
                .child(tr(lang, "permissionRulesRemove"))
                .click(theme, move |_, window, app| on_delete(window, app)),
        )
        .into_any_element()
}
