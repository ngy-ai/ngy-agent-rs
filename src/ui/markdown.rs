//! GPUI rendering of parsed Markdown blocks for the task result pane.

use gpui_kit::base::SelectableText;
use gpui_kit::{FocusHandle, Role, TextStyleRefinement, transparent_black};
use gpui_kit::{FontStyle, FontWeight, HighlightStyle, Hsla, StyledText, img, relative};

use super::markdown_math::{math_image, math_reading};
use crate::markdown::{Block, InlineSpan, InlineStyle, ListItem, parse_blocks, parse_inline};
use crate::*;

/// Render Markdown text as a column of blocks (paragraphs, headings, lists,
/// code, quotes, tables). `fullscreen` uses the reader's larger prose size.
/// `scope` 区分同一窗口里同时存在的阅读面（结果面板、全屏层、独立窗口），
/// 公式的无障碍节点与可选中文本层靠它生成不重复的稳定 id（ADR-295）。
/// 根节点带 `track_focus(focus)`：点击阅读面时 GPUI 的 focus-on-mouse-down 把
/// 焦点放进焦点链，选中公式后 Ctrl+C 的按键才能冒泡到窗口根（`Root` 上下文）
/// 触发复制绑定，没有焦点时按键到不了那里。
pub(crate) fn markdown_view(
    theme: &Theme,
    text: &str,
    fullscreen: bool,
    scope: &'static str,
    focus: Option<&FocusHandle>,
) -> Div {
    let mut root = v_flex()
        .w_full()
        .min_w(px(0.))
        .gap_2()
        .text_color(theme.foreground);
    if let Some(focus) = focus {
        root = root.track_focus(focus);
    }
    if fullscreen {
        root = root.text_base();
    } else {
        root = root.text_sm();
    }
    for (block_index, block) in parse_blocks(text).into_iter().enumerate() {
        root = root.child(block_view(theme, &block, fullscreen, scope, block_index));
    }
    root
}

fn block_view(
    theme: &Theme,
    block: &Block,
    fullscreen: bool,
    scope: &'static str,
    block_index: usize,
) -> AnyElement {
    let id_base = format!("md-{scope}-b{block_index}");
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
            heading
                .child(inline_view(theme, &spans, None, fullscreen, &id_base))
                .into_any_element()
        }
        Block::Paragraph { lines } => paragraph_view(theme, lines, None, fullscreen, &id_base),
        Block::Code { lang, text } => {
            let mut wrapper = v_flex().w_full().min_w(px(0.)).gap_1();
            if !lang.is_empty() {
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
        Block::Math { text } => math_block_view(theme, text, fullscreen, &id_base),
        Block::List { items } => list_view(theme, items, fullscreen, &id_base),
        Block::Quote { lines } => quote_view(theme, lines, fullscreen, &id_base),
        Block::Table { headers, rows } => table_view(theme, headers, rows, fullscreen, &id_base),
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
    fullscreen: bool,
    id_base: &str,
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
        .child(inline_view(theme, &spans, color, fullscreen, id_base))
        .into_any_element()
}

fn list_view(theme: &Theme, items: &[ListItem], fullscreen: bool, id_base: &str) -> AnyElement {
    let mut list = v_flex().w_full().min_w(px(0.)).gap_1();
    for (item_index, item) in items.iter().enumerate() {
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
                    .child(inline_view(
                        theme,
                        &spans,
                        None,
                        fullscreen,
                        &format!("{id_base}-l{item_index}"),
                    )),
            );
        list = list.child(row);
    }
    list.into_any_element()
}

fn quote_view(theme: &Theme, lines: &[String], fullscreen: bool, id_base: &str) -> AnyElement {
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
    let mut chunk_index = 0usize;
    for line in lines {
        if line.trim().is_empty() {
            if !chunk.is_empty() {
                quote = quote.child(paragraph_view(
                    theme,
                    &chunk,
                    Some(theme.muted_foreground),
                    fullscreen,
                    &format!("{id_base}-q{chunk_index}"),
                ));
                chunk_index += 1;
                chunk.clear();
            }
        } else {
            chunk.push(line.clone());
        }
    }
    if !chunk.is_empty() {
        quote = quote.child(paragraph_view(
            theme,
            &chunk,
            Some(theme.muted_foreground),
            fullscreen,
            &format!("{id_base}-q{chunk_index}"),
        ));
    }
    quote.into_any_element()
}

