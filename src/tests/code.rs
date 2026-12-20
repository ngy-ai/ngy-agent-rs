//! 编程模式的纯逻辑测试：语言映射、懒加载树的展平、搜索分组、git 色调与
//! 路径拼接；对应 `src/pages/code/model.rs`（ADR-111）。

use std::collections::{BTreeMap, BTreeSet};

use crate::pages::code::archive::{clamp_code_archive_preview_height, code_archive_hex_dump};
use crate::pages::code::doc_preview::{
    preview_document_url, preview_navigate_href, preview_navigation_allowed,
    preview_protocol_response,
};
use crate::pages::code::explorer::join_code_path;
use crate::pages::code::live_preview::is_live_preview_url;
use crate::pages::code::model::{
    CodeMediaKind, CodeOpenWith, CodePreviewKind, CodeTabCloseScope, GitChangeTone, GitTreeRow,
    absolute_code_path, code_ancestor_folders, code_drop_plan, code_editor_profile,
    code_format_bytes, code_git_tree_rows, code_grammar_for_path, code_is_archive_path,
    code_language_for_path, code_media_kind_for_path, code_mime_for_path,
    code_preview_kind_for_path, code_search_groups, code_tab_close_targets, code_tab_dirty,
    code_tree_rows, git_change_tone, is_external_code_href, resolve_code_preview_path,
};
use crate::pages::code::terminal::terminal_display;
use gpui_kit::component::Theme;
use terminal_rs::TerminalScreen;

fn entry(name: &str, path: &str, is_dir: bool) -> code_rs::CodeEntry {
    code_rs::CodeEntry {
        name: name.to_string(),
        path: path.to_string(),
        is_dir,
        size: 0,
    }
}

#[test]
fn language_follows_the_extension_not_a_folder_name() {
    assert_eq!(code_language_for_path("src/main.rs"), "rust");
    assert_eq!(code_language_for_path("agent/loop.py"), "python");
    assert_eq!(code_language_for_path("web/app.jsx"), "javascript");
    assert_eq!(code_language_for_path("web/app.ts"), "typescript");
    assert_eq!(code_language_for_path("json/data.txt"), "plaintext");
    assert_eq!(code_language_for_path("README.md"), "markdown");
    assert_eq!(code_language_for_path("Dockerfile"), "dockerfile");
    assert_eq!(code_language_for_path("no-extension"), "plaintext");
    assert_eq!(code_language_for_path("logs/run.jsonl"), "json");
}

/// The editor hands `code_grammar_for_path` to gpui-component's
/// `EditorState::language`. Every grammar id it returns must be a language the
/// highlighter registry actually has a tree-sitter parser for; otherwise the
/// editor silently paints plain text (ADR-134).
#[test]
fn editor_grammars_are_registered_with_a_real_parser() {
    use gpui_kit::component::highlighter::LanguageRegistry;

    let registry = LanguageRegistry::singleton();
    for (path, expected) in [
        ("README.md", "markdown"),
        ("docs/guide.markdown", "markdown"),
        ("agent/loop.py", "python"),
        ("types.pyi", "python"),
        ("package.json", "json"),
        ("logs/events.jsonl", "json"),
        ("tsconfig.jsonc", "json"),
        ("pyproject.toml", "toml"),
        ("config/cfg.ini", "toml"),
        ("layout.xml", "html"),
        ("icon.svg", "html"),
        ("scripts/deploy.ps1", "bash"),
        ("deploy.sh", "bash"),
        ("sync.bash", "bash"),
        ("login.zsh", "bash"),
        ("Dockerfile", "bash"),
        ("Makefile", "make"),
        ("web/app.tsx", "tsx"),
        ("web/app.ts", "typescript"),
        ("web/app.jsx", "javascript"),
        ("web/app.js", "javascript"),
        ("web/site.html", "html"),
        ("web/style.css", "css"),
        ("web/style.scss", "css"),
        ("src/main.rs", "rust"),
        ("src/lib.c", "c"),
        ("src/lib.cpp", "cpp"),
        ("src/Program.cs", "csharp"),
        ("src/Main.java", "java"),
        ("cmd/main.go", "go"),
        ("lib/worker.rb", "ruby"),
        ("web/index.php", "php"),
        ("app/Main.kt", "kotlin"),
        ("lua/init.lua", "lua"),
        ("db/schema.sql", "sql"),
        ("app/App.swift", "swift"),
        ("changes.diff", "diff"),
        ("changes.patch", "diff"),
        ("conf/app.yaml", "yaml"),
        ("conf/app.yml", "yaml"),
        ("api/schema.proto", "proto"),
        ("api/query.graphql", "graphql"),
        ("Main.scala", "scala"),
        ("App.svelte", "svelte"),
        ("src/main.zig", "zig"),
        ("notes.txt", "plaintext"),
    ] {
        let grammar = code_grammar_for_path(path);
        assert_eq!(grammar, expected, "{path}");
        if grammar == "plaintext" {
            continue;
        }
        let config = registry
            .language(grammar)
            .unwrap_or_else(|| panic!("{path}: grammar {grammar:?} is not registered"));
        assert!(
            config.has_grammar(),
            "{path}: grammar {grammar:?} has no parser (tree-sitter feature missing?)"
        );
    }
}

