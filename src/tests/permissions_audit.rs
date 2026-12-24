//! 白名单页对照源 `PermissionRulesManager.jsx` / `shared.jsx` 的收尾（ADR-353）。

use crate::forms::permission::permission_submit_enabled;
use crate::*;

fn normalized(source: &str) -> String {
    source.replace("\r\n", "\n")
}

/// 从一个 `impl Shell` 方法签名切到它的收尾 `    }`：内部块缩进更深，所以第一个
/// 四空格收尾就是方法边界。
fn function_source(source: &str, signature: &str) -> String {
    let source = normalized(source);
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing {signature}"));
    let rest = &source[start..];
    let end = rest
        .find("\n    }\n")
        .map(|index| index + 6)
        .unwrap_or(rest.len());
    rest[..end].to_string()
}

/// 从一个自由函数签名切到它的收尾 `}`。
fn free_function_source(source: &str, signature: &str) -> String {
    let source = normalized(source);
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing {signature}"));
    let rest = &source[start..];
    let end = rest
        .find("\n}\n")
        .map(|index| index + 3)
        .unwrap_or(rest.len());
    rest[..end].to_string()
}

/// 源 `<select>` 的收起标签与桌面表单的提交禁用规则。
#[test]
fn filter_label_and_submit_state_match_their_contracts() {
    let options = [("code_interpreter", 1usize), ("write_file", 2usize)];
    assert_eq!(
        permission_filter_label(Lang::ZhCn, None, &options, 3),
        "全部命令 (3)"
    );
    assert_eq!(
        permission_filter_label(Lang::ZhCn, Some("write_file"), &options, 3),
        "write_file (2)"
    );
    assert_eq!(
        permission_filter_label(Lang::ZhCn, Some("ghost_tool"), &options, 3),
        "ghost_tool",
        "失效筛选也要能读出名字，不能变成空标签"
    );
    assert_eq!(
        permission_filter_label(Lang::Ru, None, &options, 3),
        "Все команды (3)"
    );

    assert!(!permission_submit_enabled(None, "", "ls"));
    assert!(!permission_submit_enabled(None, "   ", "ls"));
    assert!(!permission_submit_enabled(None, "exec_command", ""));
    assert!(
        permission_submit_enabled(None, "exec_command", "   "),
        "目标的纯空白是源实现里的合法原文"
    );
    assert!(permission_submit_enabled(None, "exec_command", "ls"));

    let editing = Some(("exec_command", "ls"));
    assert!(!permission_submit_enabled(editing, "exec_command", "ls"));
    assert!(permission_submit_enabled(editing, "write_file", "ls"));
    assert!(permission_submit_enabled(editing, "exec_command", "ls -la"));
    assert!(!permission_submit_enabled(editing, "exec_command", ""));
}

/// 标题栏：源只有刷新；桌面扩展的「新增批准」保留在其右，刷新重读两表并清待确认删除。
#[test]
fn header_has_refresh_then_create_and_reloads_policies() {
    let page = include_str!("../pages/policies.rs");
    let header = function_source(page, "pub(crate) fn permissions_header_actions");
    let refresh = header
        .find("sidebarQuickRefreshPermissionRules")
        .expect("刷新按钮用源键 sidebarQuickRefreshPermissionRules");
    let create = header
        .find("guiPermissionAddTitle")
        .expect("新增按钮用桌面扩展键 guiPermissionAddTitle");
    assert!(refresh < create, "刷新在新增左边，与其它管理页一致");
    for needle in [
        "refresh-permission-rules",
        "new-permission-rule",
        "reload_policies",
        "permission_delete_pending = None",
        "open_permission_form",
        "!self.permission_form_open",
    ] {
        assert!(header.contains(needle), "header missing {needle}");
    }
}

