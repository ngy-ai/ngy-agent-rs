//! 任务检查点列表的纯规则与接线：可撤销集合、编辑冲突提示句、按钮计数、
//! 编辑区里的 diff / 快照页签键、全文件并排 diff 的补丁与默认视图。

use crate::pages::code::task_diff::{
    full_file_task_diff, task_diff_tab_key, task_snapshot_tab_key,
};
use crate::pages::tasks::changes::{
    revert_blocked_message, task_changes_button_label, undoable_paths,
};
use crate::*;
use gpui_kit::component::diff::{DiffFileStatus, DiffSide};

fn change(path: &str, conflict: bool) -> checkpoint_rs::Change {
    checkpoint_rs::Change {
        path: path.to_string(),
        status: "modified".to_string(),
        additions: 1,
        deletions: 1,
        conflict,
    }
}

#[test]
fn undoable_paths_skip_conflicts_and_keep_order() {
    let files = vec![
        change("a.py", false),
        change("b.py", true),
        change("c.py", false),
    ];
    assert_eq!(
        undoable_paths(&files),
        vec!["a.py".to_string(), "c.py".to_string()]
    );
}

#[test]
fn blocked_replacement_message_matches_the_web_copy() {
    let blocked = vec!["app.py".to_string(), "second.py".to_string()];
    assert_eq!(
        revert_blocked_message(Lang::En, &blocked),
        format!(
            "{} {} app.py, second.py",
            tr(Lang::En, "revertFailed"),
            tr(Lang::En, "revertConflictNote")
        )
    );
    assert_eq!(
        revert_blocked_message(Lang::ZhCn, &[]),
        tr(Lang::ZhCn, "revertFailed").to_string()
    );
}

#[test]
fn view_changes_button_shows_the_file_count_only_when_known() {
    assert_eq!(
        task_changes_button_label(Lang::ZhCn, Some(3)),
        "查看变更 (3)"
    );
    assert_eq!(
        task_changes_button_label(Lang::ZhCn, Some(0)),
        "查看变更 (0)"
    );
    assert_eq!(task_changes_button_label(Lang::ZhCn, None), "查看变更");
    assert_eq!(
        task_changes_button_label(Lang::En, Some(2)),
        "View changes (2)"
    );
}

#[test]
fn diff_and_snapshot_tabs_keep_their_own_identity_for_the_same_file() {
    let diff = task_diff_tab_key("task-1", "src/main.rs");
    let snapshot = task_snapshot_tab_key("task-1", "src/main.rs");
    assert_ne!(diff, "src/main.rs");
    assert_ne!(snapshot, "src/main.rs");
    assert_ne!(diff, snapshot);
    assert_eq!(
        task_diff_tab_key("task-1", "src/main.rs"),
        task_diff_tab_key("task-1", "src/main.rs")
    );
}

#[test]
fn checkpoint_git_diff_parses_into_a_diff_editor_file() {
    let patch = r#"diff --git a/src/main.rs b/src/main.rs
index 1111111..2222222 100644
--- a/src/main.rs
+++ b/src/main.rs
@@ -1,2 +1,2 @@
-old
+new
 keep
"#;
    let files = gpui_kit::component::diff::DiffFile::parse(patch).expect("git diff parses");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path().as_str(), "src/main.rs");
    assert_eq!((files[0].additions(), files[0].deletions()), (1, 1));
}

#[test]
fn full_file_diff_keeps_whole_original_and_modified_text() {
    let before = "one\ntwo\nthree\nfour\nfive\n";
    let after = "one\ntwo\nthree\nFOUR\nfive\n";
    let (patch, first) =
        full_file_task_diff("src/main.rs", Some(before), Some(after)).expect("text diff");
    assert!(patch.contains("@@ -1,5 +1,5 @@"));
    assert!(patch.contains(" three\n"));
    assert!(patch.contains("-four\n"));
    assert!(patch.contains("+FOUR\n"));
    let files = gpui_kit::component::diff::DiffFile::parse(&patch).expect("full patch parses");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path().as_str(), "src/main.rs");
    assert_eq!((files[0].additions(), files[0].deletions()), (1, 1));
    let first = first.expect("first change");
    assert_eq!(first.side(), DiffSide::Original);
    assert_eq!(first.line(), 4);
}

