//! 任务行「⋯」菜单的冻结态：源 `TaskRowActions.jsx` 在任务还在写时把编辑 /
//! 重跑 / 分支 / 撤销四项禁用，复制提示词与删除保持可用。

#[test]
fn in_flight_turns_disable_edit_rerun_fork_and_revert_in_the_row_menu() {
    let source = include_str!("../pages/tasks/task_list.rs");
    let menu = source
        .split("pub(crate) fn task_row_menu(")
        .nth(1)
        .and_then(|tail| tail.split("/// 任务行的元信息组").next())
        .expect("task_row_menu source");
    let items: Vec<&str> = menu.split(".item(").skip(1).collect();
    assert_eq!(
        items.len(),
        6,
        "行菜单应保持源 TaskRowActions.jsx 的六项顺序"
    );

    let expected = [
        ("taskCopyPrompt", false),
        ("taskEdit", true),
        ("taskRerun", true),
        ("taskFork", true),
        ("taskRevert", true),
        ("taskDelete", false),
    ];
    for (item, (key, disabled)) in items.iter().zip(expected) {
        assert!(
            item.contains(&format!("\"{key}\"")),
            "菜单项顺序应与源一致：{key}"
        );
        assert_eq!(
            item.contains(".disabled(frozen)"),
            disabled,
            "{key} 的运行中禁用状态应与源一致"
        );
    }

    assert!(
        menu.contains("let frozen = in_flight(&task.status);"),
        "菜单应在打开时按任务当前状态计算冻结态"
    );
}
