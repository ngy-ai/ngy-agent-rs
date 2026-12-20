//! Block and inline Markdown parsing for the task result pane.
//!
//! Ported from `utils/markdown.js` / `utils/markdownInline.js` as a renderer, not
//! a spec-complete parser: headings, paragraphs, fenced code, display math,
//! blockquotes, lists, tables and horizontal rules — what model answers write.

/// Character styling one inline run carries. Bools rather than an enum so
/// nested markers (`**bold with `code`**`) compose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
    pub strike: bool,
    pub math: bool,
    pub math_display: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InlineSpan {
    pub text: String,
    pub style: InlineStyle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ListItem {
    pub ordered: bool,
    pub number: usize,
    pub depth: usize,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Block {
    Heading { level: usize, text: String },
    Paragraph { lines: Vec<String> },
    Code { lang: String, text: String },
    Math { text: String },
    List { items: Vec<ListItem> },
    Quote { lines: Vec<String> },
    Table { headers: Vec<String>, rows: Vec<Vec<String>> },
    Rule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ListMarker {
    indent: usize,
    ordered: bool,
    number: usize,
    text: String,
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

fn leading_indent(line: &str) -> usize {
    line.chars().take_while(|ch| *ch == ' ').count()
}

fn fence_open(line: &str) -> Option<(char, usize, String)> {
    let indent = leading_indent(line);
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let marker = rest.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let count = rest.chars().take_while(|ch| *ch == marker).count();
    if count < 3 {
        return None;
    }
    let info = rest[count..].trim();
    if marker == '`' && info.contains('`') {
        return None;
    }
    Some((marker, count, info.to_string()))
}

fn is_fence_close(line: &str, marker: char, count: usize) -> bool {
    let indent = leading_indent(line);
    if indent > 3 {
        return false;
    }
    let rest = &line[indent..];
    let run = rest.chars().take_while(|ch| *ch == marker).count();
    run >= count && rest[run..].trim().is_empty()
}

fn is_math_open(line: &str) -> bool {
    let indent = leading_indent(line);
    indent <= 3 && line[indent..].starts_with("$$")
}

/// `parseMathBlock`: `$$ ... $$` display math on one line (`$$x^2$$`) or with
/// the body on its own lines. An unterminated opener, an empty body, or trailing
/// prose after a one-line closer returns `None` so the line falls through to the
/// paragraph parser instead of swallowing the answer.
fn parse_math_block(lines: &[String], start: usize) -> Option<(String, usize)> {
    let trimmed = lines[start].trim();
    let opening = trimmed.strip_prefix("$$")?;
    if let Some(close) = opening.find("$$") {
        let text = opening[..close].trim();
        if text.is_empty() || !opening[close + 2..].trim().is_empty() {
            return None;
        }
        return Some((text.to_string(), start + 1));
    }
    let mut body: Vec<&str> = Vec::new();
    if !opening.trim().is_empty() {
        body.push(opening);
    }
    let mut index = start + 1;
    while index < lines.len() {
        let line = &lines[index];
        if let Some(close) = line.find("$$") {
            body.push(&line[..close]);
            let text = body.join("\n");
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            return Some((text.to_string(), index + 1));
        }
        body.push(line);
        index += 1;
    }
    None
}

fn heading(line: &str) -> Option<(usize, String)> {
    let indent = leading_indent(line);
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let level = rest.chars().take_while(|ch| *ch == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let after = &rest[level..];
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    // `HEADING_PATTERN`: `(.*?)\s*#*\s*$` — trailing hashes and spaces are
    // decoration, not part of the heading.
    let text = after.trim().trim_end_matches('#').trim().to_string();
    Some((level, text))
}

fn is_rule(line: &str) -> bool {
    let indent = leading_indent(line);
    if indent > 3 {
        return false;
    }
    let rest = line[indent..].trim_end();
    let mut marker = None;
    let mut count = 0usize;
    for ch in rest.chars() {
        if ch == ' ' || ch == '\t' {
            continue;
        }
        if !matches!(ch, '-' | '*' | '_') {
            return false;
        }
        match marker {
            None => marker = Some(ch),
            Some(first) if first != ch => return false,
            Some(_) => {}
        }
        count += 1;
    }
    count >= 3
}

fn strip_quote(line: &str) -> Option<String> {
    let indent = leading_indent(line);
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let after = rest.strip_prefix('>')?;
    Some(after.strip_prefix(' ').unwrap_or(after).to_string())
}

fn list_marker(line: &str) -> Option<ListMarker> {
    if line.is_empty() {
        return None;
    }
    let indent = leading_indent(line);
    let rest = &line[indent..];
    let bytes = rest.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    if matches!(bytes[0], b'-' | b'*' | b'+') {
        if bytes.len() > 1 && (bytes[1] == b' ' || bytes[1] == b'\t') {
            return Some(ListMarker {
                indent,
                ordered: false,
                number: 0,
                text: rest[1..].trim_start().to_string(),
            });
        }
        return None;
    }
    let digits = rest.chars().take_while(|ch| ch.is_ascii_digit()).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let after = &rest[digits..];
    let marker = after.as_bytes().first().copied()?;
    if marker != b'.' && marker != b')' {
        return None;
    }
    let content_start = digits + 1;
    let content = &rest[content_start..];
    if !content.starts_with([' ', '\t']) {
        return None;
    }
    let number = rest[..digits].parse().unwrap_or(1);
    Some(ListMarker {
        indent,
        ordered: true,
        number,
        text: content.trim_start().to_string(),
    })
}

/// Splits a table row on unescaped pipes, dropping optional outer pipes.
fn split_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let trimmed = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix('|').unwrap_or(trimmed);
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = trimmed.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'|') {
            current.push('|');
            chars.next();
            continue;
        }
        if ch == '|' {
            cells.push(current.trim().to_string());
            current.clear();
            continue;
        }
        current.push(ch);
    }
    cells.push(current.trim().to_string());
    cells
}

fn is_table_divider(line: &str) -> bool {
    if !line.contains('-') {
        return false;
    }
    let cells = split_row(line);
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let cell = cell.strip_prefix(':').unwrap_or(cell);
            let cell = cell.strip_suffix(':').unwrap_or(cell);
            !cell.is_empty() && cell.chars().all(|ch| ch == '-')
        })
}

