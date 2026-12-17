//! 独立事件窗口「原始文本」页签的编辑器高度与窗口收缩：短 JSON 只留一点底部空白。

use crate::*;

#[test]
fn raw_editor_fit_height_follows_lines_and_caps_at_llm_height() {
    let line = 13. * 1.5;
    assert!((raw_editor_fitted_height("", 13., EVENT_RAW_LLM_HEIGHT) - (line + 18.)).abs() < 0.01);
    assert!(
        (raw_editor_fitted_height("{\n\"a\": 1\n}", 13., EVENT_RAW_LLM_HEIGHT)
            - (3. * line + 18.))
            .abs()
            < 0.01
    );
    // 末尾换行后编辑器还有一行空行。
    assert!(
        (raw_editor_fitted_height("a\n", 13., EVENT_RAW_LLM_HEIGHT) - (2. * line + 18.)).abs()
            < 0.01
    );
    let long = "x\n".repeat(100);
    assert_eq!(
        raw_editor_fitted_height(&long, 13., EVENT_RAW_LLM_HEIGHT),
        EVENT_RAW_LLM_HEIGHT
    );
}

#[test]
fn standalone_raw_window_fits_short_content_with_only_bottom_blank() {
    let raw = "{\n\"provider\": \"openai\",\n\"a\": 1\n}";
    let editor = raw_editor_fitted_height(raw, 13., EVENT_RAW_LLM_HEIGHT);
    let viewport = event_window_raw_viewport_height(editor);
    // 4 行内容只占约 96 高的编辑框，窗口明显小于默认 560，不留大块空白。
    assert!(editor < 100., "editor height {editor}");
    assert!(viewport < 250., "viewport height {viewport}");

    // 编辑框下方只留 `p_4` 的 16 与 1px 取整余量，不是一整块额外留白。
    let above_editor = 16.
        + 0.75 * 16. * std::f32::consts::GOLDEN_RATIO
        + 8.
        + 32.
        + 8.;
    let below_editor = EVENT_WINDOW_RAW_CHROME_HEIGHT - above_editor;
    assert!(
        (below_editor - 17.).abs() < 0.01,
        "below editor blank {below_editor}"
    );
}
