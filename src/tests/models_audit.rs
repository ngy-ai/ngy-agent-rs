//! 模型页对照源 `ModelManager.jsx` / `shared.jsx` 的收尾（ADR-349）。

use crate::forms::models::{
    INPUT_TOKEN_PRESETS, ModelDraftError, OUTPUT_TOKEN_PRESETS, parse_token_limit,
    sanitize_token_input, token_preset_active, validate_model_draft,
};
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

/// 源 `TokenLimitField` 的四个常量与三个小行为：只留数字、空串按 0、预设点亮。
#[test]
fn token_helpers_match_the_source_token_limit_field() {
    assert_eq!(INPUT_TOKEN_PRESETS, [32_768, 65_536, 131_072, 262_144]);
    assert_eq!(OUTPUT_TOKEN_PRESETS, [8_192, 16_384, 32_768, 65_536]);
    assert_eq!(
        INPUT_TOKEN_PRESETS.map(token_count),
        ["32K", "64K", "128K", "256K"]
    );
    assert_eq!(
        OUTPUT_TOKEN_PRESETS.map(token_count),
        ["8K", "16K", "32K", "64K"]
    );

    assert_eq!(sanitize_token_input("12a3-4 5.6"), "123456");
    assert_eq!(sanitize_token_input("  "), "");
    assert_eq!(parse_token_limit(""), Some(0));
    assert_eq!(parse_token_limit("   "), Some(0));
    assert_eq!(parse_token_limit(" 32768 "), Some(32_768));
    assert_eq!(parse_token_limit("-1"), None);
    assert_eq!(parse_token_limit("99999999999999999999999"), None);
    assert_eq!(parse_token_limit("abc"), None);

    assert!(token_preset_active("32768", 32_768));
    assert!(token_preset_active(" 32768 ", 32_768));
    assert!(!token_preset_active("32767", 32_768));
    assert!(!token_preset_active("", 32_768));
}

/// 源 `submit` 先 trim 名称，再按名称 → Provider → 输入 Token → 输出 Token 报错。
#[test]
fn draft_validation_trims_name_and_checks_in_source_order() {
    assert_eq!(
        validate_model_draft("  qwen3  ", Some("provider-1"), "32768", "8192"),
        Ok(("qwen3".to_string(), "provider-1".to_string(), 32_768, 8_192))
    );
    assert_eq!(
        validate_model_draft("  ", None, "bad", "bad"),
        Err(ModelDraftError::NameRequired),
        "名称先于 Provider 与 Token"
    );
    assert_eq!(
        validate_model_draft("qwen3", None, "bad", "bad"),
        Err(ModelDraftError::ProviderRequired),
        "Provider 先于 Token"
    );
    assert_eq!(
        validate_model_draft("qwen3", Some(""), "", ""),
        Err(ModelDraftError::ProviderRequired)
    );
    assert_eq!(
        validate_model_draft("qwen3", Some("provider-1"), "bad", "bad"),
        Err(ModelDraftError::InputTokens)
    );
    assert_eq!(
        validate_model_draft("qwen3", Some("provider-1"), "4096", "bad"),
        Err(ModelDraftError::OutputTokens)
    );
    assert_eq!(
        validate_model_draft("qwen3", Some("provider-1"), "", ""),
        Ok(("qwen3".to_string(), "provider-1".to_string(), 0, 0)),
        "空 Token 上限按 0（源 Number(\"\") || 0）"
    );
}

/// 源标题栏是「刷新模型 → 新建模型」；刷新重读 LLM 列表并清掉待确认删除。
#[test]
fn header_actions_has_refresh_then_create_and_reloads_llm() {
    let page = include_str!("../pages/models.rs");
    let header = function_source(page, "pub(crate) fn models_header_actions");
    let refresh = header
        .find("modelListRefresh")
        .expect("刷新按钮用源键 modelListRefresh");
    let create = header
        .find("modelFormCreate")
        .expect("新建按钮用源键 modelFormCreate");
    assert!(refresh < create, "刷新在新建左边，与源标题栏一致");
    for needle in [
        "refresh-models",
        "new-model",
        "reload_llm",
        "model_delete_pending = None",
        "open_model_create",
    ] {
        assert!(header.contains(needle), "header missing {needle}");
    }
}

