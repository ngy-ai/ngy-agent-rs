//! The models page and its form.
//!
//! A model belongs to a provider bucket, so the form's provider list is the
//! endpoint's canonical protocol and normalised URL — not its display name.

use std::rc::Rc;

use crate::*;

impl Shell {
    /// 标题行右端的两枚按钮：刷新与新建。形状照提供商页（ADR-066）：标题与说明
    /// 由壳层画，按钮挂在标题行右端；留在页面内容里的话，它会掉到标题下方、
    /// 并且从左边排起。
    pub(crate) fn models_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        // 刷新重读整个列表：别的进程（web 端）也在写这个库，所以它一直在。
        let refresh_target = weak.clone();
        let create_target = weak;
        h_flex()
            .items_center()
            .gap_3()
            .child(
                action_button(theme, tr(self.lang, "modelListRefresh"), false)
                    .id("refresh-models")
                    .click(theme, move |_, _, app| {
                        let _ = refresh_target.update(app, |this, cx| {
                            this.model_write_error = this.reload_llm().err();
                            // 重读之后，待确认的那个 id 可能已经不在了；留着它会让确认层
                            // 指着一行已经消失的模型（ADR-079）。
                            this.model_delete_pending = None;
                            cx.notify();
                        });
                    }),
            )
            .child(
                action_button(theme, tr(self.lang, "modelFormCreate"), false)
                    .id("new-model")
                    .click(theme, move |_, window, app| {
                        let _ = create_target.update(app, |this, cx| {
                            this.open_model_create(window, cx);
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

            let model_id = model.model_id.clone();
            let edit_id = model.model_id.clone();
            let delete_id = model.model_id.clone();
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            // 移除不再在行内二次点亮：确认交给模态层（ADR-079），所以这里恒为 false。
            row = row.child(row_actions(
                theme,
                self.lang,
                "model",
                &model_id,
                false,
                MODEL_ACTIONS_WIDTH,
                move |window, app| {
                    let _ = edit_target.update(app, |this, cx| {
                        this.open_model_editor(edit_id.clone(), window, cx);
                        cx.notify();
                    });
                },
                move |_, app| {
                    let model_id = delete_id.clone();
                    let _ = delete_target.update(app, |this, cx| {
                        this.open_model_delete(model_id);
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
        // 写失败的提示留在页内第一行：按钮已经挪到标题行右侧，理由同提供商页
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
        page.child(
            table_frame(theme)
                .child(model_header(theme, self.lang))
                .child(rows),
        )
        .into_any_element()
    }

    /// 搜索行：四档属性下拉在输入框**前边**（用户指定）。Provider 一档列出当前
    /// 端点，三个布尔列各是三态（全部 / 是 / 否）。
    ///
    /// 2026-12-14 按要求把 chips 收成下拉（与提供商页 ADR-068 同一形状）：Provider
    /// 一档的 chip 数随端点增长，加上三枚三态 chip，这一行在俄/德下必然折行，而
    /// 四档里通常只用一档。收起时写**当前档**（`工具调用 · 是`），不点开也知道在
    /// 筛什么；展开方向朝下（`Anchor::TopLeft`，这一行在窗口顶部）。
    fn model_filter_bar(
        &self,
        theme: &Theme,
        matched: usize,
        total: usize,
        weak: WeakEntity<Self>,
    ) -> AnyElement {
        let selected = self.model_filter_provider.as_deref();
        // 端点已删时那一档还留着 id：写 id 的头八位，而不是退回「全部」——
        // 说「全部」会让 0/total 看起来像库是空的。
        let provider_value = selected
            .map(|id| {
                self.data
                    .providers
                    .iter()
                    .find(|provider| provider.provider_id == id)
                    .map(|provider| provider.name.clone())
                    .unwrap_or_else(|| short_id(id))
            })
            .unwrap_or_else(|| tr(self.lang, "modelFilterAll").to_string());
        // 与三枚布尔下拉同一写法（`列名 · 当前档`）：四枚并排时，单写「全部」会被
        // 读成「什么都不筛」，而它只说的是端点这一列。
        let provider_label = format!(
            "{} · {provider_value}",
            tr(self.lang, "overviewStatProviders")
        );

        let mut provider_options = Vec::with_capacity(self.data.providers.len() + 1);
        {
            let all_target = weak.clone();
            provider_options.push(SelectOption {
                label: tr(self.lang, "modelFilterAll").to_string(),
                active: selected.is_none(),
                pick: Rc::new(move |_, _, cx| {
                    let _ = all_target.update(cx, |this, cx| {
                        this.model_filter_provider = None;
                        cx.notify();
                    });
                }),
            });
            for provider in &self.data.providers {
                let target = weak.clone();
                let provider_id = provider.provider_id.clone();
                provider_options.push(SelectOption {
                    label: provider.name.clone(),
                    active: selected == Some(provider.provider_id.as_str()),
                    pick: Rc::new(move |_, _, cx| {
                        let provider_id = provider_id.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.model_filter_provider = Some(provider_id);
                            cx.notify();
                        });
                    }),
                });
            }
        }

        let mut flag_dropdowns = h_flex().flex_wrap().gap_1();
        for (label, filter, id, key) in [
            (
                tr(self.lang, "modelListToolCalls"),
                self.model_filter_tools,
                "model-filter-tools",
                0usize,
            ),
            (
                tr(self.lang, "modelListImageInput"),
                self.model_filter_image,
                "model-filter-image",
                1,
            ),
            (
                tr(self.lang, "modelListThinking"),
                self.model_filter_thinking,
                "model-filter-thinking",
                2,
            ),
        ] {
            let options = ModelFlagFilter::OPTIONS
                .into_iter()
                .map(|choice| {
                    let target = weak.clone();
                    SelectOption {
                        label: choice.label(self.lang).to_string(),
                        active: choice == filter,
                        pick: Rc::new(move |_, _, cx| {
                            let _ = target.update(cx, |this, cx| {
                                let slot = match key {
                                    0 => &mut this.model_filter_tools,
                                    1 => &mut this.model_filter_image,
                                    _ => &mut this.model_filter_thinking,
                                };
                                *slot = choice;
                                cx.notify();
                            });
                        }),
                    }
                })
                .collect();
            flag_dropdowns = flag_dropdowns.child(dropdown_button(
                id,
                format!("{label} · {}", filter.label(self.lang)),
                options,
                Anchor::TopLeft,
            ));
        }

        // 长语言下这一行会超过窗口宽度：折行而不是把输入框推出窗口
        // （ADR-064 的 `min-width: auto` 教训）。
        h_flex()
            .items_center()
            .flex_wrap()
            .gap_3()
            .child(dropdown_button(
                "model-filter-provider",
                provider_label,
                provider_options,
                Anchor::TopLeft,
            ))
            .child(flag_dropdowns)
            .child(
                div()
                    .w(px(320.))
                    .child(Input::new(&self.model_search).cleanable(true)),
            )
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

    /// 新建 / 编辑模型的模态层（ADR-079）。
    ///
    /// 形状照提供商页（ADR-068）：挂在窗口根上，页面自己的滚动容器会把 `absolute`
    /// 的子元素裁在表格那一格里；`occlude` 让点击落不到下面那一页。
    ///
    /// 与那几层不同的是**遮罩可以点**：点卡片以外的地方即收起（用户指定）。所以遮罩
    /// 是卡片的一个**兄弟节点**、画在下面，卡片自己 `occlude` 挡住命中测试——点击
    /// 卡片时 gpui 的命中列表在卡片处就断了，遮罩那条 `on_any_mouse_down` 收不到
    /// 事件（`hitbox.is_hovered` 为假）；点遮罩则只有它被命中。把卡片塞进遮罩里当子
    /// 节点不行：那样卡片的点击会冒泡到遮罩的监听器，刚打开的表单会被自己关掉。
    pub(crate) fn model_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        div()
            .id("model-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("model-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_model_form();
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
                            .id("model-modal-card")
                            .occlude()
                            .w(px(MODEL_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(self.model_form(theme, weak)),
                    ),
            )
            .into_any_element()
    }

    /// 移除确认的模态层（ADR-079）。
    ///
    /// 源面板用 `window.confirm(`${modelDeleteConfirm} (${name})`)` 问一句带名字的话；
    /// 窗口此前把它做成行内「移除 → 确认」两击，而同一行里「编辑」与「确认」并排、
    /// 只差一圈红边框（ADR-070 截图里发生过点错）。现在确认独立成层：遮罩挡住整页、
    /// 可以点掉，两个按钮各自说清自己会做什么——取消什么都不做，确认才落库。
    pub(crate) fn model_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some((_, name)) = &self.model_delete_pending else {
            // `render` 只在 `Some` 时挂这一层；这里留一个空元素而不是 panic，
            // 免得将来有人在别处调用它时把整扇窗带下去。
            return div().into_any_element();
        };
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("model-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("model-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_model_delete();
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
                            .id("model-delete-card")
                            .occlude()
                            .w(px(MODEL_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                div().text_sm().child(format!(
                                    "{} ({name})",
                                    tr(self.lang, "modelDeleteConfirm")
                                )),
                            )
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
                                        .id("cancel-model-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_model_delete();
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
                                        .id("confirm-model-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_model_delete();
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

    pub(crate) fn open_model_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model_form_open = true;
        self.model_editing = None;
        self.model_write_error = None;
        self.model_delete_pending = None;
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
        self.model_delete_pending = None;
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

    /// 取消 / 点遮罩：只收层，什么都不写。表单的三个字段留着，下次打开会重新填。
    pub(crate) fn cancel_model_form(&mut self) {
        self.model_form_open = false;
        self.model_editing = None;
        self.model_write_error = None;
    }

    /// 点「移除」：不写库，只把这一行挂到确认层上（ADR-079）。
    ///
    /// 名字跟着存，是为了问句能指着用户点的那一行——列表被别的进程改过时也一样。
    pub(crate) fn open_model_delete(&mut self, model_id: String) {
        self.model_write_error = None;
        let name = self
            .data
            .models
            .iter()
            .find(|model| model.model_id == model_id)
            .map(|model| model.name.clone())
            .unwrap_or_default();
        self.model_delete_pending = Some((model_id, name));
    }

    /// 取消 / 点遮罩：什么都不做，确认层收起。
    pub(crate) fn cancel_model_delete(&mut self) {
        self.model_delete_pending = None;
    }

    /// 确认：按 `model_delete_pending` 里那个 id 落库。
    ///
    /// 失败时先收层、红字留在页内——遮罩还盖着的话那句话没人看得见（ADR-070）。
    pub(crate) fn confirm_model_delete(&mut self) {
        let Some((model_id, _)) = self.model_delete_pending.take() else {
            return;
        };
        self.model_write_error = None;
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_model(&model_id));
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
