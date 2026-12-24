//! 全局配置页对照源 `SettingsPanels.jsx` / `admin_api.py` 的收尾（ADR-352）。

use crate::*;

/// 从一个 `impl Shell` 方法签名切到它的收尾 `    }`：内部块缩进更深，所以第一个
/// 四空格收尾就是方法边界。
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

/// 从一个自由函数签名切到它的收尾 `}`。
fn free_function_source<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing {signature}"));
    let rest = &source[start..];
    let end = rest
        .find("\n}\n")
        .map(|index| index + 3)
        .unwrap_or(rest.len());
    &rest[..end]
}

/// 源标题栏第二行是 `{当前来源}: {数据库 / 默认值 / 环境变量}`，五项各用自己那组源键。
#[test]
fn source_label_uses_each_panels_own_keys() {
    let zh = Lang::ZhCn;
    assert_eq!(
        config_source_label(ConfigSection::MaxSteps, zh, "database"),
        "当前来源: 数据库"
    );
    assert_eq!(
        config_source_label(ConfigSection::MaxSteps, zh, "default"),
        "当前来源: 默认值"
    );
    assert_eq!(
        config_source_label(ConfigSection::Translation, zh, "database"),
        "当前来源: 数据库"
    );
    assert_eq!(
        config_source_label(ConfigSection::Translation, zh, "default"),
        "当前来源: 默认值"
    );
    assert_eq!(
        config_source_label(ConfigSection::AgentsMd, zh, "database"),
        "当前来源: 数据库"
    );
    assert_eq!(
        config_source_label(ConfigSection::AgentsMd, zh, "default"),
        "当前来源: 默认值"
    );
    assert_eq!(
        config_source_label(ConfigSection::Permission, zh, "database"),
        "当前来源: 数据库"
    );
    assert_eq!(
        config_source_label(ConfigSection::Permission, zh, "env"),
        "当前来源: 环境变量"
    );
    assert_eq!(
        config_source_label(ConfigSection::Retention, zh, "database"),
        "当前来源: 数据库"
    );
    assert_eq!(
        config_source_label(ConfigSection::Retention, zh, "default"),
        "当前来源: 默认值"
    );

    // 俄语里 maxStepsSourceDefault 与 translationSourceDefault 不是同一个词：
    // 用错面板的键会在实拍里露馅，这里把两者分开钉住。
    let ru = Lang::Ru;
    assert_eq!(
        config_source_label(ConfigSection::MaxSteps, ru, "default"),
        "Текущий источник: по умолчанию"
    );
    assert_eq!(
        config_source_label(ConfigSection::Translation, ru, "default"),
        "Текущий источник: значение по умолчанию"
    );
    assert_eq!(
        config_source_label(ConfigSection::Permission, ru, "env"),
        "Текущий источник: переменная окружения"
    );
    assert_eq!(
        config_source_label(ConfigSection::Permission, Lang::En, "env"),
        "Current source: environment"
    );
}

