//! 任务台对照源 `TaskConsole` / `TaskDetailPage` 的收尾（ADR-355）。

use crate::*;

fn normalized(source: &str) -> String {
    source.replace("\r\n", "\n")
}

/// 从一个 `impl Shell` 方法签名切到它的收尾 `    }`。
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

#[test]
fn task_list_batch_delete_is_disabled_without_a_selection() {
    let title = include_str!("../pages/tasks/task_list_title.rs");
    let delete = title
        .split("Button::new(\"task-batch-delete\")")
        .nth(1)
        .and_then(|tail| tail.split(".into_any_element()").next())
        .expect("batch delete button");
    assert!(
        delete.contains(".disabled(self.selected_task_ids.is_empty())"),
        "批量删除按钮在未勾选时必须禁用，与源 disabled={{selectedCount === 0}} 一致"
    );
    let actions = include_str!("../pages/tasks/actions.rs");
    assert!(actions.contains("if !self.selected_task_ids.is_empty() {"));
}

#[test]
fn composer_send_gate_matches_source_limit_and_shortcut() {
    use crate::pages::tasks::composer::composer_prompt_state;

    let blank = composer_prompt_state(" \n\t ");
    assert!(blank.send_disabled);
    assert!(!blank.too_long);
    assert_eq!(blank.chars, 4);

    let limit = agent_rs::history::MAX_MESSAGE_CHARS;
    let at_limit = composer_prompt_state(&"a".repeat(limit));
    assert!(!at_limit.too_long);
    assert!(!at_limit.send_disabled);
    assert_eq!(at_limit.chars, limit);

    let over = composer_prompt_state(&"a".repeat(limit + 1));
    assert!(over.too_long);
    assert!(over.send_disabled);
    assert_eq!(over.chars, limit + 1);

    let composer = include_str!("../pages/tasks/composer.rs");
    for needle in [
        "composer_prompt_state(&self.composer_prompt(cx).0)",
        ".disabled(disabled)",
        "taskFormQueryTooLong",
        "agent_rs::history::MAX_MESSAGE_CHARS",
        "header_right = header_right.child(self.permission_dropdown(weak.clone()));",
        ".child(self.agent_dropdown(weak.clone()))",
    ] {
        assert!(composer.contains(needle), "composer.rs missing {needle}");
    }
    let runtime = include_str!("../pages/tasks/runtime.rs");
    assert!(runtime.contains("composer_prompt_state(&query).send_disabled"));

    let mention = include_str!("../pages/tasks/composer_mention.rs");
    for needle in [
        "pub(crate) fn handle_composer_key",
        "modifiers.control || modifiers.platform",
        "self.send_composer(window, cx);",
    ] {
        assert!(
            mention.contains(needle),
            "composer_mention.rs missing {needle}"
        );
    }
    for construct in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(
            construct.contains("this.handle_composer_key(&event.keystroke, window, cx)"),
            "两个构造入口都要把 Ctrl/Cmd+Enter 交给输入区"
        );
    }
}

#[test]
fn agent_picker_uses_translated_names_and_offers_create_agent() {
    let pickers = include_str!("../pages/tasks/composer_pickers.rs");
    let agent = function_source(pickers, "pub(crate) fn agent_dropdown(");
    for needle in [
        "agent_display_name(agent, lang)",
        "agent_icon_name(agent_icon_key(agent))",
        "agentCreateOption",
        "navigate_to(Page::Agents)",
        "open_agent_create(window, cx)",
    ] {
        assert!(agent.contains(needle), "agent_dropdown missing {needle}");
    }
    let effective = function_source(pickers, "fn effective_agent_name(");
    assert!(
        effective.contains("agent_display_name(agent, self.lang)"),
        "收起按钮里的内置智能体也要走译名"
    );
}

#[test]
fn event_log_empty_state_and_footer_match_source() {
    for source in [
        include_str!("../pages/tasks/events.rs"),
        include_str!("../task_window.rs"),
    ] {
        assert!(source.contains("taskEventsNoRecords"));
        assert!(!source.contains("guiRoundNoEvents"));
    }
    let toolbar = include_str!("../pages/tasks/event_toolbar.rs");
    let footer = function_source(toolbar, "pub(crate) fn event_log_footer(");
    for needle in [
        "events-load-more",
        ".disabled(!has_more)",
        "eventsNoMore",
        "eventsLoadMore",
    ] {
        assert!(footer.contains(needle), "event_log_footer missing {needle}");
    }
}

