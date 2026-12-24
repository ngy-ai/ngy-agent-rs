//! 工作区页对照源 `WorkspaceManager.jsx` 后补齐的细节（ADR-344）。

use crate::*;

/// 从一个函数签名切到它的收尾 `    }`：这一页的方法都在 `impl Shell` 里，
/// 内部块缩进更深，所以第一个四空格收尾就是方法边界。
fn function_source<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing {signature}"));
    let rest = &source[start..];
    let end = rest
        .find("\n    }\n")
        .map(|index| index + 6)
        .unwrap_or(rest.len());
    &rest[..end]
}

/// 源 `WorkspaceManager.jsx` 的标题栏是「刷新 + 新建」：刷新在左，新建在右。
#[test]
fn header_actions_has_refresh_then_create_like_the_source() {
    let page = include_str!("../pages/workspaces.rs");
    let header = function_source(page, "pub(crate) fn workspaces_header_actions");
    let refresh = header
        .find("workspaceListRefresh")
        .expect("刷新按钮用源键 workspaceListRefresh");
    let create = header
        .find("workspaceFormCreate")
        .expect("新建按钮用源键 workspaceFormCreate");
    assert!(refresh < create, "刷新在新建左边，与源标题栏一致");
    for needle in [
        "refresh-workspaces",
        "new-workspace",
        "this.reload_workspaces().err()",
        "this.workspace_delete_pending = None",
    ] {
        assert!(header.contains(needle), "header missing {needle}");
    }
}

/// 根路径列是等宽字（源 `className="mono"`）；整行仍打开任务台（源 `onOpenTasks`）。
#[test]
fn row_root_path_is_monospace_and_the_row_opens_the_console() {
    let page = include_str!("../pages/workspaces.rs");
    let body = function_source(page, "pub(crate) fn workspaces_page");
    assert!(body.contains("font_family(theme.mono_font_family.clone())"));
    assert!(body.contains("this.open_workspace(workspace_id, window, cx)"));
}

/// 源 `openWorkspaceConsole` 进任务台时清空任务搜索；留着上一次的关键词，
/// 刚点开的工作区可能一行任务都不显示。
#[test]
fn opening_a_workspace_clears_the_task_search_like_the_source() {
    let selection = include_str!("../shell/selection.rs");
    let open = function_source(selection, "pub(crate) fn open_workspace(");
    assert!(open.contains("self.task_search"));
    assert!(open.contains("set_value(\"\", window, cx)"));
    assert!(open.contains("self.workspace_scope = Some(workspace_id)"));
}

/// 源表单的名称框带 `autoFocus`，两个输入框按回车都会 `onSubmit`。
#[test]
fn workspace_form_focuses_name_and_submits_on_enter() {
    let form = include_str!("../forms/workspace.rs");
    assert_eq!(
        form.matches("state.focus(window, cx)").count(),
        2,
        "新建与编辑都要把焦点放到名称框"
    );

    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("_workspace_name_input_subscription"));
        let workspace_block = source
            .split("let workspace_weak = cx.weak_entity();")
            .nth(1)
            .expect("workspace input subscriptions");
        let block = &workspace_block[..workspace_block
            .find("let llm_form_inputs")
            .unwrap_or(workspace_block.len())];
        assert!(
            block.contains("InputEvent::PressEnter"),
            "工作区两个输入框都要接回车"
        );
        assert!(block.contains("this.submit_workspace(window, cx)"));
        assert!(block.contains("workspace_name_weak"));
    }
}

/// 文案键照源：空态、表头、表单标题 / 字段 / 错误 / 按钮都用 `WorkspaceManager.jsx`
/// 那一批键，不另起一套。
#[test]
fn workspace_page_and_form_use_the_source_keys() {
    let page = include_str!("../pages/workspaces.rs");
    for key in [
        "workspaceListEmpty",
        "managerSearchNoMatch",
        "workspaceListName",
        "workspaceListRoot",
        "workspaceListSessions",
        "modelListActions",
        "workspaceListRefresh",
    ] {
        assert!(page.contains(key), "pages/workspaces.rs missing {key}");
    }
    let form = include_str!("../forms/workspace.rs");
    for key in [
        "workspaceFormCreate",
        "workspaceFormEdit",
        "workspaceFormSave",
        "workspaceFormUpdate",
        "workspaceFormName",
        "workspaceFormRoot",
        "workspaceNameRequired",
        "workspaceRootRequired",
        "modelFormCancel",
    ] {
        assert!(form.contains(key), "forms/workspace.rs missing {key}");
    }
    // 刷新键六份语言包都在，切换语言不会退回键名。
    for lang in i18n::LOCALES {
        assert_ne!(
            tr(lang, "workspaceListRefresh"),
            "workspaceListRefresh",
            "workspaceListRefresh missing for {lang:?}"
        );
    }
}
