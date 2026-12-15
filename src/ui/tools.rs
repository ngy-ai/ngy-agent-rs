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
        ("file", "toolCategoryFile"),
        ("network", "toolCategoryNetwork"),
        ("shell", "toolCategoryShell"),
        ("computer", "toolCategoryComputer"),
        ("compute", "toolCategoryCompute"),
        ("interaction", "toolCategoryInteraction"),
        ("task", "toolCategoryTask"),
        ("other", "toolCategoryOther"),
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

/// 分类标题。表里的第二项是**键**（`toolCategoryFile` 这类），目录里长出来的新
/// 分类没有键、第二项就是分类名本身。`tr` 查不到就退回键名，两种情况一句搞定。
pub(crate) fn category_label(label: &'static str, lang: Lang) -> &'static str {
    tr(lang, label)
}

/// 分类标题带命中数：`桌面操作（2）`。数量是标题的一部分，不再单挂在右端一列
/// （ADR-070）——右端那一个 `text_xs` 在窄窗里离标题太远，读起来像另一列的数据。
///
/// 括号只跟着语言走：中文用全角，其余用 ASCII 括号，免得英文标题里出现一对
/// 中文字宽的空括号。
pub(crate) fn category_title(label: &'static str, lang: Lang, count: usize) -> String {
    let name = category_label(label, lang);
    match lang {
        Lang::ZhCn | Lang::ZhTw => format!("{name}（{count}）"),
        _ => format!("{name} ({count})"),
    }
}

/// Column widths shared by the tool header and its rows, so the two cannot drift
/// apart: the name column carries a second line of description, hence its width.
pub(crate) const TOOL_NAME_WIDTH: f32 = 420.;
pub(crate) const TOOL_PERMISSION_WIDTH: f32 = 200.;
pub(crate) const TOOL_PARAMS_WIDTH: f32 = 80.;

pub(crate) fn tool_header(theme: &Theme, lang: Lang) -> AnyElement {
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border);
    for (label, width) in [
        (tr(lang, "toolListName"), TOOL_NAME_WIDTH),
        (tr(lang, "toolListPermission"), TOOL_PERMISSION_WIDTH),
        (tr(lang, "toolListParams"), TOOL_PARAMS_WIDTH),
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
            .child(tr(lang, "toolListAgents")),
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
    lang: Lang,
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
                        .child(shorten(shown_tool_description(tool, show_english, lang), 140)),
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
                //
                // 这两句是句子，不是词：俄语 `Подтверждает запросы с ключом из хранилища`
                // 42 个字母，200 装不下；不给宽度，gpui 按 max-content 排它，文字直接画到
                // 右边的「参数」列上（2026-12-14 实拍：胶囊比字短，后半截露在外面）。
                // 外面这层定宽让句子在胶囊里折行——两行高，但每一行都读得到。
                .child(
                    div()
                        .w(px(TOOL_PERMISSION_WIDTH))
                        .min_w_0()
                        // 12 的右内边距是留给下一列的：德语 `Bestätigt sensible
                        // Lesezugriffe` 正好把 200 用满，胶囊右缘和「参数」的数字贴成
                        // 一个字（实拍读成 `Lesezugriffe2`）。
                        .pr_3()
                        .child(if tool.permission == "none" {
                            div()
                                .text_color(theme.muted_foreground)
                                .child(permission_label(tool.permission, lang))
                                .into_any_element()
                        } else {
                            status_badge(
                                theme,
                                permission_label(tool.permission, lang),
                                theme.warning,
                            )
                            .into_any_element()
                        }),
                ),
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
        .click(theme, move |_, window, app| {
            let _ = weak.update(app, |this, cx| {
                // 再点一次收起：源里关掉对话框是同一个意思；打开时顺手建测试表单。
                this.open_tool_detail(name, window, cx);
                cx.notify();
            });
        })
        .into_any_element()
}

/// `PERMISSION_LABEL_KEYS` from `toolMeta.js`; `none` is the fallback, matching
/// the store's `PERMISSION_NONE` default.
pub(crate) fn permission_label(permission: &str, lang: Lang) -> &'static str {
    match permission {
        "read" => tr(lang, "toolPermissionRead"),
        "write" => tr(lang, "toolPermissionWrite"),
        "exec" => tr(lang, "toolPermissionExec"),
        "computer" => tr(lang, "toolPermissionComputer"),
        "vault" => tr(lang, "toolPermissionVault"),
        _ => tr(lang, "toolPermissionNone"),
    }
}