/// 搜索栏照源 `ManagerSearch`：放大镜前缀、源占位符与 `匹配 m/n`；空态两句照源，
/// 表头用源键 `modelListProvider` / `modelListTokens`。
#[test]
fn search_bar_and_table_header_match_the_source() {
    let page = include_str!("../pages/models.rs");
    let body = function_source(page, "pub(crate) fn models_page");
    assert!(body.contains("modelListEmpty"));
    assert!(body.contains("managerSearchNoMatch"));
    assert!(body.contains("IconName::Search"));
    assert!(body.contains("managerSearchResult"));
    assert!(body.contains("\"{} {matched}/{total}\""));

    let tables = include_str!("../ui/tables.rs");
    let header = free_function_source(tables, "pub(crate) fn model_header");
    for key in [
        "modelListName",
        "modelListProvider",
        "modelListToolCalls",
        "modelListImageInput",
        "modelListThinking",
        "modelListTokens",
        "modelListActions",
    ] {
        assert!(
            header.contains(&format!("\"{key}\"")),
            "model_header missing {key}"
        );
    }
    assert!(!header.contains("\"menuProviders\""));
    assert!(!header.contains("\"modelListContext\""));

    let inputs = include_str!("../forms/mod.rs");
    assert!(inputs.contains("modelSearchPlaceholder"));
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("manager_search_inputs(window, cx, prefs.lang)"));
    }
}

/// 源行把协议画成 `provider_name` 后面的等宽小字；删除键是 `modelDelete`，
/// 桌面端在「编辑 / 删除」前多一枚只读「查看」（ADR-326）。
#[test]
fn rows_show_protocol_mono_and_use_source_delete_copy() {
    let page = include_str!("../pages/models.rs");
    let body = function_source(page, "pub(crate) fn models_page");
    assert!(body.contains("model.protocol"));
    assert!(body.contains("font_family(theme.mono_font_family.clone())"));
    assert!(body.contains("modelDelete"));
    assert!(body.contains("modelEdit"));
    assert!(body.contains("guiView"));
    assert!(body.contains("row_action_chip"));
    assert!(
        !body.contains("permissionRulesRemove"),
        "模型行删除应使用源键 modelDelete，不是通用的移除"
    );
}

/// 无 Provider 时：页面底部常驻源提示 + 「去 Provider 管理」按钮；点新建模型
/// 只报 `modelProviderRequired`，不打开空下拉表单（源 `openCreate` 的早退）。
#[test]
fn no_provider_state_blocks_create_and_offers_manage_button() {
    let page = include_str!("../pages/models.rs");
    let body = function_source(page, "pub(crate) fn models_page");
    for needle in [
        "modelProviderRequired",
        "modelManageProviders",
        "manage-model-providers",
        "navigate_to(Page::Providers)",
    ] {
        assert!(body.contains(needle), "models_page missing {needle}");
    }

    let modal = include_str!("../pages/models_modal.rs");
    let create = function_source(modal, "pub(crate) fn open_model_create");
    let guard = create
        .find("self.data.providers.is_empty()")
        .expect("无 Provider 早退");
    let open = create
        .find("self.model_form_open = true")
        .expect("有 Provider 才打开表单");
    assert!(guard < open, "无 Provider 必须在打开表单前返回");
    assert!(create.contains("modelProviderRequired"));
    assert!(create.contains("state.focus(window, cx)"));
}

