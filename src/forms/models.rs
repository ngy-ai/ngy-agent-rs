//! 模型的表单：新建与编辑共用一张。
//!
//! 从 `pages/models.rs` 搬来（ADR-079）：那一页把表单搬进模态层之后越过 700 行，
//! 而表单是其中唯一能整块搬走的部分——它只读 `Shell` 的字段与输入框，不碰列表、
//! 过滤与分页。
//!
//! 这一块只画内容：边框、底色与遮罩由 `Shell::model_modal` 的卡片给。

use std::rc::Rc;

use crate::*;

impl Shell {
    /// 模型的表单。提供商是下拉：提供商一多，chip 行会折成好几行把表单撑高，而
    /// 「现在挂在哪」收起时本来就该只有一行；三个能力开关仍是 chip，它们是布尔而不是
    /// 枚举（ADR-063 的同一套判断）。
    ///
    /// 这里只画内容，边框与底色由模态层的卡片给（ADR-079）；名称、提供商、能力、
    /// 两个上限各占一行。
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
        // instead of offering an empty dropdown (`modelProviderRequired` in the source).
        let mut provider_field: AnyElement = div()
            .text_xs()
            .text_color(theme.red)
            .child(tr(self.lang, "guiModelNoProviders"))
            .into_any_element();
        if !self.data.providers.is_empty() {
            let options: Vec<SelectOption> = self
                .data
                .providers
                .iter()
                .map(|provider| {
                    let selected = self.model_provider_choice.as_deref()
                        == Some(provider.provider_id.as_str());
                    let target = weak.clone();
                    let provider_id = provider.provider_id.clone();
                    SelectOption {
                        label: format!("{} · {}", provider.name, provider.protocol),
                        active: selected,
                        pick: Rc::new(move |_, _, cx| {
                            let provider_id = provider_id.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.model_provider_choice = Some(provider_id);
                                cx.notify();
                            });
                        }),
                    }
                })
                .collect();
            // 收起时写当前值；没选过（或选中的端点已被删）就把库里的 id 原样摆出来，
            // 保存时会撞上和路由同一个 400，好过悄悄改成列表里的第一个。
            let value = self
                .model_provider_choice
                .as_deref()
                .and_then(|id| {
                    self.data
                        .providers
                        .iter()
                        .find(|provider| provider.provider_id == id)
                })
                .map(|provider| format!("{} · {}", provider.name, provider.protocol))
                .or_else(|| self.model_provider_choice.clone())
                .unwrap_or_else(|| tr(self.lang, "guiProviderRequired").to_string());
            // 向下展开：这一行在模态层中部，菜单从按钮下沿铺开。
            provider_field = dropdown_button("model-provider", value, options, Anchor::TopLeft);
        }

        let mut flag_chips = h_flex().flex_wrap().gap_1();
        for (label, on, key) in [
            (
                tr(self.lang, "modelFormToolCalls"),
                self.model_tools,
                0usize,
            ),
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
                    .child(provider_field),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiCapabilities")))
                    .child(flag_chips),
            )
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
                                    this.cancel_model_form();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }
}
