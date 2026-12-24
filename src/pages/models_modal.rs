//! 模型页的表单、删除确认与查看模态层（从 `models.rs` 拆出，保持原行为）。

use crate::forms::models::{ModelDraftError, validate_model_draft};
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
        let input_tokens = self
            .llm_form_inputs
            .model_input_tokens
            .read(cx)
            .value()
            .trim()
            .to_string();
        let output_tokens = self
            .llm_form_inputs
            .model_output_tokens
            .read(cx)
            .value()
            .trim()
            .to_string();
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
                            .child(self.model_form(theme, weak, &input_tokens, &output_tokens)),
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

    /// 查看模型的只读模态层（ADR-326）。
    ///
    /// 形状照同页的表单 / 删除确认层（ADR-079）：挂在窗口根上，遮罩可点即收，
    /// 卡片自己 `occlude`。内容抄的是点「查看」那一刻的快照，之后别的进程改了
    /// 列表，这一层仍显示用户刚才点的那一行（同 `workspace_root_view_modal`）。
    pub(crate) fn model_view_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(model) = &self.model_view else {
            return div().into_any_element();
        };
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak;
        let basic = v_flex()
            .w_full()
            .gap_2()
            .child(model_view_section(theme, tr(self.lang, "taskDetailBasic")))
            .child(detail_row(
                theme,
                tr(self.lang, "guiModelId"),
                model_view_mono_value(theme, &dash_if_empty(&model.model_id)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "overviewStatProviders"),
                model_view_value(&dash_if_empty(&model.provider_name)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "providerListProtocol"),
                model_view_value(&dash_if_empty(&model.protocol)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "providerListBaseUrl"),
                model_view_mono_value(theme, &dash_if_empty(&model.base_url)),
            ));
        let capabilities = v_flex()
            .w_full()
            .gap_2()
            .child(model_view_section(theme, tr(self.lang, "guiCapabilities")))
            .child(detail_row(
                theme,
                tr(self.lang, "modelFormToolCalls"),
                model_view_flag(theme, model.supports_tool_calls, self.lang),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "modelFormImageInput"),
                model_view_flag(theme, model.supports_image_input, self.lang),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "modelFormThinking"),
                model_view_flag(theme, model.thinking_mode, self.lang),
            ));
        let context = v_flex()
            .w_full()
            .gap_2()
            .child(model_view_section(theme, tr(self.lang, "modelListContext")))
            .child(detail_row(
                theme,
                tr(self.lang, "modelFormMaxInput"),
                model_view_value(&model_token_limit(model.max_input_tokens)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "modelFormMaxOutput"),
                model_view_value(&model_token_limit(model.max_output_tokens)),
            ));
        let timestamps = v_flex()
            .w_full()
            .gap_2()
            .child(model_view_section(theme, tr(self.lang, "guiTimestamps")))
            .child(detail_row(
                theme,
                tr(self.lang, "taskListColumnCreated"),
                model_view_value(&model_view_time(&model.created_at)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "memoryListUpdated"),
                model_view_value(&model_view_time(&model.updated_at)),
            ));
        let card = v_flex()
            .id("model-view-card")
            .occlude()
            .w(px(MODEL_VIEW_WIDTH))
            .max_h_full()
            .overflow_y_scroll()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .pb_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        v_flex()
                            .gap_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_normal()
                                    .child(dash_if_empty(&model.name)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(self.lang, "guiModelViewHint")),
                            ),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "dialogClose"), false)
                            .id("close-model-view")
                            .click(theme, move |_, _, app| {
                                let _ = close_target.update(app, |this, cx| {
                                    this.cancel_model_view();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_4()
                    .pt_4()
                    .child(basic)
                    .child(capabilities)
                    .child(context)
                    .child(timestamps),
            );
        div()
            .id("model-view-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("model-view-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_model_view();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .p_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
            .into_any_element()
    }

    pub(crate) fn open_model_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model_write_error = None;
        // 源 `openCreate` 在没有端点时只报 `modelProviderRequired`，不打开空下拉表单；
        // 页面底部同时常驻「去 Provider 管理」提示（ADR-349）。
        if self.data.providers.is_empty() {
            self.model_write_error = Some(tr(self.lang, "modelProviderRequired").to_string());
            return;
        }
        self.model_form_open = true;
        self.model_editing = None;
        self.model_delete_pending = None;
        self.model_view = None;
        self.model_provider_choice = self
            .data
            .providers
            .first()
            .map(|provider| provider.provider_id.clone());
        self.model_tools = true;
        self.model_image = false;
        self.model_thinking = false;
        for input in [
            &self.llm_form_inputs.model_input_tokens,
            &self.llm_form_inputs.model_output_tokens,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.llm_form_inputs.model_name.update(cx, |state, cx| {
            state.set_value("", window, cx);
            // 源名称框带 `autoFocus`（ADR-349）。
            state.focus(window, cx);
        });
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
        self.model_view = None;
        // A stored model whose provider is gone keeps its id here; the save then
        // reports the same 400 the route does, which is better than silently
        // re-pointing the row at whichever endpoint happens to be first.
        self.model_provider_choice = Some(model.provider_id.clone());
        self.model_tools = model.supports_tool_calls;
        self.model_image = model.supports_image_input;
        self.model_thinking = model.thinking_mode;
        self.llm_form_inputs.model_name.update(cx, |state, cx| {
            state.set_value(model.name.clone(), window, cx);
            // 源名称框带 `autoFocus`，编辑同样先落在名称上（ADR-349）。
            state.focus(window, cx);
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

    /// 点「查看」：把那一行抄进模态层；找不到（列表刚被别处改掉）就什么都不开。
    pub(crate) fn open_model_view(&mut self, model_id: &str) {
        let Some(model) = model_view_snapshot(&self.data.models, model_id) else {
            return;
        };
        self.model_view = Some(model);
        self.model_form_open = false;
        self.model_editing = None;
        self.model_delete_pending = None;
        self.model_write_error = None;
    }

    /// 关闭查看层 / 点遮罩：只收层，不写库。
    pub(crate) fn cancel_model_view(&mut self) {
        self.model_view = None;
    }

    pub(crate) fn submit_model(&mut self, cx: &mut Context<Self>) {
        self.model_write_error = None;
        let name_raw = self.llm_form_inputs.model_name.read(cx).value().to_string();
        let input_raw = self
            .llm_form_inputs
            .model_input_tokens
            .read(cx)
            .value()
            .to_string();
        let output_raw = self
            .llm_form_inputs
            .model_output_tokens
            .read(cx)
            .value()
            .to_string();
        let (name, provider_id, input_tokens, output_tokens) = match validate_model_draft(
            &name_raw,
            self.model_provider_choice.as_deref(),
            &input_raw,
            &output_raw,
        ) {
            Ok(values) => values,
            Err(ModelDraftError::NameRequired) => {
                self.model_write_error = Some(tr(self.lang, "modelNameRequired").to_string());
                return;
            }
            Err(ModelDraftError::ProviderRequired) => {
                self.model_write_error = Some(tr(self.lang, "modelProviderRequired").to_string());
                return;
            }
            Err(ModelDraftError::InputTokens) => {
                self.model_write_error =
                    Some(dao_rs::LlmWriteError::Invalid("max_input_tokens").detail());
                return;
            }
            Err(ModelDraftError::OutputTokens) => {
                self.model_write_error =
                    Some(dao_rs::LlmWriteError::Invalid("max_output_tokens").detail());
                return;
            }
        };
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
        self.model_view = None;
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

/// 模型查看层里的一组标题。
fn model_view_section(theme: &Theme, title: &'static str) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.muted_foreground)
        .child(title)
}

/// 模型查看层里的一行正文值；长文本允许折行。
fn model_view_value(text: &str) -> AnyElement {
    div()
        .text_xs()
        .whitespace_normal()
        .child(text.to_string())
        .into_any_element()
}

/// 模型 ID / 地址这类标识符用等宽字，长串允许折行。
fn model_view_mono_value(theme: &Theme, text: &str) -> AnyElement {
    div()
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .whitespace_normal()
        .child(text.to_string())
        .into_any_element()
}

/// 是/否与表格同色：是 = 正文色，否 = 次要灰，不靠色相区分。
fn model_view_flag(theme: &Theme, value: bool, lang: Lang) -> AnyElement {
    div()
        .text_xs()
        .text_color(if value {
            theme.foreground
        } else {
            theme.muted_foreground
        })
        .child(yes_no(value, lang))
        .into_any_element()
}

/// 打开查看层前先抄下这一行：点「查看」之后列表即使被别的进程重读，层里也
/// 仍是用户刚才看的那条（同 `workspace_root_snapshot`）。
pub(crate) fn model_view_snapshot(models: &[Model], model_id: &str) -> Option<Model> {
    models
        .iter()
        .find(|model| model.model_id == model_id)
        .cloned()
}

/// 时间戳按数据库原文（UTC）显示，与记忆 / 定时任务页同一口径；空值只画 `-`。
pub(crate) fn model_view_time(timestamp: &str) -> String {
    if timestamp.trim().is_empty() {
        "-".to_string()
    } else {
        format!("{} (UTC)", stamp_of(timestamp))
    }
}

/// Token 上限：表格用 `formatTokenCount` 的短写法；查看层把原始数字也带上，
/// 免得 `448K` 让用户看不到库里存的精确值。
pub(crate) fn model_token_limit(value: i64) -> String {
    if value <= 0 {
        return "-".to_string();
    }
    let short = token_count(value);
    let raw = value.to_string();
    if short == raw {
        short
    } else {
        format!("{short} ({raw})")
    }
}
