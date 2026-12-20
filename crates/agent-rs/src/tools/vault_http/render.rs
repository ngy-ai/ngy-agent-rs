//! Turning the response bytes into what the model reads, from
//! `agent/tools/vault_http/render.py`.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::output_store::{
    format_count, new_stem, path_text, persist_text, preview, preview_chars,
};
use crate::token_budget::check_text_for;

pub const PERSIST_PREFIX: &str = "vault-";
pub const PREVIEW_CHARS: usize = 2000;
pub const MIN_PREVIEW_CHARS: usize = 200;
pub const DEFAULT_ENCODING: &str = "utf-8";

static CHARSET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"charset\s*=\s*"?([A-Za-z0-9._:-]+)"#).expect("charset regex"));

/// The charset declared in a `Content-Type` header, if any.
pub fn charset_of(content_type: &str) -> Option<String> {
    CHARSET
        .captures(content_type)
        .and_then(|captures| captures.get(1))
        .map(|capture| capture.as_str().to_string())
}

/// `codecs.lookup(label).name` for the labels the web actually sends.
fn codec_name(label: &str) -> Option<String> {
    let key = label.trim().to_ascii_lowercase().replace('_', "-");
    let mapped = match key.as_str() {
        "utf-8" | "utf8" | "u8" => "utf-8",
        "ascii" | "us-ascii" => "ascii",
        "latin-1" | "latin1" | "iso-8859-1" | "iso8859-1" | "l1" => "iso8859-1",
        "cp1252" | "windows-1252" => "cp1252",
        "utf-16" => "utf-16",
        "utf-16-le" | "utf-16le" => "utf-16-le",
        "utf-16-be" | "utf-16be" => "utf-16-be",
        "shift-jis" | "shift_jis" | "sjis" => "shift_jis",
        "euc-kr" | "euckr" => "euc_kr",
        "gbk" => "gbk",
        "gb2312" => "gb2312",
        "gb18030" => "gb18030",
        "big5" => "big5",
        _ if key.starts_with("iso-8859-") => return Some(key.replace("iso-8859-", "iso8859-")),
        _ => {
            let encoding = encoding_rs::Encoding::for_label(key.as_bytes())?;
            let name = encoding.name().to_ascii_lowercase();
            return Some(match name.as_str() {
                "windows-1252" => "cp1252".to_string(),
                "euc-kr" => "euc_kr".to_string(),
                other if other.starts_with("iso-8859-") => other.replace("iso-8859-", "iso8859-"),
                other => other.to_string(),
            });
        }
    };
    Some(mapped.to_string())
}

fn decode_with(body: &[u8], encoding: &str) -> String {
    match encoding {
        "utf-8" => String::from_utf8_lossy(body).into_owned(),
        "ascii" => body
            .iter()
            .map(|byte| {
                if *byte < 0x80 {
                    char::from(*byte)
                } else {
                    '\u{FFFD}'
                }
            })
            .collect(),
        "iso8859-1" => body.iter().map(|byte| char::from(*byte)).collect(),
        "utf-16-le" => encoding_rs::UTF_16LE
            .decode_without_bom_handling(body)
            .0
            .into_owned(),
        "utf-16-be" => encoding_rs::UTF_16BE
            .decode_without_bom_handling(body)
            .0
            .into_owned(),
        "utf-16" => {
            if body.starts_with(&[0xFF, 0xFE]) {
                encoding_rs::UTF_16LE
                    .decode_without_bom_handling(&body[2..])
                    .0
                    .into_owned()
            } else if body.starts_with(&[0xFE, 0xFF]) {
                encoding_rs::UTF_16BE
                    .decode_without_bom_handling(&body[2..])
                    .0
                    .into_owned()
            } else {
                encoding_rs::UTF_16LE
                    .decode_without_bom_handling(body)
                    .0
                    .into_owned()
            }
        }
        "cp1252" => encoding_rs::WINDOWS_1252
            .decode_without_bom_handling(body)
            .0
            .into_owned(),
        "gbk" | "gb2312" => encoding_rs::GBK
            .decode_without_bom_handling(body)
            .0
            .into_owned(),
        "gb18030" => encoding_rs::GB18030
            .decode_without_bom_handling(body)
            .0
            .into_owned(),
        "big5" => encoding_rs::BIG5
            .decode_without_bom_handling(body)
            .0
            .into_owned(),
        "shift_jis" => encoding_rs::SHIFT_JIS
            .decode_without_bom_handling(body)
            .0
            .into_owned(),
        "euc_kr" => encoding_rs::EUC_KR
            .decode_without_bom_handling(body)
            .0
            .into_owned(),
        other => encoding_rs::Encoding::for_label(other.as_bytes())
            .map(|encoding| encoding.decode_without_bom_handling(body).0.into_owned())
            .unwrap_or_else(|| String::from_utf8_lossy(body).into_owned()),
    }
}

/// Return `(text, encoding)` for a response body; an unknown charset falls back
/// to UTF-8 with replacement characters.
pub fn decode_body(body: &[u8], content_type: &str) -> (String, String) {
    let declared = charset_of(content_type);
    for candidate in [declared.as_deref(), Some(DEFAULT_ENCODING)] {
        let Some(candidate) = candidate else {
            continue;
        };
        if let Some(name) = codec_name(candidate) {
            return (decode_with(body, &name), name);
        }
    }
    (
        decode_with(body, DEFAULT_ENCODING),
        DEFAULT_ENCODING.to_string(),
    )
}

fn persist_file(text: &str, directory: Option<&Path>) -> (Option<String>, Option<String>) {
    let Some(directory) = directory else {
        return (None, Some("this run has no scratch directory".to_string()));
    };
    let name = format!("{}.txt", new_stem(PERSIST_PREFIX));
    match persist_text(directory, &name, &text.replace('\0', "\u{FFFD}")) {
        Ok(path) => (Some(path_text(&path)), None),
        Err(error) => (None, Some(error.to_string())),
    }
}

/// The `body` fields of the tool result for `text`.
pub fn fit_body(
    text: &str,
    max_tokens: i64,
    directory: Option<&Path>,
    provider: &str,
    model: &str,
) -> Map<String, Value> {
    let report = check_text_for(text, max_tokens, provider, model);
    let mut out = Map::new();
    if report.ok {
        out.insert("body".to_string(), json!(text));
        out.insert("body_truncated".to_string(), json!(false));
        out.insert("persisted_path".to_string(), Value::Null);
        out.insert("original_tokens".to_string(), json!(report.tokens));
        return out;
    }

    let (path, error) = persist_file(text, directory);
    let where_text = match &path {
        Some(path) => format!(
            "The complete body is saved at {path}; read it back in slices with read_file (offset/limit; the N<TAB> prefixes are line numbers)."
        ),
        None => format!(
            "It could not be saved ({}), so only this preview is available - narrow the request instead, for example by asking the endpoint for fewer fields.",
            error.unwrap_or_default()
        ),
    };
    let headline = format!(
        "The response body is larger than one tool result returns ({} characters, about {} tokens). {where_text}",
        format_count(text.chars().count()),
        format_count(report.tokens.max(0) as usize)
    );
    out.insert(
        "body".to_string(),
        json!(format!(
            "{headline}\n\n--- preview ---\n{}",
            preview(text, preview_chars(max_tokens))
        )),
    );
    out.insert("body_truncated".to_string(), json!(true));
    out.insert(
        "persisted_path".to_string(),
        path.map(Value::String).unwrap_or(Value::Null),
    );
    out.insert("original_tokens".to_string(), json!(report.tokens));
    out
}
