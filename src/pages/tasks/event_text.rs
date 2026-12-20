//! 事件文本工具的视图状态与交互（ADR-274）：变换只改 `event_text_overrides` 里
//! 的显示副本，清洗模态只改自己的 `EventCleanState`，从不写回事件。

use crate::events::{
    escape_text, fields_to_json_text, format_json_text, from_unicode_escapes, json_field_entries,
    minify_json_text, to_unicode_escapes, unescape_text,
};
use super::payload_block;
use crate::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;

/// 清洗模态里的一个顶层字段。
#[derive(Clone)]
pub(crate) struct EventCleanField {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) checked: bool,
}

/// 事件文本清洗模态的状态（源 `EventTextCleanDialog` 的局部 state）。
#[derive(Clone)]
pub(crate) struct EventCleanState {
    pub(crate) fields: Vec<EventCleanField>,
    /// 打开对话框时的快照：`reset` 回到这里（源 `initialEntries(fields)`）。
    pub(crate) original: Vec<EventCleanField>,
    pub(crate) copied: Option<bool>,
}

/// 按 chip 的 message key 选一个变换（源 `TEXT_TRANSFORMS` 的 `apply`）。
pub(crate) fn transform_text(label: &str, text: &str) -> String {
    match label {
        "eventTextFormat" => format_json_text(text),
        "eventTextMinify" => minify_json_text(text),
        "eventTextToUnicode" => to_unicode_escapes(text),
        "eventTextToChinese" => from_unicode_escapes(text),
        "eventTextEscape" => escape_text(text),
        "eventTextUnescape" => unescape_text(text),
        _ => text.to_string(),
    }
}

fn truncate_utf16(text: &str, max_units: usize) -> String {
    let mut units = 0_usize;
    let mut out = String::new();
    for character in text.chars() {
        let width = character.len_utf16();
        if units + width > max_units {
            break;
        }
        out.push(character);
        units += width;
    }
    out
}

/// 超过 480 个 UTF-16 单元或 10 行就折叠（源 `isLong`）。
pub(crate) fn is_long_text(text: &str) -> bool {
    text.encode_utf16().count() > 480 || text.split('\n').count() > 10
}

/// 源 `previewOf`：按字符与按行各截一次，取较短的那个加省略号。
pub(crate) fn text_preview(text: &str) -> String {
    let by_chars = truncate_utf16(text, 480);
    let by_lines: String = text
        .split('\n')
        .take(10)
        .collect::<Vec<_>>()
        .join("\n");
    let chosen = if by_chars.encode_utf16().count() <= by_lines.encode_utf16().count() {
        by_chars
    } else {
        by_lines
    };
    format!("{chosen}…")
}

impl Shell {
    pub(crate) fn toggle_event_text_expanded(&mut self, event_id: &str, block: &str) {
        let key = format!("{event_id}:{block}");
        if !self.event_text_expanded.remove(&key) {
            self.event_text_expanded.insert(key);
        }
    }

    pub(crate) fn apply_event_text_transform(
        &mut self,
        event_id: &str,
        block: &str,
        current: &str,
        label: &str,
    ) {
        let next = transform_text(label, current);
        self.event_text_overrides
            .insert(format!("{event_id}:{block}"), next);
    }

    pub(crate) fn open_event_clean(&mut self, text: &str) {
        let Some(entries) = json_field_entries(text) else {
            return;
        };
        let fields: Vec<EventCleanField> = entries
            .into_iter()
            .map(|entry| EventCleanField {
                name: entry.name,
                value: entry.value,
                checked: true,
            })
            .collect();
        self.event_clean = Some(EventCleanState {
            original: fields.clone(),
            fields,
            copied: None,
        });
    }

    pub(crate) fn event_clean_close(&mut self) {
        self.event_clean = None;
    }

    pub(crate) fn event_clean_toggle(&mut self, name: &str) {
        let Some(state) = self.event_clean.as_mut() else {
            return;
        };
        if let Some(field) = state.fields.iter_mut().find(|field| field.name == name) {
            field.checked = !field.checked;
        }
        state.copied = None;
    }

    pub(crate) fn event_clean_toggle_all(&mut self) {
        let Some(state) = self.event_clean.as_mut() else {
            return;
        };
        let next = !state.fields.iter().all(|field| field.checked);
        for field in &mut state.fields {
            field.checked = next;
        }
        state.copied = None;
    }

    pub(crate) fn event_clean_apply(&mut self, label: &str) {
        let Some(state) = self.event_clean.as_mut() else {
            return;
        };
        for field in &mut state.fields {
            if field.checked {
                field.value = transform_text(label, &field.value);
            }
        }
        state.copied = None;
    }

    pub(crate) fn event_clean_reset(&mut self) {
        let Some(state) = self.event_clean.as_mut() else {
            return;
        };
        state.fields = state.original.clone();
        state.copied = None;
    }

