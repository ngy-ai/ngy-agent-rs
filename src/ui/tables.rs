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
pub(crate) fn row_actions(
    theme: &Theme,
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
            div()
                .id(SharedString::from(format!("edit-{prefix}-{row_id}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .cursor_pointer()
                .child("编辑")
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
                .child(if armed { "确认删除" } else { "移除" })
                .click(theme, move |_, window, app| on_delete(window, app)),
        )
        .into_any_element()
}

/// A 是/否 cell: fixed width, secondary colour, so three flags line up in a column.
pub(crate) fn flag_cell(theme: &Theme, width: f32, value: bool) -> AnyElement {
    div()
        .w(px(width))
        .flex_shrink_0()
        .text_xs()
        .text_color(if value {
            theme.foreground
        } else {
            theme.muted_foreground
        })
        .child(yes_no(value))
        .into_any_element()
}

pub(crate) fn provider_header(theme: &Theme, writable: bool) -> Div {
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
        .child(div().w(px(PROVIDER_NAME_WIDTH)).child(caption("名称")))
        .child(div().w(px(PROVIDER_PROTOCOL_WIDTH)).child(caption("协议")))
        .child(div().flex_1().child(caption("Base URL")))
        .child(div().w(px(PROVIDER_RPM_WIDTH)).child(caption("RPM")))
        .child(div().w(px(PROVIDER_MODELS_WIDTH)).child(caption("模型数")));
    if writable {
        head = head.child(div().w(px(PROVIDER_ACTIONS_WIDTH)).child(caption("操作")));
    }
    head
}

pub(crate) fn model_header(theme: &Theme, writable: bool) -> Div {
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
        .child(div().w(px(MODEL_NAME_WIDTH)).child(caption("名称")))
        .child(div().flex_1().child(caption("提供商")))
        .child(div().w(px(MODEL_FLAG_WIDTH)).child(caption("工具调用")))
        .child(div().w(px(MODEL_FLAG_WIDTH)).child(caption("图片输入")))
        .child(div().w(px(MODEL_THINKING_WIDTH)).child(caption("思考")))
        .child(div().w(px(MODEL_CONTEXT_WIDTH)).child(caption("上下文")));
    if writable {
        head = head.child(div().w(px(MODEL_ACTIONS_WIDTH)).child(caption("操作")));
    }
    head
}

pub(crate) fn mcp_header(theme: &Theme, writable: bool) -> Div {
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
        .child(div().w(px(MCP_NAME_WIDTH)).child(caption("名称")))
        .child(div().w(px(MCP_TRANSPORT_WIDTH)).child(caption("Transport")))
        .child(div().flex_1().child(caption("Target")))
        .child(div().flex_1().child(caption("描述")));
    if writable {
        head = head.child(div().w(px(MCP_ACTIONS_WIDTH)).child(caption("操作")));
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
pub(crate) fn batch_delete_notice(deleted: usize, requested: usize) -> String {
    if deleted >= requested {
        format!("已删除 {deleted} 条。")
    } else {
        format!(
            "已删除 {deleted} 条；其余 {} 条已不存在。",
            requested - deleted
        )
    }
}

pub(crate) fn agent_header(theme: &Theme, writable: bool) -> Div {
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
        .child(div().w(px(AGENT_NAME_WIDTH)).child(caption("名称")))
        .child(div().flex_1().child(caption("工具")))
        .child(div().flex_1().child(caption("技能")))
        .child(div().w(px(AGENT_MCP_WIDTH)).child(caption("MCP")));
    if writable {
        head = head.child(div().w(px(AGENT_ACTIONS_WIDTH)).child(caption("操作")));
    }
    head
}

pub(crate) fn skill_header(theme: &Theme) -> Div {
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
                .child("名称"),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("说明"),
        )
        .child(
            div()
                .w(px(SKILL_DIR_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("文件夹名"),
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
pub(crate) fn skill_root_source_label(source: &str) -> &'static str {
    match source {
        "database" => "数据库 skills_roots 行",
        "env" => "SKILLS_ROOT 环境变量",
        _ => "内置 skills 目录",
    }
}

/// The four kind chips, written straight into the shell's `memory_kind`.
///
/// A `String` and not an enum: the set is the tool's vocabulary and a fifth kind would
/// be a prompt change, not a migration — so the row draws whatever `MEMORY_TYPES` says
/// and the route validates it again.
pub(crate) fn memory_kind_row(theme: &Theme, current: &str, weak: WeakEntity<Shell>) -> AnyElement {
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
                .child(memory_type_label(kind))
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
                .child("类型"),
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
                .child("名称"),
        )
        .child(
            div()
                .w(px(MEMORY_TYPE_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("类型"),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("描述"),
        )
        .child(
            div()
                .w(px(MEMORY_UPDATED_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                // The stored value is UTC and is shown unshifted; the web page runs it
                // through `toLocaleString`. Labelling the unit is what stops the two
                // from looking like they disagree by eight hours.
                .child("更新时间 (UTC)"),
        );
    // Only in write mode: a column of buttons that all refuse would be worse than no
    // column, and the rows below draw their actions under the same condition.
    if writable {
        header = header.child(
            div()
                .w(px(MEMORY_ACTIONS_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("操作"),
        );
    }
    header.into_any_element()
}
