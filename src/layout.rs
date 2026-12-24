//! Every number the layout is built on: the design window, the sidebar, the
//! content width the tables assume, and each table's fixed columns.
//!
//! They are in one place because a column added on a page has to be paid for
//! out of `CONTENT_MIN_WIDTH`; a test spends that budget (ADR-027/055), so
//! the numbers and the sum live side by side.

/// The window the app opens with, and the frame the layout budget is checked
/// against. Named because two places compute with it: `main` opens the window, and
/// the `layout_budget` test asks whether a page's fixed columns still fit inside it.
pub(crate) const WINDOW_SIZE: (f32, f32) = (1280., 800.);

/// `SidebarCollapsible::None`, so the sidebar is always at its default 255 px
/// (`gpui-component/src/sidebar/mod.rs::DEFAULT_WIDTH`, private to that crate).
/// `render` also subtracts it when computing the width left for the middle
/// task console.
pub(crate) const SIDEBAR_WIDTH: f32 = 255.;

/// `p_6` on the page body. Both sides, hence two of them in the budget.
pub(crate) const PAGE_PADDING: f32 = 24.;

/// 表格按这个宽度设计（= 默认窗口减侧栏与页面留白，见 `layout_budget`）。页面以它
/// 为宽度下限：窗口更窄时整页横向滚动，而不是把最右一列裁在窗口外（ADR-049）。
pub(crate) const CONTENT_MIN_WIDTH: f32 = 977.;

/// 窄窗的断点就是设计宽度本身（ADR-055）。1280 以下是「977 的表格 + 255 的侧栏 +
/// 两侧留白」算不平的区间——不是某张表超预算，而是三样加起来必然超。所以门槛取在
/// 1280 而不是某个更小的整数：只要窗口比它窄，页面就没有它被设计时的宽度。
pub(crate) const NARROW_BELOW: f32 = WINDOW_SIZE.0;

/// 窄窗下页面的留白。24 是宽窗的呼吸感，窄窗下省下来的是实打实的内容宽度。
pub(crate) const NARROW_PAGE_PADDING: f32 = 16.;

/// 窗口能缩到的最小宽度：再窄，977 的表格就装不下了。往下走只能靠横向滚动，而
/// gpui 0.1.22 不画滚动条（ADR-059 试过两种接法都不行），屏幕上就变成「表格好像
/// 少了一列」。所以这条数由下面两行推出来，不是拍的。
pub(crate) const NARROW_MIN_WIDTH: f32 = CONTENT_MIN_WIDTH + NARROW_PAGE_PADDING * 2.;

pub(crate) fn is_narrow(width: f32) -> bool {
    width < NARROW_BELOW
}

/// 工作台「智能体」任务行在单行里放下标题 + 整组元信息（状态 / 时间 / 模型 /
/// 智能体徽标 + 「⋯」菜单）所需的最小内容宽度。低于它时元信息组先收起，
/// 点行首的展开箭头后在标题下方一行显示（ADR-151）。
pub(crate) const TASK_ROW_INLINE_META_MIN_WIDTH: f32 = 500.;

/// 任务台列左右留白。原为 `page_padding + 12`（宽窗 36）；用户指出任务列表
/// 两侧空白过宽，要求减半，宽窗即 18、窄窗 14（ADR-190）。
pub(crate) fn task_column_side_padding(page_padding: f32) -> f32 {
    (page_padding + 12.) / 2.
}

/// 任务行内容区可用宽度：任务台列左右留白 `task_column_side_padding`、行卡片
/// `px_2` 与 1 px 边框两侧都扣掉。`console_width` 是中间「智能体」面板的
/// 实际宽度（逻辑像素）。
pub(crate) fn task_row_content_width(console_width: f32, page_padding: f32) -> f32 {
    (console_width - (task_column_side_padding(page_padding) + 8.) * 2. - 2.).max(0.)
}