#[test]
fn full_file_diff_handles_added_deleted_crlf_and_missing_newline() {
    let (added, first) =
        full_file_task_diff("new.txt", Some(""), Some("a\nb\n")).expect("added file diff");
    let files = gpui_kit::component::diff::DiffFile::parse(&added).expect("added patch parses");
    assert_eq!(files[0].status(), DiffFileStatus::Added);
    assert_eq!((files[0].additions(), files[0].deletions()), (2, 0));
    assert_eq!(first.expect("insertion").side(), DiffSide::Modified);

    let (deleted, _) =
        full_file_task_diff("old.txt", Some("a\n"), Some("")).expect("deleted file diff");
    let files = gpui_kit::component::diff::DiffFile::parse(&deleted).expect("deleted patch parses");
    assert_eq!(files[0].status(), DiffFileStatus::Deleted);
    assert_eq!((files[0].additions(), files[0].deletions()), (0, 1));

    for (before, after) in [("a\r\nb\r\n", "a\r\nc\r\n"), ("a", "b")] {
        let (patch, _) = full_file_task_diff("x.txt", Some(before), Some(after)).expect("diff");
        let files = gpui_kit::component::diff::DiffFile::parse(&patch).expect("edge patch parses");
        assert_eq!((files[0].additions(), files[0].deletions()), (1, 1));
    }

    assert!(full_file_task_diff("same.txt", Some("a\n"), Some("a\n")).is_none());
    assert!(full_file_task_diff("big.bin", None, None).is_none());
}

#[test]
fn diff_tabs_default_to_split_with_a_tab_bar_toggle_to_unified() {
    let task_diff = include_str!("../pages/code/task_diff.rs");
    assert!(task_diff.contains("with_mode(DiffMode::Split)"));
    assert!(task_diff.contains("with_context_lines(None)"));
    assert!(task_diff.contains("full_file_task_diff"));
    assert!(task_diff.contains("scroll_to_line(target.clone(), cx)"));
    assert!(task_diff.contains("horizontal_scrollbar_mode(ScrollbarMode::Always)"));

    let tabs = include_str!("../pages/code/editor_tabs.rs");
    assert!(tabs.contains("Button::new(\"code-editor-diff-layout\")"));
    assert!(tabs.contains("IconName::Columns2"));
    assert!(tabs.contains("IconName::Rows2"));
    assert!(tabs.contains(".toggled(split)"));
    assert!(tabs.contains("DiffMode::Unified"));
    assert!(tabs.contains("state.set_mode(mode, cx)"));
    assert!(tabs.contains("codeDiffSwitchUnified"));
    assert!(tabs.contains("codeDiffSwitchSplit"));
}

#[test]
fn changed_file_list_wires_count_actions_and_diff_icon() {
    let result = include_str!("../pages/tasks/result.rs");
    assert!(result.contains("task_changes_button_label(lang, self.task_pane.changes_count)"));
    assert!(result.contains("this.toggle_selected_task_changes()"));
    assert!(result.contains("self.task_changes_panel(theme, weak)"));

    let changes = include_str!("../pages/tasks/changes.rs");
    assert!(changes.contains("IconName::FileDiff"));
    assert!(changes.contains("this.open_task_change_file(&task_id, &path, window, cx)"));
    assert!(changes.contains("this.open_task_change_diff(&task_id, &path, window, cx)"));
    assert!(changes.contains("format!(\"+{}\", file.additions)"));
    assert!(changes.contains("format!(\"-{}\", file.deletions)"));

    let render = include_str!("../shell/render.rs");
    assert!(
        !render.contains("task_changes_modal"),
        "变更列表应内联在结果区，不再占整窗模态层"
    );

    let detail = include_str!("../pages/tasks/detail.rs");
    assert!(detail.contains("changes_checked"));
    assert!(detail.contains("checkpoints::task_changes(store, &task_id)"));

    let task_diff = include_str!("../pages/code/task_diff.rs");
    assert!(task_diff.contains("DiffFile::parse(&payload.diff)"));
    assert!(task_diff.contains("DiffState::new(files, cx)"));
    assert!(task_diff.contains("Diff::new(state)"));

    let tabs = include_str!("../pages/code/editor_tabs.rs");
    assert!(tabs.contains("IconName::FileDiff"));
}

#[test]
fn every_locale_has_the_diff_action_and_failure_copy() {
    for lang in i18n::LOCALES {
        for key in [
            "taskChangesDiff",
            "taskChangesDiffFailed",
            "codeDiffSideBySide",
            "codeDiffSwitchUnified",
            "codeDiffSwitchSplit",
        ] {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺键 {key}");
        }
    }
    assert!(i18n::trf(Lang::ZhCn, "taskChangesDiffFailed", &["bad"]).contains("bad"));
}