fn starts_block(lines: &[String], index: usize) -> bool {
    let line = &lines[index];
    fence_open(line).is_some()
        || is_math_open(line)
        || heading(line).is_some()
        || is_rule(line)
        || strip_quote(line).is_some()
        || list_marker(line).is_some()
        || (line.contains('|')
            && lines.get(index + 1).is_some_and(|next| is_table_divider(next)))
}

/// Parse the block structure of a Markdown document.
pub(crate) fn parse_blocks(text: &str) -> Vec<Block> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = normalized.split('\n').map(str::to_string).collect();
    let mut blocks = Vec::new();
    let mut index = 0usize;

    while index < lines.len() {
        let line = &lines[index];
        if is_blank(line) {
            index += 1;
            continue;
        }

        if let Some((marker, count, lang)) = fence_open(line) {
            index += 1;
            let mut body = Vec::new();
            while index < lines.len() && !is_fence_close(&lines[index], marker, count) {
                body.push(lines[index].as_str());
                index += 1;
            }
            if index < lines.len() {
                index += 1;
            }
            blocks.push(Block::Code {
                lang,
                text: body.join("\n"),
            });
            continue;
        }

        if is_math_open(line) {
            if let Some((text, next)) = parse_math_block(&lines, index) {
                blocks.push(Block::Math { text });
                index = next;
                continue;
            }
        }

        if let Some((level, heading_text)) = heading(line) {
            blocks.push(Block::Heading {
                level,
                text: heading_text,
            });
            index += 1;
            continue;
        }

        if is_rule(line) {
            blocks.push(Block::Rule);
            index += 1;
            continue;
        }

        if line.contains('|')
            && lines
                .get(index + 1)
                .is_some_and(|next| is_table_divider(next))
        {
            let headers = split_row(line);
            index += 2;
            let mut rows = Vec::new();
            while index < lines.len() && !is_blank(&lines[index]) && lines[index].contains('|') {
                rows.push(split_row(&lines[index]));
                index += 1;
            }
            blocks.push(Block::Table { headers, rows });
            continue;
        }

        if strip_quote(line).is_some() {
            let mut quoted = Vec::new();
            while index < lines.len() {
                if let Some(content) = strip_quote(&lines[index]) {
                    quoted.push(content);
                    index += 1;
                } else {
                    break;
                }
            }
            blocks.push(Block::Quote { lines: quoted });
            continue;
        }

        if list_marker(line).is_some() {
            let mut items: Vec<ListItem> = Vec::new();
            while index < lines.len() && !is_blank(&lines[index]) {
                let current = &lines[index];
                if let Some(marker) = list_marker(current) {
                    items.push(ListItem {
                        ordered: marker.ordered,
                        number: marker.number,
                        depth: marker.indent / 2,
                        text: marker.text,
                    });
                    index += 1;
                    continue;
                }
                // An indented continuation line belongs to the item above it.
                if leading_indent(current) >= 2
                    && !starts_block(&lines, index)
                    && let Some(last) = items.last_mut()
                {
                    let continuation = current.trim();
                    if !continuation.is_empty() {
                        if !last.text.is_empty() {
                            last.text.push(' ');
                        }
                        last.text.push_str(continuation);
                    }
                    index += 1;
                    continue;
                }
                break;
            }
            blocks.push(Block::List { items });
            continue;
        }

        let mut paragraph = vec![line.clone()];
        index += 1;
        while index < lines.len() && !is_blank(&lines[index]) && !starts_block(&lines, index) {
            paragraph.push(lines[index].clone());
            index += 1;
        }
        blocks.push(Block::Paragraph { lines: paragraph });
    }
    blocks
}