/// 任务行能不能把元信息组并排放在标题右边：宽度够就保持单行（ADR-122），
/// 不够就收起，只在展开后在标题下一行显示（ADR-151）。
pub(crate) fn task_row_inline_meta(console_width: f32, page_padding: f32) -> bool {
    task_row_content_width(console_width, page_padding) >= TASK_ROW_INLINE_META_MIN_WIDTH
}

/// The task console's left session pane; the merged list + detail pane takes the rest.
pub(crate) const SESSION_PANE_WIDTH: f32 = 240.;
/// 工作台文件列左缘拖动带宽度（逻辑像素）：gpui-base 的 `resize_handle` 贴边
/// 摆放（`inside(HandleEdge::Leading)`）时是 1px 发丝线 + 4px 内边距。停靠态里的
/// HTML 预览是压在 GPUI 上的原生 WebView2 子窗口，必须从这条带子右侧开始摆，
/// 文件列手柄才收得到鼠标（ADR-155）。
pub(crate) const FILE_COLUMN_HANDLE_BAND_WIDTH: f32 = 5.;
/// 任务台合并面板里原任务列表列的基准宽度（ADR-121 把详情/日志折进任务项下边，
/// 面板不再拆成两列）。只在设计预算测试里用，所以标 `cfg(test)`。
#[cfg(test)]
pub(crate) const TASK_PANE_WIDTH: f32 = 320.;
/// 原任务台日志列在预算里保的下限（ADR-121）。
#[cfg(test)]
pub(crate) const TASK_LOG_PANE_WIDTH_MIN: f32 = 240.;
/// 运行中任务的确认 / 提问弹窗宽度：源 `PermissionPrompt` / `QuestionPrompt`
/// 都使用 `Modal wide`（920）；最小窗口 1009 两侧仍有余量。
pub(crate) const TASK_PROMPT_WIDTH: f32 = 920.;
/// 事件文本清洗模态（源 `EventTextCleanDialog`）同样使用 `Modal wide`（920）。
pub(crate) const EVENT_CLEAN_WIDTH: f32 = 920.;
/// 合并后的任务面板（任务列表 + 内联任务详情 / 任务日志）在设计预算里保的下限：
/// 原列表列 320 + 日志列下限 240（ADR-121），只由 `layout_budget` 的
/// `fits("任务台", …)` 使用；拖动分隔线的夹取下限另见
/// `WORKBENCH_CONSOLE_PANE_MIN_WIDTH`（300，ADR-140/144）。
#[cfg(test)]
pub(crate) const TASK_CONSOLE_PANE_WIDTH_MIN: f32 = TASK_PANE_WIDTH + TASK_LOG_PANE_WIDTH_MIN;

/// 事件明细「原始文本」页签里只读 JSON 编辑器的封顶高度，照 `EventDetail.jsx` 的
/// `LLM_EDITOR_HEIGHT` / `DEFAULT_EDITOR_HEIGHT`：模型请求/响应的载荷长，给 450；
/// 其余事件 150。内联任务日志量到视口后改按红框可用高度封顶（ADR-324），这两个
/// 常量仍作首帧 / 编辑器在视口外时的兜底，以及独立事件窗口的封顶。
pub(crate) const EVENT_RAW_LLM_HEIGHT: f32 = 450.;
pub(crate) const EVENT_RAW_DEFAULT_HEIGHT: f32 = 150.;

/// 事件卡底部的 `py_1`（4）与 `border_1`（1）。计算红框可用高度时留出这 5px，
/// 让卡片底边完整落在日志视口内，而不是被视口下沿裁掉。
pub(crate) const EVENT_RAW_BOTTOM_INSET: f32 = 5.;

/// 事件详情「友好展示」里字段表的标签列宽：最长的中文标签（输出长度上限）和
/// 英文标签（Supports tool calls）都放得下，长值交给右侧列折行或省略。
pub(crate) const EVENT_FIELD_LABEL_WIDTH: f32 = 140.;

