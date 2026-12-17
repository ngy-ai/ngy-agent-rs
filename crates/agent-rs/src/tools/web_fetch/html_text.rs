//! HTML to Markdown-style text, from `agent/tools/web_fetch/html_text.py`.
//!
//! The converter is deliberately lossy: headings, lists, links, fenced code and
//! table rows survive, while scripts, styles, hidden nodes, site navigation and
//! form controls are dropped. Links resolve against the fetched URL; links that
//! cannot be fetched degrade to their text. A `title` becomes the first heading
//! unless the body already opens with that heading.

use std::panic::AssertUnwindSafe;

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

use crate::web_urls::resolve_http_url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageText {
    pub text: String,
    pub title: String,
}

const SKIP_TAGS: [&str; 15] = [
    "script", "style", "noscript", "template", "svg", "canvas", "iframe", "object", "embed",
    "select", "option", "textarea", "button", "nav", "footer",
];
const SKIP_ROLES: [&str; 3] = ["navigation", "banner", "contentinfo"];
const BLOCK_TAGS: [&str; 24] = [
    "p",
    "div",
    "section",
    "article",
    "header",
    "main",
    "aside",
    "figure",
    "figcaption",
    "form",
    "fieldset",
    "legend",
    "address",
    "details",
    "summary",
    "dl",
    "dt",
    "dd",
    "blockquote",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "caption",
];
const VOID_TAGS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

