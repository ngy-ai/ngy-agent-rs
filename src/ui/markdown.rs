//! GPUI rendering of parsed Markdown blocks for the task result pane.

use gpui_kit::{relative, FontStyle, FontWeight, HighlightStyle, Hsla, StyledText};

use crate::*;
use crate::markdown::{Block, InlineSpan, InlineStyle, ListItem, parse_blocks, parse_inline};

/// Render Markdown text as a column of blocks (paragraphs, headings, lists,
/// code, quotes, tables). `fullscreen` uses the reader's larger prose size.
pub(crate) fn markdown_view(theme: &Theme, text: &str, fullscreen: bool) -> Div {
    let mut root = v_flex().w_full().min_w(px(0.)).gap_2().text_color(theme.foreground);
    if fullscreen {
        root = root.text_base();
    } else {
        root = root.text_sm();
    }
    for block in parse_blocks(text) {
        root = root.child(block_view(theme, &block, fullscreen));
    }
    root
}

fn block_view(theme: &Theme, block: &Block, fullscreen: bool) -> AnyElement {
    match block {
        Block::Heading { level, text } => {
            let spans = parse_inline(text);
            let mut heading = div()
                .w_full()
                .min_w(px(0.))
                .whitespace_normal()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground);
            heading = match level {
                1 => heading.text_lg(),
                2 => heading.text_base(),
                _ => heading.text_sm(),
            };
            heading.child(styled_spans(theme, &spans, None)).into_any_element()
        }
        Block::Paragraph { lines } => paragraph_view(theme, lines, None, fullscreen),
        Block::Code { lang, text } => {
            let mut wrapper = v_flex().w_full().min_w(px(0.)).gap_1();
            if !lang.is_empty() && lang != "math" {
                wrapper = wrapper.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(lang.clone()),
                );
            }
            wrapper
                .child(code_block(theme, text, !fullscreen))
                .into_any_element()
        }
        Block::List { items } => list_view(theme, items, fullscreen),
        Block::Quote { lines } => quote_view(theme, lines, fullscreen),
        Block::Table { headers, rows } => table_view(theme, headers, rows, fullscreen),
        Block::Rule => div()
            .w_full()
            .h(px(1.))
            .my_1()
            .bg(theme.border)
            .into_any_element(),
    }
}

fn paragraph_view(
    theme: &Theme,
    lines: &[String],
    color: Option<Hsla>,
    _fullscreen: bool,
) -> AnyElement {
    let spans = joined_spans(lines);
    let mut paragraph = div()
        .w_full()
        .min_w(px(0.))
        .whitespace_normal()
        .line_height(relative(1.55));
    if let Some(color) = color {
        paragraph = paragraph.text_color(color);
    }
    paragraph
        .child(styled_spans(theme, &spans, color))
        .into_any_element()
}

fn list_view(theme: &Theme, items: &[ListItem], fullscreen: bool) -> AnyElement {
    let mut list = v_flex().w_full().min_w(px(0.)).gap_1();
    for item in items {
        let spans = parse_inline(&item.text);
        let marker = if item.ordered {
            format!("{}.", item.number)
        } else {
            "•".to_string()
        };
        let row = h_flex()
            .w_full()
            .min_w(px(0.))
            .items_start()
            .gap_1()
            .pl(px(item.depth as f32 * 14.))
            .child(
                div()
                    .w(px(22.))
                    .flex_shrink_0()
                    .text_color(theme.muted_foreground)
                    .child(marker),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .whitespace_normal()
                    .line_height(relative(1.55))
                    .child(styled_spans(theme, &spans, None)),
            );
        let _ = fullscreen;
        list = list.child(row);
    }
    list.into_any_element()
}

fn quote_view(theme: &Theme, lines: &[String], fullscreen: bool) -> AnyElement {
    let mut quote = v_flex()
        .w_full()
        .min_w(px(0.))
        .gap_1()
        .pl_3()
        .border_l_2()
        .border_color(theme.primary)
        .text_color(theme.muted_foreground);
    // Blank quoted lines separate paragraphs; runs of non-blank lines soft-wrap.
    let mut chunk: Vec<String> = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            if !chunk.is_empty() {
                quote = quote.child(paragraph_view(theme, &chunk, Some(theme.muted_foreground), fullscreen));
                chunk.clear();
            }
        } else {
            chunk.push(line.clone());
        }
    }
    if !chunk.is_empty() {
        quote = quote.child(paragraph_view(theme, &chunk, Some(theme.muted_foreground), fullscreen));
    }
    quote.into_any_element()
}

fn table_view(
    theme: &Theme,
    headers: &[String],
    rows: &[Vec<String>],
    _fullscreen: bool,
) -> AnyElement {
    let columns = headers.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let mut table = v_flex()
        .w_full()
        .min_w(px(0.))
        .border_1()
        .border_color(theme.border)
        .rounded_md()
        .overflow_hidden();
    for (row_index, row) in std::iter::once(headers).chain(rows.iter().map(Vec::as_slice)).enumerate() {
        let mut line = h_flex().w_full().min_w(px(0.)).items_start();
        for column in 0..columns {
            let text = row.get(column).cloned().unwrap_or_default();
            let cell = div()
                .flex_1()
                .min_w(px(0.))
                .px_2()
                .py_1()
                .whitespace_normal()
                .text_xs()
                .child(styled_spans(theme, &parse_inline(&text), None));
            line = line.child(if row_index == 0 {
                cell.bg(theme.muted).font_weight(FontWeight::SEMIBOLD)
            } else if row_index % 2 == 1 {
                cell
            } else {
                cell.bg(theme.muted.opacity(0.35))
            });
        }
        if row_index > 0 {
            line = line.border_t_1().border_color(theme.border);
        }
        table = table.child(line);
    }
    table.into_any_element()
}

/// Join soft-wrapped lines with a space, then parse inline markers once.
fn joined_spans(lines: &[String]) -> Vec<InlineSpan> {
    let joined = lines
        .iter()
        .map(|line| {
            let line = line.strip_suffix("  ").unwrap_or(line);
            line.strip_suffix('\\').unwrap_or(line)
        })
        .collect::<Vec<_>>()
        .join(" ");
    parse_inline(&joined)
}

/// Build a `StyledText` where inline markers become highlight ranges.
fn styled_spans(theme: &Theme, spans: &[InlineSpan], color_override: Option<Hsla>) -> StyledText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for span in spans {
        let start = text.len();
        text.push_str(&span.text);
        let end = text.len();
        let mut style = HighlightStyle::default();
        let mut styled = false;
        if span.style.bold {
            style.font_weight = Some(FontWeight::BOLD);
            styled = true;
        }
        if span.style.italic {
            style.font_style = Some(FontStyle::Italic);
            styled = true;
        }
        if span.style.code {
            style.background_color = Some(theme.muted.opacity(0.85));
            style.color = Some(theme.foreground);
            style.font_weight = Some(FontWeight::MEDIUM);
            styled = true;
        }
        if span.style.link {
            style.color = Some(theme.primary);
            styled = true;
        }
        if span.style.strike {
            style.color = Some(theme.muted_foreground);
            styled = true;
        }
        if styled {
            if let Some(color) = color_override
                && !span.style.link
                && !span.style.code
            {
                style.color = Some(color);
            }
            highlights.push((start..end, style));
        }
    }
    StyledText::new(text).with_highlights(highlights)
}

#[allow(dead_code)]
fn _inline_style_is_copy(style: InlineStyle) -> InlineStyle {
    style
}