/// gpui-component `Editor` 的行高比例（`EDITOR_LINE_HEIGHT = 1.5`）与 Medium 输入框
/// 的上下内边距 / 边框（`input_py` 8 + 1px border，每侧共 9）。
const EVENT_RAW_LINE_HEIGHT_RATIO: f32 = 1.5;
const EVENT_RAW_EDITOR_VERTICAL_CHROME: f32 = 18.;

/// 按可见显示行数算原始文本编辑器的内容高度：行 × 等宽字号 × 1.5，加上上下
/// 内边距与边框，封顶 `max_height`。行数由调用方给：独立窗口按原始文本行数，
/// 内联任务日志用编辑器布局后的显示行（含软换行与折叠）。
pub(crate) fn raw_editor_height_for_rows(rows: usize, mono_font_size: f32, max_height: f32) -> f32 {
    let rows = rows.max(1) as f32;
    (rows * mono_font_size * EVENT_RAW_LINE_HEIGHT_RATIO + EVENT_RAW_EDITOR_VERTICAL_CHROME)
        .min(max_height)
}

/// 独立事件窗口里「原始文本」编辑框按实际行数定高：行 × 等宽字号 × 1.5，加上
/// 上下内边距与边框；封顶沿用 `EVENT_RAW_LLM_HEIGHT`，超出仍由编辑器自己滚动。
/// 这样短 JSON 的编辑框只比内容多一小段底部留白，而不是固定占满 150/450。
pub(crate) fn raw_editor_fitted_height(raw: &str, mono_font_size: f32, max_height: f32) -> f32 {
    raw_editor_height_for_rows(raw.split('\n').count(), mono_font_size, max_height)
}

/// 内联任务日志里「原始文本」编辑器的可用高度（用户截图里的红框）：从编辑器
/// 可见顶边到日志滚动视口底边，再扣掉事件卡底部内边距与边框。视口或编辑器还
/// 没量到（0 高 / 顶在 0），或编辑器完全在视口下方时返回 `None`，调用方沿用
/// 旧封顶高。
pub(crate) fn raw_editor_available_height(
    viewport_top: f32,
    viewport_bottom: f32,
    editor_top: f32,
    bottom_inset: f32,
) -> Option<f32> {
    if viewport_bottom <= viewport_top || editor_top <= 0. || editor_top >= viewport_bottom {
        return None;
    }
    let visible_top = editor_top.max(viewport_top);
    Some((viewport_bottom - visible_top - bottom_inset).max(0.))
}

/// 内联任务日志「原始文本」编辑器的最终高度：内容比红框短时刚好包住内容，
/// 内容超出时占满红框并由编辑器自己滚动。事件贴近视口底边时红框很小，也照样
/// 按红框截断，不把编辑器底边撑到输入区后面。
pub(crate) fn raw_editor_inline_height(
    rows: usize,
    mono_font_size: f32,
    available_height: f32,
) -> f32 {
    raw_editor_height_for_rows(rows, mono_font_size, available_height.max(0.))
}

/// 独立事件窗口里「原始文本」编辑框之外的高度：`p_4` 上下留白 32、时间/标题行
/// `text_xs`（0.75rem × 1.618 行高）、页签按钮 32、两处 `gap_2` 共 16，再加 1px
/// 取整余量；底部只留这一点空白。
pub(crate) const EVENT_WINDOW_RAW_CHROME_HEIGHT: f32 =
    32. + 0.75 * 16. * std::f32::consts::GOLDEN_RATIO + 8. + 32. + 8. + 1.;

/// 独立事件窗口切到「原始文本」时，窗口视口高度按「边框外固定部分 + 编辑框」收缩，
/// 只保留一点底部留白；高度由窗口 `window.resize` 应用到内容区。窗口最大化时不
/// 调用（ADR-336），保持用户选定的高度。
pub(crate) fn event_window_raw_viewport_height(editor_height: f32) -> f32 {
    EVENT_WINDOW_RAW_CHROME_HEIGHT + editor_height
}