#[test]
fn tree_rows_stop_at_collapsed_folders_and_skip_unloaded_ones() {
    let root = vec![
        entry("agent", "agent", true),
        entry("a.txt", "a.txt", false),
    ];
    let mut children = BTreeMap::new();
    children.insert(
        "agent".to_string(),
        vec![entry("loop.py", "agent/loop.py", false)],
    );
    let mut expanded = BTreeSet::new();
    // 折叠态只有根这一层。
    let rows = code_tree_rows(&root, &children, &expanded);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|(depth, _)| *depth == 0));
    // 展开后子项带缩进进表。
    expanded.insert("agent".to_string());
    let rows = code_tree_rows(&root, &children, &expanded);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].0, 1);
    assert_eq!(rows[1].1.path, "agent/loop.py");
    // 标为展开但还没加载的文件夹不凭空出现子项。
    expanded.insert("ghost".to_string());
    let rows = code_tree_rows(&root, &children, &expanded);
    assert_eq!(rows.len(), 3);
}

#[test]
fn search_groups_preserve_first_seen_file_order_and_all_hits() {
    let response = code_rs::CodeSearchResponse {
        query: "hello".to_string(),
        matches: vec![
            code_rs::CodeSearchMatch {
                path: "b.py".to_string(),
                line: 1,
                text: "hello".to_string(),
            },
            code_rs::CodeSearchMatch {
                path: "a.md".to_string(),
                line: 2,
                text: "hello".to_string(),
            },
            code_rs::CodeSearchMatch {
                path: "b.py".to_string(),
                line: 9,
                text: "hello again".to_string(),
            },
        ],
        truncated: false,
    };
    let groups = code_search_groups(&response);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].0, "b.py");
    assert_eq!(groups[0].1.len(), 2);
    assert_eq!(groups[1].0, "a.md");
    assert_eq!(groups[1].1.len(), 1);
}

#[test]
fn git_tone_reads_untracked_deleted_added_before_modified() {
    assert_eq!(git_change_tone("??"), GitChangeTone::Untracked);
    assert_eq!(git_change_tone(" D"), GitChangeTone::Deleted);
    assert_eq!(git_change_tone("A "), GitChangeTone::Added);
    assert_eq!(git_change_tone(" M"), GitChangeTone::Modified);
    assert_eq!(git_change_tone("R "), GitChangeTone::Modified);
}

