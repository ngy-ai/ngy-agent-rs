//! 提供商的表单：新建与编辑共用一张，字段与 `providerToForm` 一一对应。
//!
//! 从 `pages/providers.rs` 搬来（ADR-068）：那一页已经到 700 行的边界，而表单是
//! 其中唯一能整块搬走的部分——它只读 `Shell` 的字段与输入框，不碰列表与分页。
//!
//! 这一块只画内容：边框、底色与遮罩由 `Shell::provider_modal` 的卡片给。

use std::rc::Rc;

use crate::*;

/// 源 `ProviderManager.jsx::submit` 的草稿：名称与地址 trim，API Key 原样。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProviderDraft {
    pub(crate) name: String,
    pub(crate) protocol: String,
    pub(crate) base_url: String,
    pub(crate) api_key: String,
    pub(crate) rpm_limit: i64,
}

/// 源提交前的本地检查：名称 → `anthropic_compatible` 的必填地址 → RPM。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProviderDraftError {
    NameRequired,
    BaseUrlRequired,
    RpmInvalid,
}

/// 源 RPM 输入框是 `<input type="number" min="0" step="1">`，提交时走
/// `Number(value) || 0`。桌面端是文本输入：空串按 0，整数与整数形式的浮点
/// （`25.0` / `1e2`）照收；小数、非数字与溢出返回 `None`，由调用方按 DAO 的
/// RPM 校验句拒绝，不静默存成 0（ADR-351）。
pub(crate) fn parse_rpm_limit(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(0);
    }
    if let Ok(value) = trimmed.parse::<i64>() {
        return Some(value);
    }
    let value = trimmed.parse::<f64>().ok()?;
    if !value.is_finite()
        || value.fract() != 0.0
        || value < i64::MIN as f64
        || value >= 9_223_372_036_854_775_808.0
    {
        return None;
    }
    Some(value as i64)
}

/// 源 `ProviderManager.jsx::submit` 的本地校验顺序：名称 trim → 必填地址 → RPM。
pub(crate) fn normalize_provider_draft(
    name: &str,
    protocol: &str,
    base_url: &str,
    api_key: &str,
    rpm_limit: &str,
) -> Result<ProviderDraft, ProviderDraftError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ProviderDraftError::NameRequired);
    }
    let base_url = base_url.trim();
    if protocol == "anthropic_compatible" && base_url.is_empty() {
        return Err(ProviderDraftError::BaseUrlRequired);
    }
    let rpm_limit = parse_rpm_limit(rpm_limit).ok_or(ProviderDraftError::RpmInvalid)?;
    Ok(ProviderDraft {
        name: name.to_string(),
        protocol: protocol.to_string(),
        base_url: base_url.to_string(),
        api_key: api_key.to_string(),
        rpm_limit,
    })
}

/// 源 `<form onSubmit>`：四个单行输入按回车提交。
fn provider_submit_on_enter(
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
            if this.provider_form_open {
                this.submit_provider(cx);
                cx.notify();
            }
        });
    })
}

/// 提供商表单的名称 / 地址 / 密钥 / RPM 四个单行框：回车提交。
pub(crate) fn provider_form_subscriptions(
    window: &mut Window,
    cx: &mut Context<Shell>,
    inputs: &LlmFormInputs,
) -> [Subscription; 4] {
    [
        provider_submit_on_enter(window, cx, &inputs.provider_name),
        provider_submit_on_enter(window, cx, &inputs.provider_base_url),
        provider_submit_on_enter(window, cx, &inputs.provider_key),
        provider_submit_on_enter(window, cx, &inputs.provider_rpm),
    ]
}

impl Shell {
    /// 提供商的表单。协议下拉照源 `PROVIDER_PROTOCOL_OPTIONS`，并在库里已有
    /// 未列协议（例如 `bedrock`）时追加那一项——源面板的 select 没列它，但把它
    /// 藏起来会让一次保存静默换掉协议（ADR-037）。
    ///
    /// 这里只画内容，边框与底色由模态层的卡片给（ADR-068）；名称与 RPM 各占一整行。
    pub(crate) fn provider_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = if self.provider_editing.is_some() {
            tr(self.lang, "providerFormEdit")
        } else {
            tr(self.lang, "providerFormCreate")
        };
        let submit_label = if self.provider_editing.is_some() {
            tr(self.lang, "modelFormUpdate")
        } else {
            tr(self.lang, "providerFormSave")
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
        let protocol_options: Vec<SelectOption> = protocols
            .into_iter()
            .map(|protocol| {
                let target = weak.clone();
                let active = protocol == self.provider_protocol;
                SelectOption {
                    label: protocol.clone(),
                    active,
                    pick: Rc::new(move |_, _, cx| {
                        let choice = protocol.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.provider_protocol = choice;
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();
        let protocol_control = dropdown_button(
            "provider-protocol",
            self.provider_protocol.clone(),
            protocol_options,
            Anchor::TopLeft,
        );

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
        form = form
            // 名称一整行（这是表单里最长的一格）。
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "providerFormName")))
                    .child(Input::new(&self.llm_form_inputs.provider_name).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "providerFormProtocol")))
                    .child(protocol_control),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "providerFormBaseUrl")))
                    .child(Input::new(&self.llm_form_inputs.provider_base_url).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "providerFormApiKey")))
                    .child(Input::new(&self.llm_form_inputs.provider_key).cleanable(true)),
            )
            .child(key_line)
            // RPM **独占一行**（用户指定），位置仍照源：API Key 之后、提交之前。
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "providerFormRpm")))
                    .child(Input::new(&self.llm_form_inputs.provider_rpm).cleanable(true)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "providerRpmHint")),
            );
        // 写失败的红字也画在模态层里：遮罩把页面那句盖住了，提交一次失败却看不见
        // 原因，比不提交更让人困惑（ADR-068）。位置照源：RPM 提示之后、按钮之前。
        if let Some(error) = &self.provider_write_error {
            form = form.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        form.child(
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
                                // 与点遮罩同一条路（ADR-091）。
                                this.cancel_provider_form();
                                cx.notify();
                            });
                        }),
                ),
        )
        .into_any_element()
    }
}
