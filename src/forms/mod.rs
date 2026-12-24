//! The write forms' shared parts: the draft each one is editing, its inputs,
//! and the choice rows the four chips are drawn from.
//!
//! A form's draft is state on `Shell`, so it is built here and read by the
//! page. `Unset` versus `Value(None)` versus `Value("")` is the distinction
//! this file's patchers exist to keep straight (ADR-029/030).

pub(crate) mod agent;
pub(crate) mod agent_items;
mod deny;
mod deny_choices;
pub(crate) mod mcp;
pub(crate) mod memory;
pub(crate) mod memory_config;
pub(crate) mod models;
pub(crate) mod permission;
pub(crate) mod providers;
pub(crate) mod schedule;
pub(crate) mod schedule_cron;
pub(crate) mod schedule_submit;
pub(crate) mod workspace;

pub(crate) use agent_items::*;
pub(crate) use deny::{deny_form_subscriptions, initial_deny_args};
pub(crate) use mcp::mcp_submit_on_enter;
pub(crate) use models::model_form_subscriptions;
pub(crate) use permission::permission_form_subscriptions;
pub(crate) use providers::provider_form_subscriptions;

// The blacklist's pickers are read by its own form and by the tests that compare
// them to the source's three expressions; outside those, nothing needs them.
#[cfg_attr(not(test), allow(unused_imports))]
pub(crate) use deny_choices::*;
pub(crate) use schedule::*;
pub(crate) use schedule_cron::*;

use std::rc::Rc;

use crate::*;

/// The four text fields the new-schedule form collects.
///
/// `prompt` is a `TextareaState`: a scheduled prompt is a paragraph, and a
/// single-line field would hide everything after the first screenful. `cron` is
/// the periodic expression; `once_at` is the local `YYYY-MM-DD HH:MM` time used
/// only when "one-shot" is selected, so the crontab editor can stay hidden there.
pub(crate) struct ScheduleInputs {
    pub(crate) name: Entity<InputState>,
    pub(crate) cron: Entity<InputState>,
    pub(crate) once_at: Entity<InputState>,
    pub(crate) prompt: Entity<TextareaState>,
}

pub(crate) fn schedule_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> ScheduleInputs {
    let name = cx
        .new(|cx| InputState::new(window, cx).placeholder(tr(lang, "guiScheduleNamePlaceholder")));
    let cron = cx.new(|cx| InputState::new(window, cx).placeholder(DEFAULT_CRON));
    let once_at =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "guiOnceAtPlaceholder")));
    let prompt = cx.new(|cx| {
        TextareaState::new(window, cx).placeholder(tr(lang, "guiSchedulePromptPlaceholder"))
    });
    ScheduleInputs {
        name,
        cron,
        once_at,
        prompt,
    }
}

/// The note form's three text fields, one per column a person writes.
///
/// The name is a `InputState` and not a slug preview: the route is what slugs it, and
/// showing a normalised copy would let the operator believe an invalid name was fine.
pub(crate) fn memory_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (
    Entity<InputState>,
    Entity<InputState>,
    Entity<TextareaState>,
) {
    let name =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "memoryNamePlaceholder")));
    let description = cx.new(|cx| {
        InputState::new(window, cx).placeholder(tr(lang, "memoryDescriptionPlaceholder"))
    });
    let body =
        cx.new(|cx| TextareaState::new(window, cx).placeholder(tr(lang, "memoryBodyPlaceholder")));
    (name, description, body)
}

/// 记忆表单的名称 / 描述框里按回车提交（源 `MemoryManager.jsx` 的 `<form onSubmit>`）。
///
/// 正文是 `<textarea>`，回车仍换行；这里只订两个单行框。
pub(crate) fn memory_submit_on_enter(
    window: &mut Window,
    cx: &mut Context<Shell>,
    input: &Entity<InputState>,
) -> Subscription {
    let weak = cx.weak_entity();
    window.subscribe(input, cx, move |_, event: &InputEvent, _window, app| {
        if !matches!(event, InputEvent::PressEnter { .. }) {
            return;
        }
        let Some(shell) = weak.upgrade() else {
            return;
        };
        shell.update(app, |this, cx| {
            if this.memory_form_open {
                this.submit_memory(cx);
                cx.notify();
            }
        });
    })
}

