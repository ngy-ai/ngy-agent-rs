//! 技能页的模态层（从 `skills.rs` 拆出）。
//!
//! 删除确认照模型页 / 工作区页的形状：挂在窗口根上，遮罩可点即收，卡片自己
//! `occlude`（ADR-104）。

use crate::*;

impl Shell {
    /// 删除技能的确认层（ADR-104）：一句问话、两枚按钮。遮罩可以点掉，卡片自己
    /// `occlude`（与模型页 ADR-079 / 工作区页 ADR-083 同一形状）。
    pub(crate) fn skill_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some((root, name)) = &self.skill_delete_pending else {
            // `render` 只在 `Some` 时挂这一层；这里留一个空元素而不是 panic。
            return div().into_any_element();
        };
        // 源 `handleDelete` 用的是 `skill.display_name || skill.name`，不是文件夹名。
        // 列表可能在打开确认层后没有重扫，但仍按 `(root, name)` 查一次，查不到才
        // 退回文件夹名。
        let label = self
            .data
            .skills
            .iter()
            .find(|skill| skill.root == *root && skill.name == *name)
            .map(skill_confirm_label)
            .unwrap_or(name.as_str());
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("skill-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("skill-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_skill_delete();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        v_flex()
                            .id("skill-delete-card")
                            .occlude()
                            .w(px(SKILL_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(format!(
                                "{} ({label})",
                                tr(self.lang, "skillDeleteConfirm"),
                            )))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "modelFormCancel"),
                                            false,
                                        )
                                        .id("cancel-skill-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_skill_delete();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "guiConfirmDelete"),
                                            true,
                                        )
                                        .id("confirm-skill-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_skill_delete();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// 查看技能的只读模态层：名称、文件夹名、描述、绝对路径与所属根文件夹。
    ///
    /// 形状照同页的删除确认层：挂在窗口根上，遮罩可点即收，卡片自己 `occlude`。
    pub(crate) fn skill_view_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(skill) = &self.skill_view else {
            return div().into_any_element();
        };
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak;
        let basic = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "taskDetailBasic")))
            .child(detail_row(
                theme,
                tr(self.lang, "skillListName"),
                view_value(&skill.display_name),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "skillListFolder"),
                view_mono_value(theme, &skill.name),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "skillListDescription"),
                view_lines(&skill.description),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "skillListPath"),
                view_mono_value(theme, &skill.path),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "skillRootTitle"),
                view_mono_value(theme, &skill.root),
            ));
        let title = if skill.display_name.trim().is_empty() {
            if skill.name.trim().is_empty() {
                "-"
            } else {
                skill.name.trim()
            }
        } else {
            skill.display_name.trim()
        };
        let card = v_flex()
            .id("skill-view-card")
            .occlude()
            .w(px(SKILL_VIEW_WIDTH))
            .max_h_full()
            .overflow_y_scroll()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .pb_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        v_flex()
                            .gap_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_normal()
                                    .child(title.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(self.lang, "guiSkillViewHint")),
                            ),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "dialogClose"), false)
                            .id("close-skill-view")
                            .click(theme, move |_, _, app| {
                                let _ = close_target.update(app, |this, cx| {
                                    this.cancel_skill_view();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(v_flex().w_full().gap_4().pt_4().child(basic));
        div()
            .id("skill-view-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("skill-view-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_skill_view();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .p_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
            .into_any_element()
    }
}

/// 打开查看层前先按 `(root, name)` 抄下这一行：同名技能可以在两个根文件夹下各有一份。
pub(crate) fn skill_view_snapshot(skills: &[Skill], root: &str, name: &str) -> Option<Skill> {
    skills
        .iter()
        .find(|skill| skill.root == root && skill.name == name)
        .cloned()
}

/// 源 `handleDelete` 的 `const label = skill.display_name || skill.name`。
pub(crate) fn skill_confirm_label(skill: &Skill) -> &str {
    if skill.display_name.is_empty() {
        &skill.name
    } else {
        &skill.display_name
    }
}
