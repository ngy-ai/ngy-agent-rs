//! The whitelist and blacklist pages, and the buttons that write the two policy
//! tables (ADR-205).
//!
//! Both rule lists live in `monitor_tasks.db` now, so the launch-time database
//! backup covers them; a removal still asks first because there is no undo beyond
//! that backup (ADR-034), and since ADR-077 the question is a modal layer rather
//! than a second click on the row.

use crate::*;

impl Shell {
    /// The whitelist: approvals the permission gate remembers, one tool plus one
    /// exact target each.
    ///
    /// The source page is one table with a search box, a tool dropdown and ten rules
    /// per page; this view keeps all three. It used to group the rules by tool instead
    /// — that is what the dropdown offered — but a page of a grouped list is either a
    /// page per section (which no one asked for) or a page over a list that is not
    /// rendered in that order, and the counting chips say what the section headers
    /// said. The timestamp is shown although the source table omits it: a remembered
    /// approval has no other way of looking stale.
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

        let panel = v_flex()
            .flex_shrink_0()
            .gap_2()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_6()
                    .child(fact(
                        theme,
                        tr(self.lang, "guiRememberedPermissions"),
                        trf(self.lang, "guiItemCount", &[&view.total.to_string()]),
                    ))
                    .child(fact(
                        theme,
                        tr(self.lang, "overviewStatTools"),
                        trf(
                            self.lang,
                            "guiToolCount",
                            &[&view.options.len().to_string()],
                        ),
                    )),
            );

        let mut content = v_flex().gap_4().child(panel);
        if let Some(error) = &self.permission_write_error {
            content = content.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        // The search box and the tool chips: the source's `ManagerSearch` here, its
        // `<select>` of tools-and-counts there. The chips read from `view.options`,
        // which counts the whole list — a tool whose rules the needle just hid still
        // says how many it has, and that number is how the page answers "did I hide
        // everything, or is this tool empty?".
        content = content.child(manager_search_bar(
            theme,
            &self.permission_search,
            view.matched,
            view.total,
            self.lang,
        ));
        let mut chips = h_flex().gap_1().flex_wrap();
        chips = chips.child(permission_tool_chip(
            theme,
            weak.clone(),
            None,
            trf(self.lang, "guiAllCommands", &[&view.total.to_string()]),
            self.permission_tool.is_none(),
        ));
        for (tool, count) in &view.options {
            chips = chips.child(permission_tool_chip(
                theme,
                weak.clone(),
                Some((*tool).to_string()),
                format!("{tool} ({count})"),
                self.permission_tool.as_deref() == Some(*tool),
            ));
        }
        content = content.child(chips);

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
                // 位置：`row_actions` 只拿它拼 id，不影响任何写。
                let row_id = format!("{index}-{}", rule.tool);
                let action = Some(row_actions(
                    theme,
                    self.lang,
                    "permission",
                    &row_id,
                    false,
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
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(self.lang, "guiPermissionRulesHintLong")),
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

    /// 标题行右端的「新增批准」。
    ///
    /// 与黑名单的「新增规则」同一处、同一个理由（ADR-066/074）：动作按钮挂标题行右端，
    /// 表单开着时先收起来——遮罩盖着按钮，收起来是为了防叠出第二张。
    pub(crate) fn permissions_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let mut actions = h_flex().items_center().gap_3();
        if !self.permission_form_open {
            actions = actions.child(
                action_button(theme, tr(self.lang, "guiPermissionAddTitle"), false)
                    .id("new-permission-rule")
                    .click(theme, move |_, window, app| {
                        let _ = weak.update(app, |this, cx| {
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
                            .child(self.permission_form(theme, weak)),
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
