//! 提供商的表单：新建与编辑共用一张，字段与 `providerToForm` 一一对应。
//!
//! 从 `pages/providers.rs` 搬来（ADR-068）：那一页已经到 700 行的边界，而表单是
//! 其中唯一能整块搬走的部分——它只读 `Shell` 的字段与输入框，不碰列表与分页。
//!
//! 这一块只画内容：边框、底色与遮罩由 `Shell::provider_modal` 的卡片给。

use crate::*;

impl Shell {
    /// 提供商的表单。协议是四个 chip（源面板的 `PROVIDER_PROTOCOL_OPTIONS`），
    /// 加上一个「库里已有的、不在选项里的值」的 chip——`bedrock` 能建出来但源面板
    /// 没列它，把它藏起来会让一次保存静默换掉协议。
    ///
    /// 这里只画内容，边框与底色由模态层的卡片给（ADR-068）；名称与 RPM 各占一整行。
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

        let mut form = v_flex().gap_3().child(div().text_base().child(title));
        // 写失败的红字也画在模态层里：遮罩把页面那句盖住了，提交一次失败却看不见
        // 原因，比不提交更让人困惑（ADR-068）。
        if let Some(error) = &self.provider_write_error {
            form = form.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        form
            // 名称一整行（这是表单里最长的一格，句子里还带着字数上限）。
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiAgentNamePlaceholder")))
                    .child(Input::new(&self.llm_form_inputs.provider_name).cleanable(true)),
            )
            // RPM **独占一行**（用户指定）：它与名称原先并排，可这一格要写清
            // 「0 = 不限」，挤在 220 里提示句被截断，读的人就以为必须填个数。
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiRpmPlaceholderShort")))
                    .child(Input::new(&self.llm_form_inputs.provider_rpm).cleanable(true)),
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
}
