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
        Block::Code {
            lang: "math".to_string(),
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
