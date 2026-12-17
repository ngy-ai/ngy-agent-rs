//! 独立结果窗口：打开时抄下结果文本与当前视图；结果为空不开窗；
//! 面板标题栏在「全屏」按钮后面放「在新窗口打开」按钮。

use crate::result_window::{TaskResultWindow, TaskResultWindowPayload};
use crate::*;

#[test]
fn result_window_snapshot_trims_text_and_keeps_the_current_view() {
    let payload = TaskResultWindowPayload::new(
        Lang::ZhCn,
        "生成 Transformer 文档".to_string(),
        Some("  ## 结果\n\n正文  \n"),
        TaskResultView::Source,
    )
    .expect("非空结果应能开窗");
    assert_eq!(payload.text, "## 结果\n\n正文");
    assert_eq!(payload.view, TaskResultView::Source);
    assert_eq!(payload.task_title, "生成 Transformer 文档");
    assert_eq!(payload.window_title(), "结果 — 生成 Transformer 文档");

    let mut window = TaskResultWindow::new(payload);
    assert_eq!(
        window.view(),
        TaskResultView::Source,
        "初始页签抄自主窗当前视图"
    );
    window.set_view(TaskResultView::Rendered);
    assert_eq!(
        window.view(),
        TaskResultView::Rendered,
        "独立窗口的页签只改自己的状态"
    );
}

#[test]
fn result_window_rejects_empty_results_and_title_falls_back_to_result() {
    assert!(
        TaskResultWindowPayload::new(
            Lang::ZhCn,
            "任务".to_string(),
            None,
            TaskResultView::Rendered,
        )
        .is_none()
    );
    assert!(
        TaskResultWindowPayload::new(
            Lang::ZhCn,
            "任务".to_string(),
            Some("  \n\t "),
            TaskResultView::Rendered,
        )
        .is_none()
    );

    let payload = TaskResultWindowPayload::new(
        Lang::En,
        String::new(),
        Some("answer"),
        TaskResultView::Rendered,
    )
    .expect("非空结果应能开窗");
    assert_eq!(payload.window_title(), "Result");
}

#[test]
fn result_panel_puts_new_window_after_fullscreen_and_wires_snapshot_window() {
    let panel = include_str!("../pages/tasks/result.rs");
    let window = include_str!("../result_window.rs");
    let main = include_str!("../main.rs");

    assert!(
        main.contains("mod result_window;"),
        "独立结果窗口模块要登记在 main.rs"
    );
    let panel_end = panel
        .find("pub(crate) fn task_result_fullscreen_modal")
        .expect("结果面板在全屏层之前");
    let panel_header = &panel[..panel_end];
    let fullscreen = panel_header
        .find("Button::new(\"task-result-fullscreen\")")
        .expect("面板标题栏要有全屏按钮");
    let open_window = panel_header
        .find("result_open_window_button(")
        .expect("面板标题栏要有在新窗口打开按钮调用");
    assert!(fullscreen < open_window, "新窗口按钮必须排在全屏按钮后面");
    assert!(
        panel.contains("\"task-result-open-window\""),
        "面板标题栏的新窗口按钮使用稳定 ID"
    );
    let helper = panel
        .find("fn result_open_window_button(")
        .expect("新窗口按钮的构造器");
    let helper = &panel[helper..];
    assert!(
        helper.contains("IconName::ExternalLink"),
        "与任务 / 事件 / 归档窗口的「在新窗口打开」用同一枚图标"
    );
    assert!(
        helper.contains("eventOpenInNewTab"),
        "沿用应用里「在新窗口打开」的提示语"
    );
    assert!(
        helper.contains("this.open_task_result_window(cx)"),
        "点击按钮打开当前结果的独立窗口"
    );
    assert!(
        panel.contains("task-result-fullscreen-open-window"),
        "全屏层也保留在新窗口打开的入口，且与面板按钮不重号"
    );

    assert!(
        window.contains("gpui_kit::open_window"),
        "必须经 gpui 打开第二扇独立窗口"
    );
    assert!(
        window.contains("TaskResultWindowPayload::new"),
        "窗口只带一份结果快照"
    );
    assert!(
        window.contains("task_result_view_tabs") && window.contains("task_result_body"),
        "独立窗口与全屏层共用渲染 / 源码切换与正文渲染"
    );
    assert!(
        window.contains("RESULT_WINDOW_WIDTH") && window.contains("RESULT_WINDOW_HEIGHT"),
        "独立结果窗口使用固定阅读尺寸"
    );
}