/// 搜索框照源 `ManagerSearch`：放大镜、占位符、`匹配 m/n`；工具筛选改回源下拉，
/// 不再画 ADR-044 的 chips。切搜索或工具都回到第 1 页。
#[test]
fn toolbar_matches_source_manager_search_and_tool_select() {
    let page = include_str!("../pages/policies.rs");
    let toolbar = function_source(page, "fn permission_toolbar");
    for needle in [
        "managerSearchResult",
        "IconName::Search",
        "permission_filter_label",
        "permissionRulesFilterAll",
        "dropdown_button",
        "permission-tool-filter",
        "Anchor::TopLeft",
        "this.permission_page = 1",
    ] {
        assert!(toolbar.contains(needle), "toolbar missing {needle}");
    }
    assert!(
        toolbar.matches("this.permission_page = 1").count() >= 2,
        "「全部命令」和每个工具选项都必须重置页码"
    );

    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("permissionRulesSearchPlaceholder"));
    }
    assert!(!page.contains("permission_tool_chip"));
    assert!(!page.contains("guiAllCommands"));
    assert!(!include_str!("../ui/permissions.rs").contains("permission_tool_chip"));
}

/// 行内工具名加粗、目标用等宽强调色，删除按钮是源 `btn-danger` 的红字红框；
/// 空态、分页与提示位置保持源的两分支和 `>1` 页规则。
#[test]
fn rows_align_source_typography_and_danger_remove() {
    let page = include_str!("../pages/policies.rs");
    let body = function_source(page, "pub(crate) fn permissions_page");
    for needle in [
        "permission_header",
        "permissionRulesEmpty",
        "managerSearchNoMatch",
        "permissionRulesHint",
        "guiPermissionRulesHintLong",
        "permission_pager",
        "PERMISSION_ACTIONS_WIDTH",
        "!self.window_modal_open()",
    ] {
        assert!(body.contains(needle), "permissions_page missing {needle}");
    }
    assert!(
        !body.contains("guiRememberedPermissions"),
        "源没有统计磁贴，计数由搜索栏与工具下拉承担"
    );
    assert!(
        body.contains("if view.total_pages > 1"),
        "只有多页才画分页行"
    );

    let ui = include_str!("../ui/permissions.rs");
    let row = free_function_source(ui, "pub(crate) fn permission_rule_row");
    for needle in [
        "font_weight(FontWeight::SEMIBOLD)",
        "font_family(theme.mono_font_family.clone())",
        "text_color(theme.primary)",
        "split('\\n')",
    ] {
        assert!(row.contains(needle), "permission_rule_row missing {needle}");
    }

    let actions = free_function_source(page, "fn permission_row_actions");
    for needle in [
        "modelEdit",
        "permissionRulesRemove",
        "theme.danger",
        "theme.red",
        "delete-permission-",
    ] {
        assert!(
            actions.contains(needle),
            "permission_row_actions missing {needle}"
        );
    }
    assert!(
        !actions.contains("quiet"),
        "删除按钮不能沿用灰字 quiet 形状"
    );
}

/// 分页文案照源：`permissionRulesPage` 加 `当前 / 总数`，俄语也用 `/` 而不是「из」。
#[test]
fn pager_copy_matches_source_including_russian() {
    assert_eq!(i18n::tr(Lang::ZhCn, "guiPageOf"), "页码 {} / {}");
    assert_eq!(i18n::tr(Lang::En, "guiPageOf"), "Page {} / {}");
    assert_eq!(i18n::tr(Lang::Ru, "guiPageOf"), "Страница {} / {}");
    let pager = include_str!("../ui/pager.rs");
    for needle in ["permissionRulesPrev", "permissionRulesNext", "guiPageOf"] {
        assert!(pager.contains(needle), "pager missing {needle}");
    }
    let permissions = include_str!("../ui/permissions.rs");
    assert!(permissions.contains("permission_pager"));
    assert!(permissions.contains("shell.permission_page = page"));
}