/// `SCOPE_LABEL_KEYS` from `toolMeta.js`, `zh-CN` values. An unknown scope prints
/// itself, the way `translate(SCOPE_LABEL_KEYS[scope] || scope)` does there.
pub(crate) fn scope_label(scope: &str, lang: Lang) -> &str {
    match scope {
        "once" => tr(lang, "toolScopeOnce"),
        "session" => tr(lang, "toolScopeSession"),
        "always" => tr(lang, "toolScopeAlways"),
        other => other,
    }
}

/// `scopeSummary`: the answers a confirmation dialog may offer, or `-` when the tool
/// never asks — an empty cell would read as "unknown", which is a different claim.
pub(crate) fn scope_summary(tool: &ToolSpec, lang: Lang) -> String {
    if tool.scopes.is_empty() {
        return "-".to_string();
    }
    tool.scopes
        .iter()
        .map(|scope| scope_label(scope, lang))
        .collect::<Vec<&str>>()
        .join(" / ")
}

/// `tool.has_preview ? translate("yes") : translate("no")`.
pub(crate) fn preview_label(has_preview: bool, lang: Lang) -> &'static str {
    tr(lang, if has_preview { "yes" } else { "no" })
}

/// A tool's description as both readers show it: `ToolSpec::shown_description`
/// picks the language, and the page's own fallback handles a tool with neither —
/// `ToolRow` and `ToolDescription` both end their expression with
/// `|| translate("agentToolNoDescription")`, so an empty string is never printed.
pub(crate) fn shown_tool_description(
    tool: &ToolSpec,
    show_english: bool,
    lang: Lang,
) -> &'static str {
    let text = tool.shown_description(show_english);
    if text.is_empty() {
        tr(lang, "agentToolNoDescription")
    } else {
        text
    }
}

/// 注册表只给了两套描述：英文的 `description` 与中文的 `description_zh`。所以
/// 「跟着界面语言」只在简繁两档真的换了一种语言；法德俄三档的界面语言与 English
/// 对描述来说是同一个答案——那两档下那颗开关没有第二个状态可切，藏起来。
pub(crate) fn descriptions_follow_chinese(lang: Lang) -> bool {
    matches!(lang, Lang::ZhCn | Lang::ZhTw)
}

/// 实际该显示哪一套描述。开关只在这两档里有意义，其余档恒为英文。
pub(crate) fn description_in_english(lang: Lang, toggle_english: bool) -> bool {
    !descriptions_follow_chinese(lang) || toggle_english
}

/// 描述语言的开关：一枚图标按钮（`Languages`），按下去显示英文，松开显示界面语言那
/// 一套。图标而不是「语言：中文」四个字——这一栏右边只有这么大，而句子本身在
/// 悬停标签里（`toolDescriptionLanguage`）。
///
/// 没有第二个状态可切时不画：注册表只有中文与英文两套描述，法德俄三档的「界面语言」
/// 对描述来说就是英文，按下去什么都不会变。`None` 让调用点 `.children(..)` 直接跳过。
pub(crate) fn description_toggle(
    theme: &Theme,
    lang: Lang,
    english: bool,
    id: SharedString,
    weak: WeakEntity<Shell>,
) -> Option<AnyElement> {
    if !descriptions_follow_chinese(lang) {
        return None;
    }
    let target = weak;
    Some(
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded_md()
            .border_1()
            .border_color(if english { theme.primary } else { theme.border })
            .text_color(if english {
                theme.primary
            } else {
                theme.muted_foreground
            })
            .aria_label(tr(lang, "toolDescriptionLanguage"))
            // `Globe` 而不是 `Languages`：后者不在 gpui_kit_assets 的默认 106 个
            // 图标里（`default-icons.txt`），而 main.rs 注册的是 `Assets` 不是
            // `AllAssets` —— 路径加载不回来，gpui 就画一块空白（只在 debug 里
            // warn，界面上什么提示都没有）。2026-12-14 实拍踩到：按钮有框、里面空的。
            .child(Icon::new(gpui_kit::assets::IconName::Globe).size(px(16.)))
            .click(theme, move |_, _, app| {
                let _ = target.update(app, |this, cx| {
                    this.show_english = !this.show_english;
                    cx.notify();
                });
            })
            .into_any_element(),
    )
}

