//! 事件详情与独立事件窗口共用的只读渲染：友好展示的字段表、分区、原始 JSON
//! 编辑器（从 `event_detail.rs` 拆出，保持原行为）。

use super::event_text::{EventTextContext, event_text_block};
use crate::events::{FriendlyEvent, SectionKind, Tone};
use crate::*;
use std::cell::Cell;
use std::rc::Rc;

/// `Recalled memories` 的记忆名列表在友好展示里先露 10 行，与 `EventTextBlock`
/// 的 10 行折叠门槛一致；其余靠「展开全部」看。
pub(crate) const RECALLED_MEMORY_PREVIEW_LINES: usize = 10;

/// 记忆名列表当前应显示哪一段：未展开且超过 10 行时只露前 10 行。
pub(crate) fn recalled_memory_rows(names: &[String], expanded: bool) -> &[String] {
    if !expanded && names.len() > RECALLED_MEMORY_PREVIEW_LINES {
        &names[..RECALLED_MEMORY_PREVIEW_LINES]
    } else {
        names
    }
}

/// 未量到任务日志视口时的原始文本编辑器封顶高度：LLM 载荷沿用
/// `LLM_EDITOR_HEIGHT` 450，其余 150；量到视口后改由红框可用高度决定（ADR-324）。
pub(crate) fn raw_editor_height(category: &str) -> f32 {
    if category.eq_ignore_ascii_case("llm_request") || category.eq_ignore_ascii_case("llm_response")
    {
        EVENT_RAW_LLM_HEIGHT
    } else {
        EVENT_RAW_DEFAULT_HEIGHT
    }
}

/// 内联任务日志里原始文本编辑器的实测状态：上一帧 prepaint 量到的红框可用高度，
/// 以及编辑器当前可见的显示行数（含软换行与折叠）。两者由 `on_children_prepainted`
/// 写入，下一帧 `render` 据此定高；没有量到时按原始文本行数 / 旧封顶高兜底。
#[derive(Clone)]
pub(crate) struct RawEditorFit {
    available: Rc<Cell<Option<f32>>>,
    rows: Rc<Cell<Option<usize>>>,
    raw_rows: usize,
}

impl Default for RawEditorFit {
    fn default() -> Self {
        Self::new(1)
    }
}

impl RawEditorFit {
    pub(crate) fn new(raw_rows: usize) -> Self {
        Self {
            available: Rc::new(Cell::new(None)),
            rows: Rc::new(Cell::new(None)),
            raw_rows: raw_rows.max(1),
        }
    }

    pub(crate) fn available(&self) -> Option<f32> {
        self.available.get()
    }

    pub(crate) fn rows(&self) -> Option<usize> {
        self.rows.get()
    }

    /// 优先用编辑器布局后的显示行数（含软换行与折叠），还没量到时退回原始文本行数。
    pub(crate) fn rows_or_raw(&self) -> usize {
        self.rows().unwrap_or(self.raw_rows)
    }

    /// 写入本帧 prepaint 量到的红框可用高度与可见行数；返回是否有实质变化
    /// （高度差小于半个逻辑像素不算，避免分数像素抖动导致每帧重画）。
    pub(crate) fn record(
        &self,
        viewport_top: f32,
        viewport_bottom: f32,
        editor_top: f32,
        rows: usize,
    ) -> bool {
        let next_available = raw_editor_available_height(
            viewport_top,
            viewport_bottom,
            editor_top,
            EVENT_RAW_BOTTOM_INSET,
        );
        let available_changed = match (self.available.get(), next_available) {
            (None, None) => false,
            (Some(previous), Some(next)) => (previous - next).abs() >= 0.5,
            _ => true,
        };
        let next_rows = (rows > 0).then_some(rows);
        let rows_changed = next_rows.is_some() && self.rows.get() != next_rows;
        if available_changed {
            self.available.set(next_available);
        }
        if rows_changed {
            self.rows.set(next_rows);
        }
        available_changed || rows_changed
    }
}