fn heading_level(tag: &str) -> Option<usize> {
    match tag {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

fn emphasis_marker(tag: &str) -> Option<&'static str> {
    match tag {
        "b" | "strong" => Some("**"),
        "i" | "em" => Some("*"),
        _ => None,
    }
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn is_hidden(attrs: &[(String, String)]) -> bool {
    attrs.iter().any(|(key, value)| {
        key == "hidden" || (key == "aria-hidden" && value.trim().eq_ignore_ascii_case("true"))
    })
}

fn is_chrome(attrs: &[(String, String)]) -> bool {
    attr(attrs, "role")
        .map(|role| role.trim().to_lowercase())
        .is_some_and(|role| SKIP_ROLES.contains(&role.as_str()))
}

fn raw_kind(name: &str) -> Option<RawKind> {
    match name {
        "script" => Some(RawKind::ScriptData),
        "style" | "xmp" | "iframe" | "noembed" | "noframes" => Some(RawKind::Rawtext),
        "title" | "textarea" => Some(RawKind::Rcdata),
        _ => None,
    }
}

#[derive(Debug, Clone)]
struct Mark {
    kind: String,
    text: String,
    index: usize,
    closer: String,
    target: Option<String>,
}

struct Converter {
    base_url: String,
    parts: Vec<String>,
    pending_breaks: usize,
    pending_space: bool,
    skip_stack: Vec<String>,
    pre_depth: usize,
    pre_parts: String,
    title_parts: Vec<String>,
    in_title: bool,
    lists: Vec<(String, usize)>,
    markers: Vec<Mark>,
    cell_depth: usize,
    in_row: bool,
    row_open: bool,
}

impl Converter {
    fn new(base_url: &str) -> Self {
        Self {
            base_url: base_url.to_string(),
            parts: Vec::new(),
            pending_breaks: 0,
            pending_space: false,
            skip_stack: Vec::new(),
            pre_depth: 0,
            pre_parts: String::new(),
            title_parts: Vec::new(),
            in_title: false,
            lists: Vec::new(),
            markers: Vec::new(),
            cell_depth: 0,
            in_row: false,
            row_open: false,
        }
    }

    fn title_text(&self) -> String {
        self.title_parts
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn finish(self) -> String {
        let mut text = self.parts.concat();
        text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut trimmed_lines = String::new();
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                trimmed_lines.push('\n');
            }
            trimmed_lines.push_str(line.trim_end_matches([' ', '\t']));
        }
        let mut collapsed = String::new();
        let mut newlines = 0_usize;
        for character in trimmed_lines.chars() {
            if character == '\n' {
                newlines += 1;
                if newlines <= 2 {
                    collapsed.push('\n');
                }
            } else {
                newlines = 0;
                collapsed.push(character);
            }
        }
        collapsed.trim().to_string()
    }

    fn flush_breaks(&mut self) {
        if self.pending_breaks == 0 {
            return;
        }
        if !self.parts.is_empty() {
            self.parts.push("\n".repeat(self.pending_breaks));
        }
        self.pending_breaks = 0;
        self.pending_space = false;
    }

    fn break_line(&mut self, count: usize) {
        if self.cell_depth > 0 {
            self.pending_space = true;
            return;
        }
        self.pending_breaks = self.pending_breaks.max(count);
        self.pending_space = false;
    }

    fn start_line(&mut self) {
        self.flush_breaks();
        if self.parts.last().is_some_and(|part| !part.ends_with('\n')) {
            self.parts.push("\n".to_string());
        }
        self.pending_space = false;
    }

    fn ends_space_or_newline(text: &str) -> bool {
        text.ends_with(' ') || text.ends_with('\n')
    }

    fn inline(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.flush_breaks();
        if self.pending_space
            && self
                .parts
                .last()
                .is_some_and(|part| !Self::ends_space_or_newline(part))
        {
            self.parts.push(" ".to_string());
        }
        self.pending_space = false;
        self.parts.push(text.to_string());
    }

    fn text(&mut self, raw: &str) {
        if raw.is_empty() {
            return;
        }
        let leading = raw.chars().next().is_some_and(char::is_whitespace);
        let trailing = raw.chars().last().is_some_and(char::is_whitespace);
        let body = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if leading {
            self.pending_space = true;
        }
        if !body.is_empty() {
            self.inline(&body);
        }
        if trailing {
            self.pending_space = true;
        }
    }

    fn open_marker(&mut self, kind: &str, marker: &str, closer: &str, target: Option<String>) {
        self.flush_breaks();
        if self.pending_space
            && self
                .parts
                .last()
                .is_some_and(|part| !Self::ends_space_or_newline(part))
        {
            self.parts.push(" ".to_string());
        }
        self.pending_space = false;
        self.markers.push(Mark {
            kind: kind.to_string(),
            text: marker.to_string(),
            index: self.parts.len(),
            closer: closer.to_string(),
            target,
        });
        self.parts.push(marker.to_string());
    }

    fn close_marker(&mut self, kind: &str) -> Option<Mark> {
        while let Some(mark) = self.markers.pop() {
            if mark.kind != kind {
                if self.parts.len() == mark.index + 1 {
                    self.parts.remove(mark.index);
                }
                continue;
            }
            if self.parts.len() == mark.index + 1 {
                self.parts.remove(mark.index);
                return None;
            }
            let closer = if mark.closer.is_empty() {
                mark.text.clone()
            } else {
                mark.closer.clone()
            };
            self.parts.push(closer);
            return Some(mark);
        }
        None
    }

    fn resolve(&self, target: Option<&str>) -> Option<String> {
        let value = target?.trim();
        if value.is_empty() || value.starts_with('#') {
            return None;
        }
        resolve_http_url(&self.base_url, value)
    }

    fn start_tag(&mut self, tag: &str, attrs: &[(String, String)], self_closing: bool) {
        if self_closing {
            if VOID_TAGS.contains(&tag) {
                if self.skip_stack.is_empty() {
                    match tag {
                        "br" => self.break_line(1),
                        "hr" => {
                            self.break_line(2);
                            self.inline("---");
                            self.break_line(2);
                        }
                        "img" => self.image(attrs),
                        _ => {}
                    }
                }
                return;
            }
            self.start_tag_open(tag, attrs);
            self.end_tag(tag);
            return;
        }
        self.start_tag_open(tag, attrs);
    }

    fn start_tag_open(&mut self, tag: &str, attrs: &[(String, String)]) {
        if tag == "title" && self.skip_stack.is_empty() {
            self.in_title = true;
            self.title_parts.clear();
            return;
        }
        if !self.skip_stack.is_empty() {
            if !VOID_TAGS.contains(&tag) {
                self.skip_stack.push(tag.to_string());
            }
            return;
        }
        if SKIP_TAGS.contains(&tag) || is_hidden(attrs) || is_chrome(attrs) {
            if !VOID_TAGS.contains(&tag) {
                self.skip_stack.push(tag.to_string());
            }
            return;
        }
        if tag == "br" {
            self.break_line(1);
        } else if tag == "hr" {
            self.break_line(2);
            self.inline("---");
            self.break_line(2);
        } else if let Some(level) = heading_level(tag) {
            self.break_line(2);
            self.inline(&format!("{} ", "#".repeat(level)));
        } else if tag == "ul" || tag == "ol" {
            self.break_line(1);
            self.lists.push((tag.to_string(), 0));
        } else if tag == "li" {
            self.break_line(1);
            self.list_item();
        } else if tag == "tr" {
            self.start_line();
            self.in_row = true;
            self.row_open = false;
        } else if tag == "td" || tag == "th" {
            if !self.in_row {
                self.start_line();
                self.in_row = true;
            }
            self.flush_breaks();
            self.parts
                .push(if self.row_open { " | " } else { "| " }.to_string());
            self.row_open = true;
            self.cell_depth += 1;
        } else if tag == "pre" {
            self.break_line(2);
            self.pre_depth += 1;
            self.pre_parts.clear();
        } else if tag == "code" {
            if self.pre_depth == 0 {
                self.open_marker("code", "`", "", None);
            }
        } else if tag == "a" {
            let target = self.resolve(attr(attrs, "href"));
            if let Some(target) = target {
                self.open_marker("link", "[", "]", Some(target));
            } else {
                self.open_marker("link", "", "", None);
            }
        } else if tag == "img" {
            self.image(attrs);
        } else if let Some(marker) = emphasis_marker(tag) {
            self.open_marker("em", marker, "", None);
        } else if BLOCK_TAGS.contains(&tag) {
            self.break_line(2);
        }
    }

    fn end_tag(&mut self, tag: &str) {
        if tag == "title" && self.skip_stack.is_empty() {
            self.in_title = false;
            return;
        }
        if !self.skip_stack.is_empty() {
            if let Some(index) = self.skip_stack.iter().rposition(|item| item == tag) {
                self.skip_stack.truncate(index);
            }
            return;
        }
        if heading_level(tag).is_some() {
            self.break_line(2);
        } else if tag == "ul" || tag == "ol" {
            self.lists.pop();
            self.break_line(1);
        } else if tag == "li" {
            self.break_line(1);
        } else if tag == "tr" {
            if self.row_open {
                self.parts.push(" |".to_string());
            }
            self.row_open = false;
            self.in_row = false;
            self.break_line(1);
        } else if tag == "td" || tag == "th" {
            self.cell_depth = self.cell_depth.saturating_sub(1);
        } else if tag == "pre" {
            self.pre_depth = self.pre_depth.saturating_sub(1);
            if self.pre_depth == 0 {
                self.flush_fence();
            }
        } else if tag == "code" {
            if self.pre_depth == 0 {
                self.close_marker("code");
            }
        } else if tag == "a" {
            if let Some(mark) = self.close_marker("link")
                && let Some(target) = mark.target
            {
                self.parts.push(format!("({target})"));
            }
        } else if emphasis_marker(tag).is_some() {
            self.close_marker("em");
        } else if BLOCK_TAGS.contains(&tag) {
            self.break_line(2);
        }
    }

    fn data(&mut self, text: &str) {
        if !self.skip_stack.is_empty() {
            return;
        }
        if self.in_title {
            self.title_parts.push(text.to_string());
            return;
        }
        if self.pre_depth > 0 {
            self.pre_parts.push_str(text);
            return;
        }
        self.text(text);
    }

    fn list_item(&mut self) {
        let depth = self.lists.len().saturating_sub(1);
        let marker = if let Some((kind, count)) = self.lists.last_mut()
            && kind == "ol"
        {
            *count += 1;
            format!("{}. ", *count)
        } else {
            "- ".to_string()
        };
        self.flush_breaks();
        if self.parts.last().is_some_and(|part| !part.ends_with('\n')) {
            self.parts.push("\n".to_string());
        }
        self.pending_space = false;
        self.parts.push(format!("{}{}", "  ".repeat(depth), marker));
    }

    fn image(&mut self, attrs: &[(String, String)]) {
        let alt = attr(attrs, "alt").unwrap_or("").trim().to_string();
        let src = self.resolve(attr(attrs, "src"));
        if let Some(src) = src {
            self.inline(&format!("![{alt}]({src})"));
        } else if !alt.is_empty() {
            self.inline(&alt);
        }
    }

    fn flush_fence(&mut self) {
        let block = std::mem::take(&mut self.pre_parts)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let block = block.trim_matches('\n');
        self.flush_breaks();
        self.parts.push(format!("```\n{block}\n```"));
        self.break_line(2);
    }

    fn end_document(self) -> (String, String) {
        let title = self.title_text();
        (self.finish(), title)
    }
}

struct ConverterSink {
    converter: Converter,
}

impl TokenSink for ConverterSink {
    type Handle = ();

    fn process_token(&mut self, token: Token, _line: u64) -> TokenSinkResult<Self::Handle> {
        match token {
            Token::CharacterTokens(text) => self.converter.data(&text),
            Token::TagToken(tag) => {
                let name = tag.name.to_string();
                let attrs: Vec<(String, String)> = tag
                    .attrs
                    .iter()
                    .map(|attribute| {
                        (
                            attribute.name.local.to_string(),
                            attribute.value.to_string(),
                        )
                    })
                    .collect();
                if tag.kind == TagKind::StartTag {
                    self.converter.start_tag(&name, &attrs, tag.self_closing);
                    if !tag.self_closing
                        && let Some(kind) = raw_kind(&name)
                    {
                        return TokenSinkResult::RawData(kind);
                    }
                } else {
                    self.converter.end_tag(&name);
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn fallback_text(markup: &str) -> String {
    let mut without_tags = String::new();
    let mut in_tag = false;
    for character in markup.chars() {
        match character {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                without_tags.push(' ');
            }
            _ if !in_tag => without_tags.push(character),
            _ => {}
        }
    }
    without_tags
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn title_heading(text: &str, title: &str) -> String {
    if title.is_empty() {
        return text.to_string();
    }
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if first.starts_with("# ") && first.to_lowercase().contains(&title.to_lowercase()) {
        return text.to_string();
    }
    let heading = format!("# {title}");
    if text.is_empty() {
        heading
    } else {
        format!("{heading}\n\n{text}")
    }
}

pub fn html_to_text(markup: &str, base_url: &str) -> PageText {
    let converted = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let mut input = BufferQueue::default();
        input.push_back(StrTendril::from(markup));
        let mut tokenizer = Tokenizer::new(
            ConverterSink {
                converter: Converter::new(base_url),
            },
            TokenizerOpts::default(),
        );
        let _ = tokenizer.feed(&mut input);
        tokenizer.end();
        tokenizer.sink.converter.end_document()
    }));
    let Ok((text, title)) = converted else {
        return PageText {
            text: fallback_text(markup),
            title: String::new(),
        };
    };
    let text = title_heading(&text, &title);
    PageText { text, title }
}
