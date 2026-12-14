//! The blacklist form: its two pickers, the argument rows, and the two-step
//! checks it runs before a rule reaches the file.
//!
//! The pickers are chips here and `<select>` there. The source's second
//! picker changes with the first, which is why the choices are computed rather
//! than typed (ADR-047).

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
/// or left behind by a hand-edited file — is kept at the head of the list instead of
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
        self.deny_write_error = None;
        self.confirm_deny_delete = None;
        self.deny_tool_match = policy_rs::deny::MATCH_FIXED.to_string();
        self.deny_tool_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.deny_reason_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.deny_args = vec![DenyArgRow::new(window, cx, self.lang)];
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
        if !self.writable {
            self.deny_write_error = Some(tr(self.lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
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
                self.deny_write_error =
                    Some(tr(self.lang, "denyListArgRequired").to_string());
                return;
            }
            args.push(DenyArgumentDraft {
                field,
                match_kind: row.match_kind.clone(),
                value,
            });
        }

        let draft = DenyRuleDraft {
            // Empty, so the route invents the `ui-` id; the desktop form has no id box.
            id: String::new(),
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
        let path = policy_rs::deny::resolve_path(&self.policy_root);
        match policy_rs::deny::add(&path, &rule) {
            Ok(()) => {
                self.deny_form_open = false;
                if let Err(error) = self.reload_policies() {
                    self.deny_write_error = Some(error);
                }
            }
            Err(error) => self.deny_write_error = Some(error.detail()),
        }
    }

    /// `DELETE /api/admin/denylist?id=…`, two clicks. The id is what the file keys on,
    /// so it is the armed state.
    pub(crate) fn click_remove_deny_rule(&mut self, id: String) {
        self.deny_write_error = None;
        if !self.writable {
            self.deny_write_error = Some(tr(self.lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
        if self.confirm_deny_delete.as_deref() != Some(id.as_str()) {
            self.confirm_deny_delete = Some(id);
            return;
        }
        self.confirm_deny_delete = None;
        let path = policy_rs::deny::resolve_path(&self.policy_root);
        match policy_rs::deny::remove(&path, &id) {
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
    /// `submit_deny_rule` still reads one place per value.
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
        let tool_field: AnyElement = if pick_tool {
            let mut chips = h_flex().flex_wrap().gap_1().child(deny_name_chip(
                theme,
                "deny-tool",
                "",
                tr(self.lang, "guiPickTool"),
                tool.is_empty(),
                DenyPickSlot::Tool,
                weak.clone(),
            ));
            for name in &choices {
                chips = chips.child(deny_name_chip(
                    theme,
                    "deny-tool",
                    name,
                    name,
                    tool == *name,
                    DenyPickSlot::Tool,
                    weak.clone(),
                ));
            }
            chips.into_any_element()
        } else {
            div()
                .w(px(360.))
                .child(Input::new(&self.deny_tool_input).cleanable(true))
                .into_any_element()
        };

        let mut rows = v_flex().gap_2();
        for (index, row) in self.deny_args.iter().enumerate() {
            // The field: the declared names, or the text box when the tool has no
            // schema (a pattern, or a tool that takes no arguments).
            let field: AnyElement = if declared.is_empty() {
                div()
                    .w(px(220.))
                    .child(Input::new(&row.field).cleanable(true))
                    .into_any_element()
            } else {
                let value = row.field.read(cx).value().to_string();
                let mut chips = h_flex().flex_wrap().gap_1().child(deny_name_chip(
                    theme,
                    &format!("deny-field-{index}"),
                    "",
                    tr(self.lang, "guiPickArgument"),
                    value.is_empty(),
                    DenyPickSlot::Argument(index),
                    weak.clone(),
                ));
                for name in deny_field_choices(&value, declared) {
                    chips = chips.child(deny_name_chip(
                        theme,
                        &format!("deny-field-{index}"),
                        &name,
                        &name,
                        value == name,
                        DenyPickSlot::Argument(index),
                        weak.clone(),
                    ));
                }
                chips.into_any_element()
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
                            theme,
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
        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(div().text_sm().child(tr(self.lang, "denyListAddTitle")))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(if pick_tool {
                        tr(self.lang, "guiDenyToolHint")
                    } else {
                        tr(self.lang, "guiDenyToolRegexHint")
                    }))
                    .child(tool_field),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_end()
                    .gap_4()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(caption(tr(self.lang, "denyListToolMatch")))
                            .child(deny_matcher_row(
                                theme,
                                &self.deny_tool_match,
                                "deny-tool-kind",
                                DenyMatchSlot::Tool,
                                weak.clone(),
                                self.lang,
                            )),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption(tr(self.lang, "guiDenyReasonPlaceholder")))
                            .child(Input::new(&self.deny_reason_input).cleanable(true)),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(caption(tr(self.lang, "guiDenyArgsHint")))
                    .child(rows)
                    .child(add_arg),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, tr(self.lang, "webSearchSave"), false)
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
                                    this.deny_form_open = false;
                                    this.deny_write_error = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }
}
