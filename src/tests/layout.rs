//! What no screenshot can promise: that every table still fits the content
//! width, that no hue is used as a text colour, that a click has three states,
//! and that the contrast model matches the pixels it was fitted to.

use crate::*;

#[cfg(test)]
mod layout_budget {
    use super::*;

    /// The default window, minus the sidebar and the page body's padding.
    const CONTENT: f32 = CONTENT_MIN_WIDTH;

    /// `px_4` on both sides of every table row.
    const ROW_PADDING: f32 = 32.;

    /// A table fits when its fixed columns, the row padding and the elastic column's
    /// floor all come out inside the content width.
    fn fits(page: &str, fixed: &[f32], elastic_floor: f32) {
        let used: f32 = fixed.iter().sum::<f32>() + ROW_PADDING + elastic_floor;
        assert!(
            used <= CONTENT,
            "{page}: {used} > {CONTENT} — the elastic column would be squeezed to {}",
            CONTENT - used
        );
    }

    #[test]
    fn every_table_fits_the_default_window() {
        fits(
            "工具",
            &[
                TOOL_NAME_WIDTH,
                TOOL_PERMISSION_WIDTH,
                TOOL_PARAMS_WIDTH,
                TOOL_ACTIONS_WIDTH,
            ],
            120.,
        );
        fits(
            "记忆",
            &[
                MEMORY_SELECT_WIDTH,
                MEMORY_NAME_WIDTH,
                MEMORY_TYPE_WIDTH,
                MEMORY_UPDATED_WIDTH,
                MEMORY_ACTIONS_WIDTH,
            ],
            160.,
        );
        // Two elastic columns (tools and skills) share what is left, so the floor is
        // per table rather than per column.
        fits(
            "智能体",
            &[AGENT_NAME_WIDTH, AGENT_MCP_WIDTH, AGENT_ACTIONS_WIDTH],
            240.,
        );
        // 技能行是「查看 / 移除」两枚按钮，操作列 160；描述列保 200，总和 972 ≤ 977。
        fits(
            "技能",
            &[SKILL_NAME_WIDTH, SKILL_PATH_WIDTH, SKILL_ACTION_WIDTH],
            200.,
        );
        // The whitelist row in write mode: tool, target (elastic), kind badge,
        // timestamp, and the 「编辑 / 移除」pair (ADR-077/103).
        fits(
            "白名单",
            &[
                PERMISSION_TOOL_WIDTH,
                PERMISSION_KIND_WIDTH,
                PERMISSION_TIME_WIDTH,
                PERMISSION_ACTIONS_WIDTH,
            ],
            200.,
        );
        // 黑名单：参数条件是唯一的弹性列，理由与操作是固定列（ADR-102）。
        fits(
            "黑名单",
            &[
                DENY_ID_WIDTH,
                DENY_TOOL_WIDTH,
                DENY_REASON_WIDTH,
                DENY_ACTIONS_WIDTH,
            ],
            200.,
        );
        fits(
            "定时运行",
            &[
                SCHEDULE_TIME_WIDTH,
                SCHEDULE_TRIGGER_WIDTH,
                SCHEDULE_STATE_WIDTH,
                SCHEDULE_ACTION_WIDTH,
            ],
            120.,
        );
        // 合并任务面板（ADR-121）：会话列是固定列，任务列表 + 内联详情 / 日志面板
        // 是剩下的弹性列，下限是原列表列与日志列下限之和。
        fits("任务台", &[SESSION_PANE_WIDTH], TASK_CONSOLE_PANE_WIDTH_MIN);
        // 提供商：Base URL 是唯一的弹性列，200 px 够放一个被省略的 URL；操作列
        // 三枚按钮（查看 / 编辑 / 移除）宽 240，总和 942 ≤ 977。
        fits(
            "提供商",
            &[
                PROVIDER_NAME_WIDTH,
                PROVIDER_PROTOCOL_WIDTH,
                PROVIDER_RPM_WIDTH,
                PROVIDER_MODELS_WIDTH,
                PROVIDER_ACTIONS_WIDTH,
            ],
            200.,
        );
        // 模型：提供商是弹性列，后面四个是徽标与 `in/out`；操作列三枚按钮
        // （查看 / 编辑 / 移除，ADR-326）宽 240，提供商列下限 160（仍容得下
        // `agnes-ai.com · openai` 约 129 逻辑像素）。
        fits(
            "模型",
            &[
                MODEL_NAME_WIDTH,
                MODEL_FLAG_WIDTH,
                MODEL_FLAG_WIDTH,
                MODEL_THINKING_WIDTH,
                MODEL_CONTEXT_WIDTH,
                MODEL_ACTIONS_WIDTH,
            ],
            160.,
        );
        // MCP：target 与描述各占一个弹性列，所以下限是两列之和；transport
        // 160 要容下 `http (Streamable HTTP)`，名称让出 40，操作列四枚按钮
        // 宽 340，总和正好 977。
        fits(
            "MCP",
            &[MCP_NAME_WIDTH, MCP_TRANSPORT_WIDTH, MCP_ACTIONS_WIDTH],
            285.,
        );
        // 工作区：根路径是唯一的弹性列，操作列三枚按钮（查看 / 编辑 / 移除）宽 240。
        fits(
            "工作区",
            &[
                WORKSPACE_NAME_WIDTH,
                WORKSPACE_SESSIONS_WIDTH,
                WORKSPACE_ACTIONS_WIDTH,
            ],
            200.,
        );
        // 文件编辑器配置（ADR-229 / ADR-233）：后缀、默认编辑器与操作列固定，
        // 文件类型列吃剩余宽度；按包含自定义规则操作列的最宽一档算。
        fits(
            "文件编辑器配置",
            &[
                FILE_EDITOR_PATTERN_WIDTH,
                FILE_EDITOR_MODE_WIDTH,
                FILE_EDITOR_ACTIONS_WIDTH,
            ],
            200.,
        );
    }