#[test]
fn git_tree_rows_nest_folders_and_keep_folders_before_files() {
    let changes = vec![
        code_rs::CodeGitChange {
            status: " M".to_string(),
            path: "src/main.rs".to_string(),
        },
        code_rs::CodeGitChange {
            status: "??".to_string(),
            path: "notes.txt".to_string(),
        },
        code_rs::CodeGitChange {
            status: " M".to_string(),
            path: "src/lib.rs".to_string(),
        },
        code_rs::CodeGitChange {
            status: " M".to_string(),
            path: "src/pages/code/mod.rs".to_string(),
        },
        code_rs::CodeGitChange {
            status: " M".to_string(),
            path: "docs/a.md".to_string(),
        },
    ];
    let rows = code_git_tree_rows(&changes, &BTreeSet::new());
    let shape: Vec<(usize, String)> = rows
        .iter()
        .map(|row| match row {
            GitTreeRow::Folder {
                name, depth, count, ..
            } => {
                assert!(*count > 0);
                (*depth, format!("dir:{name}:{count}"))
            }
            GitTreeRow::File { depth, change } => (*depth, change.path.clone()),
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            (0, "dir:src:3".to_string()),
            (1, "dir:pages:1".to_string()),
            (2, "dir:code:1".to_string()),
            (3, "src/pages/code/mod.rs".to_string()),
            (1, "src/main.rs".to_string()),
            (1, "src/lib.rs".to_string()),
            (0, "dir:docs:1".to_string()),
            (1, "docs/a.md".to_string()),
            (0, "notes.txt".to_string()),
        ]
    );
}

#[test]
fn git_tree_rows_hide_children_of_collapsed_folders() {
    let changes = vec![
        code_rs::CodeGitChange {
            status: " M".to_string(),
            path: "src/pages/code/mod.rs".to_string(),
        },
        code_rs::CodeGitChange {
            status: " M".to_string(),
            path: "src/main.rs".to_string(),
        },
        code_rs::CodeGitChange {
            status: "??".to_string(),
            path: "notes.txt".to_string(),
        },
    ];
    let mut collapsed = BTreeSet::new();
    collapsed.insert("src/pages".to_string());
    let rows = code_git_tree_rows(&changes, &collapsed);
    let labels: Vec<String> = rows
        .iter()
        .map(|row| match row {
            GitTreeRow::Folder {
                path,
                depth,
                collapsed,
                ..
            } => {
                if path == "src/pages" {
                    assert!(*collapsed);
                    assert_eq!(*depth, 1);
                }
                path.clone()
            }
            GitTreeRow::File { change, .. } => change.path.clone(),
        })
        .collect();
    assert_eq!(labels, vec!["src", "src/pages", "src/main.rs", "notes.txt"]);
}

#[test]
fn tab_is_dirty_only_when_text_differs_from_disk() {
    assert!(!code_tab_dirty("same", "same"));
    assert!(code_tab_dirty("changed", "same"));
}

#[test]
fn absolute_path_matches_the_roots_separator() {
    assert_eq!(
        absolute_code_path("E:\\proj", "src/main.rs"),
        "E:\\proj\\src\\main.rs"
    );
    assert_eq!(
        absolute_code_path("/home/me/proj/", "src/main.rs"),
        "/home/me/proj/src/main.rs"
    );
    assert_eq!(absolute_code_path("E:\\proj", ""), "E:\\proj");
}

#[test]
fn ancestor_folders_expand_top_down() {
    assert_eq!(code_ancestor_folders("a/b/c.rs"), vec!["a", "a/b"]);
    assert_eq!(code_ancestor_folders("main.rs"), Vec::<String>::new());
}

#[test]
fn join_path_from_root_or_folder() {
    assert_eq!(join_code_path("", "new.txt"), "new.txt");
    assert_eq!(join_code_path("src", "new.txt"), "src/new.txt");
}