/// 独立事件窗口切页签后的目标窗口高度；`None` 表示保持当前高度不变。
///
/// 最大化窗口不能调用 `window.resize`：Windows 上它走 `SetWindowPos`，会把
/// 最大化窗口还原成指定高度，表现为点击「原始文本」后窗口突然只剩半高
/// （ADR-336）。普通窗口仍沿用 ADR-158-2：切到原始文本按内容收紧，切走时
/// 恢复进入前的高度。
pub(crate) fn event_window_tab_resize_height(
    maximized: bool,
    to_raw: bool,
    restore_height: Option<f32>,
    raw_editor_height: f32,
) -> Option<f32> {
    if maximized {
        return None;
    }
    if to_raw {
        Some(event_window_raw_viewport_height(raw_editor_height))
    } else {
        restore_height
    }
}

/// Column widths for the memory table, shared by header and rows: the note name is
/// the longest stable field, `description` absorbs the rest because it is prose.
/// 俄语类型名（如「Предпочтение пользователя」）在 96 px 下会折成两行，156 可单行；
/// 更新时间 140 仍放得下完整 UTC 时间，名称让出 20 px。
pub(crate) const MEMORY_NAME_WIDTH: f32 = 200.;
pub(crate) const MEMORY_TYPE_WIDTH: f32 = 156.;
pub(crate) const MEMORY_UPDATED_WIDTH: f32 = 140.;
/// 操作列 240：记忆行现有「查看 / 编辑 / 删除」三枚按钮，俄语 / 德语并排约 230。
/// 选择 36 + 名称 200 + 类型 156 + 更新时间 140 + 操作 240 + 行内边距 32 +
/// 描述下限 160 = 964 ≤ 977。
pub(crate) const MEMORY_ACTIONS_WIDTH: f32 = 240.;
/// The tick column, also write mode only: one 16 px box and the gap before the name.
pub(crate) const MEMORY_SELECT_WIDTH: f32 = 36.;

/// 记忆表单模态层的宽度（ADR-084）。与工作区的 640 同宽：名称与描述并排各占半行、
/// 正文框占满一行；模态层不占列，与表格的 977 预算无关。
pub(crate) const MEMORY_MODAL_WIDTH: f32 = 640.;
/// 记忆移除确认层：与另外六处确认层同一个 480（一句话 + 两枚按钮）。
pub(crate) const MEMORY_CONFIRM_WIDTH: f32 = 480.;
/// 记忆设置模态层的宽度：两枚开关 chip、一个数字框、一句说明，640 与表单同宽。
pub(crate) const MEMORY_CONFIG_WIDTH: f32 = 640.;

/// The whitelist row: the target is elastic, the timestamp is a fixed column so a
/// long code snippet does not push it around, and the action column holds the
/// 「编辑 / 移除」pair (ADR-077), so it is as wide as every other row's.
///
/// 白名单表格（ADR-103）：时间列与「编辑 / 移除」列同宽约定；类型徽标列固定 120，
/// 让徽标与表头对齐，不被目标里那段多行代码挤去右边。
pub(crate) const PERMISSION_TIME_WIDTH: f32 = 190.;
pub(crate) const PERMISSION_ACTIONS_WIDTH: f32 = 160.;
pub(crate) const PERMISSION_KIND_WIDTH: f32 = 120.;
/// The whitelist's tool column. It exists because the page stopped grouping by tool:
/// a flat table has to say on every row what the section header used to say once.
pub(crate) const PERMISSION_TOOL_WIDTH: f32 = 160.;

