//! 记忆查看层与 `Recalled memories` 记忆入口（ADR-321）。

use crate::events::{
    SectionKind, build_friendly_event, field_label, is_recalled_memories_event,
    recalled_memory_names,
};
use crate::i18n::Lang;
use crate::pages::tasks::event_detail_render::{
    RECALLED_MEMORY_PREVIEW_LINES, recalled_memory_rows,
};
use dao_rs::Memory;
use serde_json::json;

fn memory(id: &str, name: &str) -> Memory {
    Memory {
        memory_id: id.to_string(),
        name: name.to_string(),
        kind: "project".to_string(),
        description: "desc".to_string(),
        body: "body".to_string(),
        source_task_id: String::new(),
        created_at: "2026-01-01T00:00:00+00:00".to_string(),
        updated_at: "2026-01-01T00:00:00+00:00".to_string(),
    }
}

fn between<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    source
        .split(start)
        .nth(1)
        .and_then(|tail| tail.split(end).next())
        .unwrap_or_else(|| panic!("找不到 {start} .. {end}"))
}

#[test]
fn recalled_memories_event_is_recognized_by_category_and_title() {
    assert!(is_recalled_memories_event("debug", "Recalled memories"));
    assert!(is_recalled_memories_event("DEBUG", "  recalled memories  "));
    assert!(!is_recalled_memories_event("debug", "Recalled memory"));
    assert!(!is_recalled_memories_event(
        "llm_response",
        "Recalled memories"
    ));
}

#[test]
fn recalled_memory_names_reads_only_string_lists() {
    assert_eq!(
        recalled_memory_names(&json!({"count": 2, "names": ["a", "b"]})),
        Some(vec!["a".to_string(), "b".to_string()])
    );
    assert_eq!(
        recalled_memory_names(&json!({"count": 0, "names": []})),
        None
    );
    assert_eq!(recalled_memory_names(&json!({"names": ["a", 1]})), None);
    assert_eq!(recalled_memory_names(&json!({"count": 2})), None);
}

#[test]
fn recalled_memories_friendly_view_keeps_count_and_names() {
    let names: Vec<String> = (0..25).map(|index| format!("note-{index}")).collect();
    let view = build_friendly_event(
        "debug",
        "Recalled memories",
        &json!({"count": names.len(), "names": names}),
        Lang::ZhCn,
    );
    assert_eq!(view.headline, "Recalled memories");
    assert!(
        view.fields
            .iter()
            .any(|field| field.label == "Count" && field.value == "25")
    );
    let section = view
        .sections
        .iter()
        .find(|section| section.kind == SectionKind::Text)
        .expect("长名字列表仍落在分区里");
    assert_eq!(section.title, field_label(Lang::ZhCn, "names"));
    assert_eq!(section.text, names.join("\n"));

    // 短列表仍按源逻辑落在字段表里；UI 用同一份 recalled names 把它画成可点击项。
    let short = build_friendly_event(
        "debug",
        "Recalled memories",
        &json!({"count": 2, "names": ["a", "b"]}),
        Lang::ZhCn,
    );
    let names_field = short
        .fields
        .iter()
        .find(|field| field.label == field_label(Lang::ZhCn, "names"))
        .expect("短名字列表仍是字段");
    assert_eq!(names_field.value, "a、b");
}

#[test]
fn recalled_memory_preview_keeps_ten_rows_until_expanded() {
    let names: Vec<String> = (0..25).map(|index| format!("note-{index}")).collect();
    assert_eq!(
        recalled_memory_rows(&names, false),
        &names[..RECALLED_MEMORY_PREVIEW_LINES]
    );
    assert_eq!(recalled_memory_rows(&names, true), names.as_slice());
    assert_eq!(recalled_memory_rows(&names[..3], false), &names[..3]);
}

#[test]
fn memory_lookup_by_name_uses_the_loaded_library() {
    let memories = vec![memory("m1", "alpha"), memory("m2", "beta")];
    assert_eq!(
        crate::forms::memory::memory_id_by_name(&memories, "beta"),
        Some("m2".to_string())
    );
    assert_eq!(
        crate::forms::memory::memory_id_by_name(&memories, "gone"),
        None
    );
}

