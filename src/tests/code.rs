//! 编程模式的纯逻辑测试：语言映射、懒加载树的展平、搜索分组、git 色调与
//! 路径拼接；对应 `src/pages/code/model.rs`（ADR-111）。

use std::collections::{BTreeMap, BTreeSet};

use crate::pages::code::explorer::join_code_path;
use crate::pages::code::model::{
    GitChangeTone, absolute_code_path, code_ancestor_folders, code_git_groups,
    code_language_for_path, code_search_groups, code_tab_dirty, code_tree_rows, git_change_tone,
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
}

#[test]
fn tree_rows_stop_at_collapsed_folders_and_skip_unloaded_ones() {
    let root = vec![entry("agent", "agent", true), entry("a.txt", "a.txt", false)];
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
fn git_groups_put_root_files_first_then_folders_in_order() {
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
    ];
    let groups = code_git_groups(&changes);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].0, "");
    assert_eq!(groups[0].1.len(), 1);
    assert_eq!(groups[1].0, "src");
    assert_eq!(groups[1].1.len(), 2);
}

#[test]
fn tab_is_dirty_only_when_text_differs_from_disk() {
    assert!(!code_tab_dirty("same", "same"));
    assert!(code_tab_dirty("changed", "same"));
}

#[test]
fn absolute_path_matches_the_roots_separator() {
    assert_eq!(absolute_code_path("E:\\proj", "src/main.rs"), "E:\\proj\\src\\main.rs");
    assert_eq!(absolute_code_path("/home/me/proj/", "src/main.rs"), "/home/me/proj/src/main.rs");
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
