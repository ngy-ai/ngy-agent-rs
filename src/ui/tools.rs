//! The tools page's own drawing: its categories, its row, and the read-only
//! detail block that opens under a row (ADR-048).
//!
//! The descriptions are the one place two languages meet: `description` is the
//! registry's English and `description_zh` its translation, and the toggle
//! changes what is shown, never what a search can find (ADR-046).

use crate::*;

/// `CATEGORY_ORDER` and `CATEGORY_LABEL_KEYS` from
/// `components/admin/toolMeta.js`, then any category the catalog grew without
/// telling this list — shown by its raw name, which is what the admin does too.
pub(crate) fn tool_categories() -> Vec<(&'static str, &'static str)> {
    const KNOWN: [(&str, &str); 8] = [
        ("file", "文件读写"),
        ("network", "网络访问"),
        ("shell", "命令与进程"),
        ("computer", "桌面操作"),
        ("compute", "计算与代码"),
        ("interaction", "用户交互"),
        ("task", "任务管理"),
        ("other", "其他"),
    ];
    let mut out = KNOWN.to_vec();
    for tool in &dao_rs::TOOLS {
        if out.iter().any(|(category, _)| *category == tool.category) {
            continue;
        }
        out.push((tool.category, tool.category));
    }
    out
}

/// Column widths shared by the tool header and its rows, so the two cannot drift
/// apart: the name column carries a second line of description, hence its width.
pub(crate) const TOOL_NAME_WIDTH: f32 = 420.;
pub(crate) const TOOL_PERMISSION_WIDTH: f32 = 200.;
pub(crate) const TOOL_PARAMS_WIDTH: f32 = 80.;

pub(crate) fn tool_header(theme: &Theme) -> AnyElement {
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border);
    for (label, width) in [
        ("工具", TOOL_NAME_WIDTH),
        ("权限门禁", TOOL_PERMISSION_WIDTH),
        ("参数数", TOOL_PARAMS_WIDTH),
    ] {
        head = head.child(
            div()
                .w(px(width))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        );
    }
    head.child(
        div()
            .flex_1()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child("使用智能体"),
    )
    .into_any_element()
}

/// One tool: name over its truncated description, the gate, the arity, and who
/// may call it.
///
/// 整行可点：源的每行末尾有一个「详情」按钮，本端的表格（会话、记忆、定时运行）
/// 一律点行，多开一列按钮只为重复这件事。展开的那一行带底色，理由见 ADR-048。
pub(crate) fn tool_row(
    theme: &Theme,
    tool: &ToolSpec,
    agents: &[&str],
    show_english: bool,
    open: bool,
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let name = tool.name;
    // 展开态不再靠整行底色：那一档灰和悬停底色是同一个 `secondary_hover`，两个都
    // 要就没有一个看得清。开着的那一行写名字加粗，证据是紧贴在下面的详情块——它本身
    // 有底色，行与块连在一起就说明这块是从哪一行开的（ADR-050）。
    let mut name_cell = div().text_sm().child(tool.name);
    if open {
        name_cell = name_cell.font_weight(FontWeight::MEDIUM);
    }
    h_flex()
        .id(SharedString::from(format!("tool-{}", tool.name)))
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .cursor_pointer()
        .child(
            v_flex()
                .w(px(TOOL_NAME_WIDTH))
                .gap_1()
                .child(name_cell)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        // 源 `ToolRow`：语言开关关着时显示译名，开着时显示英文源，
                        // 没有译名的工具两种状态都显示英文——`shown_description`
                        // 就是这条规则，行里不再各写一遍。空串再退到「暂无描述」，
                        // 与源表达式末尾那半截 `|| translate("agentToolNoDescription")` 一致。
                        .child(shorten(shown_tool_description(tool, show_english), 140)),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .w(px(TOOL_PERMISSION_WIDTH))
                .text_xs()
                // Only gates that ask for confirmation are marked: a column where every
                // row is highlighted highlights nothing. The mark is the same pill the
                // detail panel uses, so the amber reads as a fill instead of as 1.92:1
                // words — and 无需确认 stays plain grey text.
                .child(if tool.permission == "none" {
                    div()
                        .text_color(theme.muted_foreground)
                        .child(permission_label(tool.permission))
                        .into_any_element()
                } else {
                    status_badge(theme, permission_label(tool.permission), theme.warning)
                        .into_any_element()
                }),
        )
        .child(
            div()
                .w(px(TOOL_PARAMS_WIDTH))
                .text_sm()
                .child(tool.parameter_count().to_string()),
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
                .child(if agents.is_empty() {
                    "-".to_string()
                } else {
                    agents.join(", ")
                }),
        )
        .click(theme, move |_, _, app| {
            let _ = weak.update(app, |this, cx| {
                // 再点一次收起：源里关掉对话框是同一个意思。
                this.tool_detail = if this.tool_detail.as_deref() == Some(name) {
                    None
                } else {
                    Some(name.to_string())
                };
                cx.notify();
            });
        })
        .into_any_element()
}

