//! 代码模式顶栏与左侧面板拖动（ADR-275）：宽度夹取纯函数与接线扫描。

use crate::pages::code::agent_pane::clamp_code_side_width;

#[test]
fn side_width_clamps_between_panel_bounds_and_editor_room() {
    // 1280 wide, AI column open at 340: plenty of room, so 300 stays 300.
    assert_eq!(clamp_code_side_width(300., 1280., true, 340.), 300.);
    // Dragging past the hard ceiling stops at 480.
    assert_eq!(clamp_code_side_width(600., 1280., true, 340.), 480.);
    // Dragging past the floor stops at 200.
    assert_eq!(clamp_code_side_width(50., 1280., true, 340.), 200.);
    // Narrow window: the editor keeps 320, so the ceiling drops below 480.
    assert_eq!(clamp_code_side_width(400., 1009., true, 340.), 293.);
    // AI column closed: the side panel gets the whole room up to 480.
    assert_eq!(clamp_code_side_width(600., 1280., false, 340.), 480.);
    assert_eq!(clamp_code_side_width(150., 1009., false, 340.), 200.);
}

#[test]
fn code_top_bar_has_workspace_picker_add_fullscreen_and_side_drag() {
    let chrome = include_str!("../pages/code/chrome.rs");
    for needle in [
        "code-workspace-picker",
        "code-workspace-add",
        "code-fullscreen-toggle",
        "codeWorkspaceLabel",
        "codeWorkspaceAdd",
        "codeFullscreenEnter",
        "codeFullscreenExit",
        "request_switch_code_workspace",
        "open_workspace_create",
        "toggle_fullscreen",
    ] {
        assert!(chrome.contains(needle), "chrome.rs missing {needle}");
    }
    let page = include_str!("../pages/code/page.rs");
    for needle in [
        "open_code_mode",
        "code-side-handle",
        "on_drag_move::<CodeSideDrag>",
        "clamp_code_side_width",
        "side_width: CODE_SIDE_WIDTH",
        "self.workspace_modal(cx)",
    ] {
        assert!(page.contains(needle), "code/page.rs missing {needle}");
    }
    let pane = include_str!("../pages/code/agent_pane.rs");
    assert!(pane.contains("pub(crate) fn clamp_code_side_width"));
    assert!(pane.contains("pub(crate) struct CodeSideDrag"));
}
