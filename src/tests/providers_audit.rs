//! 提供商页对照源 `ProviderManager.jsx` / `shared.jsx` 的收尾（ADR-351）。

use crate::forms::providers::{
    ProviderDraft, ProviderDraftError, normalize_provider_draft, parse_rpm_limit,
};
use crate::*;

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

/// 源 `submit`：名称 trim → `anthropic_compatible` 必填地址 → RPM；API Key 原样。
#[test]
fn draft_validation_trims_and_checks_source_order() {
    assert_eq!(
        normalize_provider_draft(
            "  Local  ",
            "openai",
            "  https://example.test/v1  ",
            "  secret  ",
            "25"
        ),
        Ok(ProviderDraft {
            name: "Local".to_string(),
            protocol: "openai".to_string(),
            base_url: "https://example.test/v1".to_string(),
            api_key: "  secret  ".to_string(),
            rpm_limit: 25,
        })
    );
    assert_eq!(
        normalize_provider_draft("   ", "anthropic_compatible", "", "k", "bad"),
        Err(ProviderDraftError::NameRequired),
        "名称先于地址与 RPM"
    );
    assert_eq!(
        normalize_provider_draft("Local", "anthropic_compatible", "   ", "k", "bad"),
        Err(ProviderDraftError::BaseUrlRequired),
        "必填地址先于 RPM"
    );
    assert_eq!(
        normalize_provider_draft("Local", "openai", "", "k", ""),
        Ok(ProviderDraft {
            name: "Local".to_string(),
            protocol: "openai".to_string(),
            base_url: String::new(),
            api_key: "k".to_string(),
            rpm_limit: 0,
        }),
        "空 RPM 按源 Number(\"\") || 0"
    );
    assert_eq!(
        normalize_provider_draft("Local", "openai", "", "k", "1.5"),
        Err(ProviderDraftError::RpmInvalid)
    );

    assert_eq!(parse_rpm_limit(""), Some(0));
    assert_eq!(parse_rpm_limit("   "), Some(0));
    assert_eq!(parse_rpm_limit("25"), Some(25));
    assert_eq!(parse_rpm_limit("25.0"), Some(25));
    assert_eq!(parse_rpm_limit("1e2"), Some(100));
    assert_eq!(parse_rpm_limit("-1"), Some(-1));
    assert_eq!(parse_rpm_limit("1.5"), None);
    assert_eq!(parse_rpm_limit("abc"), None);
    assert_eq!(parse_rpm_limit("999999999999999999999"), None);
}

/// 标题栏是「刷新 Provider → 新建 Provider」，刷新重读 LLM 两表并清待确认删除。
#[test]
fn header_actions_has_refresh_then_create_and_reloads_llm() {
    let page = include_str!("../pages/providers.rs");
    let header = function_source(page, "pub(crate) fn providers_header_actions");
    let refresh = header
        .find("providerListRefresh")
        .expect("刷新按钮用源键 providerListRefresh");
    let create = header
        .find("providerFormCreate")
        .expect("新建按钮用源键 providerFormCreate");
    assert!(refresh < create, "刷新在新建左边，与源标题栏一致");
    for needle in [
        "refresh-providers",
        "new-provider",
        "reload_llm",
        "provider_delete_pending = None",
        "open_provider_create",
    ] {
        assert!(header.contains(needle), "header missing {needle}");
    }
}