/// The read-only JSON editor the 原始文本 tab renders: line numbers, folding,
/// word wrap and copy/selection, no edits. It sits outside the event card's
/// clickable header, so selecting inside it never toggles the card.
///
/// 内联任务日志里再挂一个 `on_children_prepainted`：等编辑器布局完成后量出
/// 它到日志视口底边的红框高度与当前显示行数，写入 `fit` 并在变化时安排下一帧
/// 重画（`window.on_next_frame` 而不是在 prepaint 里直接 notify，后者会随本帧
/// 的 dirty 标记一起被丢掉）。
pub(crate) fn raw_json_editor(
    editor: &Entity<EditorState>,
    height: f32,
    label: &'static str,
    fit: Option<RawEditorFit>,
    viewport: Option<ScrollHandle>,
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let mut wrapper = div().w_full().min_w(px(0.));
    if let (Some(fit), Some(viewport)) = (fit, viewport) {
        let editor_entity = editor.clone();
        wrapper = wrapper.on_children_prepainted(move |children, window, cx| {
            let Some(editor_bounds) = children.first() else {
                return;
            };
            let viewport_bounds = viewport.bounds();
            let rows = editor_entity.read(cx).display_map().display_row_count();
            if fit.record(
                viewport_bounds.top().as_f32(),
                viewport_bounds.bottom().as_f32(),
                editor_bounds.top().as_f32(),
                rows,
            ) {
                let weak = weak.clone();
                window.on_next_frame(move |_, cx| {
                    let _ = weak.update(cx, |_, cx| cx.notify());
                });
            }
        });
    }
    wrapper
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
pub(crate) fn friendly_has_body(view: &FriendlyEvent) -> bool {
    !view.fields.is_empty()
        || view
            .sections
            .iter()
            .any(|section| section.kind != SectionKind::Thinking)
}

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
    let tone_border = match view.tone {
        Tone::Success => theme.success,
        Tone::Danger => theme.danger,
        Tone::Warning => theme.warning,
        Tone::Info => theme.primary,
    };
    let mut block = v_flex()
        .w_full()
        .min_w(px(0.))
        .gap_2()
        .border_l_2()
        .border_color(tone_border)
        .pl_2();
    if !view.headline.is_empty() {
        block = block.child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .min_w(px(0.))
                .child(view.headline.clone()),
        );
    }
    if !view.fields.is_empty() {
        block = block.child(render_rows(theme, &view.fields, lang, context));
    }
    if friendly_has_body(view) {
        block = block.child(render_sections(theme, &view.sections, true, lang, context));
    } else if !view.empty_text.is_empty() {
        block = block.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(view.empty_text.clone()),
        );
    }
    block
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
    let names_label = crate::events::field_label(lang, "names");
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
        let display = if row.value.is_empty() {
            "—".to_string()
        } else {
            row.value.clone()
        };
        let value = if let Some((context, names)) = context.and_then(|context| {
            context
                .recalled_memory_names
                .filter(|_| row.label == names_label)
                .map(|names| (context, names))
        }) {
            render_memory_name_links(theme, names, context, &format!("f{index}")).into_any_element()
        } else if let Some((context, root)) = context.and_then(|context| {
            context
                .loaded_agents_md_root
                .filter(|_| row.label == root_label)
                .map(|root| (context, root))
        }) {
            render_loaded_agents_md_link(root, &display, lang, context)
        } else if row.mono {
            // Ids、路径、命令这类值没有可断的词，正常折行而不是省略——
            // 省略会把路径里最有信息量的中段藏掉。
            div()
                .flex_1()
                .text_xs()
                .min_w(px(0.))
                .whitespace_normal()
                .child(display)
                .into_any_element()
        } else {
            div()
                .flex_1()
                .text_xs()
                .min_w(px(0.))
                .whitespace_nowrap()
                .text_ellipsis()
                .child(display)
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

/// `Recalled memories` 的短名字列表（总长 ≤ 60，落在字段表里）：每个名字是一枚
/// 可点击的小块，点一下打开记忆查看层。
fn render_memory_name_links(
    theme: &Theme,
    names: &[String],
    context: &EventTextContext<'_>,
    block_key: &str,
) -> Div {
    let mut row = h_flex().flex_1().flex_wrap().gap_1().min_w(px(0.));
    for (index, name) in names.iter().enumerate() {
        let target = context.weak.clone();
        let memory_name = name.clone();
        row = row.child(
            div()
                .id(SharedString::from(format!(
                    "recalled-memory-{}-{block_key}-{index}",
                    context.event_id
                )))
                .px_2()
                .py_1()
                .rounded_sm()
                .text_xs()
                .whitespace_normal()
                .child(name.clone())
                .click(theme, move |_, _, app| {
                    let memory_name = memory_name.clone();
                    let _ = target.update(app, |this, cx| {
                        this.open_memory_view_by_name(&memory_name);
                        cx.notify();
                    });
                }),
        );
    }
    row
}

/// `Recalled memories` 的长名字列表（落在 `Names` 文本分区里）：沿用原来的带框
/// 列表外形，但每一行都是记忆入口；超过 10 行时保留「展开全部 / 收起」。
fn render_memory_names_block(
    theme: &Theme,
    names: &[String],
    lang: Lang,
    context: &EventTextContext<'_>,
    block_key: &str,
) -> Div {
    let override_key = format!("{}:{block_key}", context.event_id);
    let expanded = context.expanded.contains(&override_key);
    let long = names.len() > RECALLED_MEMORY_PREVIEW_LINES;
    let shown = recalled_memory_rows(names, expanded);
    let mut list = v_flex()
        .w_full()
        .min_w(px(0.))
        .gap_0()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background);
    for (index, name) in shown.iter().enumerate() {
        let target = context.weak.clone();
        let memory_name = name.clone();
        list = list.child(
            div()
                .id(SharedString::from(format!(
                    "recalled-memory-{}-{block_key}-{index}",
                    context.event_id
                )))
                .w_full()
                .min_w(px(0.))
                .px_2()
                .py_1()
                .rounded_sm()
                .text_xs()
                .whitespace_normal()
                .child(name.clone())
                .click(theme, move |_, _, app| {
                    let memory_name = memory_name.clone();
                    let _ = target.update(app, |this, cx| {
                        this.open_memory_view_by_name(&memory_name);
                        cx.notify();
                    });
                }),
        );
    }
    let mut block = v_flex().w_full().min_w(px(0.)).gap_1().child(list);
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
                "recalled-memory-toggle-{}-{block_key}",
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
    let names_label = crate::events::field_label(lang, "names");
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
                SectionKind::Text | SectionKind::Thinking => {
                    if let Some((context, names)) = context.and_then(|context| {
                        context
                            .recalled_memory_names
                            .filter(|_| {
                                section.kind == SectionKind::Text && section.title == names_label
                            })
                            .map(|names| (context, names))
                    }) {
                        render_memory_names_block(
                            theme,
                            names,
                            lang,
                            context,
                            &format!("s{section_index}"),
                        )
                    } else {
                        event_text_block(
                            theme,
                            &section.text,
                            &format!("s{section_index}"),
                            lang,
                            context,
                            section.mono,
                        )
                    }
                }
            });
    }
    block
}
