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
//!
//! The pure choice functions live in `forms/deny_choices.rs`.

use std::rc::Rc;

use gpui_kit::component::Disableable as _;

use crate::*;

/// 源 `DenyListManager.jsx` 把整张表单包在 `<form onSubmit>` 里：任一单行输入框
/// 回车都会提交。桌面端没有原生 form，这里给每个单行输入框订同一条回车。
fn deny_submit_on_enter(
    window: &mut Window,
    cx: &mut Context<Shell>,
    input: &Entity<InputState>,
) -> Subscription {
    let weak = cx.weak_entity();
    window.subscribe(input, cx, move |_, event: &InputEvent, _window, app| {
        if !matches!(event, InputEvent::PressEnter { .. }) {
            return;
        }
        let Some(shell) = weak.upgrade() else {
            return;
        };
        shell.update(app, |this, cx| {
            if this.deny_form_open {
                this.submit_deny_rule(cx);
                cx.notify();
            }
        });
    })
}

/// 工具框与理由框：工具变化重画（选择器与参数名都读它），两框回车都提交。
pub(crate) fn deny_form_subscriptions(
    window: &mut Window,
    cx: &mut Context<Shell>,
    tool: &Entity<InputState>,
    reason: &Entity<InputState>,
) -> [Subscription; 2] {
    let weak = cx.weak_entity();
    let tool_subscription =
        window.subscribe(tool, cx, move |_, event: &InputEvent, _window, app| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            match event {
                InputEvent::Change => shell.update(app, |_, cx| cx.notify()),
                InputEvent::PressEnter { .. } => shell.update(app, |this, cx| {
                    if this.deny_form_open {
                        this.submit_deny_rule(cx);
                        cx.notify();
                    }
                }),
                _ => {}
            }
        });
    let reason_subscription = deny_submit_on_enter(window, cx, reason);
    [tool_subscription, reason_subscription]
}

/// One argument row plus the two Enter subscriptions its single-line boxes need.
fn new_deny_arg_row(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (DenyArgRow, [Subscription; 2]) {
    let row = DenyArgRow::new(window, cx, lang);
    let field = deny_submit_on_enter(window, cx, &row.field);
    let value = deny_submit_on_enter(window, cx, &row.value);
    (row, [field, value])
}

/// The initial one-row draft and its subscriptions, built before `Shell` exists.
pub(crate) fn initial_deny_args(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (Vec<DenyArgRow>, Vec<[Subscription; 2]>) {
    let (row, subscriptions) = new_deny_arg_row(window, cx, lang);
    (vec![row], vec![subscriptions])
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
        let (row, subscriptions) = new_deny_arg_row(window, cx, self.lang);
        self.deny_args = vec![row];
        self.deny_arg_subscriptions = vec![subscriptions];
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
        let mut rows: Vec<DenyArgRow> = Vec::new();
        let mut subscriptions: Vec<[Subscription; 2]> = Vec::new();
        for _ in &rule.args {
            let (row, subs) = new_deny_arg_row(window, cx, lang);
            rows.push(row);
            subscriptions.push(subs);
        }
        if rows.is_empty() {
            let (row, subs) = new_deny_arg_row(window, cx, lang);
            rows.push(row);
            subscriptions.push(subs);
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
        self.deny_arg_subscriptions = subscriptions;
    }

    /// Add one argument condition box. A row cannot be added without a window: its
    /// inputs are entities.
    pub(crate) fn add_deny_arg(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.deny_write_error = None;
        let (row, subscriptions) = new_deny_arg_row(window, cx, self.lang);
        self.deny_args.push(row);
        self.deny_arg_subscriptions.push(subscriptions);
    }

    pub(crate) fn remove_deny_arg(&mut self, index: usize) {
        self.deny_write_error = None;
        if index < self.deny_args.len() && deny_arg_removable(self.deny_args.len()) {
            self.deny_args.remove(index);
            if index < self.deny_arg_subscriptions.len() {
                let _ = self.deny_arg_subscriptions.remove(index);
            }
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
        let tool = deny_tool_text(&self.deny_tool_input.read(cx).value());
        if tool.trim().is_empty() {
            self.deny_write_error = Some(tr(self.lang, "denyListToolRequired").to_string());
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
                tr(self.lang, "denyListToolSelect").to_string()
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
                            tr(self.lang, "denyListToolSelect").to_string()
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
                    tr(self.lang, "denyListArgFieldSelect").to_string()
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
                                tr(self.lang, "denyListArgFieldSelect").to_string()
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

            let removable = deny_arg_removable(self.deny_args.len());
            let mut remove = Button::new(SharedString::from(format!("remove-deny-arg-{index}")))
                .compact()
                .text_xs()
                .label("×")
                .tooltip(tr(self.lang, "denyListArgRemove"))
                .accessibility_label(tr(self.lang, "denyListArgRemove"))
                .disabled(!removable);
            if removable {
                let target = weak.clone();
                remove = remove.on_click(move |_, _, app| {
                    let _ = target.update(app, |this, cx| {
                        this.remove_deny_arg(index);
                        cx.notify();
                    });
                });
            }
            let block = v_flex()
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
                        .child(div().flex_1().child(Input::new(&row.value).cleanable(true)))
                        .child(remove),
                );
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
                .child(caption(tr(self.lang, "denyListTool")))
                .child(tool_field)
                .child(div().text_xs().text_color(theme.muted_foreground).child(tr(
                    self.lang,
                    if pick_tool {
                        "guiDenyToolHint"
                    } else {
                        "guiDenyToolRegexHint"
                    },
                ))),
        );
        // 理由自己一行：与匹配方式拆开后它有了整行宽度，长句子不再被 360 px 切掉。
        form = form.child(
            v_flex()
                .gap_1()
                .child(caption(tr(self.lang, "denyListReason")))
                .child(Input::new(&self.deny_reason_input).cleanable(true)),
        );
        form = form.child(
            v_flex()
                .gap_2()
                .child(caption(tr(self.lang, "denyListArgs")))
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
                    Button::new("submit-deny-rule")
                        .primary()
                        .compact()
                        .text_xs()
                        .label(submit_label)
                        .on_click(move |_, _, app| {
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