/// 媒体分类与 `utils/media.js` 同源：扩展名决定，大小写不敏感，路径前的目录
/// 不参与；`.ts` 是 TypeScript、`.svg` 是可编辑文本、不认识的扩展名回退文本。
#[test]
fn media_kind_matches_the_extension_lists() {
    assert_eq!(
        code_media_kind_for_path("logo.PNG"),
        Some(CodeMediaKind::Image)
    );
    assert_eq!(
        code_media_kind_for_path("assets/photo.avif"),
        Some(CodeMediaKind::Image)
    );
    assert_eq!(
        code_media_kind_for_path("audio/song.mp3"),
        Some(CodeMediaKind::Audio)
    );
    assert_eq!(
        code_media_kind_for_path("audio/voice.m4a"),
        Some(CodeMediaKind::Audio)
    );
    assert_eq!(
        code_media_kind_for_path("clips/demo.mp4"),
        Some(CodeMediaKind::Video)
    );
    assert_eq!(
        code_media_kind_for_path("clips/demo.MKV"),
        Some(CodeMediaKind::Video)
    );
    assert_eq!(
        code_media_kind_for_path("src/app.ts"),
        None,
        "ts 不是 video"
    );
    assert_eq!(code_media_kind_for_path("src/app.tsx"), None);
    assert_eq!(code_media_kind_for_path("icon.svg"), None, "svg 走文本编辑");
    assert_eq!(code_media_kind_for_path("README.md"), None);
    assert_eq!(code_media_kind_for_path("noextension"), None);
    assert_eq!(
        code_media_kind_for_path("dir.mp4/readme"),
        None,
        "只看文件名"
    );
}

#[test]
fn mime_and_byte_size_read_without_the_service() {
    assert_eq!(code_mime_for_path("photo.webp"), "image/webp");
    assert_eq!(code_mime_for_path("song.mp3"), "audio/mpeg");
    assert_eq!(code_mime_for_path("movie.mp4"), "video/mp4");
    assert_eq!(code_mime_for_path("tool.exe"), "application/x-msdownload");
    assert_eq!(
        code_mime_for_path("blob.unknown"),
        "application/octet-stream"
    );

    assert_eq!(code_format_bytes(0), "0 B");
    assert_eq!(code_format_bytes(1023), "1023 B");
    assert_eq!(code_format_bytes(1024), "1.0 KB");
    assert_eq!(code_format_bytes(1536), "1.5 KB");
    assert_eq!(code_format_bytes(1024 * 1024), "1.0 MB");
    assert_eq!(code_format_bytes(3 * 1024 * 1024 * 1024), "3.0 GB");
}

#[test]
fn terminal_display_marks_cursor_and_styles_psreadline_prediction() {
    let theme = Theme::default();
    let mut screen = TerminalScreen::new(2, 20);
    // PSReadLine colours the typed character and draws the rest of its
    // suggestion dim/italic before parking the cursor right after the input.
    screen.feed("\x1b[93ma\x1b[97m\x1b[2m\x1b[3mvr-gcc\x1b[1;2H");
    let display = terminal_display(&screen, true, &theme);
    assert_eq!(display.text, "avr-gcc");
    let typed = display
        .highlights
        .iter()
        .find(|(range, _)| *range == (0..1))
        .expect("typed character run");
    assert_eq!(typed.1.color, Some(theme.yellow.opacity(0.85)));
    let cursor = display
        .highlights
        .iter()
        .find(|(_, style)| style.background_color == Some(theme.foreground))
        .expect("cursor cell");
    assert_eq!(cursor.0, 1..2);
    assert_eq!(cursor.1.color, Some(theme.background));
    let suggestion = display
        .highlights
        .iter()
        .find(|(range, _)| *range == (2..7))
        .expect("prediction run");
    assert_eq!(suggestion.1.font_style, Some(gpui_kit::FontStyle::Italic));
    assert!(suggestion.1.color.is_some_and(|color| color.a < 1.0));

    // Cursor past a trimmed line end gets a placeholder cell; a dead shell
    // shows no cursor at all.
    let mut end = TerminalScreen::new(2, 20);
    end.feed("ab");
    let display = terminal_display(&end, true, &theme);
    assert_eq!(display.text, "ab ");
    assert!(
        display
            .highlights
            .iter()
            .any(|(range, style)| *range == (2..3)
                && style.background_color == Some(theme.foreground))
    );
    let dead = terminal_display(&end, false, &theme);
    assert_eq!(dead.text, "ab");
    assert!(
        dead.highlights
            .iter()
            .all(|(_, style)| style.background_color != Some(theme.foreground))
    );
}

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