fn table_view(
    theme: &Theme,
    headers: &[String],
    rows: &[Vec<String>],
    fullscreen: bool,
    id_base: &str,
) -> AnyElement {
    let columns = headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let mut table = v_flex()
        .w_full()
        .min_w(px(0.))
        .border_1()
        .border_color(theme.border)
        .rounded_md()
        .overflow_hidden();
    for (row_index, row) in std::iter::once(headers)
        .chain(rows.iter().map(Vec::as_slice))
        .enumerate()
    {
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
                .child(inline_view(
                    theme,
                    &parse_inline(&text),
                    None,
                    fullscreen,
                    &format!("{id_base}-t{row_index}-{column}"),
                ));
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

/// 块级公式：居中显示一张栅格化后的 KaTeX 公式；排版失败时按源
/// `KatexMath` 的 `throwOnError: false` 退路，用错误色显示 TeX 原文。
fn math_block_view(theme: &Theme, text: &str, fullscreen: bool, id_base: &str) -> AnyElement {
    let px_per_em = if fullscreen { 20. } else { 16. };
    div()
        .w_full()
        .min_w(px(0.))
        .flex()
        .justify_center()
        .py_1()
        .child(math_element(
            theme,
            text,
            true,
            px_per_em,
            theme.foreground,
            id_base,
        ))
        .into_any_element()
}

/// 一张公式：栅格化图片 + 叠在上面的透明可选中文本层 + 无障碍节点（ADR-295）。
///
/// 文本层用透明字色画同一份线性化读法：拖选时 `SelectableText` 画出选区，
/// Ctrl+C 复制到的是「a / b」这样的语义文本；外层 `div` 带 `Role::Math` 与
/// `aria_label`，屏幕阅读器读到的也是它，`aria_description` 保留 TeX 原文。
/// 排版失败时退回用错误色显示 TeX 原文，同样可选中、带无障碍标签。
fn math_element(
    theme: &Theme,
    tex: &str,
    display: bool,
    px_per_em: f32,
    color: Hsla,
    id: &str,
) -> AnyElement {
    let source = tex.trim();
    let reading = math_reading(tex, display).unwrap_or_else(|| source.to_string());
    match math_image(color, tex, display, px_per_em) {
        Some(image) => {
            let label: SharedString = reading.into();
            let description: SharedString = source.to_string().into();
            let text_id: SharedString = format!("{id}-text").into();
            let font_size = math_overlay_font_size(image.width, &label);
            div()
                .id(SharedString::from(id.to_string()))
                .role(Role::Math)
                .aria_label(label.clone())
                .aria_description(description)
                .relative()
                .flex_shrink_0()
                .w(px(image.width))
                .h(px(image.height))
                .child(img(image.image).w(px(image.width)).h(px(image.height)))
                .child(div().absolute().inset_0().overflow_hidden().child(
                    SelectableText::new(text_id, label).text_style(TextStyleRefinement {
                        color: Some(transparent_black()),
                        // 透明文字排成一行、缩到公式宽度以内：拖一次就能选完整个公式，
                        // 换行会把后半段裁掉。
                        font_size: Some(px(font_size).into()),
                        // 行高撑满公式图：命中区与选区盖住整张公式，而不是只盖住
                        // 第一行透明文字。
                        line_height: Some(px(image.height).into()),
                        ..Default::default()
                    }),
                ))
                .into_any_element()
        }
        None => div()
            .id(SharedString::from(id.to_string()))
            .role(Role::Math)
            .aria_label(SharedString::from(source.to_string()))
            .text_color(theme.red)
            .child(SelectableText::new(
                SharedString::from(format!("{id}-raw")),
                SharedString::from(source.to_string()),
            ))
            .into_any_element(),
    }
}

/// 透明可选中文字的字号：按公式图宽度缩到一行内（ASCII 约 0.6em，非 ASCII 1em），
/// 限制在 4–16px。
pub(crate) fn math_overlay_font_size(width: f32, reading: &str) -> f32 {
    let em_width: f32 = reading
        .chars()
        .map(|ch| if ch.is_ascii() { 0.6 } else { 1.0 })
        .sum::<f32>()
        .max(1.0);
    (width / em_width).clamp(4., 16.)
}

/// 行内内容：没有数学 span 时仍是单个 `StyledText`（保持原来的软换行）；
/// 有数学 span 时把文字拆成可换行的词 / 字与公式图片，放进可换行的横排。
fn inline_view(
    theme: &Theme,
    spans: &[InlineSpan],
    color_override: Option<Hsla>,
    fullscreen: bool,
    id_base: &str,
) -> AnyElement {
    if !spans.iter().any(|span| span.style.math) {
        return styled_spans(theme, spans, color_override).into_any_element();
    }
    let color = color_override.unwrap_or(theme.foreground);
    let px_per_em = if fullscreen { 16. } else { 14. };
    let mut row = h_flex()
        .w_full()
        .min_w(px(0.))
        .flex_wrap()
        .items_center()
        .line_height(relative(1.55));
    for (span_index, span) in spans.iter().enumerate() {
        if span.style.math {
            row = row.child(math_element(
                theme,
                &span.text,
                span.style.math_display,
                px_per_em,
                color,
                &format!("{id_base}-m{span_index}"),
            ));
            continue;
        }
        for token in text_tokens(&span.text) {
            let piece = InlineSpan {
                text: token,
                style: span.style,
            };
            row = row.child(styled_spans(theme, &[piece], color_override));
        }
    }
    row.into_any_element()
}

/// 把一段文字拆成可换行的单位：连续 ASCII 非空白字符成词，空白合并成一段，
/// 其余字符（CJK、标点等）各自成一个单位，接近浏览器在中文里逐字换行的行为。
fn text_tokens(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut ascii = String::new();
    for ch in text.chars() {
        if ch.is_ascii() && !ch.is_whitespace() {
            ascii.push(ch);
            continue;
        }
        if !ascii.is_empty() {
            tokens.push(std::mem::take(&mut ascii));
        }
        if ch.is_whitespace() {
            if let Some(last) = tokens.last_mut()
                && last.chars().all(char::is_whitespace)
            {
                last.push(ch);
            } else {
                tokens.push(ch.to_string());
            }
        } else {
            tokens.push(ch.to_string());
        }
    }
    if !ascii.is_empty() {
        tokens.push(ascii);
    }
    tokens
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
