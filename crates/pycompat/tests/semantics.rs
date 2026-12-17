//! Python-semantics checks for `pycompat`, kept as an integration test so the crate's `src/`
//! stays the size of what it implements.

use pycompat::{
    float_repr, json_dumps, json_dumps_sorted, normalize_key, str_of, string_repr, truncate_slice,
};
use serde_json::json;

#[test]
fn float_repr_matches_cpython() {
    assert_eq!(float_repr(1.0), "1.0");
    assert_eq!(float_repr(0.1), "0.1");
    assert_eq!(float_repr(1e21), "1e+21");
    assert_eq!(float_repr(1e-5), "1e-05");
    assert_eq!(float_repr(1234567890123456.0), "1234567890123456.0");
    assert_eq!(float_repr(-1.5), "-1.5");
}

#[test]
fn string_repr_quotes_like_python() {
    assert_eq!(string_repr("a"), "'a'");
    assert_eq!(string_repr("it's"), "\"it's\"");
    assert_eq!(string_repr("a'b\"c"), "'a\\'b\"c'");
    assert_eq!(string_repr("a\nb"), "'a\\nb'");
}

#[test]
fn str_of_renders_containers_like_python() {
    assert_eq!(str_of(&json!(null)), "None");
    assert_eq!(str_of(&json!(true)), "True");
    assert_eq!(str_of(&json!([1, "a"])), "[1, 'a']");
    assert_eq!(str_of(&json!({"a": {"b": "c"}})), "{'a': {'b': 'c'}}");
}

#[test]
fn truncate_slice_counts_code_points() {
    assert_eq!(truncate_slice("中文中文", 2), "中文…");
    assert_eq!(truncate_slice("abc", -1), "ab…");
    assert_eq!(truncate_slice("abc", -100), "…");
    assert_eq!(truncate_slice("abc", 3), "abc");
}

#[test]
fn json_dumps_sorted_matches_python() {
    assert_eq!(
        json_dumps_sorted(&json!({"b": 1, "a": "x"})),
        r#"{"a": "x", "b": 1}"#
    );
    assert_eq!(json_dumps_sorted(&json!([1, 1.5, null])), "[1, 1.5, null]");
}

#[test]
fn json_dumps_keeps_the_value_order_like_python() {
    assert_eq!(
        json_dumps(&json!({"b": 1, "a": "x"})),
        r#"{"b": 1, "a": "x"}"#
    );
    assert_eq!(
        json_dumps(&json!([true, "中", null])),
        "[true, \"中\", null]"
    );
}

#[test]
fn normalize_key_folds_like_the_regex() {
    assert_eq!(normalize_key("api_key"), "api_key");
    assert_eq!(normalize_key("X-Api-Key"), "x_api_key");
    assert_eq!(normalize_key("é.1"), "_1");
}