    pub(crate) fn event_clean_copy(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.event_clean.as_ref() else {
            return;
        };
        let selected: Vec<_> = state
            .fields
            .iter()
            .filter(|field| field.checked)
            .map(|field| crate::events::JsonFieldEntry {
                name: field.name.clone(),
                value: field.value.clone(),
            })
            .collect();
        let text = fields_to_json_text(&selected);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if let Some(state) = self.event_clean.as_mut() {
            state.copied = Some(true);
        }
    }
}


/// 渲染事件文本块时需要的工具上下文（ADR-274）：事件 id、按 `{event_id}:{block}`
/// 存的显示副本与展开状态，以及更新它们的 Shell 句柄。独立窗口没有工具，传 `None`。
pub(crate) struct EventTextContext<'a> {
    pub(crate) event_id: &'a str,
    pub(crate) overrides: &'a HashMap<String, String>,
    pub(crate) expanded: &'a HashSet<String>,
    pub(crate) weak: WeakEntity<Shell>,
}

/// 一个文本块：有工具上下文时加变换 chip 行、清洗入口与长文本折叠；没有时退回
/// 原来的只读渲染（独立窗口）。显示的是 `event_text_overrides` 里的副本，原文不动。
pub(crate) fn event_text_block(
    theme: &Theme,
    text: &str,
    block_key: &str,
    lang: Lang,
    context: Option<&EventTextContext<'_>>,
    mono: bool,
) -> Div {
    let Some(context) = context else {
        return if mono {
            payload_block(theme, text)
        } else {
            div()
                .text_xs()
                .min_w(px(0.))
                .whitespace_normal()
                .child(text.to_string())
        };
    };
    let override_key = format!("{}:{block_key}", context.event_id);
    let value = context
        .overrides
        .get(&override_key)
        .cloned()
        .unwrap_or_else(|| text.to_string());
    if value.trim().is_empty() {
        return div();
    }
    let mut block = v_flex().w_full().min_w(px(0.)).gap_1();
    let mut tools = h_flex()
        .w_full()
        .min_w(px(0.))
        .items_center()
        .gap_1()
        .flex_wrap();
    for item in crate::events::TEXT_TRANSFORMS {
        let enabled = !item.json_only || crate::events::is_json_text(&value);
        let target = context.weak.clone();
        let event_id = context.event_id.to_string();
        let key = block_key.to_string();
        let current = value.clone();
        let label = item.label;
        tools = tools.child(
            Button::new(SharedString::from(format!(
                "event-text-{}-{block_key}-{label}",
                context.event_id
            )))
            .ghost()
            .compact()
            .text_xs()
            .label(tr(lang, label).to_string())
            .disabled(!enabled)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let target = target.clone();
                let event_id = event_id.clone();
                let key = key.clone();
                let current = current.clone();
                let _ = target.update(cx, |this, cx| {
                    this.apply_event_text_transform(&event_id, &key, &current, label);
                    cx.notify();
                });
            }),
        );
    }
    if crate::events::json_field_entries(&value).is_some() {
        let target = context.weak.clone();
        let current = value.clone();
        tools = tools.child(
            Button::new(SharedString::from(format!(
                "event-text-clean-{}-{block_key}",
                context.event_id
            )))
            .ghost()
            .compact()
            .text_xs()
            .label(tr(lang, "eventTextClean").to_string())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let target = target.clone();
                let current = current.clone();
                let _ = target.update(cx, |this, cx| {
                    this.open_event_clean(&current);
                    cx.notify();
                });
            }),
        );
    }
    block = block.child(tools);
    let long = crate::pages::tasks::event_text::is_long_text(&value);
    let expanded = context.expanded.contains(&override_key);
    let shown = if long && !expanded {
        crate::pages::tasks::event_text::text_preview(&value)
    } else {
        value.clone()
    };
    block = block.child(if mono {
        payload_block(theme, &shown)
    } else {
        div()
            .text_xs()
            .min_w(px(0.))
            .whitespace_normal()
            .child(shown)
    });
    if long {
        let target = context.weak.clone();
        let event_id = context.event_id.to_string();
        let key = block_key.to_string();
        let label = if expanded {
            "eventShowLess"
        } else {
            "eventShowMore"
        };
        block = block.child(
            Button::new(SharedString::from(format!(
                "event-text-toggle-{}-{block_key}",
                context.event_id
            )))
            .ghost()
            .compact()
            .text_xs()
            .label(tr(lang, label).to_string())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let target = target.clone();
                let event_id = event_id.clone();
                let key = key.clone();
                let _ = target.update(cx, |this, cx| {
                    this.toggle_event_text_expanded(&event_id, &key);
                    cx.notify();
                });
            }),
        );
    }
    block
}

impl Shell {
    /// 事件文本清洗模态（ADR-274，源 `EventTextCleanDialog`）：按顶层参数勾选并
    /// 应用变换，底部把选中的参数拼回 JSON 复制走；从不改事件本身。
    pub(crate) fn event_clean_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::pages::tasks::event_text::EventCleanField;