/// `PERMISSION_LABEL_KEYS` from `toolMeta.js`; `none` is the fallback, matching
/// the store's `PERMISSION_NONE` default.
pub(crate) fn permission_label(permission: &str) -> &'static str {
    match permission {
        "read" => "敏感读取需确认",
        "write" => "写入需确认",
        "exec" => "命令执行需确认",
        "computer" => "桌面操作需确认",
        "vault" => "携带保险柜密钥的请求需确认",
        _ => "无需确认",
    }
}

/// `SCOPE_LABEL_KEYS` from `toolMeta.js`, `zh-CN` values. An unknown scope prints
/// itself, the way `translate(SCOPE_LABEL_KEYS[scope] || scope)` does there.
pub(crate) fn scope_label(scope: &str) -> &str {
    match scope {
        "once" => "仅本次",
        "session" => "本任务",
        "always" => "永久",
        other => other,
    }
}

/// `scopeSummary`: the answers a confirmation dialog may offer, or `-` when the tool
/// never asks — an empty cell would read as "unknown", which is a different claim.
pub(crate) fn scope_summary(tool: &ToolSpec) -> String {
    if tool.scopes.is_empty() {
        return "-".to_string();
    }
    tool.scopes
        .iter()
        .map(|scope| scope_label(scope))
        .collect::<Vec<&str>>()
        .join(" / ")
}

/// `tool.has_preview ? translate("yes") : translate("no")`.
pub(crate) fn preview_label(has_preview: bool) -> &'static str {
    if has_preview { "是" } else { "否" }
}

/// A tool's description as both readers show it: `ToolSpec::shown_description`
/// picks the language, and the page's own fallback handles a tool with neither —
/// `ToolRow` and `ToolDescription` both end their expression with
/// `|| translate("agentToolNoDescription")`, so an empty string is never printed.
pub(crate) fn shown_tool_description(tool: &ToolSpec, show_english: bool) -> &'static str {
    let text = tool.shown_description(show_english);
    if text.is_empty() {
        "暂无描述"
    } else {
        text
    }
}

/// `ParamSchema`'s sentence for one argument. Every argument in the registry has
/// one (115/115), so this fallback is the rule rather than a row — kept because the
/// source's rule has it, and a hand-added tool may not.
pub(crate) fn param_description(param: &ToolParam) -> &str {
    if param.description.is_empty() {
        "暂无描述"
    } else {
        param.description
    }
}

/// Who may call this tool, by name: the same list the row's last column shows.
///
/// The source derives it from `tool.agent_ids` and falls back to the id when the
/// agent page has not loaded that row (`resolveAgentNames`). Here both sides come
/// from one read of the store, so an id without a row cannot happen — but the ids in
/// the catalog are a compile-time snapshot, and printing a since-deleted agent's id
/// as if it were one would be the stale answer, so the live rows win.
pub(crate) fn agent_names<'a>(tool: &ToolSpec, agents: &'a [Agent]) -> Vec<&'a str> {
    agents
        .iter()
        .filter(|agent| tool.enabled_by(agent))
        .map(|agent| agent.name.as_str())
        .collect()
}