/// The agent editor's three text fields.
///
/// The icon is not a text input: the source editor is a row of icon buttons
/// (`AGENT_ICON_KEYS` in `agentIcons.jsx`), so the shell keeps the chosen key as
/// a plain string. Tool and skill selections are not inputs either: they are
/// check lists over known names (`agent_tools` / `agent_skills` on the shell),
/// because `tool_names` is matched against registered names at run time and a
/// typo there is a tool that silently never runs.
pub(crate) fn agent_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (
    Entity<InputState>,
    Entity<InputState>,
    Entity<TextareaState>,
) {
    let name =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "agentFormNamePlaceholder")));
    let description = cx.new(|cx| {
        InputState::new(window, cx).placeholder(tr(lang, "agentFormDescriptionPlaceholder"))
    });
    let prompt =
        cx.new(|cx| TextareaState::new(window, cx).placeholder(tr(lang, "agentFormPrompt")));
    (name, description, prompt)
}

/// 名称 / 描述框里按回车提交（源 `AgentManager.jsx` 的 `<form onSubmit>`）。
///
/// 源表单两个单行输入都包在 `<form>` 里，回车走浏览器默认提交；系统提示词是
/// `<textarea>`，回车仍换行。这里只订这两个单行框，行为一致。
pub(crate) fn agent_submit_on_enter(
    window: &mut Window,
    cx: &mut Context<Shell>,
    input: &Entity<InputState>,
) -> Subscription {
    let weak = cx.weak_entity();
    window.subscribe(input, cx, move |_, event: &InputEvent, _window, app| {
        if !matches!(event, InputEvent::PressEnter { .. }) {
            return;
        }
        let Some(shell) = weak.upgrade() else {
            return;
        };
        shell.update(app, |this, cx| {
            if this.agent_form_open {
                this.submit_agent(cx);
                cx.notify();
            }
        });
    })
}

/// 工作区表单的两个字段：名称与根路径。
///
/// 两个都是单行输入框，与源 `WorkspaceManager.jsx` 的两个 `<input>` 一一对应；
/// 根路径虽然长，但它是一行路径而不是一段文字，多行框会让人以为这里可以贴说明。
pub(crate) fn workspace_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (Entity<InputState>, Entity<InputState>) {
    let name = cx.new(|cx| {
        InputState::new(window, cx).placeholder(tr(lang, "workspaceFormNamePlaceholder"))
    });
    let root = cx.new(|cx| {
        InputState::new(window, cx).placeholder(tr(lang, "workspaceFormRootPlaceholder"))
    });
    (name, root)
}

/// The three skills `agent/modes.py::SKILLS` registers, in its order:
/// `(name, label, instruction)`. The instruction is what the editor's detail
/// modal prints (`AgentSkillDetail`), so it travels with the label instead of
/// being duplicated in the page.
///
/// A skill contributes an instruction block to the system prompt, and the runtime
/// resolves `skill_names` against **this** namespace only (`if name in SKILLS`). The
/// library folders the skills page lists are not part of it, which is why the editor
/// shows these three first and the library folders after them; a stored name that
/// matches neither is kept in `agent_skills` on save but not drawn, as in the source.
pub(crate) const BUILTIN_SKILLS: [(&str, &str, &str); 3] = [
    (
        "step_by_step",
        "Step-by-step reasoning",
        "Break complex requests into explicit numbered steps before acting.",
    ),
    (
        "self_reflect",
        "Self-reflection",
        "After each tool result, briefly reflect on whether it moves you toward the goal.",
    ),
    (
        "cite_sources",
        "Cite sources",
        "When you use information from a tool, cite which tool produced it.",
    ),
];

