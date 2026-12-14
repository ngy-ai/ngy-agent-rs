//! The whitelist and blacklist drawing: their rows, the deny rule card, the
//! tool chips and the pager.
//!
//! The whitelist is the only panel in the source that pages (ADR-044), so its
//! pager is here with the rows it pages; a `>1` page footer hides nothing but
//! the buttons, which is what makes the clamping testable.

use crate::*;

/// One remembered approval: the target as the dialog showed it, the kind the gate
/// recorded, and when. The target can be a snippet of code, so it is drawn line by
/// line instead of being run through `whitespace_nowrap` — a rule the user cannot
/// read is a rule they cannot judge.
///
/// The action is passed in rather than built here: the row draws what it is given,
/// and a read-only window simply gives nothing.
pub(crate) fn permission_rule_row(
    theme: &Theme,
    rule: &PermissionRule,
    action: Option<AnyElement>,
) -> Div {
    let mut target = v_flex().flex_1().gap_1();
    for line in rule.target.split('\n') {
        target = target.child(div().text_sm().child(if line.is_empty() {
            " ".to_string()
        } else {
            line.to_string()
        }));
    }

    let mut line = h_flex()
        .gap_3()
        .items_start()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        // The tool the row approves. It used to live in a section header; the page is
        // flat now (`permission_view` pages one list), so every row carries its own.
        .child(
            div()
                .w(px(PERMISSION_TOOL_WIDTH))
                .min_w(px(0.))
                .flex_shrink_0()
                .text_sm()
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(rule.tool.clone()),
        )
        .child(target);
    if !rule.kind.is_empty() {
        line =
            line.child(status_badge(theme, &rule.kind, theme.muted_foreground).into_any_element());
    }
    line = line.child(
        div()
            .w(px(PERMISSION_TIME_WIDTH))
            .flex_shrink_0()
            .text_xs()
            .text_color(theme.muted_foreground)
            // Stored as UTC and shown unshifted, like the schedule timestamps; the
            // source page does not show this field at all.
            .child(format!("{} (UTC)", stamp_of(&rule.created_at))),
    );
    if let Some(action) = action {
        line = line.child(action);
    }
    line
}

/// One deny rule: the tool matcher, the argument conditions that must all hold,
/// and the reason the model is told. `specLabel` in `DenyListManager.jsx` draws a
/// regex between slashes, which is also the only way to tell `/…/` from a fixed
/// value that happens to look like one.
pub(crate) fn deny_rule_card(
    theme: &Theme,
    rule: &DenyRule,
    action: Option<AnyElement>,
    lang: Lang,
) -> Div {
    let title = h_flex()
        .flex_wrap()
        .gap_2()
        .items_center()
        .child(status_badge(theme, &rule.id, theme.muted_foreground).into_any_element())
        .child(spec_chip(theme, &rule.tool, lang))
        .child(
            div()
                .text_sm()
                .text_color(theme.primary)
                .child(rule.tool.label()),
        );

    let mut head = h_flex()
        .items_start()
        .justify_between()
        .gap_2()
        .child(title);
    if let Some(action) = action {
        head = head.child(action);
    }

    let mut card = v_flex()
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(head);

    if rule.args.is_empty() {
        card = card.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "guiDenyAllCalls")),
        );
    } else {
        let mut args = v_flex().gap_1();
        for arg in &rule.args {
            args = args.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_sm().child(format!("{} =", arg.field)))
                    .child(spec_chip(theme, &arg.spec, lang))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.primary)
                            .child(arg.spec.label()),
                    ),
            );
        }
        card = card.child(args);
    }

    if !rule.reason.is_empty() {
        card = card.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(rule.reason.clone()),
        );
    }
    card
}

pub(crate) fn spec_chip(
    theme: &Theme,
    spec: &policy_rs::deny::MatchSpec,
    lang: Lang,
) -> AnyElement {
    status_badge(
        theme,
        if spec.is_regex() {
            tr(lang, "denyListMatchRegex")
        } else {
            tr(lang, "denyListMatchFixed")
        },
        theme.muted_foreground,
    )
    .into_any_element()
}