/// Parse inline Markdown (`**`, `*`, `` ` ``, `[label](url)`, `~~`).
pub(crate) fn parse_inline(text: &str) -> Vec<InlineSpan> {
    parse_inline_with(text, InlineStyle::default(), 0)
}

fn parse_inline_with(text: &str, base: InlineStyle, depth: usize) -> Vec<InlineSpan> {
    let mut out = Vec::new();
    if depth >= 8 {
        push_span(&mut out, text, base);
        return out;
    }
    let mut plain = String::new();
    let mut index = 0usize;
    while index < text.len() {
        let rest = &text[index..];
        let ch = rest.chars().next().expect("non-empty rest");

        if ch == '\\'
            && let Some(next) = rest[1..].chars().next()
        {
            plain.push(next);
            index += 1 + next.len_utf8();
            continue;
        }

        if ch == '`'
            && let Some(close) = rest[1..].find('`')
        {
            flush_plain(&mut out, &mut plain, base);
            let mut style = base;
            style.code = true;
            push_span(&mut out, &rest[1..1 + close], style);
            index += close + 2;
            continue;
        }

        if ch == '$'
            && let Some((content, display, next)) = match_math(text, index)
        {
            flush_plain(&mut out, &mut plain, base);
            let mut style = base;
            style.math = true;
            style.math_display = display;
            push_span(&mut out, &content, style);
            index = next;
            continue;
        }

        let bold_delim = if rest.starts_with("**") {
            Some("**")
        } else if rest.starts_with("__") {
            Some("__")
        } else {
            None
        };
        if let Some(delim) = bold_delim {
            let boundary_ok = delim == "**" || !prev_is_alnum(text, index);
            if boundary_ok
                && let Some(close) = rest[2..].find(delim)
                && close > 0
            {
                flush_plain(&mut out, &mut plain, base);
                let mut style = base;
                style.bold = true;
                out.extend(parse_inline_with(
                    &rest[2..2 + close],
                    style,
                    depth + 1,
                ));
                index += close + 4;
                continue;
            }
        }

        if ch == '*' || ch == '_' {
            let boundary_ok = ch == '*'
                || (!prev_is_alnum(text, index) && !next_is_alnum(text, index + 1));
            if boundary_ok
                && let Some(close) = rest[1..].find(ch)
                && close > 0
            {
                flush_plain(&mut out, &mut plain, base);
                let mut style = base;
                style.italic = true;
                out.extend(parse_inline_with(
                    &rest[1..1 + close],
                    style,
                    depth + 1,
                ));
                index += close + 2;
                continue;
            }
        }

        if rest.starts_with("~~")
            && let Some(close) = rest[2..].find("~~")
            && close > 0
        {
            flush_plain(&mut out, &mut plain, base);
            let mut style = base;
            style.strike = true;
            out.extend(parse_inline_with(
                &rest[2..2 + close],
                style,
                depth + 1,
            ));
            index += close + 4;
            continue;
        }

        if ch == '['
            && let Some(close) = rest.find("](")
        {
            let after = &rest[close + 2..];
            if let Some(paren) = after.find(')') {
                let label = &rest[1..close];
                if !label.is_empty() {
                    flush_plain(&mut out, &mut plain, base);
                    let mut style = base;
                    style.link = true;
                    out.extend(parse_inline_with(label, style, depth + 1));
                    index += close + 2 + paren + 1;
                    continue;
                }
            }
        }

        plain.push(ch);
        index += ch.len_utf8();
    }
    flush_plain(&mut out, &mut plain, base);
    out
}

