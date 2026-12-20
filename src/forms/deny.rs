//! The blacklist form: its two pickers, the argument rows, and the two-step
//! checks it runs before a rule reaches the database.
//!
//! Both pickers and both matcher rows are dropdowns. The tool picker became one on
//! 2026-12-14 (32 registered names wrap into five rows and push the rest of the
//! form out of the card); the argument-field picker followed on 2026-12-15 (ADR-095),
//! and the fixed/regex matcher chips became dropdowns the same day (ADR-096). The
//! source's second picker changes with the first, which is why the choices are
//! computed rather than typed (ADR-047); the dropdown's first item is still the
//! empty placeholder, so a parsed field can be cleared mid-edit.

use std::rc::Rc;

use crate::*;

/// The tool names the blacklist form's exact-match picker offers.
///
/// `DenyListManager.jsx`:
///
/// ```js
/// const toolNames = (tools || []).map((item) => item.name).filter(Boolean)
/// const exactChoices = tool && !toolNames.includes(tool) ? [tool, ...toolNames] : toolNames
/// ```
///
/// A value the registry does not know — typed as a pattern and then switched to exact,
/// or left behind by a hand-edited rule — is kept at the head of the list instead of
/// being dropped, so switching the matcher never silently rewrites what the operator
/// wrote. The list itself is the same in both match kinds; only the control differs
/// (`deny_pick_tool`).
pub(crate) fn deny_tool_choices(tool: &str, names: &[&'static str]) -> Vec<String> {
    let mut choices: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    if !tool.is_empty() && !names.contains(&tool) {
        choices.insert(0, tool.to_string());
    }
    choices
}

/// `pickTool`: the picker replaces the text box only when there is something to pick.
///
/// A regex stays free text — a pattern is not a name, and offering 32 `<option>`s for
/// `^computer_` would be offering the wrong control.
pub(crate) fn deny_pick_tool(tool_match: &str, choices: &[String]) -> bool {
    tool_match == policy_rs::deny::MATCH_FIXED && !choices.is_empty()
}

/// The argument names the form offers for a tool: the schema's `properties` keys.
///
/// `selectedTool` is looked up by name alone (`toolNames.includes(tool)`) with no
/// regard for the match kind, so a regex that happens to spell a registered name —
/// `grep`, which as a pattern matches exactly that one tool — does offer its
/// arguments. An unknown name has no schema, and that empty answer is what turns the
/// field back into a text box.
pub(crate) fn deny_parameter_names(tool: &str) -> &'static [ToolParam] {
    dao_rs::TOOLS
        .iter()
        .find(|spec| spec.name == tool)
        .map_or(&[], |spec| spec.params)
}

/// One argument row's picker: the declared names, with an undeclared value kept at
/// the head so a stale name stays visible instead of blanking mid-edit.
///
/// ```js
/// fieldChoices = parameterNames.length > 0
///   ? (item.field && !parameterNames.includes(item.field) ? [item.field, ...parameterNames] : parameterNames)
///   : []
/// ```
///
/// The empty answer is the third branch above, and it means "no schema, no picker".
pub(crate) fn deny_field_choices(field: &str, declared: &[ToolParam]) -> Vec<String> {
    // The outer branch of that ternary is `parameterNames.length > 0`: a tool without
    // a schema has no picker, and the current value is not offered as one either.
    if declared.is_empty() {
        return Vec::new();
    }
    let mut choices: Vec<String> = declared
        .iter()
        .map(|param| param.name.to_string())
        .collect();
    if !field.is_empty() && !declared.iter().any(|param| param.name == field) {
        choices.insert(0, field.to_string());
    }
    choices
}

/// What `chooseTool` does to the draft's argument rows when a different tool is
/// picked: a name the new tool does not declare is cleared, not removed, so the row
/// stays where the operator put it and the value box keeps its contents.
///
/// A tool that declares nothing leaves every row alone. Clearing them all — the
/// obvious reading of "the new tool has no parameters" — would erase work that
/// switching back does not bring back, which is why the source returns early.
pub(crate) fn deny_prune_fields(fields: &[String], declared: &[ToolParam]) -> Vec<String> {
    if declared.is_empty() {
        return fields.to_vec();
    }
    fields
        .iter()
        .map(|field| {
            if declared.iter().any(|param| param.name == field.as_str()) {
                field.clone()
            } else {
                String::new()
            }
        })
        .collect()
}

