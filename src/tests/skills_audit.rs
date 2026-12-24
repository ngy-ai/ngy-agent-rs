//! 技能页对照源 `SkillManager.jsx` / `AddSkillDialog.jsx` 后补齐的细节
//! （ADR-347）。

use crate::pages::skills_modal::skill_confirm_label;
use crate::*;

/// 从一个函数签名切到它的收尾 `    }`：这一页的方法都在 `impl Shell` 里，
/// 内部块缩进更深，所以第一个四空格收尾就是方法边界。
fn function_source<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing {signature}"));
    let rest = &source[start..];
    let end = rest
        .find("\n    }\n")
        .map(|index| index + 6)
        .unwrap_or(rest.len());
    &rest[..end]
}

fn skill(name: &str, display_name: &str) -> Skill {
    Skill {
        name: name.to_string(),
        display_name: display_name.to_string(),
        description: String::new(),
        path: format!("E:/skills/{name}"),
        root: "E:/skills".to_string(),
    }
}

/// 源 `SkillManager.jsx` 的标题栏是「刷新 + 添加」：刷新在左，添加在右。
#[test]
fn header_actions_has_refresh_then_add_like_the_source() {
    let page = include_str!("../pages/skills.rs");
    let header = function_source(page, "pub(crate) fn skills_header_actions");
    let refresh = header
        .find("skillListRefresh")
        .expect("刷新按钮用源键 skillListRefresh");
    let add = header
        .find("\"skillAdd\"")
        .expect("添加按钮用源键 skillAdd");
    assert!(refresh < add, "刷新在添加左边，与源标题栏一致");
    for needle in ["refresh-skills", "add-skill", "reload_skills"] {
        assert!(header.contains(needle), "header missing {needle}");
    }
}

/// 源搜索栏只有范围下拉和输入框，没有 `matched/total` 计数；筛完的空态也用
/// 源 `managerSearchNoMatch`，不是另一句带关键词的自造文案。
#[test]
fn search_bar_and_empty_state_match_the_source() {
    let page = include_str!("../pages/skills.rs");
    let body = function_source(page, "pub(crate) fn skills_page");
    assert!(body.contains("SkillScope::OPTIONS"));
    assert!(body.contains("managerSearchNoMatch"));
    assert!(!body.contains("guiSkillNoMatchFor"));
    assert!(
        !body.contains("format!(\"{} / {}\")"),
        "源技能页搜索栏没有匹配 / 总数"
    );
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("skillSearchPlaceholder"));
    }
}

/// 源根路径输入框在 `<form onSubmit>` 里，按钮在空输入时禁用；桌面端把回车
/// 与禁用态接到同一个订阅上，避免按钮永远可点或回车丢失。
#[test]
fn root_form_disables_blank_and_submits_on_enter() {
    let page = include_str!("../pages/skills.rs");
    let body = function_source(page, "pub(crate) fn skills_page");
    assert!(body.contains("root_ready"));
    assert!(body.contains("skillRootAdd"));

    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("_skill_root_input_subscription"));
        assert!(source.contains("InputEvent::PressEnter"));
        assert!(source.contains("this.add_skill_root(window, cx)"));
    }
}

/// 根路径是等宽且截断的（源 `.skill-root-path`）；技能路径列也是等宽
/// （源 `className="mono"`）。
#[test]
fn root_and_skill_paths_are_mono_and_ellipsis() {
    let page = include_str!("../pages/skills.rs");
    let body = function_source(page, "pub(crate) fn skills_page");
    assert!(body.contains("font_family(theme.mono_font_family.clone())"));
    assert!(body.contains("whitespace_nowrap()"));
    assert!(body.contains("text_ellipsis()"));

    let tables = include_str!("../ui/tables.rs");
    assert!(tables.contains("font_family(theme.mono_font_family.clone())"));
}

/// 源 `handleDelete` 的确认标签是 `display_name || name`，不是文件夹名。
#[test]
fn delete_confirmation_uses_the_display_name() {
    assert_eq!(
        skill_confirm_label(&skill("review", "Review Skill")),
        "Review Skill"
    );
    assert_eq!(skill_confirm_label(&skill("review", "")), "review");

    let modal = include_str!("../pages/skills_modal.rs");
    assert!(modal.contains("skill_confirm_label"));
    assert!(modal.contains("\"{} ({label})\""));
}

/// 源 `AddSkillDialog.jsx`：Agent 文本框与 GitHub 输入框自动聚焦，GitHub 输入
/// 按回车提交；文本框订阅还要让「发送 / 导入」按钮随输入启用。三条路径的
/// 返回键在左、主按钮在右，选择卡有图标。
#[test]
fn add_dialog_matches_the_source_keyboard_and_action_layout() {
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("_skill_add_brief_subscription"));
        assert!(source.contains("_skill_add_github_subscription"));
        assert!(source.contains("InputEvent::PressEnter"));
        assert!(source.contains("this.submit_skill_add_github(cx)"));
    }

    let dialog = include_str!("../pages/skills_add.rs");
    assert_eq!(
        dialog.matches("state.focus(window, cx)").count(),
        2,
        "Agent 文本框与 GitHub 输入框都要自动聚焦"
    );
    for needle in [
        "Button::new(\"skill-add-agent-send\")",
        "Button::new(\"skill-add-github-import\")",
        "Button::new(\"skill-add-pick-folder\")",
        "IconName::Sparkles",
        "IconName::ArrowUp",
        "IconName::Github",
        "justify_between()",
        "pick_zip(owner)",
        "pick_folder(owner)",
        "app.spawn(",
    ] {
        assert!(dialog.contains(needle), "skills_add.rs missing {needle}");
    }
    assert_eq!(
        dialog.matches(".primary()").count(),
        3,
        "发送 / 导入 / 选择文件夹是源里的主按钮"
    );
    assert_eq!(
        dialog.matches("justify_between()").count(),
        4,
        "标题栏与三步的返回键都在左、主操作在右"
    );
    assert!(
        !dialog.contains("pick_folder(crate::dialogs::owner_hwnd"),
        "原生选择器不能留在点击回调里"
    );
}

/// `NGY_PAGE=skills` 是本次页面实拍的入口，不能只支持别的管理页。
#[test]
fn ngy_page_hook_reaches_the_skills_page() {
    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("\"skills\" => Some(Page::Skills)"));
}