pub(crate) fn deny_matcher_row(
    theme: &Theme,
    current: &str,
    prefix: impl Into<SharedString>,
    slot: DenyMatchSlot,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    let kinds: [(&str, &str); 2] = [
        ("fixed", tr(lang, "denyListMatchFixed")),
        ("regex", tr(lang, "denyListMatchRegex")),
    ];
    let prefix: SharedString = prefix.into();
    let mut chips = h_flex().gap_1();
    for (kind, label) in kinds {
        let target = weak.clone();
        let slot = match slot {
            DenyMatchSlot::Tool => DenyMatchSlot::Tool,
            DenyMatchSlot::Argument(index) => DenyMatchSlot::Argument(index),
        };
        let active = current == kind;
        chips = chips.child(
            div()
                .id(SharedString::from(format!("{prefix}-{kind}")))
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
                .child(label)
                .click(theme, move |_, _, app| {
                    let _ = target.update(app, |this, cx| {
                        match slot {
                            DenyMatchSlot::Tool => this.deny_tool_match = kind.to_string(),
                            DenyMatchSlot::Argument(index) => {
                                if let Some(row) = this.deny_args.get_mut(index) {
                                    row.match_kind = kind.to_string();
                                }
                            }
                        }
                        cx.notify();
                    });
                }),
        );
    }
    chips.into_any_element()
}

/// One name the form offers, as a chip — the port's translation of a `<select>`'s
/// `<option>`, the same way the whitelist page turned its tool `<select>` into
/// counting chips (ADR-044). A closed dropdown hides 32 names; a chip row shows them.
///
/// `name` is what gets written into the field, `label` what it reads as; they differ
/// only for the empty choice, which the source spells as `<option value="">`.
pub(crate) fn deny_name_chip(
    theme: &Theme,
    prefix: &str,
    name: &str,
    label: &str,
    active: bool,
    slot: DenyPickSlot,
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let target = weak;
    let value = name.to_string();
    let id = format!("{prefix}-{}", if name.is_empty() { "none" } else { name });
    div()
        .id(SharedString::from(id))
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
        .child(label.to_string())
        .click(theme, move |_, window, app| {
            let value = value.clone();
            let _ = target.update(app, |this, cx| {
                this.pick_deny_name(value, slot, window, cx);
            });
        })
        .into_any_element()
}

/// One chip of the whitelist's tool filter. `tool: None` is the "all" chip, which is
/// drawn for the same reason the dropdown's empty option exists: it is the only way
/// back out of a filter.
pub(crate) fn permission_tool_chip(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    tool: Option<String>,
    label: String,
    active: bool,
) -> AnyElement {
    div()
        .id(SharedString::from(match &tool {
            Some(name) => format!("permission-tool-{name}"),
            None => "permission-tool-all".to_string(),
        }))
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
        .px_2()
        .cursor_pointer()
        .child(label)
        .click(theme, move |_, _, app| {
            let tool = tool.clone();
            let _ = weak.update(app, |this, cx| {
                let next = match &tool {
                    Some(name) => toggle_permission_tool(this.permission_tool.as_deref(), name),
                    None => None,
                };
                this.permission_tool = next;
                // A different filter is a different list, so it starts where the source
                // starts it: `changeToolFilter` sets page 1.
                this.permission_page = 1;
                cx.notify();
            });
        })
        .into_any_element()
}

/// One button of the pager: disabled at the ends rather than hidden, so the row does
/// not change width between the first page and the second.
pub(crate) fn permission_pager_button(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    id: &'static str,
    label: &'static str,
    enabled: bool,
    delta: isize,
    total_pages: usize,
) -> AnyElement {
    let color = if enabled {
        theme.foreground
    } else {
        theme.muted_foreground
    };
    let mut button = div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .text_color(color);
    // Only an enabled page is a target: the disabled one keeps the shape and drops
    // the hand, the way the source's `disabled` attribute does.
    if enabled {
        button = button.cursor_pointer();
    }
    button
        .child(label)
        .click(theme, move |_, _, app| {
            if !enabled {
                return;
            }
            let _ = weak.update(app, |this, cx| {
                this.permission_page = this
                    .permission_page
                    .saturating_add_signed(delta)
                    .clamp(1, total_pages);
                cx.notify();
            });
        })
        .into_any_element()
}

/// `permissionRulesPrev` / `permissionRulesPage` / `permissionRulesNext`, and the row
/// only exists when there is somewhere to go.
///
/// "页码 1 / 2" is the source's own wording — `permissionRulesPage` is the word `页码`,
/// printed before the numbers — and the label is copied rather than improved, the same
/// way `匹配 m/n` is.
pub(crate) fn permission_pager(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    page: usize,
    total_pages: usize,
    lang: Lang,
) -> AnyElement {
    h_flex()
        .items_center()
        .gap_3()
        .child(permission_pager_button(
            theme,
            weak.clone(),
            "permission-prev",
            tr(lang, "permissionRulesPrev"),
            page > 1,
            -1,
            total_pages,
        ))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(trf(
                    lang,
                    "guiPageOf",
                    &[&page.to_string(), &total_pages.to_string()],
                )),
        )
        .child(permission_pager_button(
            theme,
            weak,
            "permission-next",
            tr(lang, "permissionRulesNext"),
            page < total_pages,
            1,
            total_pages,
        ))
        .into_any_element()
}