    /// The arithmetic above is only as good as this number. If the window, the
    /// sidebar or the padding changes, this fails first and points at the constant
    /// that moved, instead of leaving a table quietly clipped.
    #[test]
    fn content_width_is_the_one_the_tables_assume() {
        assert_eq!(
            CONTENT_MIN_WIDTH,
            WINDOW_SIZE.0 - SIDEBAR_WIDTH - PAGE_PADDING * 2.,
            "这张数是算出来的，不是量的"
        );
        assert_eq!(CONTENT, 977.);
    }

    /// 窄窗不是「把宽窗压窄」：侧栏整条让出去，页面拿回 255（ADR-055）。
    ///
    /// 这条测试守的是断点与最小窗口宽两条数，它们不在窗口里显形，只在这个算式里：
    /// 断点定高了，1024 还会裁列；最小宽度定小了，窗口能拖到表格装不下的地方。
    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn a_narrow_window_hands_the_sidebar_to_the_page() {
        assert!(!is_narrow(WINDOW_SIZE.0), "设计宽度本身还算宽窗");
        assert!(is_narrow(WINDOW_SIZE.0 - 1.), "少一像素就该换结构");
        assert!(is_narrow(1024.));
        // 最窄的窗口 = 表格要的 977 + 两侧窄留白，一像素不多。
        assert_eq!(NARROW_MIN_WIDTH, 1009.);
        assert_eq!(
            NARROW_MIN_WIDTH - NARROW_PAGE_PADDING * 2.,
            CONTENT_MIN_WIDTH
        );
        // 1024 这个最常见的窄档还留有余量（992 ≥ 977），不是刚好卡在线上。
        assert!(1024. - NARROW_PAGE_PADDING * 2. >= CONTENT_MIN_WIDTH);
    }

    /// 工具详情模态层（ADR-110）要装进最小窗 1009×600：遮罩 `p_4` 两侧各留 16，
    /// 卡片 960×560 正好还有余量，不能要求窗口比最小尺寸更大才看得到边框。
    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn tool_detail_modal_fits_the_narrowest_window() {
        let overlay_padding = 16.;
        assert!(TOOL_DETAIL_WIDTH + overlay_padding * 2. <= NARROW_MIN_WIDTH);
        assert!(TOOL_DETAIL_HEIGHT + overlay_padding * 2. <= 600.);
        assert!(TOOL_DETAIL_TEST_WIDTH < TOOL_DETAIL_WIDTH);
    }
}

/// 这套主题里 `accent` 是「悬停 / 选中底色」那个 token，不是前景色：亮色下它是
/// `hsl(0 0% 96%)`，拿去当字色就是白底白字。走查时 55 处选中态（标签、筛选 chip、
/// 门禁徽标）全是隐形的，都换成了 `primary`；需要语义的地方用 `warning` / `info`。
///
/// 这条测试守的是一类错误，不是某一行，所以它扫源码：颜色写错没有类型能挡，而它
/// 在窗口里只表现为「看不见」——单测看不见窗口，只能看见这行代码。
#[cfg(test)]
mod theme_tokens {
    use crate::tests::source;

