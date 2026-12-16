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
/// Test-only: the sidebar has no public width setter, so this is a number read out
/// of the component, not a knob the app turns.
#[cfg(test)]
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

/// The task console's two fixed panes; the log pane takes the rest.
pub(crate) const SESSION_PANE_WIDTH: f32 = 240.;
pub(crate) const TASK_PANE_WIDTH: f32 = 320.;
/// 任务台第三列（事件日志）在预算里保的下限（ADR-118 也拿它算右侧停靠面板最宽能到哪）：
/// `layout_budget` 的 `fits("任务台", …)` 与拖动分隔线的夹取共用这一个数。
pub(crate) const TASK_LOG_PANE_WIDTH_MIN: f32 = 240.;

/// 事件明细「原始文本」页签里只读 JSON 编辑器的高度，照 `EventDetail.jsx` 的
/// `LLM_EDITOR_HEIGHT` / `DEFAULT_EDITOR_HEIGHT`：模型请求/响应的载荷长，给 450；
/// 其余事件通常只有几行，150 够读。编辑器自己滚动，不撑高整张事件卡。
pub(crate) const EVENT_RAW_LLM_HEIGHT: f32 = 450.;
pub(crate) const EVENT_RAW_DEFAULT_HEIGHT: f32 = 150.;

/// Column widths for the memory table, shared by header and rows: the note name is
/// the longest stable field, `description` absorbs the rest because it is prose.
pub(crate) const MEMORY_NAME_WIDTH: f32 = 280.;
pub(crate) const MEMORY_TYPE_WIDTH: f32 = 96.;
pub(crate) const MEMORY_UPDATED_WIDTH: f32 = 170.;
/// The action column exists only in write mode; the budget test includes it anyway,
/// because a table has to fit in the mode where it is widest.
/// 两列：`Изменить` + `Убрать` 并排（俄语实测 147 逻辑像素），再加 8 的间隙与余量。
pub(crate) const MEMORY_ACTIONS_WIDTH: f32 = 160.;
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
pub(crate) const SKILL_ACTION_WIDTH: f32 = 120.;
/// 技能删除确认层（ADR-104）：与另外几处确认层同一个 480（一句话 + 两枚按钮）。
pub(crate) const SKILL_CONFIRM_WIDTH: f32 = 480.;
/// 添加技能模态层的宽度：与源 `Modal` 的 640 一致，三条路径各一屏放得下。
pub(crate) const SKILL_ADD_MODAL_WIDTH: f32 = 640.;

/// The agents table: the name column carries the built-in badge, the two allow lists
/// share what is left, the MCP count is a number, and 操作 only exists in write mode.
pub(crate) const AGENT_NAME_WIDTH: f32 = 200.;
pub(crate) const AGENT_MCP_WIDTH: f32 = 60.;
pub(crate) const AGENT_ACTIONS_WIDTH: f32 = 160.;

/// 智能体表单模态层的宽度（ADR-108）：与模型/工作区的 640 同宽，工具 chip 与
/// MCP 勾选各占一屏宽度；最小窗口 1009 两侧仍留得下边距。
pub(crate) const AGENT_MODAL_WIDTH: f32 = 640.;
/// 智能体移除确认层：与另外几处确认层同一个 480（一句问句 + 两枚按钮）。
pub(crate) const AGENT_CONFIRM_WIDTH: f32 = 480.;

/// 提供商表的列宽：名称是稳定字段，Base URL 是弹性列（长得像 URL，允许被压缩），
/// RPM 与模型数是两位数，操作列只在写模式出现。
pub(crate) const PROVIDER_NAME_WIDTH: f32 = 200.;
pub(crate) const PROVIDER_PROTOCOL_WIDTH: f32 = 120.;
pub(crate) const PROVIDER_RPM_WIDTH: f32 = 80.;
pub(crate) const PROVIDER_MODELS_WIDTH: f32 = 70.;
pub(crate) const PROVIDER_ACTIONS_WIDTH: f32 = 160.;