/// 范围与校验照源 schema / 路由：最大步数 1–10000、AGENTS.md 1024–1MiB、保留天数 ≥ 0，
/// 权限模式严格匹配、翻译模型必须存在。超界拒绝而不是悄悄 clamp（ADR-031）。
#[test]
fn save_bounds_and_validation_match_the_source() {
    assert_eq!(dao_rs::MAX_STEPS_LIMIT, 10_000);
    assert_eq!(dao_rs::MIN_AGENTS_MD_MAX_BYTES, 1024);
    assert_eq!(dao_rs::MAX_AGENTS_MD_MAX_BYTES, 1024 * 1024);
    assert_eq!(dao_rs::DEFAULT_MAX_STEPS, 9);
    assert_eq!(dao_rs::DEFAULT_AGENTS_MD_MAX_BYTES, 32 * 1024);
    assert_eq!(dao_rs::DEFAULT_RETENTION_DAYS, 36_600);

    let store = dao_rs::Store::from_dump("").expect("in-memory store");
    store.init_schema().expect("schema");

    for (steps, ok) in [(0, false), (1, true), (10_000, true), (10_001, false)] {
        let result = store.set_max_steps(steps);
        assert_eq!(result.is_ok(), ok, "max_steps={steps}");
        if let Err(error) = result {
            assert_eq!(error.status(), 422);
        }
    }

    for (bytes, ok) in [
        (1023, false),
        (1024, true),
        (1024 * 1024, true),
        (1024 * 1024 + 1, false),
    ] {
        let result = store.set_agents_md(true, bytes);
        assert_eq!(result.is_ok(), ok, "max_bytes={bytes}");
        if let Err(error) = result {
            assert_eq!(error.status(), 422);
        }
    }
    let off = store
        .set_agents_md(false, 4096)
        .expect("disable keeps the byte cap");
    assert!(!off.enabled);
    assert_eq!(off.max_bytes, 4096);

    assert_eq!(
        store.set_retention_days(-1).expect_err("negative").status(),
        422
    );
    assert_eq!(store.set_retention_days(0).expect("zero").retention_days, 0);

    assert_eq!(
        store
            .set_permission_mode("ASK")
            .expect_err("strict spelling")
            .status(),
        400
    );
    assert_eq!(
        store.set_permission_mode("ask").expect("known mode").mode,
        "ask"
    );
    assert_eq!(
        store
            .set_translation_model("nope")
            .expect_err("unknown model")
            .status(),
        400
    );
    assert_eq!(
        store
            .set_translation_model("")
            .expect("empty turns translation off")
            .model_id,
        ""
    );

    assert_eq!(dao_rs::parse_int_input(" 42 ").expect("trimmed"), 42);
    assert_eq!(dao_rs::parse_int_input("+7").expect("signed"), 7);
    for bad in ["", "   ", "3.5", "1_000", "abc"] {
        assert!(
            dao_rs::parse_int_input(bad).is_err(),
            "{bad:?} must be refused"
        );
    }
}

/// 五个面板按源顺序排列，每块是源式标题栏：标题 + 当前来源 + 独立刷新按钮 + 提示；
/// 源没有的 `settings.*` 键行已撤掉，桌面新增的版本控制偏好卡仍在最上面。
#[test]
fn panels_follow_source_order_titles_sources_refresh_and_hints() {
    let page = include_str!("../pages/config.rs");
    let body = function_source(page, "pub(crate) fn config_page");
    let order = [
        "ConfigSection::MaxSteps",
        "ConfigSection::Translation",
        "ConfigSection::AgentsMd",
        "ConfigSection::Permission",
        "ConfigSection::Retention",
    ];
    let mut last = 0;
    for section in order {
        let at = body
            .find(section)
            .unwrap_or_else(|| panic!("config_page missing {section}"));
        assert!(at > last, "{section} 不在源顺序里");
        last = at;
    }
    for needle in [
        "maxStepsTitle",
        "maxStepsHint",
        "sidebarQuickRefreshMaxSteps",
        "translationTitle",
        "translationHint",
        "sidebarQuickRefreshTranslation",
        "agentsMdTitle",
        "agentsMdHint",
        "sidebarQuickRefreshAgentsMd",
        "permissionModeTitle",
        "permissionModeHint",
        "sidebarQuickRefreshPermissionMode",
        "retentionTitle",
        "retentionHint",
        "sidebarQuickRefreshRetention",
        "config_panel_for(",
    ] {
        assert!(body.contains(needle), "config_page missing {needle}");
    }
    assert!(
        !body.contains("config_card("),
        "五块数据库配置面板不再走旧的 config_card"
    );
    for stale in [
        "settings.agent_max_steps",
        "settings.translation_model_id",
        "settings.agents_md_config",
        "settings.permission_mode",
        "settings.task_retention_days",
        "guiTranslationCardHint",
        "guiPermissionCardHint",
        "guiRetentionCleanupHint",
    ] {
        assert!(!body.contains(stale), "config_page still shows {stale}");
    }

    let panel = free_function_source(include_str!("../ui/cards.rs"), "pub(crate) fn config_panel");
    for needle in [
        "border_b_1",
        "justify_between",
        "source_line",
        "refresh",
        "editor",
        "hint",
    ] {
        assert!(panel.contains(needle), "config_panel missing {needle}");
    }

    // 版本控制默认视图卡是桌面新增（ADR-139），保留旧的徽标卡与 ui.json 说明。
    let git = function_source(page, "pub(crate) fn config_git_view_card");
    assert!(git.contains("config_card("));
    assert!(git.contains("ui.json · gitView"));
}