/// The skills table: the display name is what a person scans for, the absolute path
/// is the id and the only stable thing when two roots disagree about a display name,
/// and the description takes whatever is left.
pub(crate) const SKILL_NAME_WIDTH: f32 = 260.;
/// 路径列（ADR-104）：合并成一张表后，「路径」是技能所在的绝对路径（根文件夹 + 文件夹名），
/// 比原来的文件夹名长得多，320 能一眼看清大部分路径，超出由省略号收尾。
pub(crate) const SKILL_PATH_WIDTH: f32 = 320.;
/// The remove column, only in write mode. One button. 120 rather than 96, because the
/// armed label is a word in the language, not two letters: 俄语的 `Подтвердить` 实测
/// 88 加两侧内边距 16 = 104，96 装不下，按钮会溢出到左边一列上面去。
/// 操作列 160：两枚按钮「查看 / 移除」并排；俄语实测约 146，留 14 的余量。
/// 名称 260 + 路径 320 + 操作 160 + 行内边距 32 + 描述下限 200 = 972 ≤ 977。
pub(crate) const SKILL_ACTION_WIDTH: f32 = 160.;
/// 技能删除确认层（ADR-104）：与另外几处确认层同一个 480（一句话 + 两枚按钮）。
pub(crate) const SKILL_CONFIRM_WIDTH: f32 = 480.;
/// 添加技能模态层的宽度：与源 `Modal` 的 640 一致，三条路径各一屏放得下。
pub(crate) const SKILL_ADD_MODAL_WIDTH: f32 = 640.;
/// 技能查看模态层的宽度：与添加技能同宽 640，长路径能整行读完。
pub(crate) const SKILL_VIEW_WIDTH: f32 = 640.;

/// The agents table: the name column carries the built-in badge, the two allow lists
/// share what is left, the MCP count is a number, and 操作 only exists in write mode.
pub(crate) const AGENT_NAME_WIDTH: f32 = 200.;
pub(crate) const AGENT_MCP_WIDTH: f32 = 60.;
/// 操作列 240：智能体行现有「查看 / 编辑 / 移除」三枚按钮（内置智能体没有移除，
/// 只画前两枚），与模型 / 提供商 / MCP 三按钮列同宽。
pub(crate) const AGENT_ACTIONS_WIDTH: f32 = 240.;

/// 智能体表单模态层的宽度（ADR-346）：源 `Modal wide` 是 920
/// （`admin-forms.css` 的 `.modal-dialog-wide`）；表单里三张勾选清单要横向放下
/// 标题、徽章、描述与「详情」按钮。最小窗口 1009 两侧仍留得下边距。
pub(crate) const AGENT_MODAL_WIDTH: f32 = 920.;
/// 智能体查看模态层的宽度：与表单同宽 640，长系统提示词按行折在正文块里。
pub(crate) const AGENT_VIEW_WIDTH: f32 = 640.;
/// 智能体移除确认层：与另外几处确认层同一个 480（一句问句 + 两枚按钮）。
pub(crate) const AGENT_CONFIRM_WIDTH: f32 = 480.;

/// 提供商表的列宽：名称是稳定字段，Base URL 是弹性列（长得像 URL，允许被压缩），
/// RPM 与模型数是两位数，操作列只在写模式出现。
pub(crate) const PROVIDER_NAME_WIDTH: f32 = 200.;
pub(crate) const PROVIDER_PROTOCOL_WIDTH: f32 = 120.;
pub(crate) const PROVIDER_RPM_WIDTH: f32 = 80.;
pub(crate) const PROVIDER_MODELS_WIDTH: f32 = 70.;
/// 操作列 240 与模型 / MCP 表同宽：提供商行现有「查看 / 编辑 / 移除」三枚按钮，
/// 俄语 / 德语三枚并排约 230。弹性 Base URL 列下限仍为 200，总和 ≤ 977。
pub(crate) const PROVIDER_ACTIONS_WIDTH: f32 = 240.;

/// 提供商表单模态层的宽度（ADR-068）。640 是「Base URL 与 API Key 能一眼读完
/// 一行」与「最小窗口 1009 两侧还留得下边距」之间的数，与表格的 977 预算无关：
/// 模态层不占列。
pub(crate) const PROVIDER_MODAL_WIDTH: f32 = 640.;
/// 提供商查看模态层的宽度：与表单同宽 640，Base URL 与 ID 能整行读完。
pub(crate) const PROVIDER_VIEW_WIDTH: f32 = 640.;

