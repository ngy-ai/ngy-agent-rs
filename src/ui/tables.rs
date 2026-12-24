//! The manager tables: the shared action column, the flag cell, and one header
//! plus row per panel (agents, skills, memories).
//!
//! A header and its rows are kept together on purpose: the widths come from
//! `layout.rs`, and a header that disagrees with its row is the failure this
//! layout cannot show — the column just looks short.

use crate::*;

/// 行尾操作按钮的一枚：内边距、圆角、边框、字号与管理表共用。
///
/// `slot` + `prefix` + `row_id` 拼出稳定 id，让多个页面共用同一助手时互不冲突；
/// `quiet` 给次要的「移除」按钮用灰字，`armed` 保留两击形状（当前所有调用点都传
/// `false`，确认已经交给模态层，ADR-079）。
pub(crate) fn row_action_chip(
    theme: &Theme,
    slot: &'static str,
    prefix: &'static str,
    row_id: &str,
    label: impl Into<SharedString>,
    armed: bool,
    quiet: bool,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("{slot}-{prefix}-{row_id}")))
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if armed { theme.danger } else { theme.border })
        .text_xs()
        .text_color(if armed {
            theme.red
        } else if quiet {
            theme.muted_foreground
        } else {
            theme.foreground
        })
        .child(label.into())
}

/// The 编辑 / 两击 移除 pair every editable row carries.
///
/// The ids carry the page's `prefix` so three pages can use the same helper without
/// colliding, and the two handlers are the page's own — they need its `WeakEntity`
/// and the row's id.
///
/// 行尾的「编辑 / 删除」。窗口只有写模式之后这两枚按钮不再有「灰着」这一档
/// （ADR-069），列常数照旧由 `layout_budget` 守着。
#[allow(clippy::too_many_arguments)]
pub(crate) fn row_actions(
    theme: &Theme,
    lang: Lang,
    prefix: &'static str,
    row_id: &str,
    armed: bool,
    width: f32,
    on_edit: impl Fn(&mut Window, &mut App) + 'static,
    on_delete: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    h_flex()
        .w(px(width))
        .flex_shrink_0()
        .gap_2()
        .items_center()
        .justify_end()
        .child(
            row_action_chip(
                theme,
                "edit",
                prefix,
                row_id,
                tr(lang, "modelEdit"),
                false,
                false,
            )
            .click(theme, move |_, window, app| on_edit(window, app)),
        )
        .child(
            row_action_chip(
                theme,
                "delete",
                prefix,
                row_id,
                if armed {
                    tr(lang, "guiConfirmDelete")
                } else {
                    tr(lang, "permissionRulesRemove")
                },
                armed,
                !armed,
            )
            .click(theme, move |_, window, app| on_delete(window, app)),
        )
        .into_any_element()
}

/// 行尾三枚按钮：查看 / 编辑 / 移除（ADR-326）。
///
/// 顺序与 MCP 行的「测试连接 / 编辑 / 移除」一致，查看放在最前；与 `row_actions`
/// 共用 `row_action_chip`，避免两张表的三按钮形状各自漂移。
#[allow(clippy::too_many_arguments)]
pub(crate) fn row_actions_with_view(
    theme: &Theme,
    lang: Lang,
    prefix: &'static str,
    row_id: &str,
    width: f32,
    on_view: impl Fn(&mut Window, &mut App) + 'static,
    on_edit: impl Fn(&mut Window, &mut App) + 'static,
    on_delete: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    h_flex()
        .w(px(width))
        .flex_shrink_0()
        .gap_2()
        .items_center()
        .justify_end()
        .child(
            row_action_chip(
                theme,
                "view",
                prefix,
                row_id,
                tr(lang, "guiView"),
                false,
                false,
            )
            .click(theme, move |_, window, app| on_view(window, app)),
        )
        .child(
            row_action_chip(
                theme,
                "edit",
                prefix,
                row_id,
                tr(lang, "modelEdit"),
                false,
                false,
            )
            .click(theme, move |_, window, app| on_edit(window, app)),
        )
        .child(
            row_action_chip(
                theme,
                "delete",
                prefix,
                row_id,
                tr(lang, "permissionRulesRemove"),
                false,
                true,
            )
            .click(theme, move |_, window, app| on_delete(window, app)),
        )
        .into_any_element()
}

/// A 是/否 cell: fixed width, secondary colour, so three flags line up in a column.
pub(crate) fn flag_cell(theme: &Theme, width: f32, value: bool, lang: Lang) -> AnyElement {
    div()
        .w(px(width))
        .flex_shrink_0()
        .text_xs()
        .text_color(if value {
            theme.foreground
        } else {
            theme.muted_foreground
        })
        .child(yes_no(value, lang))
        .into_any_element()
}

