//! 任务台输入区上下文徽章的悬停明细。

#[path = "composer_rich.rs"]
mod composer_rich;

use crate::pages::tasks::composer::{
    context_meter_tip, effective_model_id, format_context_percent,
};
use crate::*;

fn usage(
    input_tokens: i64,
    output_tokens: i64,
    used_tokens: i64,
    max_tokens: i64,
    percent: f64,
    limit_source: &str,
    model_name: &str,
) -> dao_rs::ContextUsage {
    dao_rs::ContextUsage {
        session_id: "s-1".to_string(),
        model_id: Some("m-1".to_string()),
        model_name: model_name.to_string(),
        input_tokens,
        output_tokens,
        used_tokens,
        max_tokens,
        limit_source: limit_source.to_string(),
        percent,
    }
}

#[test]
fn context_tip_matches_codebuddy_summary_and_web_breakdown() {
    let reading = usage(
        220_160,
        14_336,
        234_496,
        307_200,
        76.3,
        "model",
        "deepseek-v4-pro",
    );
    let tip = context_meter_tip(&reading, Lang::ZhCn);
    assert_eq!(tip.summary, "76.3% · 229.0K / 300.0K 上下文已使用");
    assert_eq!(tip.breakdown, "输入 215.0K · 输出 14.0K");
    assert_eq!(
        tip.limit.as_deref(),
        Some("上限 模型输入窗口 · deepseek-v4-pro")
    );
}

#[test]
fn loop_limit_names_the_agent_budget_and_omits_an_empty_model() {
    let reading = usage(512, 0, 512, 50_000, 1.0, "loop", "");
    let tip = context_meter_tip(&reading, Lang::ZhCn);
    assert_eq!(tip.summary, "1.0% · 512 / 48.8K 上下文已使用");
    assert_eq!(tip.limit.as_deref(), Some("上限 Agent 上下文预算"));
}

#[test]
fn a_reading_without_a_limit_keeps_only_the_used_count() {
    let reading = usage(500, 12, 512, 0, 0.0, "none", "");
    let tip = context_meter_tip(&reading, Lang::ZhCn);
    assert_eq!(tip.summary, "512 上下文已使用");
    assert_eq!(tip.limit, None);
}

#[test]
fn context_percent_always_has_one_decimal_and_collapses_invalid_readings() {
    assert_eq!(format_context_percent(-1.0), "0.0%");
    assert_eq!(format_context_percent(0.0), "0.0%");
    assert_eq!(format_context_percent(f64::NAN), "0.0%");
    assert_eq!(format_context_percent(f64::INFINITY), "0.0%");
    // JS `toFixed(1)` rounds ties up; 76.25 must not become 76.2.
    assert_eq!(format_context_percent(76.25), "76.3%");
    assert_eq!(format_context_percent(100.0), "100.0%");
}

/// 红框里的上下文占用圆环使用 gpui-kit 的 `ProgressCircle`（ADR-258）：
/// 按占比着色、带数值与可访问名，不再手写边框 + 圆点；百分比与悬停明细保留。
#[test]
fn context_meter_uses_the_gpui_kit_progress_circle() {
    let source = include_str!("../pages/tasks/composer.rs");
    assert!(source.contains("use gpui_kit::component::Sizable as _;"));
    assert!(source.contains("use gpui_kit::component::progress::ProgressCircle;"));
    let meter = source
        .split("pub(crate) fn context_meter_view(")
        .nth(1)
        .and_then(|tail| tail.split("pub(crate) struct ContextMeterTip").next())
        .expect("context_meter_view source");
    assert!(meter.contains("ProgressCircle::new(\"composer-context\")"));
    assert!(meter.contains(".value(fill as f32)"));
    assert!(meter.contains(".color(color)"));
    assert!(meter.contains(".small()"));
    assert!(meter.contains(".accessibility_label(aria_label)"));
    assert!(
        !meter.contains("Role::Image")
            && !meter.contains(".rounded_full()")
            && !meter.contains("let dot = px("),
        "上下文占用圆环不能退回手写边框 + 圆点"
    );
    assert!(
        meter.contains(".when_some(label, |this, label| {")
            && meter.contains(".tooltip(move |window, cx| {"),
        "替换圆环后仍保留百分比文案与悬停 Token 明细"
    );
}

fn model(model_id: &str) -> Model {
    Model {
        model_id: model_id.to_string(),
        name: String::new(),
        provider_id: String::new(),
        provider_name: String::new(),
        protocol: String::new(),
        base_url: String::new(),
        supports_tool_calls: false,
        supports_image_input: false,
        thinking_mode: false,
        max_input_tokens: 0,
        max_output_tokens: 0,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

#[test]
fn the_meter_uses_the_model_the_picker_actually_shows() {
    let models = vec![model("m-1"), model("m-2")];
    assert_eq!(effective_model_id(&models, None).as_deref(), Some("m-1"));
    assert_eq!(
        effective_model_id(&models, Some("m-2")).as_deref(),
        Some("m-2")
    );
    assert_eq!(
        effective_model_id(&models, Some("gone")).as_deref(),
        Some("m-1")
    );
    assert_eq!(effective_model_id(&[], Some("m-1")), None);
}