#[test]
fn archive_suffixes_and_hex_dump_are_local_decisions() {
    assert!(code_is_archive_path("resources.pak"));
    assert!(code_is_archive_path(r"E:\elo\resources\APP.ASAR"));
    assert!(!code_is_archive_path("notes.pak.txt"));
    assert!(!code_is_archive_path("archive.pak/readme"));
    assert!(!code_is_archive_path("resources.pakx"));

    let dump = code_archive_hex_dump(b"AB\x00");
    assert!(dump.starts_with("00000000  41 42 00 "), "{dump:?}");
    assert!(dump.trim_end().ends_with("|AB.|"), "{dump:?}");
}

#[test]
fn archive_tabs_are_probed_before_text_and_rendered_as_a_list() {
    let editor = include_str!("../pages/code/editor.rs");
    let probe = editor
        .find("archive_rs::open")
        .expect("编辑区必须在读文本之前探测 pak / asar 字节");
    let text = editor
        .find("match code_read(&root, path)")
        .expect("文本打开路径仍在");
    assert!(probe < text, "归档探测必须先于文本读取");

    let archive = include_str!("../pages/code/archive.rs");
    let preview = include_str!("../pages/code/archive/preview.rs");
    let rows = include_str!("../pages/code/archive_rows.rs");
    assert!(archive.contains("uniform_list("), "条目列表必须只画可见行");
    assert!(
        archive.contains("archive_rs::read_entry"),
        "预览按偏移读取条目"
    );
    assert!(
        preview.contains("codeArchivePreviewBinary"),
        "二进制条目有十六进制提示"
    );
    assert!(
        rows.contains("code_archive_hex_dump"),
        "二进制预览有本地十六进制渲染"
    );
}

#[test]
fn archive_preview_split_height_clamps_between_both_panels() {
    // 指针在 y=300、下方可用区到 500：预览 200，仍在 96..404 之内。
    assert_eq!(clamp_code_archive_preview_height(500. - 300., 500.), 200.);
    // 拖到顶 / 拖到底都会被下限与「列表至少 96」挡住。
    assert_eq!(clamp_code_archive_preview_height(10., 500.), 96.);
    assert_eq!(clamp_code_archive_preview_height(9999., 500.), 404.);
    // 可用高度不足两个下限时，先保预览下限，范围仍有效。
    assert_eq!(clamp_code_archive_preview_height(220., 150.), 96.);
    assert_eq!(clamp_code_archive_preview_height(10., 150.), 96.);
}

#[test]
fn archive_split_wires_a_vertical_drag_handle_into_tab_state() {
    let archive = include_str!("../pages/code/archive.rs");
    let preview = include_str!("../pages/code/archive/preview.rs");
    for needle in [
        "preview_height: ARCHIVE_PREVIEW_HEIGHT",
        "on_drag_move::<CodeArchiveDrag>",
        "event.bounds.bottom() - event.event.position.y",
    ] {
        assert!(archive.contains(needle), "归档上下分栏缺少 {needle}");
    }
    for needle in [
        "resize_handle::<CodeArchiveDrag, CodeArchiveDrag>",
        "Axis::Vertical",
        "view.preview_height.max(ARCHIVE_PREVIEW_MIN_HEIGHT)",
    ] {
        assert!(preview.contains(needle), "归档上下分栏缺少 {needle}");
    }
    assert!(
        !archive.contains(".h(px(ARCHIVE_PREVIEW_HEIGHT))"),
        "预览高度必须来自页签状态，不能再写死常量"
    );
}

#[test]
fn code_doc_preview_kind_matches_the_web_console_filters() {
    assert_eq!(
        code_preview_kind_for_path("docs/guide.md"),
        Some(CodePreviewKind::Markdown)
    );
    assert_eq!(
        code_preview_kind_for_path("docs/guide.MARKDOWN"),
        Some(CodePreviewKind::Markdown)
    );
    assert_eq!(
        code_preview_kind_for_path("docs/page.html"),
        Some(CodePreviewKind::Html)
    );
    assert_eq!(
        code_preview_kind_for_path("docs/page.HTM"),
        Some(CodePreviewKind::Html)
    );
    // `.mdx` 是 JSX、`.vue` 不是独立 HTML 文档，都不进预览（ADR-147）。
    assert_eq!(code_preview_kind_for_path("src/page.mdx"), None);
    assert_eq!(code_preview_kind_for_path("src/App.vue"), None);
    assert_eq!(code_preview_kind_for_path("README"), None);
    assert_eq!(code_preview_kind_for_path("md"), None);
}