/// 删除确认层的宽度（ADR-070）。它只有一句话和两枚按钮，640 是表单的宽度、
/// 480 是这句话在俄语下折成两行还留得下边距的宽度；比表单窄，一眼就知道
/// 这不是那张要填的表，而是一个问句。
pub(crate) const PROVIDER_CONFIRM_WIDTH: f32 = 480.;

/// 黑名单表单模态层的宽度（ADR-075）。比提供商的 640 宽：这一张里有一行 32 枚
/// 工具 chip，640 下折成五行、卡片比窗口还高；720 让它折成三行，最小窗口 1009
/// 两侧仍留得下边距（卡片自己可滚）。
pub(crate) const DENY_MODAL_WIDTH: f32 = 720.;
/// 黑名单删除确认层：与提供商同一个 480，问句只多一段匹配器文字。
pub(crate) const DENY_CONFIRM_WIDTH: f32 = 480.;
/// 黑名单表（ADR-102）：ID、名称（匹配器徽标 + 工具名）、参数条件（弹性列）、
/// 理由、操作。操作列与另外几张管理表同宽（160）：俄语 `Изменить` + `Убрать`
/// 并排要 147。
pub(crate) const DENY_ID_WIDTH: f32 = 140.;
pub(crate) const DENY_TOOL_WIDTH: f32 = 200.;
pub(crate) const DENY_REASON_WIDTH: f32 = 180.;
pub(crate) const DENY_ACTIONS_WIDTH: f32 = 160.;

/// 白名单表单模态层的宽度（ADR-077）。它只有两个字段（工具、目标），640 是提供商
/// 表单的宽度，也是「目标里的命令行能一眼读完一行」的宽度；再宽只是多留白。
pub(crate) const PERMISSION_MODAL_WIDTH: f32 = 640.;
/// 白名单删除确认层：与另外三处确认层同一个 480。
pub(crate) const PERMISSION_CONFIRM_WIDTH: f32 = 480.;

/// 模型表单模态层的宽度（ADR-079）。与提供商的 640 同宽：两个 token 输入框并排各占
/// 半行，最小窗口 1009 两侧仍留得下边距；模态层不占列，与表格的 977 预算无关。
pub(crate) const MODEL_MODAL_WIDTH: f32 = 640.;
/// 模型查看模态层的宽度（ADR-326）：与表单同宽 640，地址与模型 ID 能整行读完；
/// 最小窗口 1009 两侧仍留得下边距。
pub(crate) const MODEL_VIEW_WIDTH: f32 = 640.;
/// 模型移除确认层：与另外四处确认层同一个 480。
pub(crate) const MODEL_CONFIRM_WIDTH: f32 = 480.;

/// 模型表：名称 + 弹性提供商列 + 三个是/否徽标 + `in/out` 上下文列。
///
/// 是/否两列的宽度按**表头**定，不是按「да / нет」定：俄语的 Инструменты /
/// Изображения / Размышление 都是 11 个字母，80 / 70 装不下，gpui 会在词中间
/// 断行，截图里看起来像「Инструмент」下面掉了一个「ы」(2026-12-14 实测)。
/// 96 是按 1:1 截图量出来的：西里尔字母在 text_xs 下约 8 逻辑像素一个，
/// 11 个字母约 80，留 16 的余量。
///
/// 操作列 240 与 MCP 表同宽：模型行现有「查看 / 编辑 / 移除」三枚按钮（ADR-326），
/// 俄语 / 德语三枚并排约 230。名称 170→160、上下文 126→96 腾出的宽度给操作列，
/// 弹性提供商列的下限从 200 降到 160（`agnes-ai.com · openai` 约 129，超出由
/// `text_ellipsis` 收尾），总和仍 ≤ 977。
pub(crate) const MODEL_NAME_WIDTH: f32 = 160.;
pub(crate) const MODEL_FLAG_WIDTH: f32 = 96.;
pub(crate) const MODEL_THINKING_WIDTH: f32 = 96.;
pub(crate) const MODEL_CONTEXT_WIDTH: f32 = 96.;
pub(crate) const MODEL_ACTIONS_WIDTH: f32 = 240.;

