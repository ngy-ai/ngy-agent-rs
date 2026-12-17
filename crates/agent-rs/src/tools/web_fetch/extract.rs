//! Turn a fetched body into model-readable text, from
//! `agent/tools/web_fetch/extract.py`.

use crate::tools::web_fetch::fetch::FetchedPage;
use crate::tools::web_fetch::html_text::html_to_text;
use crate::web_encoding::{
    charset_of, decode_body, detect_bom, looks_like_binary, looks_like_html, media_type_of,
};

pub const KIND_HTML: &str = "html";
pub const KIND_TEXT: &str = "text";
pub const KIND_BINARY: &str = "binary";

const HTML_TYPES: [&str; 2] = ["text/html", "application/xhtml+xml"];
const TEXT_APPLICATION_TYPES: [&str; 11] = [
    "application/json",
    "application/xml",
    "application/javascript",
    "application/x-javascript",
    "application/ecmascript",
    "application/x-www-form-urlencoded",
    "application/yaml",
    "application/x-yaml",
    "application/sql",
    "application/graphql",
    "application/rtf",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    pub kind: String,
    pub text: String,
    pub title: String,
    pub media_type: String,
    pub encoding: String,
}

pub fn is_textual(media_type: &str) -> bool {
    if media_type.is_empty() {
        return true;
    }
    if media_type.starts_with("text/") {
        return true;
    }
    if media_type.ends_with("+json") || media_type.ends_with("+xml") {
        return true;
    }
    TEXT_APPLICATION_TYPES.contains(&media_type)
}

pub fn extract_content(page: &FetchedPage) -> Extracted {
    let media_type = media_type_of(&page.content_type);
    let hint = charset_of(&page.content_type);
    let has_bom = detect_bom(&page.body).is_some();
    let binary = !has_bom && looks_like_binary(&page.body);

    if HTML_TYPES.contains(&media_type.as_str())
        || (media_type.is_empty() && looks_like_html(&page.body))
    {
        let (markup, encoding) = decode_body(&page.body, hint.as_deref());
        let document = html_to_text(&markup, &page.url);
        return Extracted {
            kind: KIND_HTML.to_string(),
            text: document.text,
            title: document.title,
            media_type: if media_type.is_empty() {
                "text/html".to_string()
            } else {
                media_type
            },
            encoding,
        };
    }

    if is_textual(&media_type) && !binary {
        let (text, encoding) = decode_body(&page.body, hint.as_deref());
        return Extracted {
            kind: KIND_TEXT.to_string(),
            text,
            title: page.title.clone(),
            media_type,
            encoding,
        };
    }

    Extracted {
        kind: KIND_BINARY.to_string(),
        text: String::new(),
        title: String::new(),
        media_type: if media_type.is_empty() {
            "application/octet-stream".to_string()
        } else {
            media_type
        },
        encoding: String::new(),
    }
}
