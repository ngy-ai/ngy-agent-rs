//! 内嵌播放器的纯逻辑：Range 头解析与播放器页面生成。
//! 两者都不需要 WebView，读的是 `pages/code/media_player.rs` 自己的函数。

use crate::i18n::{Lang, tr};
use crate::pages::code::media_player::{test_parse_range, test_player_html};

#[test]
fn range_header_matches_the_browser_forms() {
    assert_eq!(test_parse_range("bytes=0-"), Some((0, u64::MAX)));
    assert_eq!(test_parse_range("bytes=0-1023"), Some((0, 1023)));
    assert_eq!(test_parse_range("bytes= 100 - 199 "), Some((100, 199)));
    assert_eq!(test_parse_range("bytes=100-99"), None);
    assert_eq!(test_parse_range("bytes=abc-1"), None);
    assert_eq!(test_parse_range("items=0-1"), None);
    assert_eq!(test_parse_range(""), None);
}

#[test]
fn player_page_has_controls_and_the_media_address_in_every_language() {
    for lang in [
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::En,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ] {
        let html = test_player_html(lang);
        let media_url = if cfg!(windows) {
            "http://ngymedia.localhost/current"
        } else {
            "ngymedia://localhost/current"
        };
        assert!(html.contains(media_url), "{lang:?}");
        assert!(html.contains("id=\"seek\""), "{lang:?}");
        assert!(html.contains("id=\"volume\""), "{lang:?}");
        assert!(html.contains(tr(lang, "codeMediaPlay")), "{lang:?}");
        assert!(html.contains(tr(lang, "codeMediaPause")), "{lang:?}");
        assert!(!html.contains("__LABELS__"), "{lang:?}");
        assert!(!html.contains("__MEDIA_URL__"), "{lang:?}");
        assert!(!html.contains("__VARS__"), "{lang:?}");
    }
}