/// 提供商表头。操作列始终在（ADR-065 的形状保留，ADR-069 之后不再有「灰着」那一档）。
pub(crate) fn provider_header(theme: &Theme, lang: Lang) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };

    h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(PROVIDER_NAME_WIDTH))
                .child(caption(tr(lang, "modelListName"))),
        )
        .child(
            div()
                .w(px(PROVIDER_PROTOCOL_WIDTH))
                .child(caption(tr(lang, "providerListProtocol"))),
        )
        .child(
            div()
                .flex_1()
                .child(caption(tr(lang, "providerListBaseUrl"))),
        )
        .child(
            div()
                .w(px(PROVIDER_RPM_WIDTH))
                .child(caption(tr(lang, "providerListRpm"))),
        )
        .child(
            div()
                .w(px(PROVIDER_MODELS_WIDTH))
                .child(caption(tr(lang, "providerListModels"))),
        )
        .child(
            div()
                .w(px(PROVIDER_ACTIONS_WIDTH))
                .child(caption(tr(lang, "modelListActions"))),
        )
}

/// 模型表头。操作列始终在，照提供商页的样子（ADR-065）。
pub(crate) fn model_header(theme: &Theme, lang: Lang) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };

    h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(MODEL_NAME_WIDTH))
                .child(caption(tr(lang, "modelListName"))),
        )
        .child(div().flex_1().child(caption(tr(lang, "menuProviders"))))
        .child(
            div()
                .w(px(MODEL_FLAG_WIDTH))
                .child(caption(tr(lang, "modelListToolCalls"))),
        )
        .child(
            div()
                .w(px(MODEL_FLAG_WIDTH))
                .child(caption(tr(lang, "modelListImageInput"))),
        )
        .child(
            div()
                .w(px(MODEL_THINKING_WIDTH))
                .child(caption(tr(lang, "modelListThinking"))),
        )
        .child(
            div()
                .w(px(MODEL_CONTEXT_WIDTH))
                .child(caption(tr(lang, "modelListContext"))),
        )
        .child(
            div()
                .w(px(MODEL_ACTIONS_WIDTH))
                .child(caption(tr(lang, "modelListActions"))),
        )
}

pub(crate) fn mcp_header(theme: &Theme, lang: Lang) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };

    h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(MCP_NAME_WIDTH))
                .child(caption(tr(lang, "modelListName"))),
        )
        .child(
            div()
                .w(px(MCP_TRANSPORT_WIDTH))
                .child(caption(tr(lang, "mcpListTransport"))),
        )
        .child(div().flex_1().child(caption(tr(lang, "mcpListTarget"))))
        .child(
            div()
                .flex_1()
                .child(caption(tr(lang, "mcpListDescription"))),
        )
        .child(
            div()
                .w(px(MCP_ACTIONS_WIDTH))
                .child(caption(tr(lang, "modelListActions"))),
        )
}

/// Tick or untick one row in a list of ids.
///
/// Two pages share it. In the agent editor it is `toggleMcp` from `AgentManager.jsx`,
/// which filters *every* match on deselect, so a column that stored one server twice
/// loses both copies at once. On the memory table the same rule is what keeps the
/// toolbar's count equal to the number of boxes drawn.
pub(crate) fn toggle_selection_id(selection: &mut Vec<String>, id: String) {
    if selection.contains(&id) {
        selection.retain(|item| *item != id);
    } else {
        selection.push(id);
    }
}

/// The header box on the memory table: tick every row the filter shows, or — when
/// they are all ticked — untick exactly those.
///
/// Rows the filter hides are left alone in both directions. That is the reading that
/// cannot lose work: ticking after a search must not add the invisible rows, and
/// unticking after a search must not clear them either.
pub(crate) fn select_every_visible(selection: &mut Vec<String>, visible_ids: &[String]) {
    let all_ticked = !visible_ids.is_empty()
        && visible_ids
            .iter()
            .all(|id| selection.iter().any(|item| item == id));
    if all_ticked {
        selection.retain(|id| !visible_ids.contains(id));
    } else {
        for id in visible_ids {
            if !selection.iter().any(|item| item == id) {
                selection.push(id.clone());
            }
        }
    }
}

/// What the toolbar says after a bulk delete. The store ignores ids that are already
/// gone, so the two numbers can differ and both are worth printing: "3" alone would
/// leave the operator unsure whether the other two are still there.
pub(crate) fn batch_delete_notice(deleted: usize, requested: usize, lang: Lang) -> String {
    if deleted >= requested {
        trf(lang, "memoryBatchAll", &[&deleted.to_string()])
    } else {
        let rest = (requested - deleted).to_string();
        trf(lang, "memoryBatchPartial", &[&deleted.to_string(), &rest])
    }
}

