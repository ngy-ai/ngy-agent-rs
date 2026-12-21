//! The whitelist and blacklist drawing: their table headers and rows, the tool
//! chips and the pager.
//!
//! The whitelist is the only panel in the source that pages (ADR-044), so its
//! pager is here with the rows it pages; a `>1` page footer hides nothing but
//! the buttons, which is what makes the clamping testable.

use std::rc::Rc;

use crate::*;

/// 白名单表头（ADR-103）：工具、目标、类型、时间、操作五列，列宽与
/// `permission_rule_row` 共用 `layout.rs` 的常数——表头与行对不上正是这种
/// 布局看不出来的错，那一列只会看着错位一截。
pub(crate) fn permission_header(theme: &Theme, lang: Lang) -> Div {
    let caption = |key: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr(lang, key))
    };
    h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(PERMISSION_TOOL_WIDTH))
                .pr_4()
                .child(caption("permissionTool")),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .pr_4()
                .child(caption("permissionTarget")),
        )
        .child(
            div()
                .w(px(PERMISSION_KIND_WIDTH))
                .pr_4()
                .child(caption("memoryListType")),
        )
        .child(
            div()
                .w(px(PERMISSION_TIME_WIDTH))
                .pr_4()
                .child(caption("taskListColumnCreated")),
        )
        .child(
            div()
                .w(px(PERMISSION_ACTIONS_WIDTH))
                .child(caption("modelListActions")),
        )
}

/// One remembered approval: the target as the dialog showed it, the kind the gate
/// recorded, and when — one table row (ADR-103). The target can be a snippet of
/// code, so it is drawn line by line instead of being run through
/// `whitespace_nowrap` — a rule the user cannot read is a rule they cannot judge.
///
/// The action is passed in rather than built here: the row draws what it is given.
pub(crate) fn permission_rule_row(
    theme: &Theme,
    rule: &PermissionRule,
    action: Option<AnyElement>,
) -> Div {
    let mut target = v_flex().flex_1().min_w(px(0.)).gap_1().pr_4();
    for line in rule.target.split('\n') {
        target = target.child(div().text_sm().child(if line.is_empty() {
            " ".to_string()
        } else {
            line.to_string()
        }));
    }

    // The empty kind still occupies its column so every later column stays aligned.
    let mut kind = div().w(px(PERMISSION_KIND_WIDTH)).flex_shrink_0().pr_4();
    if !rule.kind.is_empty() {
        kind =
            kind.child(status_badge(theme, &rule.kind, theme.muted_foreground).into_any_element());
    }

    let mut line = h_flex()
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
        .child(target)
        .child(kind);
    line = line.child(
        div()
            .w(px(PERMISSION_TIME_WIDTH))
            .flex_shrink_0()
            .pr_4()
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

/// 黑名单表头（ADR-102）：列宽与 `deny_rule_row` 共用 `layout.rs` 的常数，
/// 表头与行对不上正是这种布局看不出来的错——那一列只会看着短一截。
pub(crate) fn deny_header(theme: &Theme, lang: Lang) -> Div {
    let caption = |key: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr(lang, key))
    };
    h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(DENY_ID_WIDTH)).child(caption("guiDenyColId")))
        .child(div().w(px(DENY_TOOL_WIDTH)).child(caption("modelListName")))
        .child(div().flex_1().child(caption("agentToolParams")))
        .child(
            div()
                .w(px(DENY_REASON_WIDTH))
                .child(caption("guiDenyColReason")),
        )
        .child(
            div()
                .w(px(DENY_ACTIONS_WIDTH))
                .child(caption("modelListActions")),
        )
}

/// One deny rule as a table row: the id, the tool matcher (badge + text), the
/// argument conditions that must all hold, the reason the model is told, and
/// the row actions. `specLabel` in `DenyListManager.jsx` draws a regex between
/// slashes, which is also the only way to tell `/…/` from a fixed value that
/// happens to look like one.
pub(crate) fn deny_rule_row(
    theme: &Theme,
    rule: &DenyRule,
    action: Option<AnyElement>,
    lang: Lang,
) -> Div {
    let id = div()
        .w(px(DENY_ID_WIDTH))
        .flex_shrink_0()
        .pr_4()
        .child(status_badge(theme, &rule.id, theme.muted_foreground).into_any_element());

    let name = h_flex()
        .w(px(DENY_TOOL_WIDTH))
        .flex_shrink_0()
        .min_w(px(0.))
        .items_center()
        .gap_2()
        .pr_4()
        .child(
            div()
                .flex_shrink_0()
                .child(spec_chip(theme, &rule.tool, lang)),
        )
        .child(
            div()
                .min_w(px(0.))
                .text_sm()
                .text_color(theme.primary)
                .whitespace_nowrap()
                .text_ellipsis()
                .child(rule.tool.label()),
        );

    let mut args = v_flex().flex_1().min_w(px(0.)).gap_1().pr_4();
    if rule.args.is_empty() {
        args = args.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "guiDenyAllCalls")),
        );
    } else {
        for arg in &rule.args {
            args = args.child(
                h_flex()
                    .min_w(px(0.))
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_sm()
                            .child(format!("{} =", arg.field)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .child(spec_chip(theme, &arg.spec, lang)),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .text_sm()
                            .text_color(theme.primary)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(arg.spec.label()),
                    ),
            );
        }
    }

    let reason = div()
        .w(px(DENY_REASON_WIDTH))
        .flex_shrink_0()
        .min_w(px(0.))
        .pr_4()
        .text_xs()
        .text_color(theme.muted_foreground)
        .whitespace_nowrap()
        .text_ellipsis()
        .child(dash_if_empty(&rule.reason));

    let mut row = h_flex()
        .items_start()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(id)
        .child(name)
        .child(args)
        .child(reason);
    if let Some(action) = action {
        row = row.child(action);
    }
    row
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

/// 精确 / 正则的匹配方式选择器：收起写当前档，点开两档（ADR-096）。
///
/// 与页面里另外几枚下拉同一个 `dropdown_button`；写回哪个槽仍由 `DenyMatchSlot`
/// 决定，工具那一枚写 `deny_tool_match`，参数行写对应 `deny_args[index].match_kind`。
pub(crate) fn deny_matcher_row(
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
    let label = kinds
        .iter()
        .find(|(kind, _)| current == *kind)
        .map(|(_, text)| (*text).to_string())
        .unwrap_or_else(|| tr(lang, "denyListMatchFixed").to_string());
    let items: Vec<SelectOption> = kinds
        .iter()
        .map(|(kind, text)| {
            let target = weak.clone();
            let kind = *kind;
            SelectOption {
                label: (*text).to_string(),
                active: current == kind,
                pick: Rc::new(move |_, _, cx| {
                    let _ = target.update(cx, |this, cx| {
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
            }
        })
        .collect();
    dropdown_button(prefix, label, items, Anchor::TopLeft)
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

/// `permissionRulesPrev` / `permissionRulesPage` / `permissionRulesNext`, and the row
/// only exists when there is somewhere to go.
///
/// "页码 1 / 2" is the source's own wording — `permissionRulesPage` is the word `页码`,
/// printed before the numbers — and the label is copied rather than improved, the same
/// way `匹配 m/n` is. 按钮本身在 `ui/pager.rs`：提供商页也翻页，两页共用同一段。
pub(crate) fn permission_pager(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    page: usize,
    total_pages: usize,
    lang: Lang,
) -> AnyElement {
    pager(
        theme,
        weak,
        "permission",
        page,
        total_pages,
        lang,
        |shell, page| shell.permission_page = page,
    )
}
