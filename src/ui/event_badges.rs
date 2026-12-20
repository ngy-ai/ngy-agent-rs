//! 任务日志里的类别徽章：debug / LLM / 工具 / 输入各用一种颜色（ADR-243）。
//!
//! 颜色参考图 2 的三条轨道：输入绿、模型蓝紫、工具琥珀；debug 与未知类别
//! 留在中性灰，错误仍走红。色相只进填色和描边，字一律用正文色（ADR-052），
//! 明暗两套主题下都能读清。

use crate::*;

/// 一类事件：日志里最容易按颜色扫出来的四类，外加错误和未知。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EventCategoryKind {
    Debug,
    Llm,
    Tool,
    Input,
    Error,
    Other,
}

/// 把事件类别归到一类。`EventCategory` 的全部取值都在这里：模型请求 / 回答、
/// 工具调用链（含编排、文件、命令、桌面与权限确认）、用户问答、debug 与 error。
pub(crate) fn event_category_kind(category: &str) -> EventCategoryKind {
    match category.trim().to_ascii_lowercase().as_str() {
        "llm_request" | "llm_response" => EventCategoryKind::Llm,
        "tool_call"
        | "tool_result"
        | "workflow"
        | "subagent"
        | "team"
        | "file_edit"
        | "file_write"
        | "file_delete"
        | "exec"
        | "computer"
        | "permission_request"
        | "permission_decision" => EventCategoryKind::Tool,
        "user_question" | "user_answer" => EventCategoryKind::Input,
        "debug" => EventCategoryKind::Debug,
        "error" => EventCategoryKind::Error,
        _ => EventCategoryKind::Other,
    }
}

/// 每个类别对应的填色 / 描边 token。只用主题已有的基础色，不硬编码色值：
/// 浅色走 600 档、深色自动换 400 档，与其余页面同一套主题。
pub(crate) fn event_category_color(theme: &Theme, category: &str) -> gpui_kit::Hsla {
    match event_category_kind(category) {
        EventCategoryKind::Llm => theme.blue,
        EventCategoryKind::Tool => theme.yellow,
        EventCategoryKind::Input => theme.green,
        EventCategoryKind::Error => theme.danger,
        // debug 与未知类别共用中性灰：既不抢三类语义色，也不与错误红混淆。
        EventCategoryKind::Debug | EventCategoryKind::Other => theme.muted_foreground,
    }
}

/// 任务日志行里的类别标签：保留原来的小圆角紧凑形状，只把色相放进底和边，
/// 字用正文色（ADR-052）。
pub(crate) fn event_category_badge(theme: &Theme, category: &str) -> Div {
    let color = event_category_color(theme, category);
    div()
        .flex_shrink_0()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(color)
        .bg(color.opacity(badge_tint(theme)))
        .text_xs()
        .text_color(theme.foreground)
        .child(category.to_string())
}

/// `getEventCategoryText` from `web-admin/src/i18n.js`: a known category reads
/// its `category_<name>` message, anything else reads `category_unknown`.
pub(crate) fn event_category_label(lang: Lang, category: &str) -> String {
    let key = match category.trim().to_ascii_lowercase().as_str() {
        "llm_request" => "category_llm_request",
        "llm_response" => "category_llm_response",
        "tool_call" => "category_tool_call",
        "tool_result" => "category_tool_result",
        "file_edit" => "category_file_edit",
        "file_write" => "category_file_write",
        "file_delete" => "category_file_delete",
        "exec" => "category_exec",
        "computer" => "category_computer",
        "debug" => "category_debug",
        "error" => "category_error",
        "permission_request" => "category_permission_request",
        "permission_decision" => "category_permission_decision",
        "user_question" => "category_user_question",
        "user_answer" => "category_user_answer",
        "workflow" => "category_workflow",
        "subagent" => "category_subagent",
        "team" => "category_team",
        _ => "category_unknown",
    };
    tr(lang, key).to_string()
}