pub(crate) fn llm_form_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> LlmFormInputs {
    let provider_key = cx.new(|cx| {
        InputState::new(window, cx).placeholder(tr(lang, "providerFormApiKeyPlaceholder"))
    });
    // 源 `type="password"`：新输入的密钥也遮挡；存进库的密钥仍不回显（ADR-037）。
    provider_key.update(cx, |state, cx| state.set_masked(true, window, cx));
    LlmFormInputs {
        provider_name: cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(lang, "providerFormNamePlaceholder"))
        }),
        provider_base_url: cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(lang, "providerFormBaseUrlPlaceholder"))
        }),
        // The key is never read back — an edit that leaves this empty keeps the
        // stored one, and the clear chip is the only way to empty it (ADR-037).
        provider_key,
        provider_rpm: cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(lang, "providerFormRpmPlaceholder"))
        }),
        model_name: cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(lang, "modelFormNamePlaceholder"))
        }),
        model_input_tokens: cx
            .new(|cx| InputState::new(window, cx).placeholder(tr(lang, "modelFormTokensDefault"))),
        model_output_tokens: cx
            .new(|cx| InputState::new(window, cx).placeholder(tr(lang, "modelFormTokensDefault"))),
        mcp_name: cx
            .new(|cx| InputState::new(window, cx).placeholder(tr(lang, "mcpFormNamePlaceholder"))),
        mcp_description: cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(lang, "mcpFormDescriptionPlaceholder"))
        }),
        mcp_target: cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(lang, "mcpFormTargetPlaceholder"))
        }),
    }
}

/// The three manager tables' search boxes.
///
/// The source gives each page one `ManagerSearch`: an input, a clear button and a
/// `matched/total` count — no scope dropdown, unlike the skills and memories pages.
/// The placeholders are the source's own sentences (`providerSearchPlaceholder` …),
/// which is also the only thing that says what the box reads without opening it.
pub(crate) fn manager_search_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (
    Entity<InputState>,
    Entity<InputState>,
    Entity<InputState>,
    [Subscription; 3],
) {
    let provider =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "providerSearchPlaceholder")));
    let model =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "modelSearchPlaceholder")));
    let mcp =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "mcpSearchPlaceholder")));
    let subscriptions = [
        // 打字是另一个问题，所以回到第一页（ADR-068）：第 3 页在只有两行的新列表里
        // 没有意义，`provider_view` 也会把它夹回去，但状态本身该跟着问题一起重置。
        cx.subscribe(&provider, |this, _, _: &InputEvent, cx| {
            this.provider_page = 1;
            cx.notify();
        }),
        cx.subscribe(&model, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&mcp, |_, _, _: &InputEvent, cx| cx.notify()),
    ];
    (provider, model, mcp, subscriptions)
}

/// 智能体页与工作区页的搜索框。
///
/// 源里这两页也各有一个 `ManagerSearch`，与三张表用的是同一个组件；占位符同样取自
/// `zh-CN.json`（`agentSearchPlaceholder` = 「搜索名称、描述、工具或技能」，
/// `workspaceSearchPlaceholder` = 「搜索名称或根路径」），所以读它的人不必先打开筛选
/// 逻辑才知道能搜什么。
pub(crate) fn agent_workspace_search_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (Entity<InputState>, Entity<InputState>, [Subscription; 2]) {
    let agent =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "agentSearchPlaceholder")));
    let workspace = cx
        .new(|cx| InputState::new(window, cx).placeholder(tr(lang, "workspaceSearchPlaceholder")));
    let subscriptions = [
        cx.subscribe(&agent, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&workspace, |_, _, _: &InputEvent, cx| cx.notify()),
    ];
    (agent, workspace, subscriptions)
}

/// 工具页的搜索框。占位符是 `zh-CN.json` 的 `toolSearchPlaceholder`：源页面
/// 明说能搜的是「工具名、描述或智能体」，四种语料（两种语言的描述、使用它的
/// 智能体）都在这一句里露出了名字。
pub(crate) fn tool_search_input(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (Entity<InputState>, Subscription) {
    let search =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "toolSearchPlaceholder")));
    let subscription = cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify());
    (search, subscription)
}

/// The task list's search box. The placeholder is the source's own sentence
/// (`taskSearchPlaceholder`), so the box says which five columns it reads without
/// opening a help pane. A keystroke resets the page to one, like the source.
pub(crate) fn task_search_input(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (Entity<InputState>, Subscription) {
    let search =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "taskSearchPlaceholder")));
    let subscription = cx.subscribe(&search, |this, search, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            this.task_page = 1;
            this.task_search_query = search.read(cx).value().to_string();
            this.follow_selected_task_page();
            cx.notify();
        }
    });
    (search, subscription)
}

