//! The per-locale vocabulary for the friendly view, loaded once.
//!
//! `dict/*.json` are the source's `web-admin/src/events/dictionary/*.js`
//! converted verbatim (fields, value tables, template texts), so a wording
//! change stays a one-file edit and the six languages cannot drift apart.
//! Lookup falls back to English, then to the raw key — the same three steps
//! `crate::i18n` takes.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

use crate::i18n::Lang;

#[derive(Debug, Default)]
pub(crate) struct Dictionary {
    pub(crate) fields: HashMap<String, String>,
    /// Value tables: field name → stored value → readable label.
    pub(crate) values: HashMap<String, HashMap<String, String>>,
    pub(crate) text: HashMap<String, String>,
}

const RAW: [(&str, &str); 6] = [
    ("en", include_str!("dict/en.json")),
    ("zh-CN", include_str!("dict/zh-CN.json")),
    ("zh-TW", include_str!("dict/zh-TW.json")),
    ("fr", include_str!("dict/fr.json")),
    ("de", include_str!("dict/de.json")),
    ("ru", include_str!("dict/ru.json")),
];

fn index_of(lang: Lang) -> usize {
    match lang {
        Lang::En => 0,
        Lang::ZhCn => 1,
        Lang::ZhTw => 2,
        Lang::Fr => 3,
        Lang::De => 4,
        Lang::Ru => 5,
    }
}

/// The locales that carry a dictionary. The friendly view exists for all six;
/// the list exists so a test can assert each one parses.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn available_locales() -> [Lang; 6] {
    [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ]
}

fn parse(raw: &str, code: &str) -> Dictionary {
    let value: Value = serde_json::from_str(raw)
        .unwrap_or_else(|error| panic!("events/dict/{code}.json 解析失败：{error}"));
    let object = value.as_object().expect("词典顶层必须是对象");
    let fields = object
        .get("fields")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|text| (key.clone(), text.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let values = object
        .get("values")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, table)| {
                    let table = table.as_object()?;
                    Some((
                        key.clone(),
                        table
                            .iter()
                            .filter_map(|(value, label)| {
                                label.as_str().map(|text| (value.clone(), text.to_string()))
                            })
                            .collect::<HashMap<_, _>>(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let text = object
        .get("text")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|text| (key.clone(), text.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    Dictionary {
        fields,
        values,
        text,
    }
}

/// The dictionary for `lang`; English when that locale's file failed to carry
/// the section (the source's `dictionaryForLocale` contract).
pub(crate) fn dictionary_for(lang: Lang) -> &'static Dictionary {
    static BUNDLES: OnceLock<Vec<Dictionary>> = OnceLock::new();
    let bundles = BUNDLES.get_or_init(|| {
        RAW.iter()
            .map(|(code, raw)| parse(raw, code))
            .collect::<Vec<_>>()
    });
    let parsed = &bundles[index_of(lang)];
    if parsed.fields.is_empty() && parsed.text.is_empty() {
        return &bundles[0];
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The six dictionaries are embedded files: every one must parse and carry
    /// the text table, or the friendly view would silently fall back to
    /// English for one locale.
    #[test]
    fn every_dictionary_parses_and_carries_text() {
        for lang in available_locales() {
            let dict = dictionary_for(lang);
            assert!(!dict.text.is_empty(), "{} 的词典没有 text 表", lang.code());
            assert!(
                !dict.fields.is_empty(),
                "{} 的词典没有 fields 表",
                lang.code()
            );
            assert!(
                dict.text.contains_key("sectionThinking"),
                "{} 的词典缺 sectionThinking",
                lang.code()
            );
        }
    }
}