/// 搜索栏补源 `ManagerSearch` 的放大镜；表头与行内等宽列、名称字重、删除键对齐源。
#[test]
fn search_and_table_match_source_with_desktop_extensions() {
    let page = include_str!("../pages/providers.rs");
    let body = function_source(page, "pub(crate) fn providers_page");
    for needle in [
        "providerListEmpty",
        "managerSearchNoMatch",
        "PROVIDER_NAME_WIDTH",
        "PROVIDER_ACTIONS_WIDTH",
        "provider_row_actions",
        "open_provider_view",
        "!self.window_modal_open()",
    ] {
        assert!(body.contains(needle), "providers_page missing {needle}");
    }
    assert!(body.contains("font_weight(FontWeight::SEMIBOLD)"));
    assert!(
        body.matches("font_family(theme.mono_font_family.clone())")
            .count()
            >= 4,
        "协议 / 地址 / RPM / 模型数都应是等宽字"
    );

    let search = function_source(page, "fn provider_search_bar");
    for needle in [
        "provider-scope",
        "ProviderScope::OPTIONS",
        "scope.label(self.lang)",
        "managerSearchResult",
        "IconName::Search",
    ] {
        assert!(
            search.contains(needle),
            "provider_search_bar missing {needle}"
        );
    }

    let tables = include_str!("../ui/tables.rs");
    let header = free_function_source(tables, "pub(crate) fn provider_header");
    for key in [
        "providerListName",
        "providerListProtocol",
        "providerListBaseUrl",
        "providerListRpm",
        "providerListModels",
        "modelListActions",
    ] {
        assert!(
            header.contains(&format!("\"{key}\"")),
            "provider_header missing {key}"
        );
    }
    assert!(!header.contains("\"modelListName\""));

    let actions = free_function_source(page, "fn provider_row_actions");
    for needle in [
        "guiView",
        "modelEdit",
        "modelDelete",
        "border_color(theme.danger)",
        "text_color(theme.red)",
    ] {
        assert!(
            actions.contains(needle),
            "provider_row_actions missing {needle}"
        );
    }
    assert!(!actions.contains("permissionRulesRemove"));

    let forms = include_str!("../forms/mod.rs");
    assert!(forms.contains("providerSearchPlaceholder"));
}

/// 表单照源顺序与文案：名称 → 协议 → 地址 → API Key → RPM → 提示 → 错误 → 按钮。
#[test]
fn form_matches_source_order_labels_and_buttons() {
    let form = include_str!("../forms/providers.rs");
    let form_fn = function_source(form, "pub(crate) fn provider_form(");
    let name = form_fn
        .find("Input::new(&self.llm_form_inputs.provider_name)")
        .expect("名称输入");
    let protocol = form_fn.find(".child(protocol_control)").expect("协议下拉");
    let base_url = form_fn
        .find("Input::new(&self.llm_form_inputs.provider_base_url)")
        .expect("地址输入");
    let key = form_fn
        .find("Input::new(&self.llm_form_inputs.provider_key)")
        .expect("API Key 输入");
    let rpm = form_fn
        .find("Input::new(&self.llm_form_inputs.provider_rpm)")
        .expect("RPM 输入");
    let hint = form_fn.find("\"providerRpmHint\"").expect("RPM 提示");
    let error = form_fn
        .find("self.provider_write_error")
        .expect("表单内错误");
    let submit = form_fn.find("\"submit-provider\"").expect("提交按钮");
    assert!(
        name < protocol
            && protocol < base_url
            && base_url < key
            && key < rpm
            && rpm < hint
            && hint < error
            && error < submit,
        "表单顺序应与源一致：名称 → 协议 → 地址 → API Key → RPM → 提示 → 错误 → 按钮"
    );

    for key in [
        "providerFormCreate",
        "providerFormEdit",
        "providerFormSave",
        "modelFormUpdate",
        "modelFormCancel",
        "providerFormName",
        "providerFormProtocol",
        "providerFormBaseUrl",
        "providerFormApiKey",
        "providerFormRpm",
        "providerRpmHint",
    ] {
        assert!(
            form_fn.contains(&format!("\"{key}\"")),
            "forms/providers.rs missing {key}"
        );
    }
    for needle in [
        "PROVIDER_PROTOCOL_OPTIONS",
        "dropdown_button(",
        "provider-protocol",
        "Rc::new",
    ] {
        assert!(form.contains(needle), "forms/providers.rs missing {needle}");
    }
    for stale in [
        "guiEditingName",
        "guiCreate",
        "guiAgentNamePlaceholder",
        "guiRpmPlaceholderShort",
        "guiProviderBaseUrlRequiredPlaceholder",
    ] {
        assert!(!form_fn.contains(stale), "form still uses {stale}");
    }

    let inputs = include_str!("../forms/mod.rs");
    for key in [
        "providerFormNamePlaceholder",
        "providerFormBaseUrlPlaceholder",
        "providerFormApiKeyPlaceholder",
        "providerFormRpmPlaceholder",
    ] {
        assert!(inputs.contains(key), "forms/mod.rs missing {key}");
    }
    for stale in [
        "guiProviderNamePlaceholder",
        "guiProviderBaseUrlPlaceholder",
        "guiProviderKeyPlaceholder",
        "guiProviderRpmPlaceholder",
    ] {
        assert!(!inputs.contains(stale), "forms/mod.rs still uses {stale}");
    }
    assert!(inputs.contains("set_masked(true"));
}

