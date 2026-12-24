//! 黑名单页对照源 `DenyListManager.jsx` 的收尾（ADR-354）。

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

/// 标题栏：源只有刷新；桌面扩展的「新增规则」保留在其右，刷新重读两表并清待确认删除。
#[test]
fn header_has_refresh_then_create_and_reloads_policies() {
    let page = include_str!("../pages/policies_deny.rs");
    let header = function_source(page, "pub(crate) fn denylist_header_actions");
    let refresh = header
        .find("sidebarQuickRefreshDenyList")
        .expect("刷新按钮用源键 sidebarQuickRefreshDenyList");
    let create = header
        .find("denyListAddTitle")
        .expect("新增按钮用源键 denyListAddTitle");
    assert!(refresh < create, "刷新在新增左边，与其它管理页一致");
    for needle in [
        "refresh-deny-list",
        "new-deny-rule",
        "reload_policies",
        "deny_delete_pending = None",
        "open_deny_form",
        "!self.deny_form_open",
    ] {
        assert!(header.contains(needle), "header missing {needle}");
    }
}

/// 页面主体：去掉源没有的统计磁贴；`denyListHint` 回到列表下方，后接桌面数据库
/// 说明；模态打开时页内错误不重复绘制。
#[test]
fn page_drops_source_less_counts_and_puts_source_hint_at_bottom() {
    let page = include_str!("../pages/policies_deny.rs");
    let body = function_source(page, "pub(crate) fn denylist_page");
    for needle in [
        "denyListProblems",
        "denyListEmpty",
        "denyListHint",
        "guiDenyListWriteHint",
        "table_frame",
        "deny_header",
        "deny_rule_row",
        "deny_row_actions",
        "font_family(theme.mono_font_family.clone())",
    ] {
        assert!(body.contains(needle), "denylist_page missing {needle}");
    }
    for forbidden in ["guiRules", "guiUnparsable", "fact("] {
        assert!(
            !body.contains(forbidden),
            "源没有统计磁贴，不应出现 {forbidden}"
        );
    }
    let guard = body
        .find("!self.window_modal_open()")
        .expect("modal guard on page error");
    let error = body.find("deny_write_error").expect("deny_write_error");
    assert!(guard < error, "页内错误必须先过模态守卫");

    let list = body.find("deny_rule_row").expect("rules table");
    let hint = body.find("denyListHint").expect("source hint");
    let write_hint = body.find("guiDenyListWriteHint").expect("db hint");
    assert!(
        list < hint && hint < write_hint,
        "源提示在列表下方，数据库说明在其后"
    );
}

/// 行内无参数条件用源 `denyListWholeTool`；参数名等宽强调；删除按钮是源
/// `btn-danger` 的红字红框，并使用源 `denyListRemove`。
#[test]
fn rows_use_source_whole_tool_text_and_danger_remove() {
    let ui = include_str!("../ui/permissions.rs");
    let row = free_function_source(ui, "pub(crate) fn deny_rule_row");
    for needle in [
        "denyListWholeTool",
        "font_family(theme.mono_font_family.clone())",
        "text_color(theme.primary)",
    ] {
        assert!(row.contains(needle), "deny_rule_row missing {needle}");
    }

    let page = include_str!("../pages/policies_deny.rs");
    let actions = free_function_source(page, "fn deny_row_actions");
    for needle in [
        "modelEdit",
        "denyListRemove",
        "theme.danger",
        "theme.red",
        "delete-deny-",
    ] {
        assert!(
            actions.contains(needle),
            "deny_row_actions missing {needle}"
        );
    }
    assert!(
        !actions.contains("quiet"),
        "删除按钮不能沿用灰字 quiet 形状"
    );
}

