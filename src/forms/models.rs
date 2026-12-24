//! 模型的表单：新建与编辑共用一张。
//!
//! 从 `pages/models.rs` 搬来（ADR-079）：那一页把表单搬进模态层之后越过 700 行，
//! 而表单是其中唯一能整块搬走的部分——它只读 `Shell` 的字段与输入框，不碰列表、
//! 过滤与分页。
//!
//! 这一块只画内容：边框、底色与遮罩由 `Shell::model_modal` 的卡片给。
//!
//! 2026-12-24 对照源 `ModelManager.jsx` 收口（ADR-349）：字段顺序、标签 / 占位符、
//! 复选框、`TokenLimitField` 预设与提示、错误位置都回到源面板的形状。

use std::rc::Rc;

use crate::*;

/// 源 `shared.jsx::INPUT_TOKEN_PRESETS` / `OUTPUT_TOKEN_PRESETS`。
pub(crate) const INPUT_TOKEN_PRESETS: [i64; 4] = [32_768, 65_536, 131_072, 262_144];
pub(crate) const OUTPUT_TOKEN_PRESETS: [i64; 4] = [8_192, 16_384, 32_768, 65_536];

/// 源 `TokenLimitField` 的 `replace(/[^\d]/g, "")`：只留 ASCII 数字。
pub(crate) fn sanitize_token_input(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_digit).collect()
}

/// 源提交时的 `Number(form.max_input_tokens) || 0`：空串按 0；只接受非负整数。
pub(crate) fn parse_token_limit(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(0);
    }
    trimmed.parse::<i64>().ok().filter(|value| *value >= 0)
}

/// 源 `TokenLimitField` 的 `current === String(preset)`：当前值恰好是预设时点亮。
pub(crate) fn token_preset_active(current: &str, preset: i64) -> bool {
    current.trim() == preset.to_string()
}

/// 模型表单提交前的四道检查，顺序与源 `ModelManager.jsx::submit` 一致：
/// 名称 → Provider → 输入 Token → 输出 Token。名称按源 trim 后再判空。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelDraftError {
    NameRequired,
    ProviderRequired,
    InputTokens,
    OutputTokens,
}

pub(crate) fn validate_model_draft(
    name: &str,
    provider_id: Option<&str>,
    input_tokens: &str,
    output_tokens: &str,
) -> Result<(String, String, i64, i64), ModelDraftError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ModelDraftError::NameRequired);
    }
    let provider_id = provider_id.unwrap_or("");
    if provider_id.is_empty() {
        return Err(ModelDraftError::ProviderRequired);
    }
    let input_tokens = parse_token_limit(input_tokens).ok_or(ModelDraftError::InputTokens)?;
    let output_tokens = parse_token_limit(output_tokens).ok_or(ModelDraftError::OutputTokens)?;
    Ok((
        name.to_string(),
        provider_id.to_string(),
        input_tokens,
        output_tokens,
    ))
}

/// 模型表单的 Token 输入框：只留数字（源 `TokenLimitField` 的
/// `replace(/[^\d]/g, "")`），回车提交（源 `<form onSubmit>`）。
fn model_token_subscription(
    window: &mut Window,
    cx: &mut Context<Shell>,
    input: &Entity<InputState>,
) -> Subscription {
    let weak = cx.weak_entity();
    let field = input.clone();
    window.subscribe(input, cx, move |_, event: &InputEvent, window, app| {
        let Some(shell) = weak.upgrade() else {
            return;
        };
        match event {
            InputEvent::Change => shell.update(app, |_, cx| {
                let raw = field.read(cx).value().to_string();
                let digits = sanitize_token_input(&raw);
                if digits != raw {
                    field.update(cx, |state, cx| state.set_value(digits, window, cx));
                }
                cx.notify();
            }),
            InputEvent::PressEnter { .. } => shell.update(app, |this, cx| {
                if this.model_form_open {
                    this.submit_model(cx);
                    cx.notify();
                }
            }),
            _ => {}
        }
    })
}