/// 会话列的关键词搜索框。占位符同时点出三处搜索范围（会话 / 任务 / 事件日志），
/// 输入变化只更新会话列筛选并触发后台事件日志查询，不重置当前选中的会话或任务。
pub(crate) fn session_search_input(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (Entity<InputState>, Subscription) {
    let search = cx
        .new(|cx| InputState::new(window, cx).placeholder(tr(lang, "guiSessionSearchPlaceholder")));
    let subscription = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            this.on_session_search_changed(cx);
        }
    });
    (search, subscription)
}

/// 「任务」分组的关键词搜索框（ADR-254）。占位符与顶部搜索框相同，因为搜索的
/// 仍是会话 / 任务 / 事件日志这三处，只是分区限定为无工作区的会话。
pub(crate) fn task_group_search_input(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (Entity<InputState>, Subscription) {
    let search = cx
        .new(|cx| InputState::new(window, cx).placeholder(tr(lang, "guiSessionSearchPlaceholder")));
    let subscription = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            this.on_task_group_search_changed(cx);
        }
    });
    (search, subscription)
}

/// 任务日志的搜索框（ADR-273）：只筛当前已加载的事件页（源 `EventFilterBar`
/// 的文本查询），输入变化时同步更新过滤词，并在第一次非空时建搜索索引。
pub(crate) fn event_filter_search_input(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> (Entity<InputState>, Subscription) {
    let search =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "eventFilterSearch")));
    let subscription = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            this.on_event_filter_query_changed(cx);
        }
    });
    (search, subscription)
}

/// The composer's query box. A `TextareaState` rather than an input: a task prompt
/// is a paragraph, and a single-line field would hide everything past the first
/// screenful (the schedule editor's prompt is a textarea for the same reason).
pub(crate) fn composer_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> Entity<TextareaState> {
    cx.new(|cx| TextareaState::new(window, cx).placeholder(tr(lang, "taskFormPlaceholder")))
}

/// The config page's three numbers, seeded with the values the loaders answered.
///
/// `default_value` rather than `placeholder`: a placeholder is grey text that looks
/// like a hint and saves nothing, while these fields are the actual value an operator
/// confirms or changes. The source inputs have no placeholder either — the range lives
/// in each panel's hint — and the bounds are enforced by the setters, so the fields
/// only carry text.
pub(crate) fn config_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    config: &ConfigView,
) -> (Entity<InputState>, Entity<InputState>, Entity<InputState>) {
    let steps = cx.new(|cx| {
        InputState::new(window, cx).default_value(config.max_steps.max_steps.to_string())
    });
    let bytes = cx.new(|cx| {
        InputState::new(window, cx).default_value(config.agents_md.max_bytes.to_string())
    });
    let days = cx.new(|cx| {
        InputState::new(window, cx).default_value(config.retention.retention_days.to_string())
    });
    (steps, bytes, days)
}

/// 点一枚定时任务选项之后写哪个字段。
///
/// 下拉只画选项，「选了写哪」写在 `apply_schedule_choice` 里，与配置页的
/// `apply_config_choice` 同一个形状。
pub(crate) fn apply_schedule_choice(
    shell: &mut Shell,
    field: ScheduleChoice,
    picked: Option<String>,
) {
    // 选完一项就清掉上一轮校验错误：例如「请选择模型。」在选中模型后不该继续挂着。
    shell.schedule_write_error = None;
    match field {
        ScheduleChoice::Agent => shell.schedule_agent_choice = picked,
        ScheduleChoice::Model => shell.schedule_model_choice = picked,
        ScheduleChoice::Workspace => shell.schedule_workspace_choice = picked,
        ScheduleChoice::Permission => shell.schedule_permission_choice = picked,
        ScheduleChoice::Recurring => shell.schedule_recurring = picked.as_deref() == Some("period"),
    }
}