#[test]
fn is_external_code_href_matches_the_web_console() {
    assert!(is_external_code_href("https://example.com/a"));
    assert!(is_external_code_href("HTTP://EXAMPLE.COM"));
    assert!(is_external_code_href("mailto:bot@example.com"));
    assert!(is_external_code_href("javascript:void(0)"));
    assert!(is_external_code_href("//cdn.example.com/x.js"));
    assert!(!is_external_code_href("docs/other.html"));
    assert!(!is_external_code_href("../other.html"));
    assert!(!is_external_code_href("#section"));
    assert!(!is_external_code_href(""));
}

#[test]
fn resolve_code_preview_path_follows_the_previewed_directory() {
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "next.html").as_deref(),
        Some("docs/next.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "../assets/x.html").as_deref(),
        Some("assets/x.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "/root.html").as_deref(),
        Some("root.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "dir/./a.html").as_deref(),
        Some("docs/dir/a.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "a.html#section").as_deref(),
        Some("docs/a.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "a.html?x=1#y").as_deref(),
        Some("docs/a.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "my%20doc.html").as_deref(),
        Some("docs/my doc.html")
    );
    // 坏掉的百分号转义退回原串（源里的 catch），不让一次解坏编码吃掉点击。
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "%zz.html").as_deref(),
        Some("docs/%zz.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "%E0%A4%A.html").as_deref(),
        Some("docs/%E0%A4%A.html")
    );
    // 走出工作区根、片段与外部链接都不产出路径。
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "../../outside.html"),
        None
    );
    assert_eq!(
        resolve_code_preview_path("guide.html", "../outside.html"),
        None
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "#section"),
        None
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "https://example.com"),
        None
    );
    assert_eq!(resolve_code_preview_path("docs/guide.html", ""), None);
}