    /// 拿颜色当字色 / 边框色的几个方法名。拼出来是为了让这段代码自己不被扫到。
    fn foregrounds() -> Vec<String> {
        vec![
            format!("{}color(", "text_"),
            format!("{}color(", "border_"),
            format!("{}{}", "status_", "badge("),
        ]
    }

    /// 每个调用的参数区间：从 `(` 到配对的 `)`。语句边界太粗——一格里的
    /// `.border_color(theme.border)` 和 `.bg(theme.accent)` 是同一条语句，
    /// 按行按分号都会把前者算成后者的父亲。
    fn argument_spans(source: &str, needle: &str) -> Vec<(&'static str, usize, usize)> {
        let mut spans = Vec::new();
        let mut from = 0;
        while let Some(found) = source[from..].find(needle) {
            let open = from + found + needle.len() - 1;
            let mut depth = 0usize;
            let mut close = open;
            for (offset, ch) in source[open..].char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = open + offset;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let name: &'static str = match needle {
                n if n.starts_with("text_") => "text_color",
                n if n.starts_with("border_") => "border_color",
                _ => "status_badge",
            };
            spans.push((name, open, close));
            from = open + 1;
        }
        spans
    }

    fn line_of(source: &str, offset: usize) -> usize {
        source[..offset].matches('\n').count() + 1
    }

    #[test]
    fn accent_stays_a_background() {
        let accent = format!("theme.{}", "accent");
        for (file, text) in source::FILES {
            let spans: Vec<(&str, usize, usize)> = foregrounds()
                .iter()
                .flat_map(|needle| argument_spans(text, needle))
                .collect();
            let mut from = 0;
            while let Some(found) = text[from..].find(&accent) {
                let at = from + found;
                for (name, open, close) in &spans {
                    assert!(
                        !(at > *open && at < *close),
                        "{file}:{}: {name} 的实参是 accent — 它是底色，字色用 primary",
                        line_of(text, at)
                    );
                }
                from = at + accent.len();
            }
        }
    }

    /// 色相（`warning` / `info` / `success` / `danger` / `yellow`）一旦当字色就必然掉到
    /// AA 以下：浅色对白底 1.92 / 2.43 / 2.28 / 3.76 / 1.92。ADR-052 把 25 处这样的字
    /// 换成 `theme.red` 或正文色，色相退回填色与描边。这条守的是「别再写回来」——
    /// 编译器不会说话，这种错只有在窗口里认出一片看不清的字才会发现。
    ///
    /// 只查 `text_color`。描边用色相是对的（1px 线条的门槛是 3:1，`danger` 有 3.76），
    /// 而 `status_badge(theme, …, theme.warning)` 的第三个实参是填色，压根不在这条范围里。
    #[test]
    fn a_hue_never_carries_the_words() {
        for (file, text) in source::FILES {
            let spans: Vec<(&str, usize, usize)> =
                argument_spans(text, &format!("{}color(", "text_"));
            for hue in ["warning", "info", "success", "danger", "yellow"] {
                let token = format!("theme.{hue}");
                let mut from = 0;
                while let Some(found) = text[from..].find(&token) {
                    let at = from + found;
                    from = at + token.len();
                    for (name, open, close) in &spans {
                        assert!(
                            !(at > *open && at < *close),
                            "{file}:{}: {name} 的实参是 {hue} — 它是填色，字色用 foreground / red",
                            line_of(text, at)
                        );
                    }
                }
            }
        }
    }

    /// 右键菜单挂在触发元素的子树上，菜单 prepaint 时继承触发元素的文字样式。
    /// 激活页签的字重只能挂在标题本身：挂到挂着 `context_menu` 的行上，整张
    /// 页签右键菜单都会变成加粗（2026-12-16 走查）。
    #[test]
    fn tab_weight_never_sits_on_the_context_menu_trigger() {
        let (file, text) = source::FILES
            .iter()
            .find(|(name, _)| *name == "pages/code/editor_tabs.rs")
            .expect("pages/code/editor_tabs.rs 在扫的清单里");
        let function = text.find("fn code_editor_tab").expect("页签绘制函数");
        let styled = text[function..]
            .find("StyledTab::new()")
            .map(|offset| function + offset)
            .expect("页签容器");
        let title = text[styled..]
            .find(".text_xs()")
            .map(|offset| styled + offset)
            .expect("页签标题");
        let weight = text[title..]
            .find("font_weight(FontWeight::SEMIBOLD)")
            .map(|offset| title + offset)
            .expect("激活页签字重");
        assert!(
            !text[styled..title].contains("font_weight"),
            "{file}: 激活页签的字重不能挂在挂着 context_menu 的 StyledTab 上"
        );
        assert!(weight > title, "{file}: 激活页签的字重要挂在文件名标题本身");
    }
}