/// 提供商表单模态层的宽度（ADR-068）。640 是「Base URL 与 API Key 能一眼读完
/// 一行」与「最小窗口 1009 两侧还留得下边距」之间的数，与表格的 977 预算无关：
/// 模态层不占列。
pub(crate) const PROVIDER_MODAL_WIDTH: f32 = 640.;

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
/// 操作列 160 与记忆页同一个道理：两枚按钮并排在俄语下要 147。
pub(crate) const MODEL_NAME_WIDTH: f32 = 170.;
pub(crate) const MODEL_FLAG_WIDTH: f32 = 96.;
pub(crate) const MODEL_THINKING_WIDTH: f32 = 96.;
pub(crate) const MODEL_CONTEXT_WIDTH: f32 = 126.;
pub(crate) const MODEL_ACTIONS_WIDTH: f32 = 160.;

/// MCP 表：名称与 transport 是固定列，target 与描述共享剩下的宽度。
///
/// 操作列是**三枚**按钮（测试连接 / 编辑 / 移除，与源 Web 端的行一致）：
/// 两枚并排是 147，三枚在俄语下约 230 留 10 的余量；预算测试按
/// `name + transport + actions + 300 ≤ 977` 守着，240 仍放得下。
pub(crate) const MCP_NAME_WIDTH: f32 = 200.;
pub(crate) const MCP_TRANSPORT_WIDTH: f32 = 90.;
pub(crate) const MCP_ACTIONS_WIDTH: f32 = 240.;

/// MCP 表单模态层的宽度（用户指定模态交互）：与提供商、模型的 640 同宽。
pub(crate) const MCP_MODAL_WIDTH: f32 = 640.;
/// MCP 移除确认层：与另外五处确认层同一个 480。
pub(crate) const MCP_CONFIRM_WIDTH: f32 = 480.;
/// 连接测试结果层的宽度：与表单同宽，工具清单里一行「名字 + 说明」读得完整。
pub(crate) const MCP_PROBE_WIDTH: f32 = 640.;

/// 工作区表：名称与根路径（弹性，路径可以很长）、会话数，以及写模式才有的
/// 「编辑 / 移除」列（ADR-082）。操作列与另外三张管理表同宽：两枚按钮并排在
/// 俄语下要 147。
pub(crate) const WORKSPACE_NAME_WIDTH: f32 = 200.;
pub(crate) const WORKSPACE_SESSIONS_WIDTH: f32 = 90.;
pub(crate) const WORKSPACE_ACTIONS_WIDTH: f32 = 160.;

/// 工作区表单模态层的宽度（ADR-082）。与模型的 640 同宽：两个字段各占一行，
/// 根路径能一眼读完一行；模态层不占列，与表格的 977 预算无关。
pub(crate) const WORKSPACE_MODAL_WIDTH: f32 = 640.;
/// 工作区移除确认层：与另外五处确认层同一个 480。
pub(crate) const WORKSPACE_CONFIRM_WIDTH: f32 = 480.;
/// 会话列工作区的右键菜单最小宽度（ADR-112）：与任务行菜单同 220，俄语那几项
/// 最长的词也放得下。
pub(crate) const WORKSPACE_MENU_WIDTH: f32 = 220.;
/// 工作区重命名输入层（ADR-112）：与编程模式的单输入层同 420。
pub(crate) const WORKSPACE_RENAME_WIDTH: f32 = 420.;
/// 查看根路径层（ADR-112）：路径要整行读，560 让长路径少折一行。
pub(crate) const WORKSPACE_ROOT_VIEW_WIDTH: f32 = 560.;

/// 定时任务表单模态层的宽度：与另外几处表单模态层同一个 640。
pub(crate) const SCHEDULE_MODAL_WIDTH: f32 = 640.;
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