/// One label/value line of the detail's metadata block.
pub(crate) fn detail_row(theme: &Theme, label: &'static str, value: AnyElement) -> AnyElement {
    h_flex()
        .gap_2()
        .items_start()
        .child(
            div()
                .w(px(160.))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        // 值这一栏是行不是块：块会把里面那枚徽标拉到整行宽（走查所见：门禁标签
        // 变成一条横贯面板的胶囊）。
        .child(h_flex().flex_1().min_w(px(0.)).child(value))
        .into_any_element()
}

/// The dialog's read-only half, expanded under the row it belongs to.
///
/// `ToolDetailDialog` 上半截是 `ToolMeta` + `ToolDescription` + 参数表，下半截是测试
/// 表单（`ParameterInput` + `buildArguments` + `POST /api/tools/{name}/test`）。下半
/// 截要能执行工具，本端没有运行时，所以这一轮只做上半截（ADR-048）。
pub(crate) fn tool_detail_block(
    theme: &Theme,
    tool: &ToolSpec,
    agents: &[Agent],
    show_english: bool,
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let gate_color = if tool.permission == "none" {
        theme.muted_foreground
    } else {
        theme.warning
    };

    // 使用该工具的智能体：一枚小标签一个名字，没有就是一句解释——空着会让人以为是
    // 没查到，而这里查过了。
    let names = agent_names(tool, agents);
    let mut who = h_flex().flex_wrap().gap_1();
    if names.is_empty() {
        who = who.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("没有智能体启用该工具"),
        );
    } else {
        for name in names {
            who = who.child(
                div()
                    .px_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .child(name.to_string()),
            );
        }
    }

    let meta = v_flex()
        .gap_1()
        .child(detail_row(
            theme,
            "权限门禁",
            status_badge(theme, permission_label(tool.permission), gate_color).into_any_element(),
        ))
        .child(detail_row(
            theme,
            "确认框可提供的答复",
            div()
                .text_sm()
                .child(scope_summary(tool))
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            "实现文件",
            div()
                .text_xs()
                .child(tool.source.to_string())
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            "确认前预演",
            div()
                .text_sm()
                .child(preview_label(tool.has_preview))
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            "使用该工具的智能体",
            who.into_any_element(),
        ));

    // 语言开关照源重复一次：窗口顶部那个在滚动后看不见，而详情里换语言时读的就是
    // 这一段。两个开关是同一个状态，源里的两个按钮也是这样（它那边还有一颗在参数
    // 标题旁，那颗只改描述语言、自己那一栏什么都不动，所以本端只画一颗）。
    let target = weak;
    let toggle = div()
        .id(SharedString::from(format!(
            "tool-detail-language-{}",
            tool.name
        )))
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if show_english {
            theme.primary
        } else {
            theme.border
        })
        .text_color(if show_english {
            theme.primary
        } else {
            theme.muted_foreground
        })
        .text_sm()
        .cursor_pointer()
        .child(if show_english {
            "语言：English"
        } else {
            "语言：中文"
        })
        .click(theme, move |_, _, app| {
            let _ = target.update(app, |this, cx| {
                this.show_english = !this.show_english;
                cx.notify();
            });
        });

    let description = v_flex()
        .gap_1()
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .child(div().text_sm().child("工具描述"))
                .child(toggle),
        )
        .child(
            div()
                .text_sm()
                .child(shown_tool_description(tool, show_english)),
        );

    let mut params = v_flex().gap_2().child(
        h_flex()
            .items_center()
            .gap_2()
            .child(div().text_sm().child("参数")),
    );
    if tool.params.is_empty() {
        // `ToolDetailBody` 的两支：声明了 schema 但没有可填的属性时把原文贴出来，
        // 连 schema 都没有时才说「没有参数」——后者是「不用填」，前者是「有声明但
        // 没有东西可填」，混成一句会让读者以为注册表里什么都没写。
        params = match tool.empty_schema_json {
            Some(json) => params.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(json.to_string()),
            ),
            None => params.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("该工具没有参数。"),
            ),
        };
    } else {
        for param in tool.params {
            let mut head = h_flex()
                .items_center()
                .gap_2()
                .child(div().text_sm().child(param.name.to_string()))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(param.ty.to_string()),
                );
            if param.required {
                head = head.child(status_badge(theme, "必填", theme.primary));
            }
            params = params.child(
                v_flex().gap_1().child(head).child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(param_description(param).to_string()),
                ),
            );
        }
    }

    v_flex()
        .gap_3()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(theme.border)
        .bg(theme.secondary_hover)
        .child(meta)
        .child(description)
        .child(params)
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("测试输入不在桌面端：它要真的执行工具，而这里没有工具运行时。"),
        )
        .into_any_element()
}
