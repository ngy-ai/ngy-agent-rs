//! 事件详情与独立事件窗口共用的只读渲染：友好展示的字段表、分区、原始 JSON
//! 编辑器（从 `event_detail.rs` 拆出，保持原行为）。

use super::event_text::{EventTextContext, event_text_block};
use crate::events::{FriendlyEvent, SectionKind, Tone};
use crate::*;

/// `RawEventView` height: LLM payloads get the taller window
/// (`LLM_EDITOR_HEIGHT`, 450), everything else `DEFAULT_EDITOR_HEIGHT` (150).
pub(crate) fn raw_editor_height(category: &str) -> f32 {
    if category.eq_ignore_ascii_case("llm_request") || category.eq_ignore_ascii_case("llm_response")
    {
        EVENT_RAW_LLM_HEIGHT
    } else {
        EVENT_RAW_DEFAULT_HEIGHT
    }
}

/// The read-only JSON editor the 原始文本 tab renders: line numbers, folding,
/// word wrap and copy/selection, no edits. It sits outside the event card's
/// clickable header, so selecting inside it never toggles the card.
pub(crate) fn raw_json_editor(
    editor: &Entity<EditorState>,
    height: f32,
    label: &'static str,
) -> AnyElement {
    div()
        .w_full()
        .min_w(px(0.))
        .child(
            Editor::new(editor)
                .readonly(true)
                .aria_label(label)
                .w_full()
                .min_w(px(0.))
                .h(px(height)),
        )
        .into_any_element()
}

/// 全屏层的只读 JSON 编辑器：高度不写死，`flex_1` 吃掉页签行以下的全部
/// 剩余空间，窗口尺寸变化时随根布局重算（gpui 每次 resize 都重跑 render）。
/// 与 `raw_json_editor` 共用同一份 `EditorState`，折叠 / 滚动 / 选中都在。
pub(crate) fn raw_json_editor_filling(
    editor: &Entity<EditorState>,
    label: &'static str,
) -> AnyElement {
    div()
        .w_full()
        .min_w(px(0.))
        .flex_1()
        .min_h(px(0.))
        .child(
            Editor::new(editor)
                .readonly(true)
                .aria_label(label)
                .w_full()
                .min_w(px(0.))
                .h_full()
                .min_h(px(0.)),
        )
        .into_any_element()
}

/// The friendly view, laid out: a headline, a short table of facts, then the
/// sections. Plain text throughout — the source renders Markdown for prose,
/// which this window's renderer does not carry yet; the words are the same.
pub(crate) fn render_friendly(theme: &Theme, view: &FriendlyEvent, lang: Lang) -> Div {
    render_friendly_with(theme, view, lang, None)
}

/// 带事件文本工具的友好展示（ADR-274）：事件详情传 `Some(context)`，独立窗口传
/// `None` 保持只读渲染。
pub(crate) fn render_friendly_with(
    theme: &Theme,
    view: &FriendlyEvent,
    lang: Lang,
    context: Option<&EventTextContext<'_>>,
) -> Div {
    let mut block = v_flex().w_full().min_w(px(0.)).gap_2();
    if !view.headline.is_empty() {
        let color = match view.tone {
            Tone::Success => theme.success,
            Tone::Danger => theme.red,
            Tone::Warning => theme.yellow,
            Tone::Info => theme.foreground,
        };
        block = block.child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .min_w(px(0.))
                .child(view.headline.clone()),
        );
    }
    if !view.fields.is_empty() {
        block = block.child(render_rows(theme, &view.fields, lang, context));
    }
    block.child(render_sections(theme, &view.sections, true, lang, context))
}