#[test]
fn preview_bridge_accepts_only_navigate_messages() {
    assert_eq!(
        preview_navigate_href(r#"{"type":"code-preview-navigate","href":"next.html"}"#).as_deref(),
        Some("next.html")
    );
    assert_eq!(
        preview_navigate_href(r#"{"type":"code-preview-navigate","href":"  "}"#),
        None
    );
    assert_eq!(
        preview_navigate_href(r#"{"type":"something-else","href":"next.html"}"#),
        None
    );
    assert_eq!(preview_navigate_href("not json"), None);
}

#[test]
fn preview_uses_custom_protocol_instead_of_navigate_to_string() {
    assert_eq!(
        preview_document_url(0),
        "http://ngypreview.localhost/index.html?rev=0"
    );
    assert_ne!(preview_document_url(1), preview_document_url(2));
    assert!(preview_navigation_allowed(&preview_document_url(0)));
    assert!(preview_navigation_allowed("about:blank"));
    assert!(preview_navigation_allowed(
        "http://ngylive.localhost/index.html"
    ));
    assert!(is_live_preview_url(
        "http://ngylive.localhost/docs/index.html"
    ));
    assert!(!is_live_preview_url(
        "http://ngylive.localhost.evil/index.html"
    ));
}

#[test]
fn preview_protocol_serves_html_larger_than_navigate_to_string_limit() {
    let html = format!("<!doctype html><p>{}</p>", "a".repeat(3 * 1024 * 1024));
    let response = preview_protocol_response("/index.html", &html);
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers()["content-type"],
        "text/html; charset=utf-8"
    );
    assert_eq!(response.body().len(), html.len());
    assert_eq!(
        preview_protocol_response("/favicon.ico", &html).status(),
        404
    );
}

#[test]
fn code_doc_preview_keys_exist_in_every_language() {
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
        "codeEditorSource",
        "codeEditorPreview",
        "codeEditorPreviewTab",
        "codeEditorViewAria",
        "codeLoading",
        "codeFileOpenFailed",
        "codeOutsideTitle",
        "codeOutsideMessage",
        "codeOutsideRemember",
        "codeOutsideOpen",
    ];
    for lang in langs {
        for key in keys {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺预览键 {key}");
        }
    }
}

#[test]
fn editor_pane_accepts_files_dropped_from_the_os() {
    let editor = include_str!("../pages/code/editor.rs");
    assert!(
        editor.contains(".on_drop::<ExternalPaths>"),
        "编辑区必须挂系统文件拖放的落点（ADR-179）"
    );
    assert!(
        editor.contains(".drag_over::<ExternalPaths>"),
        "拖动文件悬停在编辑区上时要有落点底色"
    );
    assert!(
        editor.contains("request_open_outside_files"),
        "拖入的工作区外文件必须先进确认层（ADR-181）"
    );
    let model = include_str!("../pages/code/model.rs");
    assert!(
        model.contains("relative_from_absolute"),
        "拖入的绝对路径必须经工作区相对路径检查后才能直接打开"
    );
}

#[test]
fn explorer_folders_accept_files_dropped_from_the_os() {
    let explorer = include_str!("../pages/code/explorer.rs");
    assert!(
        explorer.contains("drop_code_files_into"),
        "资源管理器文件夹行必须接受系统拖放并复制文件（ADR-182）"
    );
    assert!(
        explorer.contains(".on_drop::<ExternalPaths>"),
        "资源管理器面板与文件夹行都要挂拖放落点"
    );
    assert!(
        explorer.contains(".drag_over::<ExternalPaths>"),
        "拖到文件夹行 / 面板上要有落点底色"
    );
    assert!(
        explorer.contains("copy_files_into"),
        "复制要交给 code-rs 的沙箱校验函数，不在 UI 里手写 fs::copy"
    );
    assert!(
        explorer.contains("stop_propagation"),
        "文件夹行接管拖放后要停止冒泡，避免根面板再复制一遍到根目录"
    );
}

#[test]
fn dropped_files_split_into_workspace_and_outside_paths() {
    let base = std::env::temp_dir().join(format!(
        "ngy-code-drop-plan-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let root = base.join("ws");
    std::fs::create_dir_all(root.join("src")).unwrap();
    let inside = root.join("src").join("main.rs");
    let outside = base.join("notes.txt");
    std::fs::write(&inside, b"fn main() {}").unwrap();
    std::fs::write(&outside, b"notes").unwrap();

    let (relative, outside_paths) = code_drop_plan(&root, &[inside.clone(), outside.clone()]);
    assert_eq!(relative, vec!["src/main.rs".to_string()]);
    let expected = code_rs::absolute_code_path(&outside).unwrap();
    assert_eq!(outside_paths, vec![expected]);
    assert!(!outside_paths[0].contains('\\'), "{:?}", outside_paths);
    // 根目录自身不是工作区文件，也拿不到可打开的绝对页签。
    let (relative, outside_paths) = code_drop_plan(&root, &[root.clone()]);
    assert!(relative.is_empty());
    assert_eq!(
        outside_paths,
        vec![code_rs::absolute_code_path(&root).unwrap()]
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn outside_files_are_only_read_after_the_confirmation_modal() {
    let outside = include_str!("../pages/code/outside.rs");
    assert!(outside.contains("codeOutsideTitle"));
    assert!(outside.contains("confirm_code_outside_prompt"));
    assert!(
        outside.contains("if self.open_outside"),
        "记住决定后直接打开，否则先挂确认层"
    );
    let page = include_str!("../pages/code/mod.rs");
    assert!(
        page.contains("code_outside_modal"),
        "确认层必须挂在编程模式整页根上"
    );
}

#[test]
fn editor_profile_only_degrades_the_display_for_heavy_text() {
    let normal = code_editor_profile("src/main.rs", 10);
    assert_eq!(normal.language, "rust");
    assert!(normal.folding);
    assert!(normal.soft_wrap);

    // 14.6 MB, the size that used to trigger the refusal: still editable, with
    // the expensive display work turned off.
    let heavy = code_editor_profile("LICENSES.chromium.html", 14_600_000);
    assert_eq!(heavy.language, "plaintext");
    assert!(!heavy.folding);
    assert!(!heavy.soft_wrap);
}
