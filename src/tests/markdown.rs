//! Markdown block/inline parsing for the task result reader, pinned against
//! the shapes `utils/markdown.js` renders.

use crate::markdown::{Block, ListItem, parse_blocks, parse_inline};

#[test]
fn blocks_cover_headings_paragraphs_code_lists_quotes_tables_and_rules() {
    let text = "\
# Title

First line
second line.

- one
  - nested

1. first
2. second

```rust
fn main() {}
```

> quoted
> lines

| a | b |
|---|---|
| 1 | 2 |

---
";
    let blocks = parse_blocks(text);
    assert_eq!(
        blocks[0],
        Block::Heading {
            level: 1,
            text: "Title".to_string()
        }
    );
    assert_eq!(
        blocks[1],
        Block::Paragraph {
            lines: vec!["First line".to_string(), "second line.".to_string()]
        }
    );
    assert_eq!(
        blocks[2],
        Block::List {
            items: vec![
                ListItem {
                    ordered: false,
                    number: 0,
                    depth: 0,
                    text: "one".to_string()
                },
                ListItem {
                    ordered: false,
                    number: 0,
                    depth: 1,
                    text: "nested".to_string()
                }
            ]
        }
    );
    assert_eq!(
        blocks[3],
        Block::List {
            items: vec![
                ListItem {
                    ordered: true,
                    number: 1,
                    depth: 0,
                    text: "first".to_string()
                },
                ListItem {
                    ordered: true,
                    number: 2,
                    depth: 0,
                    text: "second".to_string()
                }
            ]
        }
    );
    assert_eq!(
        blocks[4],
        Block::Code {
            lang: "rust".to_string(),
            text: "fn main() {}".to_string()
        }
    );
    assert_eq!(
        blocks[5],
        Block::Quote {
            lines: vec!["quoted".to_string(), "lines".to_string()]
        }
    );
    assert_eq!(
        blocks[6],
        Block::Table {
            headers: vec!["a".to_string(), "b".to_string()],
            rows: vec![vec!["1".to_string(), "2".to_string()]]
        }
    );
    assert_eq!(blocks[7], Block::Rule);
}

#[test]
fn display_math_and_trailing_heading_hashes_match_the_source() {
    let blocks = parse_blocks("$$\nx^2\n$$\n\n## Heading ##\n");
    assert_eq!(
        blocks[0],
        Block::Math {
            text: "x^2".to_string()
        }
    );
    assert_eq!(
        blocks[1],
        Block::Heading {
            level: 2,
            text: "Heading".to_string()
        }
    );
}

#[test]
fn display_math_blocks_follow_the_source_rules() {
    assert_eq!(
        parse_blocks("$$x^2$$"),
        vec![Block::Math {
            text: "x^2".to_string()
        }]
    );
    assert_eq!(
        parse_blocks("$$  \\frac{a}{b}  $$\n"),
        vec![Block::Math {
            text: "\\frac{a}{b}".to_string()
        }]
    );
    // Trailing words after the closer mean the line is prose with inline math.
    let prose = parse_blocks("$$x^2$$ trailing\n");
    assert!(matches!(prose.as_slice(), [Block::Paragraph { .. }]));
    // An unterminated opener is not swallowed up to the end of the document.
    let unterminated = parse_blocks("$$\nx^2\n");
    assert!(matches!(unterminated.as_slice(), [Block::Paragraph { .. }]));
    // An empty body is not a formula either.
    let empty = parse_blocks("$$\n$$\n");
    assert!(
        !empty
            .iter()
            .any(|block| matches!(block, Block::Math { .. }))
    );
}