/// MCP 表：名称与 transport 是固定列，target 与描述共享剩下的宽度。
///
/// 操作列是**四枚**按钮（查看 / 测试连接 / 编辑 / 移除）：俄语 / 德语四枚并排
/// 约 300–320，340 留出余量；transport 要容下源 `mcpTransportLabel` 的
/// `http (Streamable HTTP)`，所以从名称列让出 40px 给它。预算测试按
/// `name + transport + actions + 285 + 行内边距 ≤ 977` 守着（正好 977）。
pub(crate) const MCP_NAME_WIDTH: f32 = 160.;
pub(crate) const MCP_TRANSPORT_WIDTH: f32 = 160.;
pub(crate) const MCP_ACTIONS_WIDTH: f32 = 340.;

/// MCP 表单模态层的宽度（用户指定模态交互）：与提供商、模型的 640 同宽。
pub(crate) const MCP_MODAL_WIDTH: f32 = 640.;
/// MCP 查看模态层的宽度：与表单同宽 640，命令 / URL 与描述能整行读完。
pub(crate) const MCP_VIEW_WIDTH: f32 = 640.;
/// MCP 移除确认层：与另外五处确认层同一个 480。
pub(crate) const MCP_CONFIRM_WIDTH: f32 = 480.;
/// 连接测试结果层的宽度：源 `McpProbeDialog` 用 `Modal wide`，即 920；
/// 最小窗口 1009 扣掉两侧 16 仍放得下，工具清单里一行「名字 + 说明」也读得完整。
pub(crate) const MCP_PROBE_WIDTH: f32 = 920.;

/// 工作区表：名称与根路径（弹性，路径可以很长）、会话数，以及写模式才有的
/// 「编辑 / 移除」列（ADR-082）。操作列与另外三张管理表同宽：两枚按钮并排在
/// 俄语下要 147。
pub(crate) const WORKSPACE_NAME_WIDTH: f32 = 200.;
pub(crate) const WORKSPACE_SESSIONS_WIDTH: f32 = 90.;
/// 操作列 240：工作区行现有「查看 / 编辑 / 移除」三枚按钮，与模型 / 提供商 /
/// 智能体 / MCP 三按钮列同宽。
pub(crate) const WORKSPACE_ACTIONS_WIDTH: f32 = 240.;

/// 工作区表单模态层的宽度（ADR-082）。与模型的 640 同宽：两个字段各占一行，
/// 根路径能一眼读完一行；模态层不占列，与表格的 977 预算无关。
pub(crate) const WORKSPACE_MODAL_WIDTH: f32 = 640.;
/// 工作区查看模态层的宽度：与表单同宽 640，根路径能整行读完。
pub(crate) const WORKSPACE_VIEW_WIDTH: f32 = 640.;
/// 工作区移除确认层：与另外五处确认层同一个 480。
pub(crate) const WORKSPACE_CONFIRM_WIDTH: f32 = 480.;
/// 会话列工作区的右键菜单最小宽度（ADR-112）：与任务行菜单同 220，俄语那几项
/// 最长的词也放得下。
pub(crate) const WORKSPACE_MENU_WIDTH: f32 = 220.;

/// 分组头「⋯」菜单的估算高度（逻辑像素），与 gpui-component `PopupMenu` 的几何对齐：
/// 每项 26（默认尺寸 `rems(1.625)`）、项间距 2（`gap_y_0p5`）、上下内边距 4+4（`p_1`）。
/// 工作区组与右键菜单合并（ADR-177）：折叠 / 新建会话 / 编程模式 / 重命名 /
/// 查看根路径 / 复制根路径 / 删除工作空间共 7 项；无工作区的「任务」组只有前 2 项。
fn group_menu_height(has_workspace: bool) -> f32 {
    const ITEM_HEIGHT: f32 = 26.;
    const ITEM_GAP: f32 = 2.;
    const VERTICAL_PADDING: f32 = 8.;
    let items = if has_workspace { 7. } else { 2. };
    items * ITEM_HEIGHT + (items - 1.) * ITEM_GAP + VERTICAL_PADDING
}