/// `ParamSchema`'s sentence for one argument. Every argument in the registry has
/// one (115/115), so this fallback is the rule rather than a row — kept because the
/// source's rule has it, and a hand-added tool may not.
pub(crate) fn param_description(param: &ToolParam, lang: Lang) -> &str {
    if param.description.is_empty() {
        tr(lang, "agentToolNoDescription")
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

/// The dialog's body, expanded under the row it belongs to.
///
/// `ToolDetailDialog` 上半截是 `ToolMeta` + `ToolDescription` + 参数表，下半截是测试
/// 表单（`ParameterInput` + `buildArguments` + `POST /api/tools/{name}/test`）。
/// 本端有执行器的 8 个核心工具（ADR-100）把参数与测试输入并排画在同一块里，并接上
/// 测试按钮与结果框（ADR-101）；未移植执行器的工具仍显示只读详情和一句说明。
pub(crate) fn tool_detail_block(
    theme: &Theme,
    tool: &ToolSpec,
    agents: &[Agent],
    show_english: bool,
    test: &ToolTestState,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    let implemented = agent_rs::tools::is_implemented(tool.name);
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
                .child(tr(lang, "toolNoAgents")),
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
            tr(lang, "toolListPermission"),
            status_badge(theme, permission_label(tool.permission, lang), gate_color)
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            tr(lang, "toolDetailScopes"),
            div()
                .text_sm()
                .child(scope_summary(tool, lang))
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            tr(lang, "toolDetailSource"),
            div()
                .text_xs()
                .child(tool.source.to_string())
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            tr(lang, "toolDetailPreview"),
            div()
                .text_sm()
                .child(preview_label(tool.has_preview, lang))
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            tr(lang, "toolDetailAgents"),
            who.into_any_element(),
        ));

    // 语言开关照源重复一次：窗口顶部那个在滚动后看不见，而详情里换语言时读的就是
    // 这一段。两个开关是同一个状态，源里的两个按钮也是这样（它那边还有一颗在参数
    // 标题旁，那颗只改描述语言、自己那一栏什么都不动，所以本端只画一颗）。
    let toggle = description_toggle(
        theme,
        lang,
        show_english,
        SharedString::from(format!("tool-detail-language-{}", tool.name)),
        weak.clone(),
    );

    let description = v_flex()
        .gap_1()
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .child(div().text_sm().child(tr(lang, "toolDetailDescription")))
                .children(toggle),
        )
        .child(
            div()
                .text_sm()
                .child(shown_tool_description(tool, show_english, lang)),
        );

    let mut params_head = h_flex()
        .items_center()
        .gap_2()
        .child(div().text_sm().child(tr(lang, "agentToolParams")));
    if implemented {
        // 左栏标题仍是「参数」，右栏标题与按钮就是源里测试表单那一栏的表头；
        // 每个输入框跟着自己的 schema 卡片走，不用再重复参数名。
        params_head = params_head.child(div().flex_1()).child(
            h_flex()
                .items_center()
                .gap_2()
                .child(div().text_sm().child(tr(lang, "toolTestPanel")))
                .child(tool_test_run_button(
                    theme,
                    test.running,
                    weak.clone(),
                    lang,
                )),
        );
    }
    let mut params = v_flex().gap_2().child(params_head);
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
                    .child(tr(lang, "toolNoParams")),
            ),
        };
    } else {
        for (index, param) in tool.params.iter().enumerate() {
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
                head = head.child(status_badge(theme, tr(lang, "agentToolRequired"), theme.primary));
            }
            let mut item = v_flex().gap_1().child(head).child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(param_description(param, lang).to_string()),
            );
            if implemented {
                if let Some(field) = test
                    .fields
                    .get(index)
                    .filter(|field| field.param.name == param.name)
                {
                    item = item.child(v_flex().w_full().pt_1().child(tool_test_field(
                        field,
                        index,
                        weak.clone(),
                        lang,
                    )));
                }
            }
            params = params.child(item);
        }
    }

    let footer = if implemented {
        tool_test_result_section(theme, tool, test, lang)
    } else {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr(lang, "toolTestNotAvailable"))
            .into_any_element()
    };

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
        .child(footer)
        .into_any_element()
}
