//! The keyless DuckDuckGo HTML backend, from
//! `agent/tools/web_search/duckduckgo.py`.

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use serde_json::Value;

use crate::tools::web_search::hits::SearchHit;
use crate::tools::web_search::http;
use crate::tools::web_search::query::SearchRequest;
use crate::web_error::WebError;

pub const NAME: &str = "duckduckgo";
pub const ENDPOINT: &str = "https://html.duckduckgo.com/html/";
pub const SUPPORTS_DEPTH: bool = false;

const TITLE_CLASS: &str = "result__a";
const SNIPPET_CLASS: &str = "result__snippet";
const VOID_TAGS: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];
const CHALLENGE_MARKERS: [&str; 3] = ["anomaly-modal", "anomaly.js", "challenge-form"];

pub fn unwrap(href: &str) -> String {
    let mut text = href.trim().to_string();
    if text.starts_with("//") {
        text = format!("https:{text}");
    }
    if let Ok(parsed) = url::Url::parse(&text) {
        let host = parsed.host_str().unwrap_or("").to_lowercase();
        if host.ends_with("duckduckgo.com") && parsed.path().starts_with("/l/") {
            let target = parsed
                .query_pairs()
                .find(|(key, value)| key == "uddg" && !value.is_empty())
                .map(|(_, value)| value.into_owned())
                .unwrap_or_default();
            if !target.is_empty() {
                text = target;
            }
        }
    }
    if text.starts_with("http://") || text.starts_with("https://") {
        text
    } else {
        String::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Title,
    Snippet,
}

struct ResultSink {
    hits: Vec<SearchHit>,
    kind: Option<Kind>,
    parts: String,
    href: String,
    depth: usize,
}

impl ResultSink {
    fn new() -> Self {
        Self {
            hits: Vec::new(),
            kind: None,
            parts: String::new(),
            href: String::new(),
            depth: 0,
        }
    }

    fn begin(&mut self, kind: Kind, tag: &Tag) {
        self.kind = Some(kind);
        self.parts.clear();
        self.href = attr(tag, "href").unwrap_or("").to_string();
        self.depth = 0;
    }

    fn finish(&mut self) {
        let text = self.parts.split_whitespace().collect::<Vec<_>>().join(" ");
        let kind = self.kind.take();
        self.parts.clear();
        self.depth = 0;
        match kind {
            Some(Kind::Title) => {
                let url = unwrap(&self.href);
                if let Some(hit) =
                    SearchHit::build(Some(&Value::String(text)), Some(&Value::String(url)), None)
                {
                    self.hits.push(hit);
                }
            }
            Some(Kind::Snippet) if !self.hits.is_empty() && !text.is_empty() => {
                if let Some(last) = self.hits.last_mut() {
                    last.snippet = text;
                }
            }
            _ => {}
        }
    }
}

fn attr<'a>(tag: &'a Tag, name: &str) -> Option<&'a str> {
    tag.attrs
        .iter()
        .find(|attribute| &*attribute.name.local == name)
        .map(|attribute| &*attribute.value)
}

fn raw_kind(name: &str) -> Option<RawKind> {
    match name {
        "script" => Some(RawKind::ScriptData),
        "style" | "xmp" | "iframe" | "noembed" | "noframes" => Some(RawKind::Rawtext),
        "title" | "textarea" => Some(RawKind::Rcdata),
        _ => None,
    }
}

impl TokenSink for ResultSink {
    type Handle = ();

    fn process_token(&mut self, token: Token, _line: u64) -> TokenSinkResult<Self::Handle> {
        match token {
            Token::CharacterTokens(text) => {
                if self.kind.is_some() {
                    self.parts.push_str(&text);
                }
                TokenSinkResult::Continue
            }
            Token::TagToken(tag) => {
                let name = tag.name.to_string();
                match tag.kind {
                    TagKind::StartTag => {
                        if tag.self_closing {
                            return TokenSinkResult::Continue;
                        }
                        if self.kind.is_some() {
                            if !VOID_TAGS.contains(&name.as_str()) {
                                self.depth += 1;
                            }
                        } else if name == "a" {
                            let classes = attr(&tag, "class").unwrap_or("").split_whitespace();
                            for class in classes {
                                if class == TITLE_CLASS {
                                    self.begin(Kind::Title, &tag);
                                    break;
                                }
                                if class == SNIPPET_CLASS {
                                    self.begin(Kind::Snippet, &tag);
                                    break;
                                }
                            }
                        }
                        if let Some(kind) = raw_kind(&name) {
                            return TokenSinkResult::RawData(kind);
                        }
                        TokenSinkResult::Continue
                    }
                    TagKind::EndTag => {
                        if self.kind.is_some() {
                            if self.depth == 0 && name == "a" {
                                self.finish();
                            } else {
                                self.depth = self.depth.saturating_sub(1);
                            }
                        }
                        TokenSinkResult::Continue
                    }
                }
            }
            _ => TokenSinkResult::Continue,
        }
    }
}

pub fn parse_results(markup: &str) -> Vec<SearchHit> {
    let mut input = BufferQueue::default();
    input.push_back(StrTendril::from(markup));
    let mut tokenizer = Tokenizer::new(ResultSink::new(), TokenizerOpts::default());
    let _ = tokenizer.feed(&mut input);
    tokenizer.end();
    tokenizer.sink.hits
}

pub fn looks_like_challenge(markup: &str) -> bool {
    let lowered = markup.to_lowercase();
    CHALLENGE_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker))
}

pub fn search(
    request: &SearchRequest,
    endpoint: &str,
    timeout: f64,
) -> Result<Vec<SearchHit>, WebError> {
    let params = [("q", request.query.clone()), ("kl", "wt-wt".to_string())];
    let markup = http::get_text(endpoint, Some(&params), &[], timeout)?;
    let hits = parse_results(&markup);
    if hits.is_empty() && looks_like_challenge(&markup) {
        return Err(
            WebError::new(
                "DuckDuckGo answered with a bot check instead of results. Set WEB_SEARCH_PROVIDER and WEB_SEARCH_API_KEY to use an API provider (tavily, serper or bing) instead of retrying.",
                "provider_blocked",
            )
            .with("provider", serde_json::json!(NAME))
            .with("url", serde_json::json!(endpoint)),
        );
    }
    Ok(hits)
}
