//! 智能体页与表单共用的小件：图标键与图标渲染（源 `agentIcons.jsx`）。
//!
//! 源把智能体的图标存成一个键（`wrench` / `message` / …），表格、表单与任务台
//! 都按同一个键画同一枚 Lucide 图标。这里只做键到 `IconName` 的映射与兜底：
//! 空或认不出的键回退到内置三档的图标，再回退到 `bot`。

use gpui_kit::assets::IconName;

use crate::*;

/// 源 `AGENT_ICON_KEYS`，顺序照原样。
pub(crate) const AGENT_ICON_KEYS: [&str; 8] = [
    "wrench",
    "message",
    "clipboard",
    "bot",
    "sparkles",
    "zap",
    "search",
    "code",
];

/// 源 `agentDisplayName`：内置三档显示翻译后的模式名（构建 / 问答 / 规划），
/// 其余显示存储的名字。任务台、定时任务表单与智能体页共用这一条口径。
pub(crate) fn agent_display_name(agent: &Agent, lang: Lang) -> String {
    if agent.is_builtin {
        match agent.agent_id.as_str() {
            "build" => return tr(lang, "modeBuild").to_string(),
            "ask" => return tr(lang, "modeAsk").to_string(),
            "plan" => return tr(lang, "modePlan").to_string(),
            _ => {}
        }
    }
    agent.name.clone()
}

/// 源 `agentIconName(agent)`：认得的 icon 键优先，其次内置三档按 id 取，最后 `bot`。
pub(crate) fn agent_icon_key(agent: &Agent) -> &'static str {
    if let Some(key) = AGENT_ICON_KEYS.iter().find(|key| **key == agent.icon) {
        return key;
    }
    match agent.agent_id.as_str() {
        "build" => "wrench",
        "ask" => "message",
        "plan" => "clipboard",
        _ => "bot",
    }
}

/// 源 `AGENT_LIBRARY_ICONS` 的八枚图标，映射到 gpui-kit 的 Lucide 名。
pub(crate) fn agent_icon_name(key: &str) -> IconName {
    match key {
        "wrench" => IconName::Wrench,
        "message" => IconName::MessageSquare,
        "clipboard" => IconName::Clipboard,
        "sparkles" => IconName::Sparkles,
        "zap" => IconName::Zap,
        "search" => IconName::Search,
        "code" => IconName::Code,
        _ => IconName::Bot,
    }
}

/// 一枚智能体图标；尺寸与字色由调用方决定（源 `.agent-icon svg` 是 14px）。
pub(crate) fn agent_icon(key: &str, size: f32, color: gpui_kit::Hsla) -> AnyElement {
    Icon::new(agent_icon_name(key))
        .size(px(size))
        .text_color(color)
        .into_any_element()
}