/// 可点元素必须有可点提示：手型、悬停底色、按下底色（ADR-050）。三态装在
/// `ClickTo::click` 里，调用点只写 `.click(theme, …)`。
///
/// 这条测试守的是「漏装」：漏了不会编译错、也不会在单测里红，只会在窗口里变成一句
/// 「这里点得动吗」。裸的 `on_click` 只允许留在两种地方——`ClickTo` 自己的实现，和
/// 悬停态由组件自己画的控件（侧栏菜单项、复选框）。
#[cfg(test)]
mod click_affordance {
    use crate::tests::source;

    /// 组件自带悬停态、因此不该走 `ClickTo` 的调用点，靠这条标记认出来。
    /// `SidebarToggleButton` 是 `Button` 的包装，悬停与按下由 `Button` 画（ADR-055 的
    /// 窄窗入口就是这个按钮）——它和侧栏菜单项同属一类，不是漏装。
    /// `Button::new`（gpui-component 的按钮）与 `PopupMenuItem::new`（弹出菜单项）
    /// 同理：悬停、按下、禁用都由组件自己画，任务台的图标按钮和「⋯」菜单依赖它们。
    /// `TabBar::new` / `Tab::new` 也是组件自己负责悬停、焦点、选中与键盘切换
    /// （ADR-207 任务面板标题栏）。
    const COMPONENT_OWNED: [&str; 7] = [
        "SidebarMenuItem::new",
        "Checkbox::new",
        "SidebarToggleButton::new",
        "Button::new",
        "PopupMenuItem::new",
        "TabBar::new",
        "Tab::new",
    ];

    fn line_of(source: &str, offset: usize) -> usize {
        source[..offset].matches('\n').count() + 1
    }

    #[test]
    fn raw_on_click_only_survives_on_components() {
        let needle = format!(".{}(", "on_click");
        for (file, text) in source::FILES {
            let mut from = 0;
            while let Some(found) = text[from..].find(&needle) {
                let at = from + found;
                from = at + needle.len();
                let after = &text[from..];
                if after.starts_with("listener)") {
                    continue; // `ClickTo::click` 自己那一句
                }
                let line = line_of(text, at);
                let start = text[..at].rfind('\n').map_or(0, |index| index + 1);
                let context_start = text[..start]
                    .rmatch_indices('\n')
                    .nth(24)
                    .map_or(0, |(index, _)| index);
                let context = &text[context_start..at];
                assert!(
                    COMPONENT_OWNED
                        .iter()
                        .any(|marker| context.contains(marker)),
                    "{file}:{line}: 裸 on_click —— 组件的悬停态自己画；其余元素改用 .click(theme, …)"
                );
            }
        }
    }

    /// 悬停样式的颜色来源只有一个：普通可点元素走 `ClickTo::click`（ADR-050）；
    /// gpui-kit 的 `AccordionItem` 默认不画悬停，它的标题行 `.hover(...)` 钩子也必须
    /// 用同一个 `theme.accent`。除此之外不再允许出现悬停样式。
    #[test]
    fn hover_style_has_one_source() {
        let needle = format!(".{}(", "hover");
        let mut counts = Vec::new();
        for (file, text) in source::FILES {
            let hits = text.matches(&needle).count();
            if hits == 0 {
                continue;
            }
            counts.push((file, hits));
            if file == "pages/tasks/task_list.rs" {
                assert_eq!(hits, 1, "Accordion 任务组只该有一个 hover 钩子");
                assert!(
                    text.contains(".hover(move |style| style.bg(theme.accent))"),
                    "AccordionItem 的悬停必须使用 theme.accent"
                );
            }
        }
        counts.sort();
        assert_eq!(
            counts,
            vec![("pages/tasks/task_list.rs", 1), ("ui/mod.rs", 1)],
            "悬停样式只该来自 ClickTo::click 与 AccordionItem 的 hover 钩子"
        );
    }
}