/// 每个面板的字段标签、选项、保存键、主按钮、未变更禁用与错误位置照源。
#[test]
fn editor_uses_source_copy_primary_save_and_disabled_when_unchanged() {
    let page = include_str!("../pages/config.rs");
    let editor = function_source(page, "pub(crate) fn config_editor");
    for needle in [
        "maxStepsSet",
        "translationModelLabel",
        "agentsMdEnabled",
        "agentsMdEnabledOn",
        "agentsMdEnabledOff",
        "agentsMdMaxBytes",
        "permissionModeSet",
        "retentionSetDays",
        "maxStepsSave",
        "translationSave",
        "agentsMdSave",
        "permissionModeSave",
        "retentionSave",
        "Button::new",
        ".primary()",
        ".disabled(!changed)",
        "if changed {",
        "self.config_changed(section, cx)",
        "self.config_write_error",
        "theme.red",
        "!current_id.is_empty() && !known",
        "if self.config_agents_md_enabled",
    ] {
        assert!(editor.contains(needle), "config_editor missing {needle}");
    }
    for stale in [
        "webSearchSave",
        "guiMaxStepsPlaceholder",
        "guiReadOn",
        "guiReadOff",
        "guiReadAgentsMd",
        "guiAgentsMdBytesPlaceholder",
        "guiGlobalMode",
        "guiRetentionDaysPlaceholder",
        "source_badge",
    ] {
        assert!(!editor.contains(stale), "config_editor still uses {stale}");
    }

    let changed = function_source(page, "fn config_changed");
    for needle in [
        "!value.is_empty()",
        "self.config_translation_choice",
        "self.config_agents_md_enabled",
        "is_some_and",
        "!mode.is_empty()",
        "retention_days",
    ] {
        assert!(changed.contains(needle), "config_changed missing {needle}");
    }
}

/// 源每个面板的 `<form onSubmit>` 用回车提交；数字框订阅同时负责重画保存按钮。
/// 保存按钮禁用时浏览器不会隐式提交，所以回车也必须先过 `changed` 守卫。
/// 源没有 autoFocus，这里也不加。
#[test]
fn numeric_inputs_wire_change_and_enter_submit() {
    let page = include_str!("../pages/config.rs");
    let subscription = free_function_source(page, "pub(crate) fn config_input_subscription");
    for needle in [
        "InputEvent::Change",
        "cx.notify()",
        "InputEvent::PressEnter",
        "this.page == Page::Config",
        "this.config_changed(section, cx)",
        "this.save_config(section, window, cx)",
    ] {
        assert!(
            subscription.contains(needle),
            "config_input_subscription missing {needle}"
        );
    }
    let enter = subscription
        .find("InputEvent::PressEnter")
        .expect("PressEnter branch");
    let guard = subscription[enter..]
        .find("this.config_changed(section, cx)")
        .expect("PressEnter must check changed before saving");
    let save = subscription[enter..]
        .find("this.save_config(section, window, cx)")
        .expect("PressEnter saves");
    assert!(
        guard < save,
        "回车必须先确认草稿已变更，再写库（源禁用提交按钮时不会隐式提交）"
    );
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        for needle in [
            "config_input_subscription",
            "ConfigSection::MaxSteps",
            "ConfigSection::AgentsMd",
            "ConfigSection::Retention",
            "_config_max_steps_subscription",
            "_config_agents_md_bytes_subscription",
            "_config_retention_days_subscription",
        ] {
            assert!(source.contains(needle), "constructor missing {needle}");
        }
    }
    let shell = include_str!("../shell/mod.rs");
    for needle in [
        "_config_max_steps_subscription: Subscription",
        "_config_agents_md_bytes_subscription: Subscription",
        "_config_retention_days_subscription: Subscription",
    ] {
        assert!(shell.contains(needle), "shell/mod.rs missing {needle}");
    }
    let forms = include_str!("../forms/mod.rs");
    let inputs = free_function_source(forms, "pub(crate) fn config_inputs");
    assert!(!inputs.contains("placeholder"), "源数字框没有 placeholder");
    assert!(inputs.contains("default_value"));
    assert!(
        !page.contains("autoFocus") && !page.contains(".focus("),
        "源 SettingsPanels 没有 autoFocus"
    );
}

