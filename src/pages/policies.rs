//! The whitelist and blacklist pages, and the remove buttons that rewrite the
//! two policy files.
//!
//! Both files are rewritten whole, pretty-printed exactly as the source does,
//! which is why a removal is a two-click action: there is no undo beyond the
//! backup (ADR-034).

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

        let mut panel = v_flex()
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
                        trf(self.lang, "guiToolCount", &[&view.options.len().to_string()]),
                    ))
                    .child(fact(
                        theme,
                        tr(self.lang, "permissionRulesPath"),
                        data.permission_rules_path.clone(),
                    )),
            );
        if !data.permission_rules_present {
            panel = panel.child(div().text_xs().text_color(theme.muted_foreground).child(
                tr(self.lang, "guiPermissionRulesNoFile"),
            ));
        }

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
            for rule in &view.rows {
                // One handler per row, armed on the pair: the pair is the identity the
                // file keys on, so a refresh between the two clicks cannot move the
                // confirmation to another rule.
                let remove_tool = rule.tool.clone();
                let remove_target = rule.target.clone();
                let armed = self
                    .confirm_permission_delete
                    .as_ref()
                    .is_some_and(|(tool, target)| tool == &rule.tool && target == &rule.target);
                let target_weak = weak.clone();
                let action = Some(
                    div()
                        .id(SharedString::from(format!(
                            "remove-permission-{}-{}",
                            rule.tool, rule.target
                        )))
                        .w(px(PERMISSION_ACTION_WIDTH))
                        .flex_shrink_0()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.danger)
                        .text_xs()
                        .text_color(theme.red)
                        .cursor_pointer()
                        .child(if armed {
                            tr(self.lang, "guiConfirmRemove")
                        } else {
                            tr(self.lang, "permissionRulesRemove")
                        })
                        .click(theme, move |_, _, app| {
                            app.stop_propagation();
                            let tool = remove_tool.clone();
                            let target = remove_target.clone();
                            let _ = target_weak.update(app, |this, cx| {
                                this.click_remove_permission_rule(tool, target);
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                );
                rows = rows.child(permission_rule_row(theme, rule, action));
            }
            content = content.child(table_frame(theme).child(rows));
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
        content = content.child(div().text_xs().text_color(theme.muted_foreground).child(
            tr(self.lang, "guiPermissionRulesHintLong"),
        ));

        v_flex()
            .id("permissions-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.permissions_scroll)
            .child(content)
            .into_any_element()
    }

    /// `DELETE /api/admin/permission-rules?tool=…&target=…`, two clicks.
    ///
    /// The pair is the identity, so the armed state is the pair and not an index: a
    /// reload between the two clicks must not make the second click delete a different
    /// row. Removing an approval only makes the gate ask again, but the click is
    /// destructive all the same, and the source has no undo either.
    pub(crate) fn click_remove_permission_rule(&mut self, tool: String, target: String) {
        self.permission_write_error = None;
        let key = (tool.clone(), target.clone());
        if self.confirm_permission_delete.as_ref() != Some(&key) {
            self.confirm_permission_delete = Some(key);
            return;
        }
        self.confirm_permission_delete = None;
        let path = policy_rs::permission::resolve_path(&self.policy_root);
        match policy_rs::permission::remove(&path, &tool, &target) {
            Ok(()) => {
                if let Err(error) = self.reload_policies() {
                    self.permission_write_error = Some(error);
                }
            }
            Err(error) => self.permission_write_error = Some(error.detail()),
        }
    }

    /// Re-read both policy files after a write.
    ///
    /// Both, not just the one that changed: they are two files read by one page pair,
    /// and a reload that touched only one would leave the other page showing rules a
    /// write had just removed from disk.
    pub(crate) fn reload_policies(&mut self) -> Result<(), String> {
        let root = self.policy_root.clone();
        let permission = policy_rs::permission::load(policy_rs::permission::resolve_path(&root));
        self.data.permission_rules_path = permission.posix_path();
        self.data.permission_rules_present = permission.present;
        self.data.permission_rules = permission.rules;
        // A filter that names a tool with no rules left is dropped here rather than
        // kept: the source keeps it and its `<select>` then *displays* "all" while
        // still filtering by the vanished tool (see `prune_permission_tool`).
        self.permission_tool =
            prune_permission_tool(self.permission_tool.as_ref(), &self.data.permission_rules);

        let deny = policy_rs::deny::load(policy_rs::deny::resolve_path(&root));
        self.data.deny_path = deny.posix_path();
        self.data.deny_present = deny.present;
        self.data.deny_rules = deny.rules;
        self.data.deny_problems = deny.problems;
        Ok(())
    }

    /// 标题行右端的「新增规则」。
    ///
    /// 形状照提供商页与模型页（ADR-066）：标题与说明由壳层画，动作按钮挂标题行右端；
    /// 留在页面内容里会掉到标题下方、并且从左边排起。表单开着时按钮被遮罩挡着本来
    /// 也点不到，这里再收起来一次，免得叠出第二张表单。
    pub(crate) fn denylist_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let mut actions = h_flex().items_center().gap_3();
        if !self.deny_form_open {
            actions = actions.child(
                action_button(theme, tr(self.lang, "denyListAddTitle"), false)
                    .id("new-deny-rule")
                    .click(theme, move |_, window, app| {
                        let _ = weak.update(app, |this, cx| {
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
    /// In write mode the page gains the add form and a remove button per rule. The
    /// form is the source's, minus two pickers: the tool is typed instead of chosen
    /// from a `select` of registered names, and an argument's field is typed instead
    /// of chosen from that tool's schema. Both are free text on the route anyway, and
    /// a dropdown of one entry ("no tool selected") teaches nothing.
    ///
    /// 开表单的按钮不在这一页里，而在标题行（`denylist_header_actions`）。
    pub(crate) fn denylist_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;
        let weak: WeakEntity<Self> = cx.weak_entity();

        let mut content = v_flex().gap_4().child(
            v_flex()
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
                            tr(self.lang, "guiRules"),
                            trf(self.lang, "guiItemCount", &[&data.deny_rules.len().to_string()]),
                        ))
                        .child(fact(
                            theme,
                            tr(self.lang, "guiUnparsable"),
                            trf(self.lang, "guiItemCount", &[&data.deny_problems.len().to_string()]),
                        ))
                        .child(fact(theme, tr(self.lang, "permissionRulesPath"), data.deny_path.clone())),
                )
                .child(div().text_xs().text_color(theme.muted_foreground).child(
                    tr(self.lang, "denyListHint"),
                )),
        );

        if !data.deny_present {
            content = content.child(div().text_xs().text_color(theme.muted_foreground).child(
                tr(self.lang, "guiDenyListNoFile"),
            ));
        }

        if !data.deny_problems.is_empty() {
            let mut list = v_flex().gap_1();
            for problem in &data.deny_problems {
                list = list.child(div().text_xs().child(problem.clone()));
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
        // 失败时对话框已经收起，消息要留在页面上。
        if let Some(error) = &self.deny_write_error {
            content = content.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        if data.deny_rules.is_empty() {
            content = content.child(empty_note(theme, tr(self.lang, "denyListEmpty")));
        }
        for rule in &data.deny_rules {
            let edit_id = rule.id.clone();
            let delete_id = rule.id.clone();
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            // 编辑与移除并排，形状照三张管理表（`row_actions`）。删除不再行内两击：
            // 确认是另一层，带工具匹配器一句话（ADR-075）。
            let action = Some(row_actions(
                theme,
                self.lang,
                "deny",
                &rule.id,
                false,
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
            content = content.child(deny_rule_card(theme, rule, action, self.lang));
        }

        content = content.child(div().text_xs().text_color(theme.muted_foreground).child(
            tr(self.lang, "guiDenyListWriteHint"),
        ));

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
    /// 与提供商表单同一个形状（ADR-068）：挂在窗口根上、整窗遮罩、`occlude` 让点击
    /// 落不到下面那一页。表单里 32 枚工具 chip 会折好几行，所以卡片比提供商的 640
    /// 宽一些，并且自己可滚——最小窗口 1009 下也要能滚到「保存」。
    pub(crate) fn deny_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        div()
            .id("deny-modal")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .child(
                div()
                    .id("deny-modal-card")
                    .w(px(DENY_MODAL_WIDTH))
                    .max_h_full()
                    .overflow_y_scroll()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .child(self.deny_form(theme, weak, cx)),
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
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("deny-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .child(
                v_flex()
                    .id("deny-delete-card")
                    .w(px(DENY_CONFIRM_WIDTH))
                    .gap_3()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .child(
                        div()
                            .text_sm()
                            .child(format!("{} ({label})", tr(self.lang, "guiDenyDeleteConfirm"))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                action_button(theme, tr(self.lang, "modelFormCancel"), false)
                                    .id("cancel-deny-delete")
                                    .click(theme, move |_, _, app| {
                                        let _ = cancel_target.update(app, |this, cx| {
                                            this.cancel_deny_delete();
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child(
                                action_button(theme, tr(self.lang, "guiConfirmDelete"), true)
                                    .id("confirm-deny-delete")
                                    .click(theme, move |_, _, app| {
                                        let _ = confirm_target.update(app, |this, cx| {
                                            this.confirm_deny_delete();
                                            cx.notify();
                                        });
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }
}
