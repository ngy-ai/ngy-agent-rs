//! 只读详情模态层共用的标题、值、开关、时间与多行正文。
//!
//! 提供商 / 技能 / 智能体 / 工作区四页的查看层与模型页同一形状：遮罩与卡片由
//! 各页的模态层负责，这里只放不依赖 `Shell` 的绘制小块，免得四份口径各自漂移。

use crate::*;

/// 查看层里的一组标题。
pub(crate) fn view_section(theme: &Theme, title: &'static str) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.muted_foreground)
        .child(title)
}

/// 查看层里的一行正文值；长文本允许折行，空值统一画 `-`。
pub(crate) fn view_value(text: &str) -> AnyElement {
    let text = text.trim();
    div()
        .w_full()
        .min_w(px(0.))
        .text_xs()
        .whitespace_normal()
        .child(if text.is_empty() { "-" } else { text }.to_string())
        .into_any_element()
}

/// ID / 地址 / 路径这类标识符用等宽字，长串允许折行。
pub(crate) fn view_mono_value(theme: &Theme, text: &str) -> AnyElement {
    let text = text.trim();
    div()
        .w_full()
        .min_w(px(0.))
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .whitespace_normal()
        .child(if text.is_empty() { "-" } else { text }.to_string())
        .into_any_element()
}

/// 是/否与表格同色：是 = 正文色，否 = 次要灰，不靠色相区分。
pub(crate) fn view_flag(theme: &Theme, value: bool, lang: Lang) -> AnyElement {
    div()
        .text_xs()
        .text_color(if value {
            theme.foreground
        } else {
            theme.muted_foreground
        })
        .child(yes_no(value, lang))
        .into_any_element()
}

/// 时间戳按数据库原文（UTC）显示，与模型 / 记忆 / 定时任务页同一口径。
pub(crate) fn view_time(timestamp: &str) -> String {
    if timestamp.trim().is_empty() {
        "-".to_string()
    } else {
        format!("{} (UTC)", stamp_of(timestamp))
    }
}

/// 多行正文按行画成纵向块，保留空行；空内容只画一个 `-`。
pub(crate) fn view_lines(text: &str) -> AnyElement {
    let text = if text.trim().is_empty() { "-" } else { text };
    let mut lines = v_flex().w_full().min_w(px(0.)).gap_1();
    for line in text.split('\n') {
        let line = if line.is_empty() { " " } else { line };
        lines = lines.child(
            div()
                .w_full()
                .min_w(px(0.))
                .text_xs()
                .whitespace_normal()
                .child(line.to_string()),
        );
    }
    lines.into_any_element()
}

/// 整段只读正文（系统提示词等）放在一个浅底框中，长内容随卡片一起滚动。
pub(crate) fn view_text_block(theme: &Theme, text: &str) -> AnyElement {
    let text = if text.trim().is_empty() { "-" } else { text };
    let mut block = v_flex()
        .w_full()
        .min_w(px(0.))
        .gap_1()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted);
    for line in text.split('\n') {
        let line = if line.is_empty() { " " } else { line };
        block = block.child(
            div()
                .w_full()
                .min_w(px(0.))
                .text_sm()
                .whitespace_normal()
                .child(line.to_string()),
        );
    }
    block.into_any_element()
}