/// 表单：字段标签回到源 `permissionTool` / `permissionTarget`，工具框自动聚焦、
/// 回车提交；保存按钮是主按钮且必填未填 / 编辑未改时禁用；错误只画在模态内。
#[test]
fn form_has_source_labels_focus_enter_and_disabled_submit() {
    let form = include_str!("../forms/permission.rs");
    for needle in [
        "permission_submit_enabled",
        "Button::new(\"submit-permission-rule\")",
        ".primary()",
        ".disabled(!submit_enabled)",
        "permissionTool",
        "permissionTarget",
        "self.permission_write_error",
    ] {
        assert!(
            form.contains(needle),
            "forms/permission.rs missing {needle}"
        );
    }
    let form_fn = function_source(form, "pub(crate) fn permission_form(");
    assert!(form_fn.contains("caption(tr(self.lang, \"permissionTool\"))"));
    assert!(form_fn.contains("caption(tr(self.lang, \"permissionTarget\"))"));
    assert!(form_fn.contains("permission_submit_enabled(editing, &tool, &target)"));

    for signature in [
        "pub(crate) fn open_permission_form",
        "pub(crate) fn open_permission_editor",
    ] {
        let body = function_source(form, signature);
        assert!(
            body.contains("state.focus(window, cx)"),
            "{signature} must focus the tool input"
        );
    }

    let subscriptions = free_function_source(form, "pub(crate) fn permission_form_subscriptions");
    for needle in [
        "InputEvent::PressEnter",
        "InputEvent::Change",
        "submit_permission_rule",
        "this.permission_write_error = None",
        "TextareaState",
    ] {
        assert!(
            subscriptions.contains(needle),
            "permission_form_subscriptions missing {needle}"
        );
    }

    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("permission_form_subscriptions("));
        assert!(source.contains("_permission_form_subscriptions: permission_form_subscriptions"));
        assert!(source.contains("guiPermissionToolPlaceholder"));
        assert!(source.contains("guiPermissionTargetPlaceholder"));
    }
    assert!(include_str!("../forms/mod.rs").contains("permission_form_subscriptions"));
}

/// 搜索订阅只在内容变化时回第 1 页（源 `onChange`），焦点事件不能偷偷把用户从第 2
/// 页踢走；模态打开时页内错误条不重复绘制。
#[test]
fn search_change_only_resets_page_and_modal_error_not_duplicated() {
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        let source = normalized(source);
        let start = source
            .find("let permission_search_subscription =")
            .expect("permission_search_subscription");
        let rest = &source[start..];
        let end = rest
            .find("let permission_tool_input")
            .expect("permission_tool_input after search subscription");
        let subscription = &rest[..end];
        assert!(
            subscription.contains("if matches!(event, InputEvent::Change)"),
            "搜索框只在 Change 时重置页码"
        );
        assert!(subscription.contains("this.permission_page = 1"));
    }

    let page = include_str!("../pages/policies.rs");
    let body = function_source(page, "pub(crate) fn permissions_page");
    let guard = body
        .find("!self.window_modal_open()")
        .expect("modal guard on page error");
    let error = body
        .find("permission_write_error")
        .expect("permission_write_error");
    assert!(guard < error, "页内错误必须先过模态守卫");
}

/// 本次用到的源 / 桌面键六份语言包都得有；`NGY_PAGE=policies` 走查入口保持可达。
#[test]
fn permission_copy_keys_exist_in_every_language_and_page_hook_works() {
    for lang in i18n::LOCALES {
        for key in [
            "permissionRulesEmpty",
            "permissionRulesRemove",
            "permissionRulesHint",
            "permissionRulesSearchPlaceholder",
            "permissionRulesFilterAll",
            "permissionRulesPrev",
            "permissionRulesNext",
            "permissionRulesPage",
            "sidebarQuickRefreshPermissionRules",
            "permissionTool",
            "permissionTarget",
            "managerSearchResult",
            "managerSearchNoMatch",
            "modelEdit",
            "modelFormCancel",
            "webSearchSave",
            "guiConfirmDelete",
            "guiPermissionAddTitle",
            "guiPermissionSubmit",
            "guiPermissionDeleteConfirm",
            "guiPermissionToolPlaceholder",
            "guiPermissionTargetPlaceholder",
            "guiPermissionTargetRequired",
            "guiPermissionHint",
            "guiPermissionRulesHintLong",
            "guiToolNameRequired",
        ] {
            assert!(
                i18n::has_key(lang, key),
                "{} 缺白名单页键 {key}",
                lang.code()
            );
        }
    }
    assert_eq!(i18n::tr(Lang::ZhCn, "permissionRulesFilterAll"), "全部命令");
    assert_eq!(
        i18n::tr(Lang::Ru, "permissionRulesFilterAll"),
        "Все команды"
    );
    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("\"policies\" => Some(Page::Permissions)"));
}
