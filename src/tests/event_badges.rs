//! 任务日志类别徽章的颜色分组、对比度与接线（ADR-243）。

use crate::ui::event_badges::{EventCategoryKind, event_category_color, event_category_kind};
use crate::*;
use gpui_kit::component::ThemeColor;

#[test]
fn event_families_have_distinct_colours() {
    // `Theme::default()` 的 `ThemeColor` 是派生默认（全透明），这里要读真实
    // 默认主题的浅色 / 深色两套 token。
    let light = Theme::from(&*ThemeColor::light());
    let dark = Theme::from(&*ThemeColor::dark());
    for (mode, theme) in [("浅色", &light), ("深色", &dark)] {
        let llm = event_category_color(theme, "llm_request");
        let tool = event_category_color(theme, "tool_call");
        let input = event_category_color(theme, "user_answer");
        let debug = event_category_color(theme, "debug");
        let error = event_category_color(theme, "error");

        assert_eq!(llm, theme.blue);
        assert_eq!(tool, theme.yellow);
        assert_eq!(input, theme.green);
        assert_eq!(debug, theme.muted_foreground);
        assert_eq!(error, theme.danger);

        let families = [
            ("llm", llm),
            ("tool", tool),
            ("input", input),
            ("debug", debug),
            ("error", error),
        ];
        for (left_name, left) in families {
            for (right_name, right) in families {
                if left_name != right_name {
                    assert_ne!(
                        left, right,
                        "{mode}：{left_name} 与 {right_name} 必须是不同的颜色"
                    );
                }
            }
        }
    }
}

#[test]
fn every_source_event_category_maps_to_its_family() {
    for category in ["llm_request", "llm_response"] {
        assert_eq!(event_category_kind(category), EventCategoryKind::Llm);
    }
    for category in [
        "tool_call",
        "tool_result",
        "workflow",
        "subagent",
        "team",
        "file_edit",
        "file_write",
        "file_delete",
        "exec",
        "computer",
        "permission_request",
        "permission_decision",
    ] {
        assert_eq!(
            event_category_kind(category),
            EventCategoryKind::Tool,
            "{category} 属于工具链"
        );
    }
    for category in ["user_question", "user_answer"] {
        assert_eq!(event_category_kind(category), EventCategoryKind::Input);
    }
    assert_eq!(event_category_kind("debug"), EventCategoryKind::Debug);
    assert_eq!(event_category_kind("error"), EventCategoryKind::Error);
    assert_eq!(
        event_category_kind("unknown_kind"),
        EventCategoryKind::Other
    );
    // 数据库里的类别大小写、空白可能不规整，归类和颜色都不该漏。
    assert_eq!(
        event_category_kind("  LLM_REQUEST  "),
        EventCategoryKind::Llm
    );
    assert_eq!(event_category_kind(" Tool_Call "), EventCategoryKind::Tool);
}

fn blend(page: u32, fill: u32, alpha: f32) -> u32 {
    let channel = |shift: u32| {
        let page = ((page >> shift) & 0xff) as f32;
        let fill = ((fill >> shift) & 0xff) as f32;
        (page * (1. - alpha) + fill * alpha).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

fn luminance(hex: u32) -> f32 {
    let linear = |shift: u32| {
        let value = ((hex >> shift) & 0xff) as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
}

fn ratio(a: f32, b: f32) -> f32 {
    let (high, low) = if a > b { (a, b) } else { (b, a) };
    (high + 0.05) / (low + 0.05)
}

/// `badge_pill` 的同一套色值来自 gpui-component 0.13.0 默认主题：浅色用 500 /
/// 600 档，深色用 400 档，正文色在两种模式下分别是 `#0a0a0a` / `#fafafa`。
/// 新增的四类与错误徽章都按 `badge_tint` 的 0.20 / 0.12 填底，这里直接算它们
/// 在屏幕上的可读性与可见度，避免换了 token 之后字沉进底色里。
#[test]
fn coloured_badges_stay_readable_in_both_modes() {
    struct Mode {
        name: &'static str,
        page: u32,
        ink: u32,
        alpha: f32,
        fills: [(&'static str, u32); 5],
    }

    let modes = [
        Mode {
            name: "浅色",
            page: 0xffffff,
            ink: 0x0a0a0a,
            alpha: 0.20,
            fills: [
                ("llm/blue", 0x2563eb),
                ("tool/yellow", 0xca8a04),
                ("input/green", 0x16a34a),
                ("debug/muted", 0x737373),
                ("error/danger", 0xef4444),
            ],
        },
        Mode {
            name: "深色",
            page: 0x0a0a0a,
            ink: 0xfafafa,
            alpha: 0.12,
            fills: [
                ("llm/blue", 0x60a5fa),
                ("tool/yellow", 0xfacc15),
                ("input/green", 0x4ade80),
                ("debug/muted", 0xa3a3a3),
                ("error/danger", 0xf87171),
            ],
        },
    ];

    for mode in modes {
        let ink = luminance(mode.ink);
        let page = luminance(mode.page);
        for (name, fill) in mode.fills {
            let fill = luminance(blend(mode.page, fill, mode.alpha));
            let words = ratio(ink, fill);
            assert!(
                words >= 4.5,
                "{} {name}: 正文色压在填色上只有 {words:.2}:1",
                mode.name
            );
            let visible = ratio(fill, page);
            assert!(
                visible >= 1.05,
                "{} {name}: 填色和页面底色只差 {visible:.2}:1",
                mode.name
            );
        }
    }
}

#[test]
fn all_task_log_surfaces_use_the_coloured_badge() {
    let badge = include_str!("../ui/event_badges.rs");
    assert!(badge.contains(".border_color(color)"));
    assert!(badge.contains(".bg(color.opacity(badge_tint(theme)))"));
    assert!(badge.contains(".text_color(theme.foreground)"));
    assert!(!badge.contains(".text_color(theme.muted_foreground)"));

    let main_log = include_str!("../pages/tasks/events.rs");
    assert!(main_log.contains("event_category_badge(theme, &event.category)"));
    assert!(!main_log.contains("event.category.clone()"));

    let task_window = include_str!("../task_window.rs");
    assert!(task_window.contains("event_category_badge(theme, &event.category)"));
    assert!(!task_window.contains("event.category.clone()"));

    let event_window = include_str!("../event_window.rs");
    assert!(event_window.contains("event_category_badge("));
    assert!(event_window.contains("&self.payload.event.category"));
    assert!(!event_window.contains("self.payload.event.category.clone()"));
}
