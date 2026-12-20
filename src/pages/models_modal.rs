//! 模型页的表单与删除确认模态层（从 `models.rs` 拆出，保持原行为）。

use crate::*;

impl Shell {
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