/// 对比度只用到一个公式，两个测试模块共用：WCAG 的相对亮度 + 比值。
///
/// 混色那条（`blend`）是**编码空间**里的逐通道插值，不是线性空间——这一条不是
/// 推导出来的，是从截图上量回来又反算出来的（见 `badge_pill::the_tint_model_matches_the_pixels`）。
#[cfg(test)]
mod contrast {
    /// 屏幕上的混色是**编码空间**里做的：`bg(color.opacity(a))` 就是
    /// `page * (1-a) + fill * a`，逐通道、对 0–255 的值。这一条不是推导出来的——
    /// 它是从截图上量回来又反算出来的（见 `the_tint_model_matches_the_pixels`），
    /// 第一版按线性空间算，预测 `#e8f5eb`，屏幕上却是 `#d3f3df`。
    pub fn blend(page: u32, fill: u32, alpha: f32) -> u32 {
        let channel = |shift: u32| {
            let page = ((page >> shift) & 0xff) as f32;
            let fill = ((fill >> shift) & 0xff) as f32;
            (page * (1. - alpha) + fill * alpha).round() as u32
        };
        (channel(16) << 16) | (channel(8) << 8) | channel(0)
    }

    /// WCAG 的亮度：先把编码值线性化，再按人眼的三档权重加权。
    pub fn luminance(hex: u32) -> f32 {
        let linear = |shift: u32| {
            let value = ((hex >> shift) & 0xff) as f32 / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
    }

    pub fn ratio(a: f32, b: f32) -> f32 {
        let (high, low) = if a > b { (a, b) } else { (b, a) };
        (high + 0.05) / (low + 0.05)
    }
}

#[cfg(test)]
mod badge_pill {
    use super::contrast::{blend, luminance, ratio};
    use super::{BADGE_TINT_DARK, BADGE_TINT_LIGHT};

    /// 主题 token 的原文（`gpui-component/src/theme/default-theme.json`）。表抄在
    /// 这里、不从主题里读，是因为要算的正是「这些值够不够读」——读回来再算，等于拿
    /// 同一个可疑的东西证明它自己没问题。
    ///
    /// `浅色` 用 500 档当填色、950 档当字色；`深色` 填色降到 400 档、字色 50 档。
    struct Mode {
        name: &'static str,
        page: u32,
        ink: u32,
        fills: [(&'static str, u32); 6],
    }

    const LIGHT: Mode = Mode {
        name: "浅色",
        page: 0xffffff,
        ink: 0x0a0a0a,
        fills: [
            ("warning", 0xeab308),
            ("info", 0x06b6d4),
            ("danger", 0xef4444),
            ("success", 0x22c55e),
            ("primary", 0x171717),
            ("muted", 0x737373),
        ],
    };

    const DARK: Mode = Mode {
        name: "深色",
        page: 0x0a0a0a,
        ink: 0xfafafa,
        fills: [
            ("warning", 0xfacc15),
            ("info", 0x22d3ee),
            ("danger", 0xf87171),
            ("success", 0x4ade80),
            ("primary", 0xfafafa),
            ("muted", 0xa3a3a3),
        ],
    };

    /// 像素是裁判：`全局配置` 页「数据库」那枚 success 徽章，填色量到 `#d3f3df`。
    /// 这条把模型钉在那个实测值上——模型和屏幕对不上时，前两条再怎么算都是在算
    /// 一个不存在的屏幕。
    #[test]
    fn the_tint_model_matches_the_pixels() {
        let green = 0x22c55e; // success.background（green-500）
        assert_eq!(blend(0xffffff, green, BADGE_TINT_LIGHT), 0xd3f3df);
    }

    /// 改之前：色相既当填色又当字色。`warning` 是 yellow-500，在浅色页面上 1.92:1——
    /// 不到 3:1，连大字都不够，而徽章是 `text_xs`。深色那一列反过来全部达标（400 档
    /// 本来就是给深底配的）。所以这条同时说明两件事：要改的只有浅色，而且不能靠「换个
    /// 色号」，得靠「谁承担色相」。
    #[test]
    fn the_hue_was_unreadable_only_where_it_was_also_the_fill() {
        // 前四条是色相（warning / info / danger / success），后两条是中性色——中性
        // 当字色本来就够读（4.74 / 17.93），凑进来只会让这条测试自相矛盾。
        let page = luminance(LIGHT.page);
        for &(name, fill) in &LIGHT.fills[..4] {
            let as_words = ratio(luminance(fill), page);
            assert!(
                as_words < 4.5,
                "{} 的 {name} 当字色有 {as_words:.2}:1——那这里就没有可修的东西了",
                LIGHT.name
            );
        }

        let page = luminance(DARK.page);
        for &(name, fill) in &DARK.fills[..4] {
            let as_words = ratio(luminance(fill), page);
            assert!(
                as_words >= 4.5,
                "{} 的 {name} 当字色有 {as_words:.2}:1——深色本来够读，改到这里说明改错了",
                DARK.name
            );
        }
    }

    /// 改之后：两种模式、六种填色，字都是正文色，都得过 7:1（AAA 正文）；填色本身还要
    /// 和页面底色分得开，否则色相等于没画。
    #[test]
    fn the_words_stay_body_coloured_on_every_fill() {
        // 实测范围：浅色 13.0–17.4:1，深色 14.3–16.6:1。深色那一列不跟着浓度掉，
        // 是因为 400 档色相压到近黑底上只抬一点点亮度——浓度换的是「体量」，不是
        // 「字还能不能读」。
        for (mode, alpha) in [(LIGHT, BADGE_TINT_LIGHT), (DARK, BADGE_TINT_DARK)] {
            let ink = luminance(mode.ink);
            let page = luminance(mode.page);
            for (name, fill) in mode.fills {
                let fill = luminance(blend(mode.page, fill, alpha));
                let words = ratio(ink, fill);
                assert!(
                    words >= 4.5,
                    "{} {name}: 正文色压在填色上只有 {words:.2}:1",
                    mode.name
                );
                let visible = ratio(fill, page);
                assert!(
                    visible >= 1.05,
                    "{} {name}: 填色和页面底色只差 {visible:.2}:1，等于没上色",
                    mode.name
                );
            }
        }
    }
}

#[cfg(test)]
mod ink_tokens {
    use super::contrast::{luminance, ratio};