/// 一枚定时任务下拉：上面一行说明，下面一枚按钮写着**当前选项**。
///
/// 智能体、模型、工作区、权限模式、重复五行用同一种控件，收起后「现在是哪一档」
/// 一眼看得见，选项再多也不会把模态窗口撑高。当前没有选项可匹配时显示
/// `empty_text`（模型的必填占位「选择模型」）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn schedule_choice_row(
    theme: &Theme,
    id: &'static str,
    label: &'static str,
    empty_text: &'static str,
    field: ScheduleChoice,
    current: Option<&str>,
    options: &[(Option<String>, String)],
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let value = options
        .iter()
        .find(|(value, _)| value.as_deref() == current)
        .map(|(_, text)| text.clone())
        .or_else(|| current.filter(|text| !text.is_empty()).map(str::to_string))
        .unwrap_or_else(|| empty_text.to_string());
    let items: Vec<SelectOption> = options
        .iter()
        .map(|(value, text)| {
            let target = weak.clone();
            let picked = value.clone();
            SelectOption {
                label: text.clone(),
                active: value.as_deref() == current,
                pick: Rc::new(move |_, window, cx| {
                    let picked = picked.clone();
                    let prefill_once =
                        matches!(field, ScheduleChoice::Recurring) && picked.as_deref().is_none();
                    let _ = target.update(cx, |this, cx| {
                        apply_schedule_choice(this, field, picked);
                        if prefill_once {
                            this.prefill_schedule_once(window, cx);
                        }
                        cx.notify();
                    });
                }),
            }
        })
        .collect();
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label.to_string()),
        )
        .child(dropdown_button(id, value, items, Anchor::TopLeft))
        .into_any_element()
}