        let theme = cx.theme();
        let lang = self.lang;
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some(state) = self.event_clean.as_ref() else {
            return div().into_any_element();
        };
        let selected: Vec<&EventCleanField> =
            state.fields.iter().filter(|field| field.checked).collect();
        let any_selected = !selected.is_empty();
        let any_selected_json = selected
            .iter()
            .any(|field| crate::events::is_json_text(&field.value));
        let all_checked =
            !state.fields.is_empty() && state.fields.iter().all(|field| field.checked);
        let dirty = state
            .fields
            .iter()
            .zip(state.original.iter())
            .any(|(left, right)| left.value != right.value);
        let copied = state.copied;

        let backdrop_target = weak.clone();
        let close_target = weak.clone();
        let mut card = v_flex()
            .id("event-clean-card")
            .occlude()
            .w(px(680.))
            .max_h(px(560.))
            .gap_2()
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
                    .gap_2()
                    .child(div().text_sm().child(tr(lang, "eventCleanTitle")))
                    .child(
                        Button::new("event-clean-close")
                            .ghost()
                            .compact()
                            .icon(IconName::Close)
                            .tooltip(tr(lang, "dialogClose"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let target = close_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.event_clean_close();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "eventCleanHint")),
            );

        let mut toolbar = h_flex()
            .w_full()
            .min_w(px(0.))
            .items_center()
            .gap_1()
            .flex_wrap();
        for item in crate::events::TEXT_TRANSFORMS {
            let enabled = any_selected && (!item.json_only || any_selected_json);
            let target = weak.clone();
            let label = item.label;
            toolbar = toolbar.child(
                Button::new(SharedString::from(format!("event-clean-{label}")))
                    .ghost()
                    .compact()
                    .text_xs()
                    .label(tr(lang, label).to_string())
                    .disabled(!enabled)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let target = target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.event_clean_apply(label);
                            cx.notify();
                        });
                    }),
            );
        }
        let all_target = weak.clone();
        let reset_target = weak.clone();
        toolbar = toolbar
            .child(div().flex_1().min_w(px(0.)))
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Checkbox::new("event-clean-all")
                            .checked(all_checked)
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let target = all_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.event_clean_toggle_all();
                                    cx.notify();
                                });
                            }),
                    )
                    .child(div().text_xs().child(tr(lang, "eventFilterSelectAll"))),
            )
            .child(
                Button::new("event-clean-reset")
                    .outline()
                    .compact()
                    .text_xs()
                    .label(tr(lang, "eventCleanReset").to_string())
                    .disabled(!dirty)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let target = reset_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.event_clean_reset();
                            cx.notify();
                        });
                    }),
            );
        card = card.child(toolbar).child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "eventCleanFields")),
        );

        let mut fields = v_flex()
            .id("event-clean-fields")
            .w_full()
            .min_w(px(0.))
            .flex_1()
            .min_h(px(0.))
            .gap_2()
            .overflow_y_scroll();
        for field in &state.fields {
            let toggle_target = weak.clone();
            let copy_target = weak.clone();
            let name = field.name.clone();
            let value = field.value.clone();
            let field_row = v_flex()
                .w_full()
                .min_w(px(0.))
                .gap_1()
                .child(
                    h_flex()
                        .w_full()
                        .min_w(px(0.))
                        .items_center()
                        .gap_2()
                        .child(
                            Checkbox::new(SharedString::from(format!(
                                "event-clean-field-{}",
                                field.name
                            )))
                            .checked(field.checked)
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let target = toggle_target.clone();
                                let name = name.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.event_clean_toggle(&name);
                                    cx.notify();
                                });
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_xs()
                                .child(field.name.clone()),
                        )
                        .child(
                            Button::new(SharedString::from(format!(
                                "event-clean-copy-{}",
                                field.name
                            )))
                            .ghost()
                            .compact()
                            .icon(IconName::Copy)
                            .tooltip(tr(lang, "eventCleanFieldCopy"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                                let _ = copy_target.update(cx, |_this, cx| cx.notify());
                            }),
                        ),
                )
                .child(payload_block(theme, &field.value));
            fields = fields.child(field_row);
        }
        card = card.child(fields);

        let copy_target = weak.clone();
        let mut footer = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                Button::new("event-clean-copy")
                    .primary()
                    .compact()
                    .label(tr(lang, "detailResultCopy").to_string())
                    .disabled(!any_selected)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let target = copy_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.event_clean_copy(cx);
                            cx.notify();
                        });
                    }),
            );
        if let Some(done) = copied {
            footer = footer.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(
                        lang,
                        if done {
                            "detailResultCopyDone"
                        } else {
                            "detailResultCopyFailed"
                        },
                    )),
            );
        }
        card = card.child(footer);

        div()
            .id("event-clean-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("event-clean-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, cx| {
                        let target = backdrop_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.event_clean_close();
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
                    .child(card),
            )
            .into_any_element()
    }
}