impl Shell {
    /// Open the blacklist form on an empty draft.
    pub(crate) fn open_deny_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.deny_form_open = true;
        self.deny_editing = None;
        self.deny_write_error = None;
        self.deny_delete_pending = None;
        self.deny_tool_match = policy_rs::deny::MATCH_FIXED.to_string();
        self.deny_tool_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.deny_reason_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.deny_args = vec![DenyArgRow::new(window, cx, self.lang)];
    }

    /// 打开表单并填入一条已有规则（ADR-075）。
    ///
    /// 编辑不需要第二条写路径：`Store::add_deny_rule` 的语义本来就是「同 id 替换」，
    /// 所以这里只把 id 记进 `deny_editing`，提交时带回草稿里。源面板没有编辑入口
    /// （`onCreate` / `onDelete` 两条路由），能这么做是因为**路由的语义**允许。
    ///
    /// 参数条件逐行重建：每行两个 `InputState` 是实体，拼不出字符串。一条没有参数
    /// 条件的规则仍然给一行空行——否则表单连第一个条件都加不上。
    pub(crate) fn open_deny_editor(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rule) = self
            .data
            .deny_rules
            .iter()
            .find(|rule| rule.id == id)
            .cloned()
        else {
            // 行在点击与重读之间消失了（别的进程改了库）：不打开一张空表单假装
            // 正在编辑，页面上那条也没了，留一个红字指向刷新也没有意义。
            return;
        };
        self.deny_form_open = true;
        self.deny_editing = Some(rule.id.clone());
        self.deny_write_error = None;
        self.deny_delete_pending = None;
        self.deny_tool_match = if rule.tool.is_regex() {
            policy_rs::deny::MATCH_REGEX.to_string()
        } else {
            policy_rs::deny::MATCH_FIXED.to_string()
        };
        self.deny_tool_input.update(cx, |state, cx| {
            state.set_value(rule.tool.text(), window, cx)
        });
        self.deny_reason_input.update(cx, |state, cx| {
            state.set_value(rule.reason.clone(), window, cx)
        });
        let lang = self.lang;
        let mut rows: Vec<DenyArgRow> = rule
            .args
            .iter()
            .map(|_| DenyArgRow::new(window, cx, lang))
            .collect();
        if rows.is_empty() {
            rows.push(DenyArgRow::new(window, cx, lang));
        }
        for (row, arg) in rows.iter_mut().zip(rule.args.iter()) {
            row.field.update(cx, |state, cx| {
                state.set_value(arg.field.clone(), window, cx)
            });
            row.value
                .update(cx, |state, cx| state.set_value(arg.spec.text(), window, cx));
            row.match_kind = if arg.spec.is_regex() {
                policy_rs::deny::MATCH_REGEX.to_string()
            } else {
                policy_rs::deny::MATCH_FIXED.to_string()
            };
        }
        self.deny_args = rows;
    }

    /// Add one argument condition box. A row cannot be added without a window: its
    /// inputs are entities.
    pub(crate) fn add_deny_arg(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.deny_write_error = None;
        self.deny_args.push(DenyArgRow::new(window, cx, self.lang));
    }

    pub(crate) fn remove_deny_arg(&mut self, index: usize) {
        self.deny_write_error = None;
        if index < self.deny_args.len() && self.deny_args.len() > 1 {
            self.deny_args.remove(index);
        }
    }

    /// A name clicked in one of the form's two pickers.
    ///
    /// The pickers write into the same `InputState` the text box would have owned, so
    /// the value has one home and `submit_deny_rule` needs no second path. Picking a
    /// tool also runs `chooseTool`'s pruning: a row whose field the new tool does not
    /// declare is cleared in place, because a rule naming an argument the tool never
    /// receives is a rule that never matches.
    pub(crate) fn pick_deny_name(
        &mut self,
        value: String,
        slot: DenyPickSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.deny_write_error = None;
        match slot {
            DenyPickSlot::Tool => {
                self.deny_tool_input
                    .update(cx, |state, cx| state.set_value(value.clone(), window, cx));
                let declared = deny_parameter_names(&value);
                let fields: Vec<String> = self
                    .deny_args
                    .iter()
                    .map(|row| row.field.read(cx).value().to_string())
                    .collect();
                for (row, field) in self
                    .deny_args
                    .iter()
                    .zip(deny_prune_fields(&fields, declared))
                {
                    if row.field.read(cx).value().as_ref() != field {
                        row.field
                            .update(cx, |state, cx| state.set_value(field, window, cx));
                    }
                }
            }
            DenyPickSlot::Argument(index) => {
                if let Some(row) = self.deny_args.get_mut(index) {
                    row.field
                        .update(cx, |state, cx| state.set_value(value, window, cx));
                }
            }
        }
        cx.notify();
    }

    /// `POST /api/admin/denylist`, from the form.
    ///
    /// The page's two checks come first, in the same order the source's `submit` does
    /// them: a blank tool is a message, and a half-filled argument row is refused
    /// instead of being sent as "one condition with an empty value" — the prefix that
    /// would then block every call of that tool.
    pub(crate) fn submit_deny_rule(&mut self, cx: &mut Context<Self>) {
        self.deny_write_error = None;
        let tool = self.deny_tool_input.read(cx).value().to_string();
        if tool.trim().is_empty() {
            self.deny_write_error = Some(tr(self.lang, "guiToolNameRequired").to_string());
            return;
        }

        let mut args = Vec::new();
        for row in &self.deny_args {
            let field = row.field.read(cx).value().to_string();
            let value = row.value.read(cx).value().to_string();
            if field.trim().is_empty() && value.trim().is_empty() {
                continue;
            }
            if field.trim().is_empty() || value.trim().is_empty() {
                self.deny_write_error = Some(tr(self.lang, "denyListArgRequired").to_string());
                return;
            }
            args.push(DenyArgumentDraft {
                field,
                match_kind: row.match_kind.clone(),
                value,
            });
        }

        let draft = DenyRuleDraft {
            // 新建时留空，由 `build_rule` 发明 `ui-` id（表单没有 id 框）；编辑时带
            // 回原 id，`add()` 于是替换那一行而不是再挂一条（ADR-075）。
            id: self.deny_editing.clone().unwrap_or_default(),
            tool,
            tool_match: self.deny_tool_match.clone(),
            args,
            reason: self.deny_reason_input.read(cx).value().to_string(),
        };
        let rule = match policy_rs::deny::build_rule(&draft) {
            Ok(rule) => rule,
            Err(error) => {
                self.deny_write_error = Some(error.detail());
                return;
            }
        };
        let Some(store) = self.store.as_ref() else {
            self.deny_write_error = Some(trf(
                self.lang,
                "guiLoadPoliciesFailed",
                &["database is not open"],
            ));
            return;
        };
        match store.add_deny_rule(&rule) {
            Ok(()) => {
                self.deny_form_open = false;
                self.deny_editing = None;
                if let Err(error) = self.reload_policies() {
                    self.deny_write_error = Some(error);
                }
            }
            Err(error) => self.deny_write_error = Some(error.detail()),
        }
    }

    /// 行上的「移除」：不写库，只把确认层打开（ADR-075）。
    ///
    /// 工具匹配器的文字在这里一起取：确认层要写「确认删除这条规则？ (`exec_command`)」，
    /// 而表可能在对话框开着的时候被别的进程改掉——存下文字，问句至少指着用户点的那一行。
    pub(crate) fn open_deny_delete(&mut self, id: String) {
        self.deny_write_error = None;
        let label = self
            .data
            .deny_rules
            .iter()
            .find(|rule| rule.id == id)
            .map(|rule| rule.tool.label())
            .unwrap_or_default();
        self.deny_delete_pending = Some((id, label));
    }

    /// 取消 / 点遮罩（ADR-075）：只收表单层，什么都不写。
    pub(crate) fn cancel_deny_form(&mut self) {
        self.deny_form_open = false;
        self.deny_editing = None;
        self.deny_write_error = None;
    }

    /// 取消：什么都不写，遮罩收起。
    pub(crate) fn cancel_deny_delete(&mut self) {
        self.deny_delete_pending = None;
    }

    /// 确认：按 `deny_delete_pending` 里那个 id 写库。
    ///
    /// 失败时对话框先收起、红字留在页内——遮罩还盖着的话那句话没人看得见
    /// （与 ADR-070 同一处理）。
    pub(crate) fn confirm_deny_delete(&mut self) {
        let Some((id, _)) = self.deny_delete_pending.take() else {
            return;
        };
        self.deny_write_error = None;
        let Some(store) = self.store.as_ref() else {
            self.deny_write_error = Some(trf(
                self.lang,
                "guiLoadPoliciesFailed",
                &["database is not open"],
            ));
            return;
        };
        match store.remove_deny_rule(&id) {
            Ok(()) => {
                if let Err(error) = self.reload_policies() {
                    self.deny_write_error = Some(error);
                }
            }
            Err(error) => self.deny_write_error = Some(error.detail()),
        }
    }

    /// The add form: tool, matcher kind, argument rows, reason.
    ///
    /// One row of arguments is the minimum the source form keeps; dropping the last
    /// one is refused by disabling its button rather than by an error message, because
    /// "remove this condition" and "block the whole tool" are easy to confuse when the
    /// list is empty.
    ///
    /// Two of the five fields are pickers rather than text boxes, because a name the
    /// registry never heard of makes a rule that can never match (ADR-047): the tool,
    /// in exact-match mode, and each argument's field, from the selected tool's
    /// schema. Both write into the same `InputState` the text box would, so
    /// `submit_deny_rule` still reads one place per value. Both are dropdowns
    /// (ADR-078 for the tool, ADR-095 for the argument field).
    pub(crate) fn deny_form(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        let names: Vec<&'static str> = dao_rs::TOOLS.iter().map(|tool| tool.name).collect();
        let tool = self.deny_tool_input.read(cx).value().to_string();
        let choices = deny_tool_choices(&tool, &names);
        let pick_tool = deny_pick_tool(&self.deny_tool_match, &choices);
        let declared = deny_parameter_names(&tool);

        // The tool: every registered name, or the text box when a pattern is being
        // typed. `choices` already carries a value the registry does not know.
        //
        // 32 chips stacked five rows tall and pushed the rest of the form out of the
        // card, so this one picker collapses into a dropdown (2026-12-14). The empty
        // option stays at the head of the list: with chips it was the "选择工具" chip,
        // and it is still the only way back to "no tool picked".
        let tool_field: AnyElement = if pick_tool {
            let value = if tool.is_empty() {
                tr(self.lang, "guiPickTool").to_string()
            } else {
                tool.clone()
            };
            let items: Vec<SelectOption> = std::iter::once(String::new())
                .chain(choices.iter().cloned())
                .map(|name| {
                    let target = weak.clone();
                    let active = tool == name;
                    SelectOption {
                        label: if name.is_empty() {
                            tr(self.lang, "guiPickTool").to_string()
                        } else {
                            name.clone()
                        },
                        active,
                        // 选中即写回同一个 `InputState`（`pick_deny_name`），与 chip 时
                        // 是同一个入口，所以 `submit_deny_rule` 仍然只读一个地方。
                        pick: Rc::new(move |_, window, cx| {
                            let picked = name.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.pick_deny_name(picked, DenyPickSlot::Tool, window, cx);
                            });
                        }),
                    }
                })
                .collect();
            // 向下展开：这一枚在页面中部，菜单从按钮下沿铺开。
            dropdown_button("deny-tool-dropdown", value, items, Anchor::TopLeft)
        } else {
            div()
                .w(px(360.))
                .child(Input::new(&self.deny_tool_input).cleanable(true))
                .into_any_element()
        };

        let mut rows = v_flex().gap_2();
        for (index, row) in self.deny_args.iter().enumerate() {
            // The field: the declared names as a dropdown, or the text box when the
            // tool has no schema (a pattern, or a tool that takes no arguments).
            // The empty option stays at the head of the list — it is the only way
            // back to "no argument picked", matching the source's `<option value="">`.
            let field: AnyElement = if declared.is_empty() {
                div()
                    .w(px(220.))
                    .child(Input::new(&row.field).cleanable(true))
                    .into_any_element()
            } else {
                let value = row.field.read(cx).value().to_string();
                let label = if value.is_empty() {
                    tr(self.lang, "guiPickArgument").to_string()
                } else {
                    value.clone()
                };
                let items: Vec<SelectOption> = std::iter::once(String::new())
                    .chain(deny_field_choices(&value, declared))
                    .map(|name| {
                        let target = weak.clone();
                        let active = value == name;
                        SelectOption {
                            label: if name.is_empty() {
                                tr(self.lang, "guiPickArgument").to_string()
                            } else {
                                name.clone()
                            },
                            active,
                            pick: Rc::new(move |_, window, cx| {
                                let picked = name.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.pick_deny_name(
                                        picked,
                                        DenyPickSlot::Argument(index),
                                        window,
                                        cx,
                                    );
                                });
                            }),
                        }
                    })
                    .collect();
                dropdown_button(
                    SharedString::from(format!("deny-field-{index}")),
                    label,
                    items,
                    Anchor::TopLeft,
                )
            };

            let mut block = v_flex()
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(caption(tr(self.lang, "denyListArgField")))
                        .child(field),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(deny_matcher_row(
                            &row.match_kind,
                            format!("deny-arg-kind-{index}"),
                            DenyMatchSlot::Argument(index),
                            weak.clone(),
                            self.lang,
                        ))
                        .child(div().flex_1().child(Input::new(&row.value).cleanable(true))),
                );
            if self.deny_args.len() > 1 {
                let target = weak.clone();
                block = block.child(
                    h_flex().child(
                        div()
                            .id(SharedString::from(format!("remove-deny-arg-{index}")))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .cursor_pointer()
                            .child(tr(self.lang, "denyListArgRemove"))
                            .click(theme, move |_, _, app| {
                                let _ = target.update(app, |this, cx| {
                                    this.remove_deny_arg(index);
                                    cx.notify();
                                });
                            }),
                    ),
                );
            }
            rows = rows.child(block);
        }

        let add_arg_target = weak.clone();
        let add_arg = action_button(theme, tr(self.lang, "denyListArgAdd"), false)
            .id("add-deny-arg")
            .click(theme, move |_, window, app| {
                let _ = add_arg_target.update(app, |this, cx| {
                    this.add_deny_arg(window, cx);
                    cx.notify();
                });
            });

        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        // 标题与提交按钮随模式换字：编辑时标题写「编辑：`exec_command`」，用户才看得
        // 出这一次保存会替换哪一条（ADR-075）。
        let title = match &self.deny_editing {
            None => tr(self.lang, "denyListAddTitle").to_string(),
            Some(id) => self
                .data
                .deny_rules
                .iter()
                .find(|rule| &rule.id == id)
                .map(|rule| trf(self.lang, "guiEditingName", &[&rule.tool.label()]))
                .unwrap_or_else(|| tr(self.lang, "denyListAddTitle").to_string()),
        };
        let submit_label = if self.deny_editing.is_some() {
            tr(self.lang, "webSearchSave")
        } else {
            tr(self.lang, "denyListSubmit")
        };
        let mut form = v_flex().gap_3().child(div().text_sm().child(title));
        // 工具匹配独占第一行（用户要求）：它决定下面那个格子是「选工具」还是「填模式」，
        // 所以得先读它再读选择器。与理由并排时它被挤在左侧一小块，后来两枚 chip 又
        // 收成一枚下拉（ADR-096），但位置仍在标题下的第一行（ADR-076）。
        form = form.child(
            v_flex()
                .gap_1()
                .child(caption(tr(self.lang, "denyListToolMatch")))
                .child(deny_matcher_row(
                    &self.deny_tool_match,
                    "deny-tool-kind",
                    DenyMatchSlot::Tool,
                    weak.clone(),
                    self.lang,
                )),
        );
        form = form.child(
            v_flex()
                .gap_1()
                .child(caption(if pick_tool {
                    tr(self.lang, "guiDenyToolHint")
                } else {
                    tr(self.lang, "guiDenyToolRegexHint")
                }))
                .child(tool_field),
        );
        // 理由自己一行：与匹配方式拆开后它有了整行宽度，长句子不再被 360 px 切掉。
        form = form.child(
            v_flex()
                .gap_1()
                .child(caption(tr(self.lang, "guiDenyReasonPlaceholder")))
                .child(Input::new(&self.deny_reason_input).cleanable(true)),
        );
        form = form.child(
            v_flex()
                .gap_2()
                .child(caption(tr(self.lang, "guiDenyArgsHint")))
                .child(rows)
                .child(add_arg),
        );
        // 提交被拒时遮罩还盖着整页，红字必须画在卡片里，否则那句话没人看得见
        // （与 ADR-070 的理由相同）。
        if let Some(error) = &self.deny_write_error {
            form = form.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        form.child(
            h_flex()
                .gap_2()
                .child(
                    action_button(theme, submit_label, false)
                        .id("submit-deny-rule")
                        .click(theme, move |_, _, app| {
                            let _ = submit_target.update(app, |this, cx| {
                                this.submit_deny_rule(cx);
                                cx.notify();
                            });
                        }),
                )
                .child(
                    action_button(theme, tr(self.lang, "modelFormCancel"), false)
                        .id("cancel-deny-rule")
                        .click(theme, move |_, _, app| {
                            let _ = cancel_target.update(app, |this, cx| {
                                this.cancel_deny_form();
                                cx.notify();
                            });
                        }),
                ),
        )
        .into_any_element()
    }
}