#[test]
fn memory_form_orders_fields_like_the_source() {
    let source = include_str!("../forms/memory.rs");
    let form = between(
        source,
        "pub(crate) fn memory_form(",
        "pub(crate) fn reload_memories(",
    );
    let name = form.find("memory_name_input").expect("name field");
    let kind = form.find("\"memory-kind\"").expect("type dropdown");
    let description = form
        .find("memory_description_input")
        .expect("description field");
    let body = form.find("memory_body_input").expect("body field");
    assert!(
        name < kind && kind < description && description < body,
        "字段顺序应与源一致：名称 → 类型 → 描述 → 正文"
    );
    for label in [
        "memoryName",
        "memoryType",
        "memoryDescription",
        "memoryBody",
    ] {
        assert!(form.contains(label), "form missing label {label}");
    }
    assert!(
        !between(form, "memoryName", "memoryType").contains("h_flex()"),
        "名称独占一行，不能与类型或描述并排"
    );
}

#[test]
fn memory_view_modal_and_recalled_memory_links_are_wired() {
    let memories_page = include_str!("../pages/memories.rs");
    assert!(memories_page.contains("open_memory_view("));
    assert!(
        !memories_page.contains("this.open_memory ="),
        "记忆页不再就地展开正文"
    );

    let modal = include_str!("../pages/memories_modal.rs");
    for needle in [
        "pub(crate) fn memory_view_modal",
        "memoryViewTitle",
        "memoryBody",
        "guiOpenSourceTask",
        "guiTaskLabel",
        "close_memory_view",
    ] {
        assert!(modal.contains(needle), "memories_modal.rs missing {needle}");
    }

    let render = include_str!("../shell/render.rs");
    let event_fullscreen = render
        .find("self.event_fullscreen_modal(cx)")
        .expect("event fullscreen");
    let memory_view = render
        .find("self.memory_view_modal(cx)")
        .expect("memory view modal");
    assert!(
        memory_view > event_fullscreen,
        "记忆查看层要挂在事件全屏之后，才能盖住全屏日志"
    );

    let event_detail = include_str!("../pages/tasks/event_detail.rs");
    for needle in [
        "is_recalled_memories_event",
        "recalled_memory_names",
        "recalled_memory_names: recalled.as_deref()",
    ] {
        assert!(
            event_detail.contains(needle),
            "event_detail.rs missing {needle}"
        );
    }
    let event_render = include_str!("../pages/tasks/event_detail_render.rs");
    for needle in [
        "recalled_memory_rows",
        "render_memory_names_block",
        "render_memory_name_links",
        "open_memory_view_by_name",
    ] {
        assert!(
            event_render.contains(needle),
            "event_detail_render.rs missing {needle}"
        );
    }
    let event_text = include_str!("../pages/tasks/event_text.rs");
    assert!(event_text.contains("recalled_memory_names: Option<&'a [String]>"));

    let forms = include_str!("../forms/memory.rs");
    for needle in [
        "pub(crate) fn open_memory_view(",
        "pub(crate) fn open_memory_view_by_name(",
        "pub(crate) fn close_memory_view(",
        "memory_id_by_name",
    ] {
        assert!(forms.contains(needle), "forms/memory.rs missing {needle}");
    }
    for (start, end) in [
        (
            "pub(crate) fn open_memory_create(",
            "pub(crate) fn open_memory_editor(",
        ),
        (
            "pub(crate) fn open_memory_editor(",
            "pub(crate) fn submit_memory(",
        ),
        (
            "pub(crate) fn open_memory_delete(",
            "pub(crate) fn cancel_memory_delete(",
        ),
        (
            "pub(crate) fn open_memory_batch_delete(",
            "pub(crate) fn open_memory_view(",
        ),
    ] {
        assert!(
            between(forms, start, end).contains("self.open_memory = None;"),
            "{start} 应清掉已开的查看层"
        );
    }
    let config_forms = include_str!("../forms/memory_config.rs");
    assert!(
        between(
            config_forms,
            "pub(crate) fn open_memory_config(",
            "pub(crate) fn cancel_memory_config("
        )
        .contains("self.open_memory = None;"),
        "打开记忆设置应清掉查看层"
    );

    let doc_preview = include_str!("../pages/code/doc_preview.rs");
    assert!(doc_preview.contains("|| self.open_memory.is_some()"));
}