#[test]
fn friendly_event_shows_source_empty_details_and_empty_scalar() {
    use crate::events::{FriendlyEvent, Section, SectionKind, Tone, build_friendly_event};
    use crate::pages::tasks::event_detail_render::friendly_has_body;

    let view = build_friendly_event(
        "generic",
        "Generic",
        &serde_json::json!({"description": ""}),
        Lang::En,
    );
    assert_eq!(view.fields.len(), 1);
    assert_eq!(view.fields[0].value, "—");

    let empty = FriendlyEvent {
        tone: Tone::Info,
        headline: "Headline".to_string(),
        fields: Vec::new(),
        sections: Vec::new(),
        empty_text: "This record has no details to show.".to_string(),
    };
    assert!(!friendly_has_body(&empty));

    let thinking = FriendlyEvent {
        sections: vec![Section {
            kind: SectionKind::Thinking,
            title: "Thinking".to_string(),
            text: "trace".to_string(),
            mono: false,
            meta: String::new(),
            rows: Vec::new(),
            items: Vec::new(),
        }],
        ..empty.clone()
    };
    assert!(
        !friendly_has_body(&thinking),
        "友好展示过滤深度思考；只剩思考时仍应显示 noDetails"
    );

    let text = FriendlyEvent {
        sections: vec![Section {
            kind: SectionKind::Text,
            title: "Result".to_string(),
            text: "done".to_string(),
            mono: false,
            meta: String::new(),
            rows: Vec::new(),
            items: Vec::new(),
        }],
        ..empty
    };
    assert!(friendly_has_body(&text));

    let render = include_str!("../pages/tasks/event_detail_render.rs");
    assert!(render.contains("friendly_has_body(view)"));
    assert!(render.contains("view.empty_text"));
}

#[test]
fn event_fullscreen_header_keeps_category_and_time() {
    let detail = include_str!("../pages/tasks/event_detail.rs");
    let header = function_source(detail, "pub(crate) fn event_fullscreen_modal(");
    for needle in [
        "event_category_badge(theme, &event.category)",
        "clock_of(&event.timestamp)",
        "event-fullscreen-close",
    ] {
        assert!(
            header.contains(needle),
            "event fullscreen header missing {needle}"
        );
    }
}

fn task_row(task_id: &str, session_id: Option<&str>, created_at: &str) -> dao_rs::Task {
    dao_rs::Task {
        task_id: task_id.to_string(),
        query: format!("query {task_id}"),
        name: String::new(),
        status: "completed".to_string(),
        provider: "provider".to_string(),
        created_at: created_at.to_string(),
        updated_at: created_at.to_string(),
        session_id: session_id.map(str::to_string),
        model_id: None,
        agent_id: "build".to_string(),
        model_name: None,
        result: String::new(),
        event_count: 0,
    }
}

#[test]
fn session_selection_and_refresh_fall_back_to_latest_task_and_follow_page() {
    use crate::pages::tasks::{latest_task_id, page_of_task};

    let tasks = vec![
        task_row("t-old", Some("s1"), "2026-01-01T00:00:00"),
        task_row("other", Some("s2"), "2026-01-02T00:00:00"),
        task_row("t-new", Some("s1"), "2026-01-03T00:00:00"),
    ];
    assert_eq!(latest_task_id(&tasks, Some("s1")), Some("t-new"));
    assert_eq!(latest_task_id(&tasks, Some("missing")), None);
    assert_eq!(latest_task_id(&tasks, None), None);

    let ordered: Vec<&dao_rs::Task> = tasks.iter().collect();
    assert_eq!(page_of_task(&ordered, "t-old", 12), Some(1));
    assert_eq!(page_of_task(&ordered, "missing", 12), None);
    let many: Vec<dao_rs::Task> = (0..13)
        .map(|index| task_row(&format!("t{index}"), Some("s1"), "2026-01-01"))
        .collect();
    let many_refs: Vec<&dao_rs::Task> = many.iter().collect();
    assert_eq!(page_of_task(&many_refs, "t12", 12), Some(2));

    let actions = include_str!("../pages/tasks/actions.rs");
    assert!(actions.contains("self.select_latest_task_for_session();"));
    assert!(actions.contains("self.follow_selected_task_page();"));
    let selection = include_str!("../shell/selection.rs");
    assert!(selection.contains("self.follow_selected_task_page();"));
    let construct = include_str!("../shell/construct.rs");
    assert!(
        construct.contains("shell.select_latest_task_for_session();"),
        "启动后的默认会话也要选中最新任务"
    );
    let open_workspace = function_source(selection, "pub(crate) fn open_workspace(");
    assert!(open_workspace.contains("self.select_latest_task_for_session();"));
}

