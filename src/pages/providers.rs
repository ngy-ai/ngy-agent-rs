//! The providers page and its form: endpoints, protocols and the key that is
//! never shown once stored.
//!
//! The same `null` in a patch means five different things here (name, key,
//! protocol, base URL, rpm), so the form sends `Unset` for anything untouched
//! and an empty string for "clear the key" (ADR-037).

use crate::*;

impl Shell {
    /// 提供商：一个端点一行。列表沿用源面板的列（协议 / Base URL / RPM / 模型数），
    /// 写模式下多一列操作与一张新建／编辑表单。
    pub(crate) fn providers_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut toolbar = h_flex().items_center().gap_3();
        if self.writable {
            let target = weak.clone();
            toolbar = toolbar.child(
                action_button(theme, tr(self.lang, "providerFormCreate"), false)
                    .id("new-provider")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_provider_create(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        if let Some(error) = &self.provider_write_error {
            toolbar = toolbar.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        let mut rows = v_flex();
        // The box filters the list already in hand, so the count and the rows come from
        // the same pass — no second query, and no chance of the two disagreeing.
        let query = self.provider_search.read(cx).value().to_string();
        let visible: Vec<&Provider> = data
            .providers
            .iter()
            .filter(|provider| provider_matches(&query, provider))
            .collect();
        if data.providers.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "providerListEmpty")));
        } else if visible.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "managerSearchNoMatch")));
        }
        for provider in &visible {
            let mut row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .w(px(PROVIDER_NAME_WIDTH))
                        .min_w(px(0.))
                        .flex_shrink_0()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(provider.name.clone()),
                )
                .child(
                    div()
                        .w(px(PROVIDER_PROTOCOL_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(provider.protocol.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(dash_if_empty(&provider.base_url)),
                )
                .child(
                    div()
                        .w(px(PROVIDER_RPM_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .child(if provider.rpm_limit > 0 {
                            provider.rpm_limit.to_string()
                        } else {
                            tr(self.lang, "providerRpmUnlimited").to_string()
                        }),
                )
                .child(
                    div()
                        .w(px(PROVIDER_MODELS_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .child(provider.model_count.to_string()),
                );

            if self.writable {
                let provider_id = provider.provider_id.clone();
                let edit_id = provider.provider_id.clone();
                let delete_id = provider.provider_id.clone();
                let edit_target = weak.clone();
                let delete_target = weak.clone();
                let armed = self.confirm_provider_delete.as_deref() == Some(provider_id.as_str());
                row = row.child(row_actions(
                    theme,
                    self.lang,
                    "provider",
                    &provider_id,
                    armed,
                    PROVIDER_ACTIONS_WIDTH,
                    move |window, app| {
                        let _ = edit_target.update(app, |this, cx| {
                            this.open_provider_editor(edit_id.clone(), window, cx);
                            cx.notify();
                        });
                    },
                    move |_, app| {
                        let provider_id = delete_id.clone();
                        let _ = delete_target.update(app, |this, cx| {
                            this.click_delete_provider(provider_id);
                            cx.notify();
                        });
                    },
                ));
            }
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("providers-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.providers_scroll)
            .child(toolbar)
            .child(manager_search_bar(
                theme,
                &self.provider_search,
                visible.len(),
                data.providers.len(),
                self.lang,
            ));
        if self.provider_form_open {
            page = page.child(self.provider_form(theme, weak.clone()));
        }
        page.child(
            table_frame(theme)
                .child(provider_header(theme, self.writable, self.lang))
                .child(rows),
        )
        .into_any_element()
    }

    /// 提供商的表单。协议是四个 chip（源面板的 `PROVIDER_PROTOCOL_OPTIONS`），
    /// 加上一个「库里已有的、不在选项里的值」的 chip——`bedrock` 能建出来但源面板
    /// 没列它，把它藏起来会让一次保存静默换掉协议。
    pub(crate) fn provider_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = match &self.provider_editing {
            None => tr(self.lang, "providerFormCreate").to_string(),
            Some(provider_id) => self
                .data
                .providers
                .iter()
                .find(|provider| &provider.provider_id == provider_id)
                .map(|provider| trf(self.lang, "guiEditingName", &[&provider.name]))
                .unwrap_or_else(|| tr(self.lang, "providerFormEdit").to_string()),
        };
        let submit_label = if self.provider_editing.is_some() {
            tr(self.lang, "providerFormSave")
        } else {
            tr(self.lang, "guiCreate")
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        let mut protocols: Vec<String> = dao_rs::PROVIDER_PROTOCOL_OPTIONS
            .iter()
            .map(|name| (*name).to_string())
            .collect();
        if !protocols.iter().any(|name| name == &self.provider_protocol) {
            protocols.push(self.provider_protocol.clone());
        }
        let mut protocol_chips = h_flex().flex_wrap().gap_1();
        for protocol in protocols {
            let selected = protocol == self.provider_protocol;
            let target = weak.clone();
            let clicked = protocol.clone();
            protocol_chips = protocol_chips.child(
                div()
                    .id(SharedString::from(format!("provider-protocol-{protocol}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected {
                        theme.primary
                    } else {
                        theme.border
                    })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(protocol)
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let _ = target.update(app, |this, cx| {
                            this.provider_protocol = clicked;
                            cx.notify();
                        });
                    }),
            );
        }

        // The stored key is never read back. On an edit the field starts empty and
        // means "leave it"; the chip is the only way to say "empty it" (ADR-037).
        let key_state = match (self.provider_editing.is_some(), self.provider_key_length) {
            (true, Some(length)) if length > 0 => {
                trf(self.lang, "guiKeyConfigured", &[&length.to_string()])
            }
            (true, _) => tr(self.lang, "guiKeyMissing").to_string(),
            _ => tr(self.lang, "guiKeyNotEchoed").to_string(),
        };
        let mut key_line = h_flex().items_center().gap_2().child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(if self.provider_clear_key {
                    tr(self.lang, "guiKeyClearOnSave").to_string()
                } else {
                    key_state
                }),
        );
        if self.provider_editing.is_some() && self.provider_key_length.unwrap_or(0) > 0 {
            let target = weak.clone();
            key_line = key_line.child(
                div()
                    .id("provider-clear-key")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if self.provider_clear_key {
                        theme.danger
                    } else {
                        theme.border
                    })
                    .text_color(if self.provider_clear_key {
                        theme.red
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(if self.provider_clear_key {
                        tr(self.lang, "guiKeyClearCancel")
                    } else {
                        tr(self.lang, "guiKeyClear")
                    })
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.provider_clear_key = !this.provider_clear_key;
                            cx.notify();
                        });
                    }),
            );
        }

        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(div().text_sm().child(title))
            .child(
                h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption(tr(self.lang, "guiAgentNamePlaceholder")))
                            .child(Input::new(&self.llm_form_inputs.provider_name).cleanable(true)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .w(px(220.))
                            .child(caption(tr(self.lang, "guiRpmPlaceholderShort")))
                            .child(Input::new(&self.llm_form_inputs.provider_rpm).cleanable(true)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "providerFormProtocol")))
                    .child(protocol_chips),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(
                        self.lang,
                        "guiProviderBaseUrlRequiredPlaceholder",
                    )))
                    .child(Input::new(&self.llm_form_inputs.provider_base_url).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "providerFormApiKey")))
                    .child(Input::new(&self.llm_form_inputs.provider_key).cleanable(true)),
            )
            .child(key_line)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, submit_label, false)
                            .id("submit-provider")
                            .click(theme, move |_, _, app| {
                                let _ = submit_target.update(app, |this, cx| {
                                    this.submit_provider(cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "modelFormCancel"), false)
                            .id("cancel-provider")
                            .click(theme, move |_, _, app| {
                                let _ = cancel_target.update(app, |this, cx| {
                                    this.provider_form_open = false;
                                    this.provider_editing = None;
                                    this.provider_write_error = None;
                                    this.provider_clear_key = false;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// Re-read both LLM tables together: a provider edit changes `provider_name` and
    /// `protocol` on every model row, and those two are joined at read time.
    pub(crate) fn reload_llm(&mut self) -> Result<(), String> {
        // 先取语言：闭包与 `&self.store` 同时活着，闭包里读 `self.lang` 会撞借用。
        let lang = self.lang;
        let Some(store) = &self.store else {
            return Ok(());
        };
        self.data.providers = store
            .list_providers()
            .map_err(|error| trf(lang, "guiLoadProvidersFailed", &[&error.to_string()]))?;
        self.data.models = store
            .list_models()
            .map_err(|error| trf(lang, "guiLoadModelsFailed", &[&error.to_string()]))?;
        Ok(())
    }

    pub(crate) fn open_provider_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.provider_form_open = true;
        self.provider_editing = None;
        self.provider_write_error = None;
        self.confirm_provider_delete = None;
        self.provider_protocol = "openai".to_string();
        self.provider_clear_key = false;
        self.provider_key_length = None;
        for input in [
            &self.llm_form_inputs.provider_name,
            &self.llm_form_inputs.provider_base_url,
            &self.llm_form_inputs.provider_key,
            &self.llm_form_inputs.provider_rpm,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    /// Open the form on a stored endpoint. The key field starts **empty** and the
    /// page reports only its length: reading it back would put a credential on the
    /// screen, where a screenshot would capture it (ADR-037).
    pub(crate) fn open_provider_editor(
        &mut self,
        provider_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let provider = self
            .data
            .providers
            .iter()
            .find(|provider| provider.provider_id == provider_id)
            .cloned();
        let Some(provider) = provider else {
            self.provider_write_error = Some("Provider not found.".to_string());
            return;
        };
        self.provider_form_open = true;
        self.provider_editing = Some(provider.provider_id.clone());
        self.provider_write_error = None;
        self.confirm_provider_delete = None;
        self.provider_protocol = provider.protocol.clone();
        self.provider_clear_key = false;
        self.provider_key_length = self.store.as_ref().and_then(|store| {
            store
                .provider_api_key_length(&provider.provider_id)
                .ok()
                .flatten()
        });
        self.llm_form_inputs.provider_name.update(cx, |state, cx| {
            state.set_value(provider.name.clone(), window, cx)
        });
        self.llm_form_inputs
            .provider_base_url
            .update(cx, |state, cx| {
                state.set_value(provider.base_url.clone(), window, cx)
            });
        self.llm_form_inputs
            .provider_key
            .update(cx, |state, cx| state.set_value("", window, cx));
        // `providerToForm` prints `""` for a zero budget, so the field shows empty
        // rather than a misleading "0".
        self.llm_form_inputs.provider_rpm.update(cx, |state, cx| {
            state.set_value(
                if provider.rpm_limit > 0 {
                    provider.rpm_limit.to_string()
                } else {
                    String::new()
                },
                window,
                cx,
            )
        });
    }

    pub(crate) fn submit_provider(&mut self, cx: &mut Context<Self>) {
        self.provider_write_error = None;
        if !self.writable {
            self.provider_write_error = Some(tr(self.lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
        let name = self
            .llm_form_inputs
            .provider_name
            .read(cx)
            .value()
            .trim()
            .to_string();
        let base_url = self
            .llm_form_inputs
            .provider_base_url
            .read(cx)
            .value()
            .trim()
            .to_string();
        let key = self
            .llm_form_inputs
            .provider_key
            .read(cx)
            .value()
            .to_string();
        let rpm_text = self
            .llm_form_inputs
            .provider_rpm
            .read(cx)
            .value()
            .to_string();
        let protocol = self.provider_protocol.clone();
        if name.is_empty() {
            self.provider_write_error = Some(tr(self.lang, "memoryNameRequired").to_string());
            return;
        }
        // `providerBaseUrlRequired`: the source dialog refuses this before posting,
        // and the route would answer 400 with the same sentence.
        if protocol == "anthropic_compatible" && base_url.is_empty() {
            self.provider_write_error = Some(tr(self.lang, "guiBaseUrlRequired").to_string());
            return;
        }
        // `Number(form.rpm_limit) || 0`: anything unparsable is 0, i.e. unlimited.
        // A negative or over-large number is left for the route to refuse.
        let rpm_limit = rpm_text.trim().parse::<i64>().unwrap_or(0);
        let editing = self.provider_editing.clone();
        let clear_key = self.provider_clear_key;

        let written = self.store.as_ref().map(|store| match &editing {
            None => store
                .create_provider(dao_rs::ProviderInput {
                    name,
                    protocol,
                    base_url,
                    api_key: key,
                    rpm_limit,
                })
                .map(|_| ()),
            Some(provider_id) => store
                .update_provider(
                    provider_id,
                    dao_rs::ProviderPatch {
                        name: Some(name),
                        protocol: dao_rs::Patch::Value(protocol),
                        base_url: dao_rs::Patch::Value(base_url),
                        // The form never shows the key, so an empty field means "keep
                        // it"; only the clear chip sends an empty string.
                        api_key: if clear_key {
                            Some(String::new())
                        } else if key.is_empty() {
                            None
                        } else {
                            Some(key)
                        },
                        rpm_limit: dao_rs::Patch::Value(rpm_limit),
                    },
                )
                .map(|_| ()),
        });
        match written {
            None => {}
            Some(Err(error)) => self.provider_write_error = Some(error.detail()),
            Some(Ok(())) => {
                self.provider_form_open = false;
                self.provider_editing = None;
                self.provider_clear_key = false;
                if let Err(error) = self.reload_llm() {
                    self.provider_write_error = Some(error);
                }
            }
        }
    }

    /// Two clicks, and arming another row re-arms that row — the rule every other
    /// page uses. A provider with models is refused by the store with a 409.
    pub(crate) fn click_delete_provider(&mut self, provider_id: String) {
        self.provider_write_error = None;
        if self.confirm_provider_delete.as_deref() != Some(provider_id.as_str()) {
            self.confirm_provider_delete = Some(provider_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_provider(&provider_id));
        self.confirm_provider_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.provider_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.provider_editing.as_deref() == Some(provider_id.as_str()) {
                    self.provider_form_open = false;
                    self.provider_editing = None;
                }
                if let Err(error) = self.reload_llm() {
                    self.provider_write_error = Some(error);
                }
            }
        }
    }
}