/// 每个面板的刷新按钮重读配置并把这一块的控件写回；其余面板的草稿不动。
#[test]
fn panel_refresh_reloads_and_syncs_only_the_clicked_section() {
    let page = include_str!("../pages/config.rs");
    let refresh = function_source(page, "pub(crate) fn refresh_config_section");
    for needle in [
        "self.config_write_error = None",
        "self.reload_config()",
        "self.sync_config_editor(section, window, cx)",
        "cx.notify()",
    ] {
        assert!(refresh.contains(needle), "refresh missing {needle}");
    }
    let panel = function_source(page, "fn config_panel_for");
    for needle in [
        "action_button(theme, tr(self.lang, refresh_key), false)",
        "refresh_config_section(section, window, cx)",
        "config_panel(",
        "config_source_label(section, self.lang, source)",
        "tr(self.lang, hint)",
    ] {
        assert!(panel.contains(needle), "config_panel_for missing {needle}");
    }
}

/// 本次用到的源语言键六份语言包都得有；`NGY_PAGE=config` 走查入口保持可达。
#[test]
fn config_copy_keys_exist_in_every_language_and_page_hook_works() {
    for lang in i18n::LOCALES {
        for key in [
            "maxStepsTitle",
            "maxStepsCurrentSource",
            "maxStepsSourceDb",
            "maxStepsSourceDefault",
            "maxStepsSet",
            "maxStepsSave",
            "maxStepsHint",
            "sidebarQuickRefreshMaxSteps",
            "translationTitle",
            "translationCurrentSource",
            "translationSourceDb",
            "translationSourceDefault",
            "translationModelLabel",
            "translationModelOff",
            "translationSave",
            "translationHint",
            "sidebarQuickRefreshTranslation",
            "agentsMdTitle",
            "agentsMdCurrentSource",
            "agentsMdSourceDb",
            "agentsMdSourceDefault",
            "agentsMdEnabled",
            "agentsMdEnabledOn",
            "agentsMdEnabledOff",
            "agentsMdMaxBytes",
            "agentsMdSave",
            "agentsMdHint",
            "sidebarQuickRefreshAgentsMd",
            "permissionModeTitle",
            "permissionModeCurrentSource",
            "permissionModeSourceDb",
            "permissionModeSourceEnv",
            "permissionModeSet",
            "permissionModeAsk",
            "permissionModeAuto",
            "permissionModeDenyAll",
            "permissionModeSave",
            "permissionModeHint",
            "sidebarQuickRefreshPermissionMode",
            "retentionTitle",
            "retentionCurrentSource",
            "retentionSourceDb",
            "retentionSourceDefault",
            "retentionSetDays",
            "retentionSave",
            "retentionHint",
            "sidebarQuickRefreshRetention",
        ] {
            assert!(
                i18n::has_key(lang, key),
                "{} 缺全局配置页键 {key}",
                lang.code()
            );
        }
    }
    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("\"config\" => Some(Page::Config)"));
}
