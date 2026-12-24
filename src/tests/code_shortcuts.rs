//! 文件编辑器的 Ctrl+W（ADR-236）：只在焦点位于文件编辑区时关闭当前页签，
//! 关闭后焦点留在新的当前编辑器或编辑区容器上，连续按仍可继续关闭。

use crate::*;

#[test]
fn ctrl_w_belongs_to_the_file_editor_pane_not_the_whole_page() {
    let editor = include_str!("../pages/code/editor.rs");
    let pane_start = editor
        .find("pub(crate) fn code_editor_pane")
        .expect("code_editor_pane");
    let pane = &editor[pane_start..];
    assert!(
        pane.contains("on_key_down")
            && pane.contains("eq_ignore_ascii_case(\"w\")")
            && pane.contains("close_active_code_tab(window, cx)")
            && pane.contains("app.stop_propagation()"),
        "文件编辑区容器在焦点位于其内部时处理 Ctrl+W 并消费按键"
    );
    assert!(
        pane.contains("track_focus(focus)") && pane.contains("self.code.file_editor_focus"),
        "文件编辑区容器必须跟踪焦点，点进非文本预览也能拿到 Ctrl+W"
    );

    // 不能同时在整页根或文件列上重复处理，否则一次按键会连关两个页签。
    let page_rs = include_str!("../pages/code/page.rs");
    let root_start = page_rs.find("pub(crate) fn code_page").expect("code_page");
    let root = &page_rs[root_start..];
    let root_key_end = root
        .find(".child(self.code_top_bar")
        .expect("code_page 顶栏");
    let root_key = &root[..root_key_end];
    assert!(
        !root_key.contains("\"w\" =>"),
        "整页编程模式根节点不再抢 Ctrl+W（终端 / 搜索框里的 Ctrl+W 应留给它们）"
    );
    assert!(
        page_rs.contains("code.file_editor_focus = Some(cx.focus_handle())"),
        "打开代码上下文时为文件编辑区创建焦点句柄"
    );

    let workbench = include_str!("../shell/workbench.rs");
    let column_start = workbench
        .find("pub(crate) fn workbench_file_column")
        .expect("workbench_file_column");
    let column = &workbench[column_start..];
    let column_key_end = column
        .find(".child(self.code_editor_pane")
        .expect("文件列正文");
    let column_key = &column[..column_key_end];
    assert!(
        column_key.contains("if key == \"s\"") && !column_key.contains("\"w\" =>"),
        "停靠文件列保留 Ctrl+S、不再重复处理 Ctrl+W"
    );
}

#[test]
fn focus_returns_to_the_next_editor_or_the_editor_pane_after_ctrl_w() {
    for mode in [CodeOpenMode::Text, CodeOpenMode::MarkdownSplit] {
        assert!(
            crate::pages::code::model::code_open_mode_uses_text_editor(mode),
            "{mode:?} 的正文是文本编辑器"
        );
    }
    for mode in [
        CodeOpenMode::HtmlPreview,
        CodeOpenMode::LivePreview,
        CodeOpenMode::MarkdownPreview,
        CodeOpenMode::ImageViewer,
    ] {
        assert!(
            !crate::pages::code::model::code_open_mode_uses_text_editor(mode),
            "{mode:?} 应聚焦编辑区容器而不是隐藏的文本编辑器"
        );
    }

    let close_source = include_str!("../pages/code/editor_close.rs");
    let close_start = close_source
        .find("pub(crate) fn close_active_code_tab")
        .expect("close_active_code_tab");
    let close = &close_source[close_start..];
    assert!(
        close.contains("self.request_close_code_tabs(vec![path], true, window, cx)"),
        "Ctrl+W 关闭当前页签要走带未保存确认的关闭入口，并标记关闭后归还焦点"
    );
    let confirm_start = close_source
        .find("pub(crate) fn confirm_code_close")
        .expect("confirm_code_close");
    let confirm = &close_source[confirm_start..];
    assert!(
        confirm.contains("self.focus_active_code_editor(window, cx)"),
        "确认关闭后要恢复文件编辑器的焦点"
    );
    let focus_start = close_source
        .find("pub(crate) fn focus_active_code_editor")
        .expect("focus_active_code_editor");
    let focus = &close_source[focus_start..];
    assert!(
        focus.contains("code_open_mode_uses_text_editor(tab.open_mode)")
            && focus.contains("editor.focus_handle(cx)")
            && focus.contains("self.code.file_editor_focus"),
        "文本页签聚焦正文编辑器，其余打开方式聚焦编辑区容器"
    );
    assert!(
        focus.contains("if self.code.open"),
        "停靠态关掉最后一个页签后文件列会隐藏，只在整页编程模式聚焦空编辑区"
    );

    let tabs = include_str!("../pages/code/editor_tabs.rs");
    assert!(
        tabs.contains("this.request_close_code_tabs("),
        "点页签关闭按钮走带未保存确认的关闭入口（确认后同样恢复焦点）"
    );
}