pub(crate) fn agent_header(theme: &Theme, lang: Lang) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(AGENT_NAME_WIDTH))
                .child(caption(tr(lang, "agentListName"))),
        )
        .child(div().flex_1().child(caption(tr(lang, "agentListTools"))))
        .child(div().flex_1().child(caption(tr(lang, "agentListSkills"))))
        .child(
            div()
                .w(px(AGENT_MCP_WIDTH))
                .child(caption(tr(lang, "agentListMcp"))),
        )
        .child(
            div()
                .w(px(AGENT_ACTIONS_WIDTH))
                .child(caption(tr(lang, "modelListActions"))),
        )
}

pub(crate) fn skill_header(theme: &Theme, lang: Lang) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(SKILL_NAME_WIDTH))
                .child(caption(tr(lang, "skillListName"))),
        )
        .child(
            div()
                .flex_1()
                .child(caption(tr(lang, "skillListDescription"))),
        )
        .child(
            div()
                .w(px(SKILL_PATH_WIDTH))
                .child(caption(tr(lang, "skillListPath"))),
        )
        .child(
            div()
                .w(px(SKILL_ACTION_WIDTH))
                .child(caption(tr(lang, "modelListActions"))),
        )
}

/// One skill. The action is passed in rather than built here: the skill table gives
/// the remove button that opens the confirmation modal (ADR-104).
pub(crate) fn skill_row(theme: &Theme, skill: &Skill, action: Option<AnyElement>) -> Div {
    let mut row = h_flex()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(SKILL_NAME_WIDTH))
                .min_w(px(0.))
                .text_sm()
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(skill.display_name.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(dash_if_empty(&skill.description)),
        )
        .child(
            div()
                .w(px(SKILL_PATH_WIDTH))
                .min_w(px(0.))
                .text_xs()
                .text_color(theme.muted_foreground)
                .font_family(theme.mono_font_family.clone())
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(skill.path.clone()),
        );
    if let Some(action) = action {
        row = row.child(
            div()
                .w(px(SKILL_ACTION_WIDTH))
                .flex_shrink_0()
                .child(action),
        );
    }
    row
}

/// The four kind chips, written straight into the shell's `memory_kind`.
///
/// A `String` and not an enum: the set is the tool's vocabulary and a fifth kind would
/// be a prompt change, not a migration — so the row draws whatever `MEMORY_TYPES` says
/// and the route validates it again.
pub(crate) fn memory_kind_row(
    theme: &Theme,
    current: &str,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    let mut chips = h_flex().flex_wrap().gap_1();
    for kind in dao_rs::MEMORY_TYPES {
        let target = weak.clone();
        let active = current == kind;
        chips = chips.child(
            div()
                .id(SharedString::from(format!("memory-kind-{kind}")))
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
                .child(memory_type_label(kind, lang))
                .click(theme, move |_, _, app| {
                    let _ = target.update(app, |this, cx| {
                        this.memory_kind = kind.to_string();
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
                .child(tr(lang, "memorySearchScopeType")),
        )
        .child(chips)
        .into_any_element()
}

pub(crate) fn memory_header(
    theme: &Theme,
    visible_ids: Vec<String>,
    all_ticked: bool,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    let target = weak;
    // The header's box is the bulk "select everything this filter shows" control. It
    // acts on the visible ids only — the ticks outside the filter are neither added nor
    // removed by it, which is the one reading that cannot destroy a hidden selection.
    let header = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div().w(px(MEMORY_SELECT_WIDTH)).flex_shrink_0().child(
                Checkbox::new("pick-all-memories")
                    .checked(all_ticked)
                    .cursor_pointer()
                    .on_click(move |_, _, app| {
                        let visible_ids = visible_ids.clone();
                        let _ = target.update(app, |this, cx| {
                            this.toggle_memory_selected_all(&visible_ids);
                            cx.notify();
                        });
                    }),
            ),
        )
        .child(
            div()
                .w(px(MEMORY_NAME_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "memoryListName")),
        )
        .child(
            div()
                .w(px(MEMORY_TYPE_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "memoryListType")),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "memoryListDescription")),
        )
        .child(
            div()
                .w(px(MEMORY_UPDATED_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                // The stored value is UTC and is shown unshifted; the web page runs it
                // through `toLocaleString`. Labelling the unit is what stops the two
                // from looking like they disagree by eight hours.
                .child(format!("{} (UTC)", tr(lang, "memoryListUpdated"))),
        )
        .child(
            div()
                .w(px(MEMORY_ACTIONS_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "modelListActions")),
        );
    header.into_any_element()
}