/// 分组头「⋯」菜单默认在触发按钮下方展开；只有下方放不下（会被窗口底边裁掉）时才翻到
/// 上方。gpui-component 的 `Popover` 只按固定锚点摆放、不会自动翻转（ADR-152）。
///
/// `click_y` 是按下点在窗口内的 y；触发按钮是 32 高的图标按钮，取按下点往下 16 作为按钮
/// 下沿的估计。下方还要留出弹层间隙 4 与 `Popup` 的窗口边距 8。
pub(crate) fn group_menu_opens_upward(
    click_y: f32,
    viewport_height: f32,
    has_workspace: bool,
) -> bool {
    const TRIGGER_BOTTOM_ESTIMATE: f32 = 16.;
    const TRIGGER_GAP: f32 = 4.;
    const WINDOW_MARGIN: f32 = 8.;
    click_y
        + TRIGGER_BOTTOM_ESTIMATE
        + TRIGGER_GAP
        + group_menu_height(has_workspace)
        + WINDOW_MARGIN
        > viewport_height
}
/// 工作区重命名输入层（ADR-112）：与编程模式的单输入层同 420。
pub(crate) const WORKSPACE_RENAME_WIDTH: f32 = 420.;
/// 查看根路径层（ADR-112）：路径要整行读，560 让长路径少折一行。
pub(crate) const WORKSPACE_ROOT_VIEW_WIDTH: f32 = 560.;

/// 文件编辑器配置表（ADR-229 / ADR-233）：后缀范围、弹性的文件类型列、
/// 默认编辑器下拉与自定义规则的操作列。按 977 内容宽算，固定列加左右内边距
/// 共 648，给文件类型列留 329，长后缀与俄语选项都放得下。
pub(crate) const FILE_EDITOR_PATTERN_WIDTH: f32 = 220.;
pub(crate) const FILE_EDITOR_MODE_WIDTH: f32 = 300.;
pub(crate) const FILE_EDITOR_ACTIONS_WIDTH: f32 = 96.;
/// 添加文件编辑器配置模态层的宽度：与另外几处表单模态层同一个 640。
pub(crate) const FILE_EDITOR_MODAL_WIDTH: f32 = 640.;

/// 定时任务表单模态层的宽度：与另外几处表单模态层同一个 640。
pub(crate) const SCHEDULE_MODAL_WIDTH: f32 = 640.;
/// 定时任务查看模态层的宽度：与表单同宽 640，提示词按行折在正文块里。
pub(crate) const SCHEDULE_VIEW_WIDTH: f32 = 640.;
/// 定时任务删除确认层：与另外几处确认层同一个 480。
pub(crate) const SCHEDULE_CONFIRM_WIDTH: f32 = 480.;

/// 工具详情模态层（ADR-110）。源 `.modal-dialog-tool` 是 `min(1080px, 100%)`，
/// 但桌面最小窗 1009 去掉遮罩留白只有 977：960 让默认 1280 窗留 160 边距、最小窗
/// 两侧仍留得下 24，左右两栏（1.6fr / 1fr）也放得下 340 的测试列。
pub(crate) const TOOL_DETAIL_WIDTH: f32 = 960.;
/// 固定高度让左右两列在模态层内部滚动，而不是把卡片撑出窗口；560 连 600 高的
/// 最小窗（去掉 `p_4` 的 32 留白只剩 568）也能完整露出上下边框。
pub(crate) const TOOL_DETAIL_HEIGHT: f32 = 560.;
/// 右侧测试列：结果框与测试输入共用的宽度（源网格 `minmax(280px, 1fr)` 在
/// 960 卡片里取到的实际值）。
pub(crate) const TOOL_DETAIL_TEST_WIDTH: f32 = 340.;
