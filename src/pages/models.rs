//! The models page and its form.
//!
//! A model belongs to a provider bucket, so the form's provider list is the
//! endpoint's canonical protocol and normalised URL — not its display name.

use crate::*;

impl Shell {
    /// 标题行右端的两枚按钮：刷新与新建。形状照提供商页（ADR-066）：标题与说明
    /// 由壳层画，按钮挂在标题行右端；留在页面内容里的话，它会掉到标题下方、
    /// 并且从左边排起。
    pub(crate) fn models_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        // 刷新不是写操作：只读窗口里数据也会被别的进程改（web 端在写这个库），
        // 所以它一直在，且不受 `writable` 影响。
        let refresh_target = weak.clone();
        // 「新建」在只读窗口里也画出来：理由同提供商页——藏起来的话，看到的是
        // 「这个页面没有添加功能」，而不是「这个窗口只读」。点了给一句原因。
        let create_target = weak;
        let writable = self.writable;
        h_flex()
            .items_center()
            .gap_3()
            .child(
                action_button(theme, tr(self.lang, "modelListRefresh"), false)
                    .id("refresh-models")
                    .click(theme, move |_, _, app| {
                        let _ = refresh_target.update(app, |this, cx| {
                            this.model_write_error = this.reload_llm().err();
                            // 重读之后，待确认的那个 id 可能已经不在了；留着它会让下一次
                            // 点击删掉一个用户没在看的目标。
                            this.confirm_model_delete = None;
                            cx.notify();
                        });
                    }),
            )
            .child(
                action_button(theme, tr(self.lang, "modelFormCreate"), false)
                    .id("new-model")
                    .click(theme, move |_, window, app| {
                        let _ = create_target.update(app, |this, cx| {
                            if writable {
                                this.open_model_create(window, cx);
                            } else {
                                this.model_write_error =
                                    Some(tr(this.lang, "guiReadOnlyNoWrite").to_string());
                            }
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    /// 模型：一行是「某个端点上的一个模型名」。提供商只能从已有端点里选——模型离开
    /// 端点就无法构建，源路由也会以 400 拒绝。
    pub(crate) fn models_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut rows = v_flex();
        let query = self.model_search.read(cx).value().to_string();
        let provider_filter = self.model_filter_provider.clone();
        let visible: Vec<&Model> = data
            .models
            .iter()
            .filter(|model| {
                model_matches(&query, model)
                    && model_filter_matches(
                        provider_filter.as_deref(),
                        self.model_filter_tools,
                        self.model_filter_image,
                        self.model_filter_thinking,
                        model,
                    )
            })
            .collect();
        if data.models.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "modelListEmpty")));
        } else if visible.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "managerSearchNoMatch")));
        }
        for model in &visible {
            let provider = if model.provider_name.is_empty() {
                "-".to_string()
            } else if model.protocol.is_empty() {
                model.provider_name.clone()
            } else {
                format!("{} · {}", model.provider_name, model.protocol)
            };
            let mut row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .w(px(MODEL_NAME_WIDTH))
                        .min_w(px(0.))
                        .flex_shrink_0()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(model.name.clone()),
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
                        .child(provider),
                )
                .child(flag_cell(
                    theme,
                    MODEL_FLAG_WIDTH,
                    model.supports_tool_calls,
                    self.lang,
                ))
                .child(flag_cell(
                    theme,
                    MODEL_FLAG_WIDTH,
                    model.supports_image_input,
                    self.lang,
                ))
                .child(flag_cell(
                    theme,
                    MODEL_THINKING_WIDTH,
                    model.thinking_mode,
                    self.lang,
                ))
                .child(
                    div()
                        .w(px(MODEL_CONTEXT_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{}/{}",
                            token_count(model.max_input_tokens),
                            token_count(model.max_output_tokens)
                        )),
                );

            // 操作列在只读窗口里也在——两枚按钮是灰的，点了说原因。理由同提供商页
            // （ADR-065）：整列消失时，看不出是「没有这个功能」还是「这个窗口只读」。
            let model_id = model.model_id.clone();
            let edit_id = model.model_id.clone();
            let delete_id = model.model_id.clone();
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            let armed = self.writable
                && self.confirm_model_delete.as_deref() == Some(model_id.as_str());
            let writable = self.writable;
            row = row.child(row_actions(
                theme,
                self.lang,
                "model",
                &model_id,
                armed,
                writable,
                MODEL_ACTIONS_WIDTH,
                move |window, app| {
                    let _ = edit_target.update(app, |this, cx| {
                        if writable {
                            this.open_model_editor(edit_id.clone(), window, cx);
                        } else {
                            this.model_write_error =
                                Some(tr(this.lang, "guiReadOnlyNoWrite").to_string());
                        }
                        cx.notify();
                    });
                },
                move |_, app| {
                    let model_id = delete_id.clone();
                    let _ = delete_target.update(app, |this, cx| {
                        if writable {
                            this.click_delete_model(model_id);
                        } else {
                            this.model_write_error =
                                Some(tr(this.lang, "guiReadOnlyNoWrite").to_string());
                        }
                        cx.notify();
                    });
                },
            ));
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("models-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.models_scroll);
        // 写失败/只读的提示留在页内第一行：按钮已经挪到标题行右侧，理由同提供商页
        // （ADR-066）——红字跟着上去会把标题挤走。
        if let Some(error) = &self.model_write_error {
            page = page.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        page = page.child(self.model_filter_bar(
            theme,
            visible.len(),
            data.models.len(),
            weak.clone(),
        ));
        if self.model_form_open {
            page = page.child(self.model_form(theme, weak.clone()));
        }
        page.child(
            table_frame(theme)
                .child(model_header(theme, self.lang))
                .child(rows),
        )
        .into_any_element()
    }

    /// 搜索行：属性过滤 chips 在输入框**前边**（用户指定）。Provider 一档是当前
    /// 端点之一的 chips，三个布尔列各是一个三态 chip：一次点击在 全部 → 是 → 否
    /// 之间循环，当前档写在 chip 上，不点开也看得见。
    fn model_filter_bar(
        &self,
        theme: &Theme,
        matched: usize,
        total: usize,
        weak: WeakEntity<Self>,
    ) -> AnyElement {
        let chip = |theme: &Theme, active: bool| {
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if active { theme.primary } else { theme.border })
                .text_color(if active {
                    theme.primary
                } else {
                    theme.muted_foreground
                })
                .text_xs()
                .cursor_pointer()
        };

        let mut provider_chips = h_flex().flex_wrap().gap_1();
        let all_target = weak.clone();
        provider_chips = provider_chips.child(
            chip(theme, self.model_filter_provider.is_none())
                .id("model-filter-provider-all")
                .child(tr(self.lang, "modelFilterAll"))
                .click(theme, move |_, _, app| {
                    let _ = all_target.update(app, |this, cx| {
                        this.model_filter_provider = None;
                        cx.notify();
                    });
                }),
        );
        for provider in &self.data.providers {
            let selected =
                self.model_filter_provider.as_deref() == Some(provider.provider_id.as_str());
            let target = weak.clone();
            let provider_id = provider.provider_id.clone();
            provider_chips = provider_chips.child(
                chip(theme, selected)
                    .id(SharedString::from(format!("model-filter-provider-{provider_id}")))
                    .child(provider.name.clone())
                    .click(theme, move |_, _, app| {
                        let provider_id = provider_id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.model_filter_provider = Some(provider_id);
                            cx.notify();
                        });
                    }),
            );
        }

        let mut flag_chips = h_flex().flex_wrap().gap_1();
        for (label, filter, key) in [
            (tr(self.lang, "modelListToolCalls"), self.model_filter_tools, 0usize),
            (tr(self.lang, "modelListImageInput"), self.model_filter_image, 1),
            (tr(self.lang, "modelListThinking"), self.model_filter_thinking, 2),
        ] {
            let target = weak.clone();
            let value = filter.label(self.lang);
            flag_chips = flag_chips.child(
                chip(theme, filter != ModelFlagFilter::Any)
                    .id(SharedString::from(format!("model-filter-{key}-{}", filter.id())))
                    .child(format!("{label} · {value}"))
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            let next = match key {
                                0 => &mut this.model_filter_tools,
                                1 => &mut this.model_filter_image,
                                _ => &mut this.model_filter_thinking,
                            };
                            *next = match *next {
                                ModelFlagFilter::Any => ModelFlagFilter::Yes,
                                ModelFlagFilter::Yes => ModelFlagFilter::No,
                                ModelFlagFilter::No => ModelFlagFilter::Any,
                            };
                            cx.notify();
                        });
                    }),
            );
        }

        // 长语言下这一行会超过窗口宽度：折行而不是把输入框推出窗口
        // （ADR-064 的 `min-width: auto` 教训）。
        h_flex()
            .items_center()
            .flex_wrap()
            .gap_3()
            .child(provider_chips)
            .child(flag_chips)
            .child(div().w(px(320.)).child(Input::new(&self.model_search).cleanable(true)))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} {matched}/{total}",
                        tr(self.lang, "managerSearchResult")
                    )),
            )
            .into_any_element()
    }

    pub(crate) fn model_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = match &self.model_editing {
            None => tr(self.lang, "modelFormCreate").to_string(),
            Some(model_id) => self
                .data
                .models
                .iter()
                .find(|model| &model.model_id == model_id)
                .map(|model| trf(self.lang, "guiEditingName", &[&model.name]))
                .unwrap_or_else(|| tr(self.lang, "modelFormEdit").to_string()),
        };
        let submit_label = if self.model_editing.is_some() {
            tr(self.lang, "modelFormSave")
        } else {
            tr(self.lang, "guiCreate")
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        // A model has to hang off an endpoint; when there is none the form says so
        // instead of offering an empty chip row (`modelProviderRequired` in the source).
        let mut provider_chips = h_flex().flex_wrap().gap_1();
        if self.data.providers.is_empty() {
            provider_chips = provider_chips.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(tr(self.lang, "guiModelNoProviders")),
            );
        }
        for provider in &self.data.providers {
            let selected =
                self.model_provider_choice.as_deref() == Some(provider.provider_id.as_str());
            let target = weak.clone();
            let provider_id = provider.provider_id.clone();
            provider_chips = provider_chips.child(
                div()
                    .id(SharedString::from(format!("model-provider-{provider_id}")))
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
                    .child(format!("{} · {}", provider.name, provider.protocol))
                    .click(theme, move |_, _, app| {
                        let provider_id = provider_id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.model_provider_choice = Some(provider_id);
                            cx.notify();
                        });
                    }),
            );
        }

        let mut flag_chips = h_flex().flex_wrap().gap_1();
        for (label, on, key) in [
            (tr(self.lang, "modelFormToolCalls"), self.model_tools, 0usize),
            (tr(self.lang, "modelFormImageInput"), self.model_image, 1),
            (tr(self.lang, "modelFormThinking"), self.model_thinking, 2),
        ] {
            let target = weak.clone();
            flag_chips = flag_chips.child(
                div()
                    .id(SharedString::from(format!("model-flag-{key}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if on { theme.primary } else { theme.border })
                    .text_color(if on {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(label)
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            match key {
                                0 => this.model_tools = !this.model_tools,
                                1 => this.model_image = !this.model_image,
                                _ => this.model_thinking = !this.model_thinking,
                            }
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
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiModelNameLongPlaceholder")))
                    .child(Input::new(&self.llm_form_inputs.model_name).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "overviewStatProviders")))
                    .child(provider_chips),
            )
            .child(v_flex().gap_1().child(caption(tr(self.lang, "guiCapabilities"))).child(flag_chips))
            .child(
                h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption(tr(self.lang, "guiModelInputTokensPlaceholder")))
                            .child(
                                Input::new(&self.llm_form_inputs.model_input_tokens)
                                    .cleanable(true),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption(tr(self.lang, "guiModelOutputTokensPlaceholder")))
                            .child(
                                Input::new(&self.llm_form_inputs.model_output_tokens)
                                    .cleanable(true),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, submit_label, false)
                            .id("submit-model")
                            .click(theme, move |_, _, app| {
                                let _ = submit_target.update(app, |this, cx| {
                                    this.submit_model(cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "modelFormCancel"), false)
                            .id("cancel-model")
                            .click(theme, move |_, _, app| {
                                let _ = cancel_target.update(app, |this, cx| {
                                    this.model_form_open = false;
                                    this.model_editing = None;
                                    this.model_write_error = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn open_model_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model_form_open = true;
        self.model_editing = None;
        self.model_write_error = None;
        self.confirm_model_delete = None;
        self.model_provider_choice = self
            .data
            .providers
            .first()
            .map(|provider| provider.provider_id.clone());
        self.model_tools = true;
        self.model_image = false;
        self.model_thinking = false;
        for input in [
            &self.llm_form_inputs.model_name,
            &self.llm_form_inputs.model_input_tokens,
            &self.llm_form_inputs.model_output_tokens,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    pub(crate) fn open_model_editor(
        &mut self,
        model_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let model = self
            .data
            .models
            .iter()
            .find(|model| model.model_id == model_id)
            .cloned();
        let Some(model) = model else {
            self.model_write_error = Some("Model not found.".to_string());
            return;
        };
        self.model_form_open = true;
        self.model_editing = Some(model.model_id.clone());
        self.model_write_error = None;
        self.confirm_model_delete = None;
        // A stored model whose provider is gone keeps its id here; the save then
        // reports the same 400 the route does, which is better than silently
        // re-pointing the row at whichever endpoint happens to be first.
        self.model_provider_choice = Some(model.provider_id.clone());
        self.model_tools = model.supports_tool_calls;
        self.model_image = model.supports_image_input;
        self.model_thinking = model.thinking_mode;
        self.llm_form_inputs.model_name.update(cx, |state, cx| {
            state.set_value(model.name.clone(), window, cx)
        });
        self.llm_form_inputs
            .model_input_tokens
            .update(cx, |state, cx| {
                state.set_value(
                    if model.max_input_tokens > 0 {
                        model.max_input_tokens.to_string()
                    } else {
                        String::new()
                    },
                    window,
                    cx,
                )
            });
        self.llm_form_inputs
            .model_output_tokens
            .update(cx, |state, cx| {
                state.set_value(
                    if model.max_output_tokens > 0 {
                        model.max_output_tokens.to_string()
                    } else {
                        String::new()
                    },
                    window,
                    cx,
                )
            });
    }

    pub(crate) fn submit_model(&mut self, cx: &mut Context<Self>) {
        self.model_write_error = None;
        if !self.writable {
            self.model_write_error = Some(tr(self.lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
        let name = self
            .llm_form_inputs
            .model_name
            .read(cx)
            .value()
            .trim()
            .to_string();
        if name.is_empty() {
            self.model_write_error = Some(tr(self.lang, "memoryNameRequired").to_string());
            return;
        }
        let Some(provider_id) = self.model_provider_choice.clone() else {
            self.model_write_error = Some(tr(self.lang, "guiProviderRequired").to_string());
            return;
        };
        let input_tokens = self
            .llm_form_inputs
            .model_input_tokens
            .read(cx)
            .value()
            .trim()
            .parse::<i64>()
            .unwrap_or(0);
        let output_tokens = self
            .llm_form_inputs
            .model_output_tokens
            .read(cx)
            .value()
            .trim()
            .parse::<i64>()
            .unwrap_or(0);
        let tools = self.model_tools;
        let images = self.model_image;
        let thinking = self.model_thinking;
        let editing = self.model_editing.clone();

        let written = self.store.as_ref().map(|store| match &editing {
            None => store
                .create_model(dao_rs::ModelInput {
                    name,
                    provider_id,
                    supports_tool_calls: tools,
                    supports_image_input: images,
                    thinking_mode: thinking,
                    max_input_tokens: input_tokens,
                    max_output_tokens: output_tokens,
                })
                .map(|_| ()),
            Some(model_id) => store
                .update_model(
                    model_id,
                    dao_rs::ModelPatch {
                        name: Some(name),
                        provider_id: Some(provider_id),
                        supports_tool_calls: Some(tools),
                        supports_image_input: Some(images),
                        thinking_mode: Some(thinking),
                        max_input_tokens: Some(input_tokens),
                        max_output_tokens: Some(output_tokens),
                    },
                )
                .map(|_| ()),
        });
        match written {
            None => {}
            Some(Err(error)) => self.model_write_error = Some(error.detail()),
            Some(Ok(())) => {
                self.model_form_open = false;
                self.model_editing = None;
                if let Err(error) = self.reload_llm() {
                    self.model_write_error = Some(error);
                }
            }
        }
    }

    pub(crate) fn click_delete_model(&mut self, model_id: String) {
        self.model_write_error = None;
        if self.confirm_model_delete.as_deref() != Some(model_id.as_str()) {
            self.confirm_model_delete = Some(model_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_model(&model_id));
        self.confirm_model_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.model_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.model_editing.as_deref() == Some(model_id.as_str()) {
                    self.model_form_open = false;
                    self.model_editing = None;
                }
                if let Err(error) = self.reload_llm() {
                    self.model_write_error = Some(error);
                }
            }
        }
    }
}
