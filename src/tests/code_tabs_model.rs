//! 页签批量关闭范围与「打开方式」菜单模型（从 `code.rs` 拆出）。

use crate::pages::code::model::{CodeOpenWith, CodeTabCloseScope, code_tab_close_targets};

fn tab_paths(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| path.to_string()).collect()
}

#[test]
fn close_tabs_scope_skips_pinned_and_respects_side() {
    let tabs: Vec<(String, bool)> = [
        ("a.txt", false),
        ("b.txt", true),
        ("c.txt", false),
        ("d.txt", false),
        ("e.txt", true),
        ("f.txt", false),
    ]
    .into_iter()
    .map(|(path, pinned)| (path.to_string(), pinned))
    .collect();
    let targets = |index, scope| code_tab_close_targets(&tabs, index, scope);

    // 右键 d（非固定）：其它 = 除 d 外的非固定；左侧 / 右侧按 d 的位置并跳过固定。
    assert_eq!(
        targets(3, CodeTabCloseScope::Others),
        tab_paths(&["a.txt", "c.txt", "f.txt"])
    );
    assert_eq!(
        targets(3, CodeTabCloseScope::Left),
        tab_paths(&["a.txt", "c.txt"])
    );
    assert_eq!(targets(3, CodeTabCloseScope::Right), tab_paths(&["f.txt"]));
    assert_eq!(
        targets(3, CodeTabCloseScope::All),
        tab_paths(&["a.txt", "c.txt", "d.txt", "f.txt"])
    );

    // 右键固定页签 b：固定页签自己（b、e）不进入批量关闭目标。
    assert_eq!(
        targets(1, CodeTabCloseScope::Others),
        tab_paths(&["a.txt", "c.txt", "d.txt", "f.txt"])
    );
    assert_eq!(targets(1, CodeTabCloseScope::Left), tab_paths(&["a.txt"]));
    assert_eq!(
        targets(1, CodeTabCloseScope::Right),
        tab_paths(&["c.txt", "d.txt", "f.txt"])
    );

    // 越界与全固定：没有可关的目标，菜单项置灰。
    assert!(targets(6, CodeTabCloseScope::Others).is_empty());
    let pinned_only = vec![("a".to_string(), true)];
    assert!(code_tab_close_targets(&pinned_only, 0, CodeTabCloseScope::All).is_empty());
}

#[test]
fn open_with_options_only_list_real_window_openers() {
    let available = |path: &str, is_text: bool| -> Vec<CodeOpenWith> {
        CodeOpenWith::ALL
            .into_iter()
            .filter(|mode| mode.available(path, is_text))
            .collect()
    };
    assert_eq!(
        available("src/main.rs", true),
        [CodeOpenWith::Text, CodeOpenWith::System]
    );
    assert_eq!(
        available("shots/icon.png", false),
        [CodeOpenWith::Image, CodeOpenWith::System]
    );
    assert_eq!(
        available("audio/ding.mp3", false),
        [CodeOpenWith::Media, CodeOpenWith::System]
    );
    assert_eq!(
        available("video/clip.mp4", false),
        [CodeOpenWith::Media, CodeOpenWith::System]
    );
    assert_eq!(
        available("lib/resources.pak", false),
        [CodeOpenWith::Archive, CodeOpenWith::System]
    );
    assert_eq!(
        available("web/app.asar", false),
        [CodeOpenWith::Archive, CodeOpenWith::System]
    );
    // 后缀只决定是否可试；文本内容仍可回到文本编辑器。
    assert_eq!(
        available("notes.pak", true),
        [
            CodeOpenWith::Text,
            CodeOpenWith::Archive,
            CodeOpenWith::System
        ]
    );
    // 源 `media.js` 把 svg 留给文本编辑器；二进制信息卡页签只剩系统默认
    // 应用这一条真实出口。
    assert_eq!(
        available("images/icon.svg", true),
        [CodeOpenWith::Text, CodeOpenWith::System]
    );
    assert_eq!(available("bin/blob.dat", false), [CodeOpenWith::System]);
    assert_eq!(CodeOpenWith::Text.label_key(), "codeTabOpenWithText");
}

#[test]
fn code_tab_menu_keys_exist_in_every_language() {
    use crate::i18n::{self, Lang};
    let langs = [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ];
    let keys = [
        "codeTabClose",
        "codeTabCloseOthers",
        "codeTabCloseRight",
        "codeTabCloseLeft",
        "codeTabCloseAll",
        "codeTabCopyPath",
        "codeTabCopyRelativePath",
        "codeTabReopenWith",
        "codeTabOpenWithText",
        "codeTabOpenWithImage",
        "codeTabOpenWithMedia",
        "codeTabOpenWithArchive",
        "codeTabOpenWithSystem",
        "codeAddToChat",
        "codeMenuRevealSystem",
        "codeMenuRevealExplorer",
        "codeTabPin",
        "codeTabUnpin",
        "codeTabAddedToChat",
    ];
    for lang in langs {
        for key in keys {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺菜单键 {key}");
        }
    }
    for mode in CodeOpenWith::ALL {
        assert!(i18n::has_key(Lang::En, mode.label_key()));
    }
}