fn render_rows(
    theme: &Theme,
    rows: &[crate::events::Field],
    lang: Lang,
    context: Option<&EventTextContext<'_>>,
) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let root_label = crate::events::loaded_agents_md_root_label(lang);
    let mut table = table_frame(theme).w_full().min_w(px(0.));
    // 两列表头让这一块读作字段表，而不是一串 `Key：Value` 文本。列宽与数据行
    // 共用 EVENT_FIELD_LABEL_WIDTH，标签与值不会在表头/行之间错开。
    table = table.child(
        h_flex()
            .flex_shrink_0()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .w(px(EVENT_FIELD_LABEL_WIDTH))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(theme.border)
                    .pr_3()
                    .child(caption(tr(lang, "guiEventField"))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(caption(tr(lang, "guiEventValue"))),
            ),
    );
    for (index, row) in rows.iter().enumerate() {
        let mut line = h_flex().w_full().min_w(px(0.)).px_3().py_1().gap_3();
        if index > 0 {
            line = line.border_t_1().border_color(theme.border);
        }
        let value = if let Some((context, root)) = context.and_then(|context| {
            context
                .loaded_agents_md_root
                .filter(|_| row.label == root_label)
                .map(|root| (context, root))
        }) {
            render_loaded_agents_md_link(root, &row.value, lang, context)
        } else if row.mono {
            // Ids、路径、命令这类值没有可断的词，正常折行而不是省略——
            // 省略会把路径里最有信息量的中段藏掉。
            div()
                .flex_1()
                .text_xs()
                .min_w(px(0.))
                .whitespace_normal()
                .child(row.value.clone())
                .into_any_element()
        } else {
            div()
                .flex_1()
                .text_xs()
                .min_w(px(0.))
                .whitespace_nowrap()
                .text_ellipsis()
                .child(row.value.clone())
                .into_any_element()
        };
        line = line
            .child(
                div()
                    .w(px(EVENT_FIELD_LABEL_WIDTH))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(theme.border)
                    .pr_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .whitespace_normal()
                    .child(row.label.clone()),
            )
            .child(value);
        table = table.child(line);
    }
    table
}

/// `Loaded AGENTS.md` 的 `Root` 字段（ADR-323）：工作区相对路径画成文本按钮，
/// 点击在编辑区打开这个任务所属工作区的文件。
fn render_loaded_agents_md_link(
    root: &str,
    label: &str,
    lang: Lang,
    context: &EventTextContext<'_>,
) -> AnyElement {
    let target = context.weak.clone();
    let event_id = context.event_id.to_string();
    let path = root.to_string();
    let button = Button::new(SharedString::from(format!(
        "event-agents-md-{}-{path}",
        context.event_id
    )))
    .text()
    .compact()
    .text_xs()
    .label(label.to_string())
    .tooltip(tr(lang, "codeMenuOpen"))
    .on_click(move |_, window, cx| {
        cx.stop_propagation();
        let target = target.clone();
        let event_id = event_id.clone();
        let path = path.clone();
        let _ = target.update(cx, |this, cx| {
            this.open_event_workspace_file(&event_id, &path, window, cx);
            cx.notify();
        });
    });
    h_flex()
        .flex_1()
        .min_w(px(0.))
        .child(button)
        .into_any_element()
}

/// The sections, laid out under the headline. Also the standalone window's
/// renderer — that window shows the same sections without a tab row.
pub(crate) fn render_friendly_sections(
    theme: &Theme,
    sections: &[crate::events::Section],
    skip_thinking: bool,
    lang: Lang,
) -> Div {
    render_sections(theme, sections, skip_thinking, lang, None)
}

pub(crate) fn render_sections(
    theme: &Theme,
    sections: &[crate::events::Section],
    skip_thinking: bool,
    lang: Lang,
    context: Option<&EventTextContext<'_>>,
) -> Div {
    let mut block = v_flex().w_full().min_w(px(0.)).gap_2();
    for (section_index, section) in sections.iter().enumerate() {
        if skip_thinking && section.kind == SectionKind::Thinking {
            // The trace has its own tab; repeating it here is what the source
            // filters out (`EventFriendlyView.jsx` L69).
            continue;
        }
        block = block
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(section.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(section.meta.clone()),
                    ),
            )
            .child(match section.kind {
                SectionKind::Entries => render_rows(theme, &section.rows, lang, None),
                SectionKind::Blocks => {
                    let mut items = v_flex().w_full().min_w(px(0.)).gap_1();
                    for (item_index, item) in section.items.iter().enumerate() {
                        items = items.child(
                            v_flex()
                                .w_full()
                                .min_w(px(0.))
                                .gap_0()
                                .p_2()
                                .rounded_md()
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .min_w(px(0.))
                                        .child(
                                            div()
                                                .text_xs()
                                                .min_w(px(0.))
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(item.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .min_w(px(0.))
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(item.meta.clone()),
                                        ),
                                )
                                .child(event_text_block(
                                    theme,
                                    &item.text,
                                    &format!("s{section_index}-b{item_index}"),
                                    lang,
                                    context,
                                    true,
                                )),
                        );
                    }
                    items
                }
                SectionKind::Text | SectionKind::Thinking => event_text_block(
                    theme,
                    &section.text,
                    &format!("s{section_index}"),
                    lang,
                    context,
                    section.mono,
                ),
            });
    }
    block
}
