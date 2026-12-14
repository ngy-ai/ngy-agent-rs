//! The manager tables: the shared action column, the flag cell, and one header
//! plus row per panel (agents, skills, memories).
//!
//! A header and its rows are kept together on purpose: the widths come from
//! `layout.rs`, and a header that disagrees with its row is the failure this
//! layout cannot show — the column just looks short.

use crate::*;

/// The 编辑 / 两击 移除 pair every editable row carries in write mode.
///
/// The ids carry the page's `prefix` so three pages can use the same helper without
/// colliding, and the two handlers are the page's own — they need its `WeakEntity`
/// and the row's id.
/// 行尾的「编辑 / 删除」。`writable` 为假时两枚按钮仍在，只是灰着、指针不变——
/// 调用方在点击回调里说明为什么不能写（提供商页 ADR-065）；其余页面只在写模式
/// 画这一列，把 `true` 传进来即可。
#[allow(clippy::too_many_arguments)]
pub(crate) fn row_actions(
    theme: &Theme,
    lang: Lang,
    prefix: &'static str,
    row_id: &str,
    armed: bool,
    writable: bool,
    width: f32,
    on_edit: impl Fn(&mut Window, &mut App) + 'static,
    on_delete: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let edit_color = if writable {
        theme.foreground
    } else {
        theme.muted_foreground
    };
    h_flex()
        .w(px(width))
        .flex_shrink_0()
        .gap_2()
        .items_center()
        .justify_end()
        .child(
            div()
                .id(SharedString::from(format!("edit-{prefix}-{row_id}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(edit_color)
                .cursor_pointer()
                .child(tr(lang, "modelEdit"))
                .click(theme, move |_, window, app| on_edit(window, app)),
        )
        .child(
            div()
                .id(SharedString::from(format!("delete-{prefix}-{row_id}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if armed { theme.danger } else { theme.border })
                .text_xs()
                .text_color(if armed {
                    theme.red
                } else {
                    theme.muted_foreground
                })
                .cursor_pointer()
                .child(if armed {
                    tr(lang, "guiConfirmDelete")
                } else {
                    tr(lang, "permissionRulesRemove")
                })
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

/// 提供商表头。操作列**始终**在：只读模式下那两枚按钮是灰的，点了会说明为什么
/// 不能写——把整列藏起来时，用户看到的是「这个页面没有编辑功能」，而不是
/// 「这个窗口只读」（ADR-065）。
pub(crate) fn provider_header(theme: &Theme, lang: Lang) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(PROVIDER_NAME_WIDTH)).child(caption(tr(lang, "modelListName"))))
        .child(
            div()
                .w(px(PROVIDER_PROTOCOL_WIDTH))
                .child(caption(tr(lang, "providerListProtocol"))),
        )
        .child(div().flex_1().child(caption(tr(lang, "providerListBaseUrl"))))
        .child(
            div()
                .w(px(PROVIDER_RPM_WIDTH))
                .child(caption(tr(lang, "providerListRpm"))),
        )
        .child(div().w(px(PROVIDER_MODELS_WIDTH)).child(caption(tr(lang, "providerListModels"))))
        .child(
            div()
                .w(px(PROVIDER_ACTIONS_WIDTH))
                .child(caption(tr(lang, "modelListActions"))),
        );
    head
}

/// 模型表头。操作列**始终**在：只读模式下那两枚按钮是灰的，点了会说明为什么
/// 不能写（ADR-065，照提供商页的样子）。
pub(crate) fn model_header(theme: &Theme, lang: Lang) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(MODEL_NAME_WIDTH)).child(caption(tr(lang, "modelListName"))))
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
        );
    head
}

pub(crate) fn mcp_header(theme: &Theme, writable: bool, lang: Lang) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(MCP_NAME_WIDTH)).child(caption(tr(lang, "modelListName"))))
        .child(
            div()
                .w(px(MCP_TRANSPORT_WIDTH))
                .child(caption(tr(lang, "mcpListTransport"))),
        )
        .child(div().flex_1().child(caption(tr(lang, "mcpListTarget"))))
        .child(div().flex_1().child(caption(tr(lang, "mcpListDescription"))));
    if writable {
        head = head.child(
            div()
                .w(px(MCP_ACTIONS_WIDTH))
                .child(caption(tr(lang, "modelListActions"))),
        );
    }
    head
}

/// Tick or untick one row in a list of ids.
///
/// Two pages share it. In the agent editor it is `toggleMcp` from `AgentManager.jsx`,
/// which filters *every* match on deselect, so a column that stored one server twice
/// loses both copies at once. On the memory table the same rule is what keeps the
/// toolbar's count equal to the number of boxes drawn.
pub(crate) fn toggle_selection_id(selection: &mut Vec<String>, id: String) {
    if selection.iter().any(|item| *item == id) {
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

pub(crate) fn agent_header(theme: &Theme, writable: bool, lang: Lang) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(AGENT_NAME_WIDTH)).child(caption(tr(lang, "agentListName"))))
        .child(div().flex_1().child(caption(tr(lang, "agentListTools"))))
        .child(div().flex_1().child(caption(tr(lang, "agentListSkills"))))
        .child(
            div()
                .w(px(AGENT_MCP_WIDTH))
                .child(caption(tr(lang, "agentListMcp"))),
        );
    if writable {
        head = head.child(
            div()
                .w(px(AGENT_ACTIONS_WIDTH))
                .child(caption(tr(lang, "modelListActions"))),
        );
    }
    head
}

pub(crate) fn skill_header(theme: &Theme, lang: Lang) -> Div {
    h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(SKILL_NAME_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "skillListName")),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "skillListNote")),
        )
        .child(
            div()
                .w(px(SKILL_DIR_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "skillListFolder")),
        )
}

/// One skill. The action is passed in rather than built here: a read-only window
/// gives nothing, and the write table gives the two-step remove.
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
                .w(px(SKILL_DIR_WIDTH))
                .min_w(px(0.))
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(skill.name.clone()),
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

/// `_skills_root_source`'s three answers, as the page spells them.
pub(crate) fn skill_root_source_label(source: &str, lang: Lang) -> &'static str {
    match source {
        "database" => tr(lang, "skillRootSourceDb"),
        "env" => tr(lang, "skillRootSourceEnv"),
        _ => tr(lang, "skillRootSourceBuiltin"),
    }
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
    writable: bool,
    visible_ids: Vec<String>,
    all_ticked: bool,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    let mut header = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border);
    // The header's box is the bulk "select everything this filter shows" control. It
    // acts on the visible ids only — the ticks outside the filter are neither added nor
    // removed by it, which is the one reading that cannot destroy a hidden selection.
    if writable {
        let target = weak;
        header = header.child(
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
        );
    }
    let mut header = header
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
        );
    // Only in write mode: a column of buttons that all refuse would be worse than no
    // column, and the rows below draw their actions under the same condition.
    if writable {
        header = header.child(
            div()
                .w(px(MEMORY_ACTIONS_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "modelListActions")),
        );
    }
    header.into_any_element()
}
