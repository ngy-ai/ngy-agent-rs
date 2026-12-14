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
                "文件不存在。缺失或无法解析都按「没有规则」处理：Agent 会重新询问，\
                         而不是自动放行。",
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
                let action = if self.writable {
                    let remove_tool = rule.tool.clone();
                    let remove_target = rule.target.clone();
                    let armed = self
                        .confirm_permission_delete
                        .as_ref()
                        .is_some_and(|(tool, target)| tool == &rule.tool && target == &rule.target);
                    let target_weak = weak.clone();
                    Some(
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
                    )
                } else {
                    None
                };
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
            if self.writable {
                "一条规则只记住「一个工具 + 一个精确目标」，因此不会悄悄覆盖到别的命令或文件。\
                     移除后 Agent 会重新询问。目标按记录时的原文显示，不裁剪空白。"
            } else {
                "只读视图：规则由 web 管理端（或授权弹窗的「总是允许」）写入 \
                     data/permission_rules.json。"
            },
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
        if !self.writable {
            self.permission_write_error = Some(tr(self.lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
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

    /// The blacklist: tool calls that never run and never ask. The source page
    /// leads with the entries that failed to parse, and so does this one — those
    /// are the rules the user thinks are enforced but which the tasks ignore.
    ///
    /// In write mode the page gains the add form and a remove button per rule. The
    /// form is the source's, minus two pickers: the tool is typed instead of chosen
    /// from a `select` of registered names, and an argument's field is typed instead
    /// of chosen from that tool's schema. Both are free text on the route anyway, and
    /// a dropdown of one entry ("no tool selected") teaches nothing.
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

        // The toolbar opens the form; the error line sits beside it because a refusal
        // can come from a delete, which has no form to hold a message.
        let mut toolbar = h_flex().items_center().gap_3();
        if self.writable && !self.deny_form_open {
            let target = weak.clone();
            toolbar = toolbar.child(
                action_button(theme, tr(self.lang, "denyListAddTitle"), false)
                    .id("new-deny-rule")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_deny_form(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        if let Some(error) = &self.deny_write_error {
            toolbar = toolbar.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        content = content.child(toolbar);

        if self.deny_form_open {
            content = content.child(self.deny_form(theme, weak.clone(), cx));
        }

        if data.deny_rules.is_empty() {
            content = content.child(empty_note(theme, tr(self.lang, "denyListEmpty")));
        }
        for rule in &data.deny_rules {
            let action = if self.writable {
                let remove_id = rule.id.clone();
                let armed = self.confirm_deny_delete.as_deref() == Some(remove_id.as_str());
                let target = weak.clone();
                Some(
                    div()
                        .id(SharedString::from(format!("remove-deny-{remove_id}")))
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
                            let remove_id = remove_id.clone();
                            let _ = target.update(app, |this, cx| {
                                this.click_remove_deny_rule(remove_id);
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                )
            } else {
                None
            };
            content = content.child(deny_rule_card(theme, rule, action, self.lang));
        }

        content = content.child(div().text_xs().text_color(theme.muted_foreground).child(
            if self.writable {
                "规则写在 data/tool_denylist.json，保存后下一次工具调用即生效。\
                     无法解析的条目在保存时会被丢弃——它本来就拦不住任何调用。"
            } else {
                tr(self.lang, "guiDenyListReadOnly")
            },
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
}