fn flush_plain(out: &mut Vec<InlineSpan>, plain: &mut String, style: InlineStyle) {
    if !plain.is_empty() {
        push_span(out, plain, style);
        plain.clear();
    }
}

fn push_span(out: &mut Vec<InlineSpan>, text: &str, style: InlineStyle) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.style == style
    {
        last.text.push_str(text);
        return;
    }
    out.push(InlineSpan {
        text: text.to_string(),
        style,
    });
}

/// Index of the closing `$` (or `$$`) run, or `None`. Escaped dollars are literal.
fn find_dollar_close(text: &str, from: usize, width: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut index = from;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            index += 1;
            if index < bytes.len() {
                let ch = text[index..].chars().next()?;
                index += ch.len_utf8();
            }
            continue;
        }
        if bytes[index] == b'$' {
            if width == 1 || bytes.get(index + 1) == Some(&b'$') {
                return Some(index);
            }
            index += 1;
            continue;
        }
        let ch = text[index..].chars().next()?;
        index += ch.len_utf8();
    }
    None
}

/// `matchMath`: `$...$` and `$$...$$` inside a line. Currency stays text: a
/// single-`$` opener may not be followed by whitespace, its closer may not follow
/// whitespace, and a closer followed by a digit (`$5-$10`) is not math either.
fn match_math(text: &str, index: usize) -> Option<(String, bool, usize)> {
    let display = text[index..].starts_with("$$");
    let width = if display { 2 } else { 1 };
    let open = index + width;
    let first = text[open..].chars().next();
    if !display && first.is_none_or(char::is_whitespace) {
        return None;
    }
    let close = find_dollar_close(text, open, width)?;
    let content = &text[open..close];
    if content.trim().is_empty() {
        return None;
    }
    if !display && content.chars().next_back().is_some_and(char::is_whitespace) {
        return None;
    }
    if !display
        && text[close + width..]
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_digit())
    {
        return None;
    }
    Some((content.to_string(), display, close + width))
}

fn prev_is_alnum(text: &str, index: usize) -> bool {
    text[..index]
        .chars()
        .next_back()
        .is_some_and(|ch| ch.is_alphanumeric())
}

fn next_is_alnum(text: &str, index: usize) -> bool {
    text.get(index..)
        .and_then(|rest| rest.chars().next())
        .is_some_and(|ch| ch.is_alphanumeric())
}