/// 表单照源顺序与文案：名称 → 提供商（含说明）→ 三个复选框 → 两个 Token 字段 →
/// 错误 → 保存 / 取消；旧的自造标签与 chip 不再出现。
#[test]
fn form_matches_source_fields_checkboxes_and_token_limits() {
    let form = include_str!("../forms/models.rs");
    let form_fn = function_source(form, "pub(crate) fn model_form(");
    let name = form_fn.find("\"modelFormName\"").expect("名称标签");
    let provider = form_fn.find("\"modelFormProvider\"").expect("提供商标签");
    let hint = form_fn
        .find("\"modelFormProviderHint\"")
        .expect("提供商说明");
    let flags = form_fn.find("\"model-flag-tools\"").expect("能力复选框");
    let tokens = form_fn
        .find("\"model-input-tokens\"")
        .expect("输入 Token 字段");
    let error = form_fn.find("self.model_write_error").expect("表单内错误");
    let submit = form_fn.find("\"submit-model\"").expect("提交按钮");
    assert!(
        name < provider
            && provider < hint
            && hint < flags
            && flags < tokens
            && tokens < error
            && error < submit,
        "表单顺序应与源一致：名称 → 提供商 → 说明 → 能力 → Token → 错误 → 按钮"
    );

    for key in [
        "modelFormCreate",
        "modelFormEdit",
        "modelFormSave",
        "modelFormUpdate",
        "modelFormCancel",
        "modelFormName",
        "modelFormProvider",
        "modelFormProviderHint",
        "modelFormToolCalls",
        "modelFormImageInput",
        "modelFormThinking",
        "modelFormMaxInput",
        "modelFormMaxOutput",
        "modelFormTokensClear",
        "modelFormTokensDefaultHint",
    ] {
        assert!(
            form.contains(&format!("\"{key}\"")),
            "forms/models.rs missing {key}"
        );
    }
    for needle in [
        "Checkbox::new(id)",
        "accessibility_label(label)",
        "INPUT_TOKEN_PRESETS",
        "OUTPUT_TOKEN_PRESETS",
        "token_preset_active",
        "modelFormTokensClear",
        "tokens",
    ] {
        assert!(form.contains(needle), "forms/models.rs missing {needle}");
    }
    for stale in [
        "guiModelNameLongPlaceholder",
        "guiModelInputTokensPlaceholder",
        "guiModelOutputTokensPlaceholder",
        "guiModelNamePlaceholder",
        "\"guiCreate\"",
        "guiEditingName",
        "memoryNameRequired",
        "model-flag-{key}",
    ] {
        assert!(!form.contains(stale), "form still uses {stale}");
    }

    let inputs = include_str!("../forms/mod.rs");
    assert!(inputs.contains("modelFormNamePlaceholder"));
    assert!(inputs.contains("modelFormTokensDefault"));
    assert!(!inputs.contains("guiModelInputTokensPlaceholder"));
    assert!(!inputs.contains("guiModelOutputTokensPlaceholder"));
}

/// 名称框打开即聚焦（源 `autoFocus`），名称 / Token 框回车提交（源 `<form onSubmit>`），
/// Token 框只留数字；提交走纯函数校验并显示源必填文案。
#[test]
fn model_form_focuses_name_and_submits_on_enter_and_filters_tokens() {
    let modal = include_str!("../pages/models_modal.rs");
    for signature in [
        "pub(crate) fn open_model_create",
        "pub(crate) fn open_model_editor",
    ] {
        let body = function_source(modal, signature);
        assert!(
            body.contains("state.focus(window, cx)"),
            "{signature} must focus the name input"
        );
    }
    let submit = function_source(modal, "pub(crate) fn submit_model");
    for needle in [
        "validate_model_draft",
        "modelNameRequired",
        "modelProviderRequired",
        "max_input_tokens",
        "max_output_tokens",
    ] {
        assert!(submit.contains(needle), "submit_model missing {needle}");
    }
    assert!(!submit.contains("memoryNameRequired"));

    let form = include_str!("../forms/models.rs");
    for needle in [
        "InputEvent::PressEnter",
        "sanitize_token_input",
        "state.set_value(digits",
        "this.submit_model(cx)",
        "model_form_subscriptions",
    ] {
        assert!(form.contains(needle), "forms/models.rs missing {needle}");
    }
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("model_form_subscriptions(window, cx, &llm_form_inputs)"));
        assert!(source.contains("_model_form_subscriptions: model_form_subscriptions"));
    }
}

/// 本次用到的源语言键六份语言包都得有；`NGY_PAGE=models` 走查入口保持可达。
#[test]
fn model_copy_keys_exist_in_every_language_and_page_hook_works() {
    for lang in i18n::LOCALES {
        for key in [
            "modelListProvider",
            "modelListTokens",
            "modelFormName",
            "modelFormNamePlaceholder",
            "modelFormProvider",
            "modelFormProviderHint",
            "modelFormToolCalls",
            "modelFormImageInput",
            "modelFormThinking",
            "modelFormMaxInput",
            "modelFormMaxOutput",
            "modelFormTokensDefault",
            "modelFormTokensClear",
            "modelFormTokensDefaultHint",
            "modelFormSave",
            "modelFormUpdate",
            "modelFormEdit",
            "modelFormCreate",
            "modelProviderRequired",
            "modelManageProviders",
            "modelNameRequired",
            "modelDelete",
        ] {
            assert!(i18n::has_key(lang, key), "{} 缺模型页键 {key}", lang.code());
        }
    }
    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("\"models\" => Some(Page::Models)"));
}
