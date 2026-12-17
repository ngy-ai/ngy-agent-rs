//! 会话右键菜单、分页折叠与批量删除确认句的纯规则（对照源 `SessionTabs.jsx`）。

use crate::pages::tasks::session_menu::*;
use crate::*;

#[test]
fn session_menu_has_two_entries_in_source_order() {
    assert_eq!(SessionMenuEntry::ALL.len(), 2);
    assert_eq!(SessionMenuEntry::ALL[0].locale_key(), "sessionRename");
    assert!(!SessionMenuEntry::ALL[0].is_danger());
    assert_eq!(SessionMenuEntry::ALL[1].locale_key(), "sessionDelete");
    assert!(SessionMenuEntry::ALL[1].is_danger());
}

#[test]
fn groups_show_ten_rows_until_expanded() {
    assert_eq!(SESSION_PREVIEW_LIMIT, 10);
    assert_eq!(ORPHAN_GROUP_KEY, "__orphan__");
    assert_eq!(visible_session_limit(false, 0), 0);
    assert_eq!(visible_session_limit(false, 7), 7);
    assert_eq!(visible_session_limit(false, 10), 10);
    assert_eq!(visible_session_limit(false, 17), 10);
    assert_eq!(visible_session_limit(true, 17), 17);
}

#[test]
fn batch_delete_question_carries_the_count() {
    assert_eq!(
        batch_delete_question(Lang::ZhCn, 3),
        format!("{} (3)", tr(Lang::ZhCn, "taskListBatchDeleteConfirm"))
    );
    assert_eq!(
        batch_delete_question(Lang::En, 1),
        format!("{} (1)", tr(Lang::En, "taskListBatchDeleteConfirm"))
    );
}

#[test]
fn group_menu_opens_downward_until_bottom_would_clip_it() {
    // 七项（工作区组：折叠 / 新建会话 / 编程模式 / 重命名 / 查看根路径 / 复制根路径 /
    // 删除工作空间）菜单高 7×26 + 6×2 + 8 = 202；按下点 + 按钮半高 16 + 弹层间隙 4 +
    // 菜单 202 + 窗口边距 8 = 向下需要 230。
    assert!(!group_menu_opens_upward(300., 800., true));
    assert!(!group_menu_opens_upward(800. - 230., 800., true));
    assert!(group_menu_opens_upward(800. - 230. + 1., 800., true));
    // 两行（「任务」组只有折叠 / 新建会话）菜单高 62，向下只需 16 + 4 + 62 + 8 = 90。
    assert!(!group_menu_opens_upward(800. - 90., 800., false));
    assert!(group_menu_opens_upward(800. - 90. + 1., 800., false));
    // 同一点：七项放不下会翻上去，两行仍留在下方。
    let y = 800. - 100.;
    assert!(group_menu_opens_upward(y, 800., true));
    assert!(!group_menu_opens_upward(y, 800., false));
}