/// One chip row of the config page.
///
/// The same control as `schedule_choice_row`, and deliberately not the same function:
/// these rows write three shell fields that are not a form's draft — a config choice is
/// saved only when its card's button is pressed, while a schedule choice is part of the
/// draft the form submits. Sharing the widget would need a shared draft type, and the
/// two pages would then save each other's fields.
///
/// 2026-12-14 之后全局配置页的三行改走 `config_dropdown`（ADR-073），这里只剩记忆页
/// 的两枚开关（`MemoryEnabled` / `MemoryAutoExtract`）。
pub(crate) fn config_choice_row(
    theme: &Theme,
    label: &'static str,
    field: ConfigChoice,
    current: Option<&str>,
    options: &[(Option<String>, String)],
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let mut chips = h_flex().flex_wrap().gap_1();
    for (index, (value, text)) in options.iter().enumerate() {
        let target = weak.clone();
        let picked = value.clone();
        let active = current == value.as_deref();
        chips = chips.child(
            div()
                .id(SharedString::from(format!("config-choice-{label}-{index}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if active { theme.primary } else { theme.border })
                .text_color(if active {
                    theme.primary
                } else {
                    theme.muted_foreground
                })
                .text_xs()
                .cursor_pointer()
                .child(text.clone())
                .click(theme, move |_, _, app| {
                    let picked = picked.clone();
                    let _ = target.update(app, |this, cx| {
                        apply_config_choice(this, field, picked);
                        cx.notify();
                    });
                }),
        );
    }
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(chips)
        .into_any_element()
}

/// 点一枚配置选项之后写哪个字段。
///
/// 下拉与 chip 行共用这一处：两个控件的形状不同，「选了写哪」必须是同一个答案，
/// 否则换控件时容易漏掉一个分支或写错字段。
pub(crate) fn apply_config_choice(shell: &mut Shell, field: ConfigChoice, picked: Option<String>) {
    match field {
        ConfigChoice::Translation => shell.config_translation_choice = picked,
        ConfigChoice::Permission => shell.config_permission_choice = picked,
        // 控件上写「读取 / 不读取」，行里存的是 bool，`"on"` 是这一页对它的拼法
        // （与重复规则行用 `"period"` 是同一招）。
        ConfigChoice::AgentsMdToggle => {
            shell.config_agents_md_enabled = picked.as_deref() == Some("on")
        }
        ConfigChoice::MemoryEnabled => shell.memory_enabled = picked.as_deref() == Some("on"),
        ConfigChoice::MemoryAutoExtract => {
            shell.memory_auto_extract = picked.as_deref() == Some("on")
        }
    }
}

/// 一枚配置下拉：上面一行说明，下面一枚按钮写着**当前选项**。
///
/// 2026-12-14 按要求把全局配置里翻译模型、读取 AGENTS.md、全局模式三行 chip 收成
/// 下拉：模型一多，chip 会把卡片撑成两三行，而这三处都只在按下「保存」时才写库，
/// 收起后「现在是哪一档」一眼看得见就够了。选项集与写哪个字段仍由 `ConfigChoice`
/// 说，与 `config_choice_row` 走同一条写路径（`apply_config_choice`）。
pub(crate) fn config_dropdown(
    theme: &Theme,
    id: &'static str,
    label: &str,
    field: ConfigChoice,
    current: Option<&str>,
    options: &[(Option<String>, String)],
    weak: WeakEntity<Shell>,
) -> AnyElement {
    // 收起时写当前选项的文字；当前值不在选项里（库里的模型被删了）就写回原值——
    // 空白按钮会让人以为「没选」，而保存确实会写库里那个 id。
    let value = options
        .iter()
        .find(|(value, _)| value.as_deref() == current)
        .map(|(_, text)| text.clone())
        .or_else(|| current.map(str::to_string))
        .unwrap_or_default();
    let items: Vec<SelectOption> = options
        .iter()
        .map(|(value, text)| {
            let target = weak.clone();
            let picked = value.clone();
            SelectOption {
                label: text.clone(),
                active: value.as_deref() == current,
                pick: Rc::new(move |_, _, cx| {
                    let picked = picked.clone();
                    let _ = target.update(cx, |this, cx| {
                        apply_config_choice(this, field, picked);
                        cx.notify();
                    });
                }),
            }
        })
        .collect();
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label.to_string()),
        )
        // 向下展开：这几张卡片在页面中部，菜单跟着按钮从上沿展开。
        .child(dropdown_button(id, value, items, Anchor::TopLeft))
        .into_any_element()
}

/// The patch an edit submits: every field the form has, all as `Value`.
///
/// The one field it does not have is `enabled` — pausing is a card button, not a form
/// control — so that stays `Unset`. `Unset` and `Null` are different instructions here,
/// not two spellings: `Null` on `enabled` is an error, and leaving it `Unset` is the
/// only way to say "the button owns this, not the form".
///
/// The model is required in the form (ADR-331), so it is always `Value(Some(id))`;
/// `workspace_id` still uses `Value(None)` for "no workspace".
#[allow(clippy::too_many_arguments)]
pub(crate) fn schedule_form_patch(
    name: String,
    cron: String,
    prompt: String,
    agent_id: String,
    model_id: String,
    workspace_id: Option<String>,
    permission_mode: String,
    recurring: bool,
) -> dao_rs::SchedulePatch {
    dao_rs::SchedulePatch {
        name: dao_rs::Patch::Value(name),
        cron: dao_rs::Patch::Value(cron),
        prompt: dao_rs::Patch::Value(prompt),
        agent_id: dao_rs::Patch::Value(agent_id),
        // 模型是必填项（ADR-331），表单只提交具体模型；工作区仍保留
        // `Value(None)` 表示「不指定」。
        model_id: dao_rs::Patch::Value(Some(model_id)),
        workspace_id: dao_rs::Patch::Value(workspace_id),
        permission_mode: dao_rs::Patch::Value(permission_mode),
        recurring: dao_rs::Patch::Value(recurring),
        // The only field the form has no widget for: pausing is the card's button, and
        // `Null` here would be an error rather than a no-op.
        enabled: dao_rs::Patch::Unset,
    }
}

/// The three variables one network-backend loader reads, read once.
///
/// Nothing is normalised here: an unset variable and one set to whitespace arrive as
/// `None` and `Some("")`/`Some("   ")`, and the loader already treats both as "not
/// set". Doing the trimming twice would make a test that pins one side disagree with
/// the other.
pub(crate) fn env_triplet(names: [&str; 3]) -> (Option<String>, Option<String>, Option<String>) {
    let read = |name: &str| std::env::var(name).ok();
    (read(names[0]), read(names[1]), read(names[2]))
}