#[test]
fn inline_math_matches_the_source_rules() {
    let spans = parse_inline("$x^2$");
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].text, "x^2");
    assert!(spans[0].style.math);
    assert!(!spans[0].style.math_display);

    let display = parse_inline("$$x^2$$");
    assert_eq!(display.len(), 1);
    assert!(display[0].style.math);
    assert!(display[0].style.math_display);

    // Currency stays text: no opener before space, no closer after space, and
    // a closer followed by a digit is not math.
    for text in ["price $5-$10", "$ x$", "$x $", "$5 and $10"] {
        let spans = parse_inline(text);
        assert!(
            !spans.iter().any(|span| span.style.math),
            "{text:?} must not become math"
        );
    }

    let escaped = parse_inline("\\$5");
    assert_eq!(escaped[0].text, "$5");
    assert!(!escaped[0].style.math);

    let mixed = parse_inline("a $x$ b");
    let math: Vec<_> = mixed.iter().filter(|span| span.style.math).collect();
    assert_eq!(math.len(), 1);
    assert_eq!(math[0].text, "x");
    let text: String = mixed.iter().map(|span| span.text.as_str()).collect();
    assert_eq!(text, "a x b");

    let escaped_dollar = parse_inline("$a \\$ b$");
    assert!(escaped_dollar.iter().any(|span| span.style.math));
    assert_eq!(
        escaped_dollar
            .iter()
            .find(|span| span.style.math)
            .unwrap()
            .text,
        "a \\$ b"
    );
}

#[test]
fn inline_markers_compose_and_snake_case_does_not_become_italic() {
    let spans = parse_inline("**bold** *it* `code` [link](https://x) snake_case");
    let joined: String = spans
        .iter()
        .map(|span| span.text.as_str())
        .collect::<String>();
    assert_eq!(joined, "bold it code link snake_case");

    let bold = spans.iter().find(|span| span.text == "bold").unwrap();
    assert!(bold.style.bold);
    let italic = spans.iter().find(|span| span.text == "it").unwrap();
    assert!(italic.style.italic);
    let code = spans.iter().find(|span| span.text == "code").unwrap();
    assert!(code.style.code);
    let link = spans.iter().find(|span| span.text == "link").unwrap();
    assert!(link.style.link);
    let plain = spans
        .iter()
        .find(|span| span.text.contains("snake_case"))
        .unwrap();
    assert!(!plain.style.italic);
    assert!(!plain.style.bold);
}

#[test]
fn nested_bold_code_and_escaped_markers_keep_their_text() {
    let spans = parse_inline("**a `b` c** \\*literal\\* ~~gone~~");
    let text: String = spans.iter().map(|span| span.text.as_str()).collect();
    assert_eq!(text, "a b c *literal* gone");
    assert!(
        spans
            .iter()
            .any(|span| span.text == "a " && span.style.bold)
    );
    assert!(
        spans
            .iter()
            .any(|span| span.text == "b" && span.style.bold && span.style.code)
    );
    assert!(
        spans
            .iter()
            .any(|span| span.text == "gone" && span.style.strike)
    );
}

#[test]
fn markdown_view_renders_math_through_katex_native() {
    let ui = include_str!("../ui/markdown.rs");
    for needle in ["Block::Math", "math_image(", "inline_view("] {
        assert!(ui.contains(needle), "ui/markdown.rs missing {needle}");
    }
    let math = include_str!("../ui/markdown_math.rs");
    for needle in [
        "katex_native::layout",
        "katex_native::raster::rasterize",
        "RenderImage::new",
    ] {
        assert!(
            math.contains(needle),
            "ui/markdown_math.rs missing {needle}"
        );
    }
}

#[test]
fn math_image_rasterizes_a_formula_with_katex_native() {
    let color = gpui_kit::Hsla {
        h: 0.,
        s: 0.,
        l: 0.2,
        a: 1.,
    };
    let image = crate::ui::markdown_math::math_image(color, r"\frac{a}{b}", true, 16.)
        .expect("KaTeX layout and rasterization");
    assert!(image.width > 0. && image.height > 0.);
    assert!(
        crate::ui::markdown_math::math_image(color, r"\frac{a", true, 16.).is_none(),
        "an unclosed group is a parse error, not a blank image"
    );
}

