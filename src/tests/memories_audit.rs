//! 记忆页对照源 `MemoryManager.jsx` 的收尾（ADR-348）。

use crate::forms::memory::{MemoryDraftError, memory_kind_or_default, normalize_memory_draft};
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

/// 源 `submit` 先 trim，再按名称 → 正文的顺序报必填；描述可以空。
#[test]
fn draft_normalization_trims_and_checks_name_before_body() {
    assert_eq!(
        normalize_memory_draft("  alpha  ", "  desc  ", "  body  "),
        Ok(("alpha".into(), "desc".into(), "body".into()))
    );
    assert_eq!(
        normalize_memory_draft("   ", "desc", "body"),
        Err(MemoryDraftError::NameRequired)
    );
    assert_eq!(
        normalize_memory_draft("alpha", "desc", "   "),
        Err(MemoryDraftError::BodyRequired)
    );
    assert_eq!(
        normalize_memory_draft("alpha", "   ", "body"),
        Ok(("alpha".into(), "".into(), "body".into()))
    );
    assert_eq!(memory_kind_or_default(""), "user");
    assert_eq!(memory_kind_or_default("project"), "project");
}

/// 源标题栏是「刷新记忆 → 新建记忆」；桌面端在两者之间多一枚「记忆设置」
/// （ADR-084），刷新必须仍在最左。
#[test]
fn header_actions_has_refresh_config_then_new() {
    let page = include_str!("../pages/memories.rs");
    let header = function_source(page, "pub(crate) fn memories_header_actions");
    let refresh = header
        .find("memoryListRefresh")
        .expect("刷新按钮用源键 memoryListRefresh");
    let config = header
        .find("\"memoryConfigTitle\"")
        .expect("设置按钮用 memoryConfigTitle");
    let new = header
        .find("\"memoryNew\"")
        .expect("新建按钮用源键 memoryNew");
    assert!(refresh < config && config < new);
    for needle in [
        "refresh-memories",
        "memory-config",
        "new-memory",
        "reload_memories",
        "sync_memory_config_editor",
    ] {
        assert!(header.contains(needle), "header missing {needle}");
    }
}

/// 源搜索栏只有范围下拉与带放大镜的输入框，没有匹配计数；桌面端保留
/// `guiMemoryNoMatchFor` 作为有意的空态偏离（ADR-026）。
#[test]
fn search_bar_matches_source_without_count() {
    let page = include_str!("../pages/memories.rs");
    let body = function_source(page, "pub(crate) fn memories_page");
    assert!(body.contains("IconName::Search"));
    assert!(!body.contains("format!(\"{} / {}\")"));
    assert!(!body.contains("visible.len(), self.data.memories.len()"));
    assert!(body.contains("guiMemoryNoMatchFor"));
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("memorySearchPlaceholder"));
        assert!(source.contains("memory_submit_on_enter"));
        assert!(source.contains("_memory_name_input_subscription"));
        assert!(source.contains("_memory_description_input_subscription"));
    }
}

/// 表单字段顺序、标签、占位符与错误位置照源；类型用桌面下拉，保存 / 取消用
/// 源键，错误在模态表单内可见。
#[test]
fn form_matches_source_fields_and_shows_errors_in_place() {
    let form = include_str!("../forms/memory.rs");
    let form_fn = function_source(form, "pub(crate) fn memory_form");
    let name = form_fn.find("memory_name_input").expect("name field");
    let kind = form_fn.find("\"memory-kind\"").expect("type dropdown");
    let description = form_fn
        .find("memory_description_input")
        .expect("description field");
    let body = form_fn.find("memory_body_input").expect("body field");
    assert!(
        name < kind && kind < description && description < body,
        "字段顺序应与源一致：名称 → 类型 → 描述 → 正文"
    );
    for needle in [
        "memoryName",
        "memoryType",
        "memoryDescription",
        "memoryBody",
        "memorySave",
        "memoryCancel",
        "memoryEdit",
        "memoryNew",
        "memoryNameRequired",
        "memoryBodyRequired",
        "self.memory_write_error",
    ] {
        assert!(form.contains(needle), "forms/memory.rs missing {needle}");
    }
    for stale in [
        "guiMemoryNameLongPlaceholder",
        "guiMemoryDescriptionShortPlaceholder",
        "guiMemoryBodyLongPlaceholder",
        "memory_kind_row",
    ] {
        assert!(!form_fn.contains(stale), "form still uses {stale}");
    }
    assert!(form_fn.contains("dropdown_button("));
    assert!(form_fn.contains("self.memory_write_error"));
}

/// 配置表单照源使用三个设置项、保存 / 已保存 / 来源文案，并在保存后把重读值
/// 同步回输入框；桌面端保留 chip 与模态层（ADR-084）。
#[test]
fn config_form_matches_source_and_syncs_reloaded_values() {
    let config = include_str!("../forms/memory_config.rs");
    for needle in [
        "memoryEnabled",
        "memoryAutoExtract",
        "memoryMaxPromptChars",
        "memoryConfigSave",
        "memoryConfigSaved",
        "memoryConfigSource",
        "sync_memory_config_editor",
        "memory_config_saved",
    ] {
        assert!(
            config.contains(needle),
            "forms/memory_config.rs missing {needle}"
        );
    }
    assert!(config.contains("set_value"));
    assert!(!config.contains("fact("));
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("memory_config_saved: false"));
    }
}

/// 列表底部的 `memoryHint`、批量栏与行操作使用源语言键；批量确认用源的
/// `memoryDeleteManyConfirm` 并替换 `{count}`。
#[test]
fn list_hint_batch_bar_and_actions_use_source_copy() {
    let page = include_str!("../pages/memories.rs");
    let body = function_source(page, "pub(crate) fn memories_page");
    for needle in [
        "memoryHint",
        "memorySelectedCount",
        "memoryDeleteSelected",
        "memoryEditAction",
        "modelDelete",
        "replace_count",
        "font_family(theme.mono_font_family.clone())",
        "items_center()",
        "flex_shrink_0()",
    ] {
        assert!(body.contains(needle), "memories.rs missing {needle}");
    }
    assert!(!body.contains("guiDeleteSelected"));

    let modal = include_str!("../pages/memories_modal.rs");
    assert!(modal.contains("memoryDeleteManyConfirm"));
    assert!(modal.contains("replace_count"));
    assert!(modal.contains("memoryCancel"));
    assert!(modal.contains("view_time(&memory.updated_at)"));
    assert!(modal.contains("view_time(&memory.created_at)"));
}

#[test]
fn count_placeholder_is_replaced_everywhere() {
    assert_eq!(replace_count("已选 {count} 条", 3), "已选 3 条");
    assert_eq!(
        replace_count("确定删除选中的 {count} 条记忆？", 12),
        "确定删除选中的 12 条记忆？"
    );
    assert_eq!(replace_count("no placeholder", 2), "no placeholder");
}

#[test]
fn ngy_page_hook_reaches_the_memories_page() {
    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("\"memories\" => Some(Page::Memories)"));
}