/// 模型表单的名称 / 两个 Token 框：回车提交（源 `<form onSubmit>`）。
///
/// 名称框只订回车；Token 框还要过滤非数字，所以共用上面的订阅形状。
pub(crate) fn model_form_subscriptions(
    window: &mut Window,
    cx: &mut Context<Shell>,
    inputs: &LlmFormInputs,
) -> [Subscription; 3] {
    let weak = cx.weak_entity();
    let name = window.subscribe(
        &inputs.model_name,
        cx,
        move |_, event: &InputEvent, _window, app| {
            if !matches!(event, InputEvent::PressEnter { .. }) {
                return;
            }
            let Some(shell) = weak.upgrade() else {
                return;
            };
            shell.update(app, |this, cx| {
                if this.model_form_open {
                    this.submit_model(cx);
                    cx.notify();
                }
            });
        },
    );
    let input_tokens = model_token_subscription(window, cx, &inputs.model_input_tokens);
    let output_tokens = model_token_subscription(window, cx, &inputs.model_output_tokens);
    [name, input_tokens, output_tokens]
}

/// 源 `TokenLimitField`：标签、数字输入、预设按钮、清空按钮与当前值提示。
///
/// 源里每个预设按钮点一次写入对应值，再点已点亮的预设清空；「默认」按钮始终在，
/// 只在有值时可用。
#[allow(clippy::too_many_arguments)]
fn token_limit_field(
    theme: &Theme,
    lang: Lang,
    weak: WeakEntity<Shell>,
    id_prefix: &'static str,
    label: &'static str,
    input: &Entity<InputState>,
    current: &str,
    presets: &[i64],
) -> AnyElement {
    let current = current.trim();
    let mut preset_row = h_flex().flex_wrap().gap_1();
    for preset in presets {
        let target = weak.clone();
        let field = input.clone();
        let active = token_preset_active(current, *preset);
        let next = if active {
            String::new()
        } else {
            preset.to_string()
        };
        preset_row = preset_row.child(
            div()
                .id(SharedString::from(format!("{id_prefix}-preset-{preset}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if active { theme.primary } else { theme.border })
                .text_xs()
                .text_color(if active {
                    theme.primary
                } else {
                    theme.muted_foreground
                })
                .cursor_pointer()
                .child(token_count(*preset))
                .click(theme, move |_, window, app| {
                    let next = next.clone();
                    let _ = target.update(app, |_, cx| {
                        field.update(cx, |state, cx| state.set_value(next, window, cx));
                        cx.notify();
                    });
                }),
        );
    }
    let clear_target = weak;
    let clear_field = input.clone();
    let clear_enabled = !current.is_empty();
    let mut clear = div()
        .id(SharedString::from(format!("{id_prefix}-clear")))
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if clear_enabled {
            theme.border
        } else {
            theme.border.opacity(0.45)
        })
        .text_xs()
        .text_color(if clear_enabled {
            theme.muted_foreground
        } else {
            theme.muted_foreground.opacity(0.45)
        })
        .child(tr(lang, "modelFormTokensClear"));
    if clear_enabled {
        clear = clear.cursor_pointer().click(theme, move |_, window, app| {
            let _ = clear_target.update(app, |_, cx| {
                clear_field.update(cx, |state, cx| state.set_value("", window, cx));
                cx.notify();
            });
        });
    }
    preset_row = preset_row.child(clear);
    let hint = if current.is_empty() {
        tr(lang, "modelFormTokensDefaultHint").to_string()
    } else {
        format!("{current} tokens")
    };
    v_flex()
        .gap_1()
        .flex_1()
        .min_w(px(0.))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        // 源输入框没有清除按钮；清空走下面的「默认」按钮（与源 `token-preset-clear`
        // 一致），所以这里不挂 `Input` 自带的 cleanable。
        .child(Input::new(input))
        .child(preset_row)
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(hint),
        )
        .into_any_element()
}

fn toggle_model_tools(shell: &mut Shell) {
    shell.model_tools = !shell.model_tools;
}

fn toggle_model_image(shell: &mut Shell) {
    shell.model_image = !shell.model_image;
}

fn toggle_model_thinking(shell: &mut Shell) {
    shell.model_thinking = !shell.model_thinking;
}

/// 源 `model-form-checks` 里的一枚复选框：方框与文字都代点（源是 `<label>`）。
fn model_flag_row(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    id: &'static str,
    label: &'static str,
    checked: bool,
    toggle: fn(&mut Shell),
) -> AnyElement {
    let checkbox_target = weak.clone();
    let row_target = weak;
    h_flex()
        .id(SharedString::from(format!("{id}-row")))
        .items_center()
        .gap_2()
        .rounded_md()
        .px_1()
        .py_1()
        .child(
            Checkbox::new(id)
                .checked(checked)
                .cursor_pointer()
                .accessibility_label(label)
                .on_click(move |_, _, app| {
                    app.stop_propagation();
                    let _ = checkbox_target.update(app, |this, cx| {
                        toggle(this);
                        cx.notify();
                    });
                }),
        )
        .child(div().text_xs().child(label))
        .click(theme, move |_, _, app| {
            let _ = row_target.update(app, |this, cx| {
                toggle(this);
                cx.notify();
            });
        })
        .into_any_element()
}

impl Shell {
    /// 模型的表单。提供商仍是下拉（ADR-080）；三个能力开关回到源式复选框，
    /// 两个上限用源 `TokenLimitField` 的预设 / 清空 / 当前值提示。
    ///
    /// 字段顺序照源：名称 → 提供商（含说明）→ 三个能力 → 输入 / 输出 Token。
    pub(crate) fn model_form(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        input_tokens: &str,
        output_tokens: &str,
    ) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = if self.model_editing.is_some() {
            tr(self.lang, "modelFormEdit")
        } else {
            tr(self.lang, "modelFormCreate")
        };
        let submit_label = if self.model_editing.is_some() {
            tr(self.lang, "modelFormUpdate")
        } else {
            tr(self.lang, "modelFormSave")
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
                        // 源 `<option>` 写 `名字 (协议)`；桌面端沿用 ADR-080 用户
                        // 指定的 `名字 · 协议`（见 ADR-349 偏离）。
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

        let mut form = v_flex()
            .gap_3()
            .child(div().text_sm().child(title))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "modelFormName")))
                    .child(Input::new(&self.llm_form_inputs.model_name).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "modelFormProvider")))
                    .child(provider_field)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(self.lang, "modelFormProviderHint")),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_4()
                    .child(model_flag_row(
                        theme,
                        weak.clone(),
                        "model-flag-tools",
                        tr(self.lang, "modelFormToolCalls"),
                        self.model_tools,
                        toggle_model_tools,
                    ))
                    .child(model_flag_row(
                        theme,
                        weak.clone(),
                        "model-flag-image",
                        tr(self.lang, "modelFormImageInput"),
                        self.model_image,
                        toggle_model_image,
                    ))
                    .child(model_flag_row(
                        theme,
                        weak.clone(),
                        "model-flag-thinking",
                        tr(self.lang, "modelFormThinking"),
                        self.model_thinking,
                        toggle_model_thinking,
                    )),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(token_limit_field(
                        theme,
                        self.lang,
                        weak.clone(),
                        "model-input-tokens",
                        tr(self.lang, "modelFormMaxInput"),
                        &self.llm_form_inputs.model_input_tokens,
                        input_tokens,
                        &INPUT_TOKEN_PRESETS,
                    ))
                    .child(token_limit_field(
                        theme,
                        self.lang,
                        weak.clone(),
                        "model-output-tokens",
                        tr(self.lang, "modelFormMaxOutput"),
                        &self.llm_form_inputs.model_output_tokens,
                        output_tokens,
                        &OUTPUT_TOKEN_PRESETS,
                    )),
            );
        // 写失败 / 必填错误画在表单里：遮罩把页内那句盖住了，提交失败却看不见原因
        // 比不提交更让人困惑（与提供商表单 ADR-068 同一处教训）。
        if let Some(error) = &self.model_write_error {
            form = form.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        form.child(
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
