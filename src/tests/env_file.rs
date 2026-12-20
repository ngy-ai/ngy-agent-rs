//! Startup `.env` parsing, from `routes/admin_api.py::load_env_file`.

use std::collections::HashMap;

use crate::env_file::{load_env_file, parse_env};

fn parse_map(text: &str) -> HashMap<String, String> {
    parse_env(text).into_iter().collect()
}

#[test]
fn parse_env_handles_quotes_comments_and_exports() {
    let map = parse_map(
        r#"
# a comment
A=1
export B = two
C='a b # c'
D="line\nnext"
E="say \"hi\""
F=value # trailing
G=a=b
H=${A}-$B
I=$MISSING
J='${A}'
NOVALUE
=empty
"#,
    );
    assert_eq!(map.get("A").map(String::as_str), Some("1"));
    assert_eq!(map.get("B").map(String::as_str), Some("two"));
    assert_eq!(map.get("C").map(String::as_str), Some("a b # c"));
    assert_eq!(map.get("D").map(String::as_str), Some("line\nnext"));
    assert_eq!(map.get("E").map(String::as_str), Some("say \"hi\""));
    assert_eq!(map.get("F").map(String::as_str), Some("value"));
    assert_eq!(map.get("G").map(String::as_str), Some("a=b"));
    assert_eq!(map.get("H").map(String::as_str), Some("1-two"));
    assert_eq!(map.get("I").map(String::as_str), Some("$MISSING"));
    assert_eq!(map.get("J").map(String::as_str), Some("${A}"));
    assert!(!map.contains_key("NOVALUE"));
    assert!(!map.contains_key(""));
}

#[test]
fn load_env_file_adds_missing_variables_without_overwriting() {
    let added_key = format!("NGY_TEST_ENV_FILE_ADDED_{}", std::process::id());
    let kept_key = format!("NGY_TEST_ENV_FILE_KEPT_{}", std::process::id());
    // Safety: the keys are unique to this test; no other thread reads them.
    unsafe {
        std::env::set_var(&kept_key, "keep");
    }
    let directory = std::env::temp_dir().join(format!("ngy-env-file-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join(".env");
    std::fs::write(
        &path,
        format!("{added_key}=fresh\n{kept_key}=new\n"),
    )
    .expect("write .env");

    let added = load_env_file(&path);
    assert_eq!(added, 1);
    assert_eq!(std::env::var(&added_key).as_deref(), Ok("fresh"));
    assert_eq!(std::env::var(&kept_key).as_deref(), Ok("keep"));

    // Safety: same unique keys, cleaned up after the assertions.
    unsafe {
        std::env::remove_var(&added_key);
        std::env::remove_var(&kept_key);
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn missing_env_file_is_ignored() {
    let path = std::env::temp_dir().join("ngy-env-file-does-not-exist/.env");
    assert_eq!(load_env_file(&path), 0);
}
