//! 系统文件拖进编辑区的接线测试（ADR-180 / ADR-181）：编辑区同时出现在
//! 整页编程模式与工作台右侧停靠面板，两处都要能收到拖放并弹出确认层。

#[test]
fn docked_editor_mounts_the_outside_confirmation_at_the_window_root() {
    let render = include_str!("../shell/render.rs").replace("\r\n", "\n");
    assert!(
        render.contains(
            "            if self.code.outside_prompt.is_some() {\n                frame = frame.child(self.code_outside_modal(cx));\n            }"
        ),
        "工作台停靠态的窗口根也必须挂工作区外文件确认层，否则拖入时页签不出现也没有提示"
    );
}