#[test]
fn task_search_and_pager_match_source_controls() {
    let forms = include_str!("../forms/mod.rs");
    let search = function_source(forms, "pub(crate) fn task_search_input(");
    assert!(search.contains("matches!(event, InputEvent::Change)"));
    assert!(search.contains("this.task_search_query = search.read(cx).value().to_string();"));
    assert!(search.contains("this.follow_selected_task_page();"));

    let list = include_str!("../pages/tasks/task_list.rs");
    assert!(list.contains("IconName::Search"));
    assert!(list.contains("task_pager("));
    let pager = include_str!("../ui/pager.rs");
    for needle in ["taskListPrev", "taskListPage", "taskListNext"] {
        assert!(pager.contains(needle), "task pager missing {needle}");
    }
}

#[test]
fn task_row_shows_query_tooltip_agent_icon_and_copy_feedback() {
    let list = include_str!("../pages/tasks/task_list.rs");
    for needle in [
        "task-title-",
        ".tooltip(move |window, cx|",
        "agent_icon(agent_icon_key, 12., theme.muted_foreground)",
        "taskCopyPromptDone",
        ".disabled(copy_disabled)",
    ] {
        assert!(list.contains(needle), "task row missing {needle}");
    }
    assert!(
        !list.contains(".separator()"),
        "源 TaskRowActions 六项之间没有分隔线"
    );
    let actions = include_str!("../pages/tasks/actions.rs");
    let copy = function_source(actions, "pub(crate) fn copy_task_prompt(");
    assert!(copy.contains("from_millis(1600)"));
    assert!(copy.contains("self.task_copy_feedback = Some(task_id.to_string());"));
}

#[test]
fn friendly_headline_uses_foreground_and_tone_only_on_border() {
    let render = include_str!("../pages/tasks/event_detail_render.rs");
    let body = function_source(render, "pub(crate) fn render_friendly_with(");
    assert!(body.contains(".text_color(theme.foreground)"));
    for forbidden in [
        ".text_color(theme.success)",
        ".text_color(theme.yellow)",
        ".text_color(theme.red)",
    ] {
        assert!(
            !body.contains(forbidden),
            "填色 token 不能当友好展示标题字色：{forbidden}"
        );
    }
    assert!(body.contains("Tone::Success => theme.success"));
    assert!(body.contains(".border_l_2()"));
}

#[test]
fn skill_picker_has_search_description_import_and_source_toolbar_order() {
    let pickers = include_str!("../pages/tasks/composer_pickers.rs");
    let skills = function_source(pickers, "pub(crate) fn skills_button(");
    for needle in [
        "Popover::new(\"composer-skills-picker\")",
        "Input::new(&input)",
        "skillPickerEmpty",
        "skillImport",
        "skill_label(&skill)",
        "skill.description",
        "to_uppercase()",
        "this.open_skill_add(window, cx)",
    ] {
        assert!(skills.contains(needle), "skills_button missing {needle}");
    }
    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("skillSearchPlaceholder"));
    let composer = include_str!("../pages/tasks/composer.rs");
    let body = function_source(composer, "pub(crate) fn composer(");
    let agent = body.find("self.agent_dropdown(").expect("agent picker");
    let model = body.find("self.model_dropdown(").expect("model picker");
    let skill = body.find("self.skills_button(").expect("skill picker");
    let attach = body.find("self.attach_button(").expect("attach button");
    assert!(
        agent < model && model < skill && skill < attach,
        "工具栏顺序应为智能体 → 模型 → 技能 → 桌面附件"
    );
    for lang in [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ] {
        assert!(crate::i18n::has_key(lang, "skillSearchPlaceholder"));
        assert!(crate::i18n::has_key(lang, "skillImport"));
    }
}

