//! 编程模式页对照走查（ADR-356）：侧栏折叠、工作区切换与关闭脏页签的确认、
//! 搜索跳行、新建即打开、git / 资源管理器 / 编辑区 / 终端 / 顶栏对齐。

use std::collections::{BTreeMap, BTreeSet};

use crate::pages::code::CodeView;
use crate::pages::code::model::{
    code_git_change_badge, code_select_view_target, code_tree_row_index, code_tree_rows,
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
fn clicking_the_active_activity_toggles_the_side_panel() {
    // 源 `changeView`：当前视图已展开时再点一次折起侧栏；其它视图切换并展开。
    assert_eq!(
        code_select_view_target(CodeView::Explorer, true, CodeView::Explorer),
        (CodeView::Explorer, false)
    );
    assert_eq!(
        code_select_view_target(CodeView::Explorer, true, CodeView::Search),
        (CodeView::Search, true)
    );
    // 侧栏收起时点当前视图重新展开。
    assert_eq!(
        code_select_view_target(CodeView::Explorer, false, CodeView::Explorer),
        (CodeView::Explorer, true)
    );
    assert_eq!(
        code_select_view_target(CodeView::Source, false, CodeView::Explorer),
        (CodeView::Explorer, true)
    );
}

#[test]
fn explorer_reveal_indexes_the_visible_rows() {
    let root = vec![
        entry("agent", "agent", true),
        entry("README.md", "README.md", false),
    ];
    let mut children = BTreeMap::new();
    children.insert(
        "agent".to_string(),
        vec![entry("loop.py", "agent/loop.py", false)],
    );
    let mut expanded = BTreeSet::new();
    let collapsed = code_tree_rows(&root, &children, &expanded);
    assert_eq!(code_tree_row_index(&collapsed, "README.md"), Some(1));
    assert_eq!(code_tree_row_index(&collapsed, "agent/loop.py"), None);
    expanded.insert("agent".to_string());
    let open = code_tree_rows(&root, &children, &expanded);
    assert_eq!(code_tree_row_index(&open, "agent/loop.py"), Some(1));
    assert_eq!(code_tree_row_index(&open, "README.md"), Some(2));
    assert_eq!(code_tree_row_index(&open, "missing.txt"), None);
}

#[test]
fn git_badge_shows_the_source_status_verbatim() {
    // 源 `CodeSourceControl` 直接渲染 `file.status`，`??` / `MM` 不能缩成一个字母。
    assert_eq!(code_git_change_badge("??"), "??");
    assert_eq!(code_git_change_badge(" M"), "M");
    assert_eq!(code_git_change_badge("MM"), "MM");
    assert_eq!(code_git_change_badge(" D "), "D");
    assert_eq!(code_git_change_badge(""), "?");
}

#[test]
fn workspace_switch_and_create_guard_dirty_tabs() {
    let chrome = include_str!("../pages/code/chrome.rs");
    assert!(
        chrome.contains("request_switch_code_workspace"),
        "顶栏工作区下拉必须走带未保存确认的切换入口"
    );
    assert!(
        !chrome.contains("this.open_code_mode(&workspace_id, window, cx)"),
        "工作区下拉不能直接重建上下文（会丢掉未保存页签）"
    );

    let page = include_str!("../pages/code/page.rs");
    let switch_start = page
        .find("pub(crate) fn request_switch_code_workspace")
        .expect("request_switch_code_workspace");
    let switch = &page[switch_start..];
    assert!(
        switch.contains("workspace_id == self.code.workspace_id"),
        "选中的就是当前工作区时应直接返回，不能清空页签"
    );
    assert!(
        switch.contains("self.code_has_dirty_tabs(cx)")
            && switch.contains("CodeLeaveAction::SwitchWorkspace"),
        "切换工作区前有未保存页签要先挂离开确认层"
    );
    assert!(
        page.contains("CodeLeaveAction::SwitchWorkspace(workspace_id)) =>")
            && page.contains("self.open_code_mode(&workspace_id, window, cx)"),
        "确认后才真正切到目标工作区"
    );

    let form = include_str!("../forms/workspace.rs");
    assert!(
        form.contains("self.request_switch_code_workspace(&workspace_id, window, cx)"),
        "编程模式顶栏 + 新建工作区后要切到新建的工作区（同样受未保存确认保护）"
    );
}

#[test]
fn closing_dirty_tabs_asks_for_confirmation() {
    let close_source = include_str!("../pages/code/editor_close.rs");
    assert!(
        close_source.contains("pub(crate) fn request_close_code_tabs")
            && close_source.contains("code_tab_dirty_by_key")
            && close_source.contains("self.code.pending_close = Some(CodeClosePrompt"),
        "关闭页签入口要先检查未保存并挂待决状态"
    );
    assert!(
        close_source.contains("self.request_close_code_tabs(vec![path], true, window, cx)"),
        "Ctrl+W 关闭当前页签也要经过未保存确认"
    );
    assert!(
        close_source.contains("pub(crate) fn confirm_code_close"),
        "确认层确认后要真正移除页签并归还焦点"
    );

    let tabs = include_str!("../pages/code/editor_tabs.rs");
    assert!(
        tabs.contains("this.request_close_code_tabs("),
        "页签关闭按钮要走确认入口"
    );
    let menu = include_str!("../pages/code/tab_menu.rs");
    assert!(
        menu.contains("this.request_close_code_tabs(vec![target_key], false, window, cx)")
            && menu.contains("this.close_code_tabs_with(&target_key, scope, window, cx)"),
        "页签右键菜单的单项 / 批量关闭都要走确认入口"
    );
    let modals = include_str!("../pages/code/modals.rs");
    assert!(
        modals.contains("pub(crate) fn code_close_modal")
            && modals.contains("codeDiscardChanges")
            && modals.contains("confirm_code_close"),
        "确认层用源的 codeDiscardChanges 文案并调用确认关闭"
    );
    let page = include_str!("../pages/code/page.rs");
    assert!(
        page.contains("self.code_close_modal(cx)"),
        "关闭确认层要挂在编程模式整页根上"
    );
}

#[test]
fn search_results_open_at_the_matching_line() {
    let search = include_str!("../pages/code/search.rs");
    assert!(
        search.contains("open_code_file_at_line(&path, first_line, window, cx)")
            && search.contains("open_code_file_at_line(&path, line, window, cx)"),
        "搜索分组与命中行都要把行号传给打开入口"
    );
    assert!(
        search.contains("first_line") && search.contains("hit.line > 0"),
        "点文件分组时打开第一条带行号的命中"
    );
    assert!(
        search.contains("response.matches.len().to_string()")
            && search.contains(".disabled(self.code.search_busy || query_empty)"),
        "搜索标题显示命中总数，空查询 / 搜索中禁用按钮"
    );
    assert!(
        search.contains("hits.into_iter().filter(|hit| hit.line > 0)"),
        "文件名命中（line == 0）只用于分组跳转，不单独画命中行"
    );
    let editor = include_str!("../pages/code/editor.rs");
    assert!(
        editor.contains("pub(crate) fn open_code_file_at_line")
            && editor.contains("set_cursor_position(Position::new(row, 0), window, cx)"),
        "打开文件后把光标移到命中行"
    );
}

#[test]
fn new_file_from_explorer_opens_immediately() {
    let explorer = include_str!("../pages/code/explorer.rs");
    assert!(
        explorer.contains("self.open_code_file(&created.path, window, cx)"),
        "源 `CodeEntryMenu`：新建文件后直接打开（源里是 onOpenFile(created)）"
    );
    let modals = include_str!("../pages/code/modals.rs");
    assert!(
        modals.contains("window.subscribe(&input, cx,")
            && modals.contains("this.submit_code_prompt(window, cx)"),
        "回车提交新建 / 重命名时要把窗口带进回调"
    );
}

#[test]
fn code_audit_panels_align_with_the_source() {
    let source = include_str!("../pages/code/source.rs");
    assert!(
        source.contains("self.code.git_busy && self.code.git.is_none()"),
        "刷新版本控制时保留旧状态，只有首次加载才显示加载提示"
    );
    assert!(
        source.contains("let label = change.path.clone();")
            && source.contains("code_git_change_badge(&status)"),
        "列表视图显示完整路径，徽标原样显示 status"
    );

    let explorer = include_str!("../pages/code/explorer.rs");
    assert!(
        explorer.contains("track_scroll(&self.code.explorer_scroll)")
            && explorer.contains("code_tree_row_index(&rows, path)")
            && explorer.contains("CODE_EXPLORER_HIGHLIGHT_MS"),
        "定位文件要滚动到目标行并短暂高亮"
    );
    assert!(
        explorer.contains("active_tab") && !explorer.contains("explorer.active"),
        "资源管理器高亮跟随当前页签，而不是单独的 active 字段"
    );
    assert!(
        explorer.contains("IconName::ChevronDown") && explorer.contains("IconName::ChevronRight"),
        "目录行要有源里的 ▾ / ▸ 折叠箭头"
    );
    assert!(
        explorer.contains("mouse.down.click_count > 1 || mouse.up.click_count > 1"),
        "目录行要忽略双击的第二次 click（源 activateRow 的 detail > 1）"
    );

    let editor = include_str!("../pages/code/editor.rs");
    assert!(
        editor.contains("code-editor-error-dismiss") && editor.contains("self.code.root_path"),
        "错误条要有源里的关闭按钮，空态显示工作区根路径"
    );

    let chrome = include_str!("../pages/code/chrome.rs");
    assert!(
        chrome.contains("codeSaveShortcut") && chrome.contains("tab.path.clone()"),
        "状态栏显示当前文件完整路径与右端 Ctrl+S 提示"
    );
    let tabs = include_str!("../pages/code/editor_tabs.rs");
    assert!(
        tabs.contains(".disabled(!dirty)"),
        "保存按钮在文件未修改时禁用（源 disabled={{!dirty}}）"
    );
    let ai = chrome.find("code-ai-toggle").expect("AI toggle");
    let terminal = chrome
        .find("code-terminal-toggle")
        .expect("terminal toggle");
    let fullscreen = chrome
        .find("code-fullscreen-toggle")
        .expect("fullscreen toggle");
    assert!(
        ai < terminal && terminal < fullscreen,
        "顶栏右侧顺序对齐源：AI → 终端 → 全屏"
    );

    let terminal = include_str!("../pages/code/terminal.rs");
    for needle in [
        "code-terminal-clear",
        "code-terminal-restart",
        "code-terminal-hide",
        "codeTerminalClosed",
    ] {
        assert!(terminal.contains(needle), "terminal.rs missing {needle}");
    }
    assert!(
        !terminal.contains("code-terminal-more"),
        "终端头部恢复源里的三个可见图标按钮，不再收进 ⋯ 菜单"
    );
}

#[test]
fn code_audit_keys_exist_in_every_language() {
    use crate::i18n::{self, Lang};
    let langs = [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ];
    for lang in langs {
        for key in [
            "codeDiscardChanges",
            "codeLeaveWithChanges",
            "codeSaveShortcut",
            "codeTerminalClosed",
            "codeSearching",
        ] {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺键 {key}");
        }
    }
}