/// 名称框打开即聚焦（源 `autoFocus`），四个单行框回车提交（源 `<form onSubmit>`），
/// 提交走纯函数并显示源必填文案。
#[test]
fn provider_form_focuses_name_and_submits_on_enter() {
    let page = include_str!("../pages/providers.rs");
    for signature in [
        "pub(crate) fn open_provider_create",
        "pub(crate) fn open_provider_editor",
    ] {
        let body = function_source(page, signature);
        assert!(
            body.contains("state.focus(window, cx)"),
            "{signature} must focus the name input"
        );
    }
    let submit = function_source(page, "pub(crate) fn submit_provider");
    for needle in [
        "normalize_provider_draft",
        "providerNameRequired",
        "providerBaseUrlRequired",
        "LlmWriteError::Invalid(\"rpm_limit\")",
    ] {
        assert!(submit.contains(needle), "submit_provider missing {needle}");
    }
    assert!(!submit.contains("memoryNameRequired"));
    assert!(!submit.contains("guiBaseUrlRequired"));

    let form = include_str!("../forms/providers.rs");
    for needle in [
        "InputEvent::PressEnter",
        "this.submit_provider(cx)",
        "provider_form_subscriptions",
    ] {
        assert!(form.contains(needle), "forms/providers.rs missing {needle}");
    }
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("provider_form_subscriptions(window, cx, &llm_form_inputs)"));
        assert!(source.contains("_provider_form_subscriptions: provider_form_subscriptions"));
    }
}

/// 删除确认沿用源问句（带名字）与桌面模态层；查看层保留 ADR-332 的只读详情。
#[test]
fn delete_and_view_modals_keep_source_copy_and_desktop_view() {
    let modal = include_str!("../pages/providers_modal.rs");
    let delete = function_source(modal, "pub(crate) fn provider_delete_modal");
    for needle in [
        "providerDeleteConfirm",
        "format!",
        "modelFormCancel",
        "guiConfirmDelete",
    ] {
        assert!(
            delete.contains(needle),
            "provider_delete_modal missing {needle}"
        );
    }

    let view = function_source(modal, "pub(crate) fn provider_view_modal");
    for needle in [
        "guiProviderViewHint",
        "guiProviderId",
        "providerListProtocol",
        "providerListBaseUrl",
        "providerListRpm",
        "providerListModels",
        "provider_key_state",
    ] {
        assert!(
            view.contains(needle),
            "provider_view_modal missing {needle}"
        );
    }
}

/// 本次用到的源语言键六份语言包都得有；`NGY_PAGE=providers` 走查入口保持可达。
#[test]
fn provider_copy_keys_exist_in_every_language_and_page_hook_works() {
    for lang in i18n::LOCALES {
        for key in [
            "providerListRefresh",
            "providerFormCreate",
            "providerListEmpty",
            "providerListName",
            "providerListProtocol",
            "providerListBaseUrl",
            "providerListRpm",
            "providerListModels",
            "providerRpmUnlimited",
            "providerSearchPlaceholder",
            "providerFormEdit",
            "providerFormSave",
            "providerFormName",
            "providerFormNamePlaceholder",
            "providerFormProtocol",
            "providerFormBaseUrl",
            "providerFormBaseUrlPlaceholder",
            "providerFormApiKey",
            "providerFormApiKeyPlaceholder",
            "providerFormRpm",
            "providerFormRpmPlaceholder",
            "providerRpmHint",
            "providerNameRequired",
            "providerBaseUrlRequired",
            "providerDeleteConfirm",
            "modelFormUpdate",
            "modelFormCancel",
            "modelListActions",
            "modelEdit",
            "modelDelete",
            "managerSearchResult",
            "managerSearchNoMatch",
            "guiView",
            "guiProviderId",
            "guiProviderViewHint",
            "guiTimestamps",
            "guiConfirmDelete",
            "guiKeyConfigured",
            "guiKeyMissing",
            "guiKeyNotEchoed",
            "guiKeyClear",
            "guiKeyClearOnSave",
            "guiKeyClearCancel",
            "dialogClose",
        ] {
            assert!(
                i18n::has_key(lang, key),
                "{} 缺提供商页键 {key}",
                lang.code()
            );
        }
    }
    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("\"providers\" => Some(Page::Providers)"));
}