#[test]
fn math_reading_linearizes_formulas_in_semantic_order() {
    use crate::ui::markdown_math::math_reading;
    assert_eq!(
        math_reading(r"E = mc^2", true).as_deref(),
        Some("E = m c^2")
    );
    assert_eq!(math_reading(r"\frac{a}{b}", true).as_deref(), Some("a / b"));
    assert_eq!(
        math_reading(r"\sum_{i=1}^{n} i", true).as_deref(),
        Some("∑_{i = 1}^n i")
    );
    assert_eq!(
        math_reading(r"\sqrt{x^2 + y^2}", true).as_deref(),
        Some("√(x^2 + y^2)")
    );
    assert_eq!(
        math_reading(r"\alpha + \beta = \gamma", false).as_deref(),
        Some("α + β = γ")
    );
    assert_eq!(
        math_reading(r"\frac{n(n+1)}{2}", true).as_deref(),
        Some("n(n + 1) / 2")
    );
    let reading = math_reading(r"\frac{a}{b}", true).expect("reading");
    assert!(
        !reading.contains("frac"),
        "the TeX annotation must not leak into the reading"
    );
    assert!(
        math_reading(r"\frac{a", true).is_none(),
        "an unclosed group has no reading, callers fall back to the TeX source"
    );
    assert!(math_reading("   ", true).is_none());
}

#[test]
fn math_formulas_carry_accessible_text_and_a_selectable_layer() {
    let ui = include_str!("../ui/markdown.rs");
    for needle in [
        "use gpui_kit::base::SelectableText;",
        "Role::Math",
        ".aria_label(label.clone())",
        ".aria_description(description)",
        "SelectableText::new(text_id, label)",
        "color: Some(transparent_black())",
        "math_reading(tex, display)",
        "fn math_element(",
        "fn math_block_view(theme: &Theme, text: &str, fullscreen: bool, id_base: &str)",
    ] {
        assert!(ui.contains(needle), "ui/markdown.rs missing {needle}");
    }
    let math = include_str!("../ui/markdown_math.rs");
    for needle in [
        "OutputFormat::Mathml",
        "MathNodeType::Mfrac",
        "MathNodeType::Msqrt",
        "MathNodeType::Annotation => String::new()",
        "pub(crate) fn math_reading(",
    ] {
        assert!(
            math.contains(needle),
            "ui/markdown_math.rs missing {needle}"
        );
    }
    // 结果面板、全屏层与独立窗口同时存在时，公式 id 靠 scope 区分。
    let result = include_str!("../pages/tasks/result.rs");
    assert!(result.contains("\"panel\"") && result.contains("\"fullscreen\""));
    assert!(include_str!("../result_window.rs").contains("\"window\""));
    assert!(include_str!("../task_window.rs").contains("\"task-window\""));
    // 选中公式后 Ctrl+C 需要焦点链回到窗口根（ADR-295）：阅读面带 track_focus，
    // 主窗 / 独立结果窗 / 独立任务窗各自提供句柄。
    assert!(ui.contains("root = root.track_focus(focus);"));
    assert!(include_str!("../shell/construct.rs").contains("markdown_focus: cx.focus_handle()"));
    assert!(include_str!("../result_window.rs").contains(".with_focus(cx.focus_handle())"));
    assert!(include_str!("../pages/tasks/actions.rs").contains(".with_focus(cx.focus_handle())"));
}

#[test]
fn math_overlay_text_is_scaled_to_fit_one_line() {
    use crate::ui::markdown::math_overlay_font_size;
    let fitted = math_overlay_font_size(192., "∑_{i = 1}^n i = n (n + 1) / 2");
    assert!(
        (4. ..=16.).contains(&fitted) && fitted < 14.,
        "long reading shrinks to fit the formula width, got {fitted}"
    );
    assert_eq!(
        math_overlay_font_size(8., "∑_{i = 1}^n i = n (n + 1) / 2"),
        4.,
        "tiny formulas clamp at 4px"
    );
    assert_eq!(
        math_overlay_font_size(200., "E = m c^2"),
        16.,
        "short readings clamp at the body size"
    );
}