#[test]
fn todo_panel_persists_fold_and_carries_source_a11y() {
    let closed = UiPrefs {
        todo_panel_open: false,
        ..UiPrefs::fallback()
    };
    let text = ui_prefs_state(&closed);
    assert!(text.contains("\"todoPanelOpen\":false"), "{text:?}");
    assert!(!ui_prefs_from_state(&text).todo_panel_open);
    assert!(ui_prefs_from_state(r#"{"theme":"dark"}"#).todo_panel_open);
    assert!(UiPrefs::fallback().todo_panel_open);

    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("shell.task_pane.todo_panel_open = prefs.todo_panel_open;"));
    let panels = include_str!("../pages/tasks/panels.rs");
    let todo = function_source(panels, "pub(crate) fn todo_panel(");
    for needle in [
        ".aria_label(tr(lang, \"todoPanelTitle\"))",
        ".aria_expanded(open)",
        "detailSectionCollapse",
        "detailSectionExpand",
        ".tab_index(0)",
        "save_ui_prefs(&this.ui_prefs())",
        "todoStatusCompleted",
        "todo-item-",
    ] {
        assert!(todo.contains(needle), "todo_panel missing {needle}");
    }
    let board = function_source(panels, "pub(crate) fn task_board_panel(");
    for needle in [
        ".aria_label(tr(lang, \"taskBoardTitle\"))",
        "taskBoardHint",
        "board-item-",
        "tip.push_str(status_label)",
    ] {
        assert!(board.contains(needle), "task_board_panel missing {needle}");
    }
}

#[test]
fn task_detail_shows_agent_icon_and_event_count_fallback() {
    let detail = include_str!("../pages/tasks/detail.rs");
    let body = function_source(detail, "pub(crate) fn task_detail_body(");
    assert!(body.contains("task_agent_icon_key(self, task)"));
    assert!(body.contains("agent_icon("));
    assert!(body.contains("self.events_total as i64"));
}

#[test]
fn fullscreen_layers_close_on_escape_and_empty_results_are_disabled() {
    let detail = include_str!("../pages/tasks/event_detail.rs");
    let event_overlay = function_source(detail, "pub(crate) fn event_fullscreen_modal(");
    for needle in [
        "focus_trap(\"event-fullscreen\", &self.overlay_focus)",
        "eq_ignore_ascii_case(\"escape\")",
        "this.close_event_fullscreen();",
    ] {
        assert!(
            event_overlay.contains(needle),
            "event fullscreen missing {needle}"
        );
    }
    let result = include_str!("../pages/tasks/result.rs");
    let result_overlay = function_source(result, "pub(crate) fn task_result_fullscreen_modal(");
    for needle in [
        "focus_trap(\"task-result-fullscreen\", &self.overlay_focus)",
        "eq_ignore_ascii_case(\"escape\")",
        "this.close_task_result_fullscreen();",
    ] {
        assert!(
            result_overlay.contains(needle),
            "result fullscreen missing {needle}"
        );
    }
    let panel = result
        .split("pub(crate) fn task_result_fullscreen_modal(")
        .next()
        .unwrap();
    assert!(panel.contains(".disabled(true)"));
    assert!(!panel.contains(".opacity(0.4)"));

    let events = include_str!("../pages/tasks/events.rs");
    let panel_overlay = function_source(events, "pub(crate) fn task_panel_fullscreen_modal(");
    for needle in [
        "focus_trap(\"task-panel-fullscreen\", &self.overlay_focus)",
        "eq_ignore_ascii_case(\"escape\")",
        "this.close_task_panel_fullscreen();",
    ] {
        assert!(
            panel_overlay.contains(needle),
            "task panel fullscreen missing {needle}"
        );
    }
    let card = events
        .split("pub(crate) fn event_card(")
        .nth(1)
        .and_then(|tail| tail.split("fn event_card_buttons").next())
        .expect("event_card");
    assert!(
        card.contains("self.event_card_buttons(weak.clone(), event_id.clone(), open)"),
        "全屏入口要在折叠状态下也留在标题行"
    );
    let buttons = events
        .split("fn event_card_buttons(")
        .nth(1)
        .expect("event_card_buttons");
    assert!(buttons.contains("include_window"));

    let toolbar = include_str!("../pages/tasks/event_toolbar.rs");
    let menu = function_source(toolbar, "fn event_category_menu(");
    assert!(menu.contains(".disabled(selected.is_empty())"));
}

#[test]
fn permission_and_question_prompts_match_source_details() {
    use crate::pages::tasks::prompt_parts::{permission_scope_offered, prompt_target};

    assert!(permission_scope_offered(&[], "session"));
    assert!(permission_scope_offered(&[], "always"));
    assert!(!permission_scope_offered(&["once".to_string()], "session"));
    assert!(permission_scope_offered(
        &["once".to_string(), "session".to_string()],
        "session"
    ));
    let _ = prompt_target(&Theme::default(), "E:/tmp/file.txt");

    let prompt = include_str!("../pages/tasks/prompt.rs");
    assert!(prompt.contains("permission_scope_offered(&request.scopes, \"session\")"));
    assert!(prompt.contains("permission_scope_offered(&request.scopes, \"always\")"));
    assert!(prompt.contains("prompt_target(theme, &request.target)"));
    assert!(prompt.contains("font_weight(FontWeight::SEMIBOLD)"));
    assert!(prompt.contains("prompt.notes.get(&question.id)"));
    assert!(!prompt.contains("other_header"));

    let parts = include_str!("../pages/tasks/prompt_parts.rs");
    let target = function_source(parts, "pub(crate) fn prompt_target(");
    assert!(target.contains("theme.mono_font_family.clone()"));
    assert!(target.contains("theme.primary"));
    assert!(!target.contains("bg(theme.muted)"));

    let layout = include_str!("../layout.rs");
    assert!(layout.contains("TASK_PROMPT_WIDTH: f32 = 920."));
    assert!(layout.contains("EVENT_CLEAN_WIDTH: f32 = 920."));
    let event_text = include_str!("../pages/tasks/event_text.rs");
    assert!(event_text.contains("EVENT_CLEAN_WIDTH"));
}
