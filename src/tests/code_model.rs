//! 编程模式的模型纯逻辑测试：语言映射、懒加载树、搜索分组、git 色调、
//! 路径拼接与重文件降级（从 `code.rs` 拆出，对应 `pages/code/model.rs`）。

use std::collections::{BTreeMap, BTreeSet};

use crate::pages::code::explorer::join_code_path;
use crate::pages::code::model::{
    GitChangeTone, GitTreeRow, absolute_code_path, code_ancestor_folders, code_editor_profile,
    code_git_tree_rows, code_grammar_for_path, code_language_for_path, code_search_groups,
    code_tab_dirty, code_tree_rows, git_change_tone,
};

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