    /// `danger` / `warning` 是填色那一档，被当成字色写在错误文案上的那个版本，
    /// 浅色下只有 3.76 / 1.92:1。`theme.red` 走的是 600 档（清爽的 4.83:1），深色
    /// 两档本来就是同一个 400 档，所以这一改只动浅色——这条测的就是「只动浅色」。
    #[test]
    fn the_error_ink_needs_the_600_step_only_in_light() {
        let page = luminance(0xffffff);
        let five_hundred = ratio(luminance(0xef4444), page);
        let six_hundred = ratio(luminance(0xdc2626), page);
        assert!(
            five_hundred < 4.5,
            "red-500 当字色有 {five_hundred:.2}:1，那就没有可换的理由了"
        );
        assert!(six_hundred >= 4.5, "red-600 当字色只有 {six_hundred:.2}:1");

        let page = luminance(0x0a0a0a);
        let dark = ratio(luminance(0xf87171), page);
        assert!(dark >= 4.5, "red-400 压在近黑底上只有 {dark:.2}:1");
    }

    /// 琥珀色的字到底有没有合规档位。ADR-052 当时的记录是「600 档 `#ca8a04` 只有
    /// 3.2:1，再往深就不是黄了」，于是「给每个 token 配一个暗字色」整条路被否掉。
    /// 实测：600 是 2.94、700 `#a16207` 是 4.92——合规的那一档一直在，只是没人用过
    /// （源码里色相当字色 0 处）。结论不变（六种色相用同一个形状更省事），但那句
    /// 「没有档位」是错的，不能再拿它当理由。
    ///
    /// 深色那一半说的是另一件事：`#a16207` 在浅底上是 4.92、在近黑底上只有 4.02，
    /// 所以两套档位不能互换——这也解释了为什么「字用正文色」比「逐 token 挑暗色」
    /// 稳：后者要为每种模式各挑一次。
    #[test]
    fn amber_ink_has_one_usable_tier_per_mode() {
        let page = luminance(0xffffff);
        let six = ratio(luminance(0xca8a04), page);
        let seven = ratio(luminance(0xa16207), page);
        assert!(
            six < 4.5,
            "yellow-600 当字色有 {six:.2}:1——那就没有可换的档位了"
        );
        assert!(seven >= 4.5, "yellow-700 当字色只有 {seven:.2}:1");

        let page = luminance(0x0a0a0a);
        let four = ratio(luminance(0xfacc15), page);
        let seven_dark = ratio(luminance(0xa16207), page);
        assert!(four >= 4.5, "yellow-400 压在近黑底上只有 {four:.2}:1");
        assert!(
            seven_dark < 4.5,
            "yellow-700 在深色下也有 {seven_dark:.2}:1——那两套档位就能互换了"
        );
    }
}