/// 表单：标签 / 占位符 / 错误 / 主按钮回到源键；参数行的移除按钮是 `×`，只剩一行时
/// 禁用；工具提交前按源 `tool.trim()` 裁空白。
#[test]
fn form_uses_source_labels_placeholders_and_primary_submit() {
    let form = include_str!("../forms/deny.rs");
    let form_fn = function_source(form, "pub(crate) fn deny_form(");
    for needle in [
        "denyListTool",
        "denyListToolSelect",
        "denyListToolMatch",
        "denyListArgs",
        "denyListArgField",
        "denyListArgFieldSelect",
        "denyListReason",
        "denyListArgAdd",
        "denyListArgRemove",
        "Button::new(\"submit-deny-rule\")",
        ".primary()",
        ".disabled(!removable)",
        "deny_arg_removable",
        "guiDenyToolHint",
        "guiDenyToolRegexHint",
    ] {
        assert!(form_fn.contains(needle), "deny_form missing {needle}");
    }
    assert!(form_fn.contains(".label(\"×\")"), "参数移除按钮是源 ×");
    assert!(
        !form_fn.contains("guiDenyArgsHint"),
        "参数条件标题改用源 denyListArgs"
    );

    let submit = function_source(form, "pub(crate) fn submit_deny_rule");
    for needle in [
        "deny_tool_text",
        "denyListToolRequired",
        "denyListArgRequired",
        "build_rule",
    ] {
        assert!(submit.contains(needle), "submit_deny_rule missing {needle}");
    }

    let types = include_str!("../types.rs");
    assert!(types.contains("placeholder(tr(lang, \"denyListArgField\"))"));
    assert!(types.contains("placeholder(tr(lang, \"denyListArgValue\"))"));

    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        for needle in [
            "denyListToolPlaceholder",
            "denyListReasonPlaceholder",
            "deny_form_subscriptions(",
            "initial_deny_args(",
            "_deny_form_subscriptions:",
            "deny_arg_subscriptions",
        ] {
            assert!(source.contains(needle), "construct missing {needle}");
        }
    }
    let forms_mod = include_str!("../forms/mod.rs");
    assert!(forms_mod.contains("deny_form_subscriptions"));
    assert!(forms_mod.contains("initial_deny_args"));
}

/// 源 `<form onSubmit>`：任一单行输入框回车都提交；参数行订阅与行一起增删。
#[test]
fn enter_submits_from_every_single_line_input() {
    let form = include_str!("../forms/deny.rs");
    for needle in [
        "deny_submit_on_enter",
        "InputEvent::PressEnter",
        "deny_form_subscriptions",
        "new_deny_arg_row",
        "initial_deny_args",
        "if this.deny_form_open",
        "deny_arg_removable",
    ] {
        assert!(form.contains(needle), "forms/deny.rs missing {needle}");
    }
    let add = function_source(form, "pub(crate) fn add_deny_arg");
    let remove = function_source(form, "pub(crate) fn remove_deny_arg");
    assert!(add.contains("deny_arg_subscriptions.push"));
    assert!(remove.contains("deny_arg_subscriptions.remove"));

    assert!(!deny_arg_removable(1));
    assert!(deny_arg_removable(2));
    assert_eq!(deny_tool_text("  exec_command  "), "exec_command");
    assert_eq!(deny_tool_text("^computer_"), "^computer_");
}

/// 本次用到的源 / 桌面键六份语言包都得有；`NGY_PAGE=denylist`（及旧 `deny`）走查
/// 入口保持可达。
#[test]
fn deny_copy_keys_exist_in_every_language_and_page_hook_works() {
    for lang in i18n::LOCALES {
        for key in [
            "denyListTitle",
            "denyListEmpty",
            "denyListRemove",
            "denyListWholeTool",
            "denyListHint",
            "denyListProblems",
            "denyListAddTitle",
            "denyListTool",
            "denyListToolMatch",
            "denyListToolSelect",
            "denyListToolPlaceholder",
            "denyListArgs",
            "denyListArgField",
            "denyListArgFieldSelect",
            "denyListArgMatch",
            "denyListArgValue",
            "denyListArgAdd",
            "denyListArgRemove",
            "denyListReason",
            "denyListReasonPlaceholder",
            "denyListSubmit",
            "denyListToolRequired",
            "denyListArgRequired",
            "denyListMatchFixed",
            "denyListMatchRegex",
            "sidebarQuickRefreshDenyList",
            "modelListName",
            "agentToolParams",
            "modelListActions",
            "modelEdit",
            "modelFormCancel",
            "webSearchSave",
            "guiConfirmDelete",
            "guiEditingName",
            "guiLoadPoliciesFailed",
            "guiDenyDeleteConfirm",
            "guiDenyListWriteHint",
            "guiDenyToolHint",
            "guiDenyToolRegexHint",
            "guiDenyColId",
            "guiDenyColReason",
        ] {
            assert!(
                i18n::has_key(lang, key),
                "{} 缺黑名单页键 {key}",
                lang.code()
            );
        }
    }
    assert_eq!(
        i18n::tr(Lang::ZhCn, "denyListWholeTool"),
        "该工具的所有调用都会被拒绝"
    );
    assert_eq!(i18n::tr(Lang::Ru, "denyListRemove"), "Удалить");
    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("\"deny\" | \"denylist\" => Some(Page::Denylist)"));
}
