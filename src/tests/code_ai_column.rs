//! 编程模式最右侧智能体列的纯逻辑测试：宽度夹取与语言键（ADR-149）。

use super::*;

use crate::pages::code::agent_pane::clamp_code_ai_width;
use crate::pages::code::{
    CODE_AI_MAX_WIDTH, CODE_AI_MIN_WIDTH, CODE_AI_WIDTH, CODE_EDITOR_MIN_WIDTH, CODE_SIDE_WIDTH,
};

/// 智能体列宽度夹取（源 `CodeModePage.jsx` 的 AI 列规则）：平时 280–640，窗口
/// 窄到编辑器保底 320 放不下时先压智能体列，连最窄都放不下就保 280。
#[test]
fn ai_column_width_clamps_between_its_min_and_the_editor_floor() {
    assert_eq!(
        clamp_code_ai_width(CODE_AI_WIDTH, 1280., CODE_SIDE_WIDTH),
        CODE_AI_WIDTH,
        "1280 默认窗下 340 放得下"
    );
    assert_eq!(
        clamp_code_ai_width(100., 1280., CODE_SIDE_WIDTH),
        CODE_AI_MIN_WIDTH,
        "往左拖到头停在 280"
    );
    assert_eq!(
        clamp_code_ai_width(900., 1400., CODE_SIDE_WIDTH),
        CODE_AI_MAX_WIDTH,
        "宽窗往右拖到头停在 640"
    );
    assert_eq!(
        clamp_code_ai_width(900., 1280., CODE_SIDE_WIDTH),
        1280. - 44. - CODE_SIDE_WIDTH - CODE_EDITOR_MIN_WIDTH,
        "1280 默认窗上限 636 而不是 640：两侧都占着时编辑器保底 320 先到期"
    );
    assert_eq!(
        clamp_code_ai_width(640., 1009., CODE_SIDE_WIDTH),
        1009. - 44. - CODE_SIDE_WIDTH - CODE_EDITOR_MIN_WIDTH,
        "最小窗 1009 + 左侧面板时上限由编辑器保底 320 决定（365）"
    );
    assert_eq!(
        clamp_code_ai_width(640., 1009., 0.),
        CODE_AI_MAX_WIDTH,
        "左侧面板收起后上限回到 640（1009 - 44 - 320 = 645）"
    );
    assert_eq!(
        clamp_code_ai_width(640., 800., CODE_SIDE_WIDTH),
        CODE_AI_MIN_WIDTH,
        "窗口窄到上限低于 280 时保智能体列最窄"
    );
}

#[test]
fn code_ai_panel_keys_exist_in_every_language() {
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
            "codeAiPanelLabel",
            "codeAiPanelClose",
            "codeAiPanelExpand",
            "codeAiResize",
        ] {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺 AI 面板键 {key}");
        }
    }
}
