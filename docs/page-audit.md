# 页面 × 源组件 对照走查

把桌面端页面逐页与源 Web 端（`E:\projects\ngy-py-agent\web-admin\src`）对照：差异要么修齐、要么在 ADR 里记偏离。ADR-341 起按本表推进，避免重复和遗漏。

状态：`已对照` = 逐项对过（差异已修或已记）；`待对照` = 还没有系统对过（只有零散 ADR 覆盖过某些点）。

| 页面 | Rust 入口 | 源组件 | 状态 | 证据 |
|---|---|---|---|---|
| 概览 | `src/pages/overview.rs` + `src/ui/overview_cards.rs` | `pages/OverviewPage.jsx` | **已对照**（2026-12-23） | ADR-341 |
| 任务台 | `src/pages/tasks/`、`src/event_window.rs`、`src/task_window.rs` | `App.jsx`（TaskConsole / TaskDetailPage / TaskList / TaskDetail）+ `components/Task*`、`Event*`、`SessionTabs`、`TodoPanel`、`TaskComposer`、`AgentPicker`、`SkillPicker`、`ContextMeter` | **已对照**（2026-12-24） | ADR-355 / ADR-357（承接 ADR-086/087/088/114/121/162/222/273 等） |
| 定时任务 | `src/pages/schedules.rs`、`schedules_modal.rs`、`forms/schedule*.rs` | `pages/ScheduledTasksPage.jsx` + `components/scheduled/*` | **已对照**（2026-12-24） | ADR-342 |
| 工作区 | `src/pages/workspaces.rs`、`forms/workspace.rs` | `components/admin/WorkspaceManager.jsx` | **已对照**（2026-12-24） | ADR-344 |
| 智能体 | `src/pages/agents.rs`、`agents_modal.rs`、`forms/agent*.rs` | `components/admin/AgentManager.jsx` + `AgentDetail` / `AgentCheckList` | **已对照**（2026-12-24） | ADR-346 |
| 工具 | `src/pages/tools.rs`、`tools_backends.rs`、`tool_detail_modal.rs`、`tool_test.rs` | `components/admin/ToolsPage.jsx` + `ToolManager` / `WebSearchManager` / `WebFetchManager` / `ToolDetailDialog` / `ToolDetailBody` | **已对照**（2026-12-24） | ADR-343 |
| 技能 | `src/pages/skills.rs`、`skills_add.rs`、`skills_modal.rs` | `components/admin/SkillManager.jsx` + `AddSkillDialog` | **已对照**（2026-12-24） | ADR-347 |
| 记忆 | `src/pages/memories.rs`、`memories_modal.rs`、`forms/memory*.rs` | `components/admin/MemoryManager.jsx` | **已对照**（2026-12-24） | ADR-348 |
| MCP | `src/pages/mcp.rs`、`mcp_modal.rs`、`mcp_probe_modal.rs`、`mcp_tool_test.rs`、`src/forms/mcp.rs` | `components/admin/McpServerManager.jsx` + `McpProbeDialog` / `McpToolTestView` | **已对照**（2026-12-24） | ADR-350 |
| 模型 | `src/pages/models.rs`、`models_modal.rs`、`forms/models.rs` | `components/admin/ModelManager.jsx` + `shared.jsx` | **已对照**（2026-12-24） | ADR-349 |
| 提供商 | `src/pages/providers.rs`、`providers_modal.rs`、`forms/providers.rs` | `components/admin/ProviderManager.jsx` + `shared.jsx` | **已对照**（2026-12-24） | ADR-351 |
| 全局配置 | `src/pages/config.rs` | `components/admin/SettingsPanels.jsx` | **已对照**（2026-12-24） | ADR-352 |
| 白名单 | `src/pages/policies.rs`、`forms/permission.rs` | `components/admin/PermissionRulesManager.jsx` + `shared.jsx` | **已对照**（2026-12-24） | ADR-353 |
| 黑名单 | `src/pages/policies_deny.rs`、`forms/deny.rs`、`forms/deny_choices.rs` | `components/admin/DenyListManager.jsx` | **已对照**（2026-12-24） | ADR-354 |
| 外观与语言 | `src/pages/appearance.rs` | 桌面端新增（源 `ThemeToggle.jsx` / `i18n.js`） | 桌面端新增，不对照 | ADR-051/054/061/063/330 |
| 文件编辑器配置 | `src/pages/file_editors.rs` | 桌面端新增 | 桌面端新增，不对照 | ADR-218 |
| 编程模式 | `src/pages/code/` | `pages/CodeModePage.jsx` + `components/code/*` | **已对照**（2026-12-24） | ADR-356（承接 ADR-111/124/134/137/149/175/184/193/199/219/224/231/232/238/245/275/277/278/289 等） |

## 概览页已核对清单（ADR-341）

- 统计磁贴：五块都是按钮 → 任务台 / 智能体 / 工具 / 模型 / 提供商（已修）。
- 工作区区块：标题「工作区」+ `overviewWorkspacesHint` + 「管理工作区」按钮；空态 `overviewWorkspacesEmpty` + 「新建工作区」按钮（已修）。
- 工作区卡片：主区打开编程模式；页脚会话数 + 「任务台」「编程模式」（已修）。
- 全局任务区块：标题「全局任务」+ `overviewGlobalTasksHint` + 「查看全部」按钮；空态 `overviewGlobalTasksEmpty`（已修）。
- 全局会话卡片：整卡打开会话；标题 `name || query_preview || 未分组`；摘要 `query_preview || result_preview || 暂无任务摘要`；页脚「N 个任务 + 打开该会话」（已修）。
- 运行环境：健康 / 工作区数 / MCP 数（已一致）。
- 保留的偏离：统计磁贴无图标（源有 `NAV_ICONS`）；运行环境副标题沿用 `guiOverviewSystemHint`（源无副标题）；会话摘要先 `shorten(…, 90)` 再省略（源交给 CSS）；`guiGlobalSessions` 等 5 个旧键留在语言包里未删。

## 定时任务页已核对清单（ADR-342）

- 三页签、提示语与默认页：定时任务 → 运行中的任务 → 运行记录（顺序为用户要求，源为运行中 → 定时任务 → 运行记录，已记偏离）；运行记录提示用 `名称 - cron`（已修）。
- 运行中：名称 / 任务状态徽章 / 提示词 / UTC 时间 + 显式「打开」按钮（已修）；整行仍可点。
- 定时任务卡片：名称、cron、启用/暂停徽章（`scheduleEnabledOff`，已修）、运行中徽章、仅一次徽章；提示词、下次 / 上次运行、权限模式、最近一次运行；操作顺序立即运行 → 运行记录 → 启停 → 查看 → 编辑 → 删除（已修）。
- 运行记录：表头 开始时间 / 触发方式 / 状态 / 任务 / 打开列（已修）；任务列 `scheduleRunsTask`（已修）；无摘要时取任务 id 前 8 位不补省略号（已修）；有会话即显示「打开」（已修）；失败运行打开会话、有任务再选任务（已修）。
- 新建 / 编辑表单：名称 → 提示词 → 智能体 / 模型 → 工作区 / 权限 → 重复 → 时间编辑区（保留 ADR-325/327/331 的桌面布局与模型必填）；提交前拦空 cron / 空提示词 / 超长提示词并显示计数与禁用提交（已修）。
- 错误条在页签条下方、内容上方（已修）；俄语窄窗状态列 190px 不再压任务列（已修）。
- 保留的偏离：表单是模态层（源为内联）；表单无启用复选框（启停在卡片，ADR-030）；模型必填（ADR-331）；时间标 `(UTC)`（ADR-021）；卡片多显示最近一次运行；页头为文字按钮。

## 工具页已核对清单（ADR-343）

- 三页签（工具管理 / 联网搜索 / 网页抓取）与标题栏：每档刷新按钮（清单重读智能体，网络两档重读配置）在语言开关前；语言开关仅清单档且简繁两档出现（ADR-046）。
- 工具清单：表头 工具 / 权限门禁 / 参数数 / 使用智能体 / 操作 与数据列对齐（已修）；内置智能体显示翻译名（构建 / 问答 / 规划，已修）；描述 140 码点摘要、搜索栏与 `匹配 N/32` 已一致。
- 工具详情模态层：权限门禁徽章（`none` 灰字，与行一致）、确认前预演纯文本、实现文件、使用智能体徽章（翻译名）、描述语言开关仅在工具带译名时出现（已修）；测试结果运行中显示空态（已修）；参数 schema 与测试输入两栏（ADR-110）。
- 联网搜索 / 网页抓取：可编辑表单（provider 下拉、遮挡的 API 密钥 + 眼睛切换、端点覆盖、保存按钮字段未变即禁用、当前来源、缺密钥 / 无需密钥 / DeepSeek 提示，已修）；保存走 `set_web_search_config` / `set_web_fetch_config`，校验文案与状态码照源路由；失败红字在页签下方且不覆盖原行。
- 保留的偏离：保存无 `busy` 态；摘要 `…` 与源 `...` 的截断细节；`none` 权限不加徽章；分类数量在标题里；工具名非 `<code>`；参数语言开关不画；`webBackend*` 旧文案键未删。

## 工作区页已核对清单（ADR-344）

- 标题栏：刷新工作空间（`workspaceListRefresh`）+ 新建工作空间，刷新在左（已修）；刷新重读工作区与会话，清掉待确认删除的 id。
- 搜索与空态：名称 / 根路径匹配、清空按钮、`匹配 m/n`、`workspaceListEmpty` / `managerSearchNoMatch` 已一致；空态保留表头（记偏离）。
- 表格行：名称、等宽根路径（已修）、会话数、操作列；整行点击打开任务台（源 `onOpenTasks`）；行点击会清空任务搜索（已修，源 `setTaskSearchQuery("")`）。
- 新建 / 编辑表单：标题、两个字段、占位符、空值错误、保存 / 更新 / 取消键已一致；打开即聚焦名称框（已修，源 `autoFocus`）；两个输入框回车提交（已修，源 `<form onSubmit>`）；保留桌面新增的「选择文件夹」与根路径自动填名称（ADR-169）。
- 移除确认：问句 `workspaceDeleteConfirm (name)` 与取消 / 确认已一致；写失败红字留页内。
- 保留的偏离：页头用壳层标题 + `guiSummaryWorkspaces`（ADR-061）；操作列为「查看 / 编辑 / 移除」（查看为 ADR-332 新增，删除沿用桌面「移除」文案）；无行 `title` 与键盘 `Enter`；空工作区不自动建会话（ADR-018）；无 `busy` 态；名称列非粗体。

## 智能体页已核对清单（ADR-346）

- 标题栏：刷新智能体（`agentListRefresh`）在新建智能体左侧（已修）；刷新重读智能体与技能库，失败写页内红字。
- 表格：名称列 = 图标 + 译名（构建 / 问答 / 规划，已修；`agentIconKey` 八枚键与内置三档兜底）+ 内置徽章；工具 / 技能 / MCP 三列等宽字（已修）；搜索按译名（已修，ADR-045 的偏离撤掉）；空态仍保留表头（记偏离）。
- 表单：宽度 920（已修）；标题 `agentFormCreate` / `agentFormEdit`、提交 `agentFormSave` / `agentFormUpdate`、字段 `agentFormName` / `agentFormDescription` 与源占位符、错误 `agentNameRequired`（已修）；图标改八枚按钮（已修）；工具 / 技能 / MCP 改源 `AgentCheckList`（勾选框 + 标题 + 徽章 + 描述 + 详情，已修）；技能清单含技能库（已修）；MCP 清单含缺失旧快照与「MCP 管理」跳转（已修）；名称框聚焦、名称 / 描述回车提交（已修）；「使用全部工具」为标题行勾选框，取消一枚转显式列表（已修）。
- 详情模态：工具（英文 + 中文描述、参数名 / 类型 / 必填 / 描述、无属性原始 JSON）、技能（标识 + 徽章 + 路径 / 指令）、MCP（传输方式、目标、描述）三种均已补齐（已修）。
- 查看层与移除确认：名称 / 问句用译名（已修）。
- 保留的偏离：页头用壳层标题 + `guiSummaryAgents`（ADR-061）；行末多「查看」按钮（ADR-332）；移除按钮文案沿用「移除」；空态保留表头；无行键盘 Enter、无 `busy` 态；图标按钮无 aria / tooltip；勾选框标签文字不代点；名称列非粗体、等宽列沿用 `muted_foreground`；工具参数描述仅英文；既非内置也非技能库的存量技能名不显示但保存保留。

## 技能页已核对清单（ADR-347）

- 标题栏：刷新技能 + 添加技能，刷新在左、添加在右（已对齐；按钮挂在壳层页头）。
- 根面板：路径行单行省略 + 底色；空输入时「添加」禁用、回车提交；根操作即时写库并重扫（已修）。源行的 `title` 悬浮提示未做。
- 搜索与列表：范围下拉 + 输入框，无「匹配 / 总数」计数（已修）；筛选无命中用 `managerSearchNoMatch`（已修）；路径列等宽（已修）；空态保留表头（记偏离）。
- 删除确认：显示名优先（`display_name || name`，已修）；确认层保留桌面模态形状（ADR-104）。
- 添加技能对话框：三张选择卡带图标与粗体标题（已修）；返回键在左、主按钮在右（已修）；Agent 文本框与 GitHub 输入框自动聚焦（已修）；GitHub 回车提交、文本框变化刷新禁用态（已修）；本地文件夹 / ZIP 选择器移到前台 executor（已修）；窄窗卡片可滚动（已修）；关闭后迟到的导入失败写回技能页错误行（已修）。
- 保留的偏离：页头用壳层标题 + `guiSummarySkills`（ADR-061）；行末多「查看」（ADR-332）；根操作无 `busy` 态；空态保留表头；搜索框无放大镜图标；选择卡用 Lucide 图标替代字符图标；`busy` 时选择卡不降透明度。

## 记忆页已核对清单（ADR-348）

- 标题栏：刷新记忆 → 记忆设置 → 新建记忆；刷新重读列表与配置、清待确认状态并同步配置控件；`NGY_PAGE=memories` 可直达（已修）。
- 搜索与空态：范围下拉 + 带放大镜输入框，去掉「匹配 / 总数」计数；占位符改用 `memorySearchPlaceholder`；无命中保留 `guiMemoryNoMatchFor`，空态保留表头（已修 / 记偏离）。
- 表格：行垂直居中，名称列等宽，固定列 `flex_shrink_0`，列宽 200 / 156 / 140 / 240、描述下限 160 适配俄语；行操作「查看 / 编辑 / 删除」用 `memoryEditAction` / `modelDelete`；底部补 `memoryHint`（已修）。
- 新建 / 编辑表单：名称 → 类型 → 描述 → 正文；源标签 / 占位符 / 标题 / 保存 / 取消；类型改下拉；提交前 trim 并报 `memoryNameRequired` / `memoryBodyRequired`，错误显示在模态内；空类型回落 `user`；名称 / 描述回车提交（已修）。
- 记忆设置：源三项标签、保存键与 `memoryConfigSaved` / `memoryConfigSource` 回执；保存后重读并同步三个控件（0 回读 4000）；配置模态保留桌面 chip（已修 / 记偏离）。
- 批量与确认：批量栏用 `memorySelectedCount` / `memoryDeleteSelected`，批量确认用 `memoryDeleteManyConfirm` 填 `{count}`；保留清除选择与隐藏选中数（已修 / 记偏离）。
- 查看层：时间统一标 `(UTC)`；行点击与显式「查看」沿用 ADR-321/334（已修 / 记偏离）。
- 保留的偏离：页头用壳层标题 + `guiSummaryMemories`（ADR-061）；表单 / 确认 / 设置仍为模态层（ADR-084），配置开关用 chip 而非 checkbox；数字输入严格解析；无 `busy` 态；搜索范围为下拉且无 `title`/aria；无匹配文案与空表头保留；批量栏在表格上方；时间显示 UTC 原文；进入页面不重复拉取而用 live-updates + 手动刷新；源当前已含批量删除（ADR-040 的旧描述已过时）。

## 模型页已核对清单（ADR-349）

- 标题栏：「刷新模型 → 新建模型」顺序；刷新调 `reload_llm` 重读提供商与模型并清掉待确认删除；无 Provider 时点「新建模型」只报 `modelProviderRequired` 并返回，不打开空表单（已修）。
- 搜索与空态：补放大镜前缀，占位符 `modelSearchPlaceholder`、计数 `managerSearchResult {matched}/{total}`；保留桌面四档属性过滤下拉（记偏离）；空态 `modelListEmpty` / `managerSearchNoMatch` 保留表头（记偏离）。
- 表头与行：提供商 / Token 列改回 `modelListProvider` / `modelListTokens`；提供商列 `provider_name || "-"` + 等宽协议（`provider_name` 为空仍显示协议）；行末「查看 / 编辑 / 删除」，删除改用源 `modelDelete` 红字红框；无 Provider 时底部显示 `modelProviderRequired` + 「去 Provider 管理」并跳转提供商页（已修）。
- 表单：标题 / 提交 / 字段 / 占位符改用源键；顺序 名称 → 提供商（含 `modelFormProviderHint`）→ 三个能力复选框 → 输入 / 输出 Token；错误显示在模态表单内；新建 / 编辑打开即聚焦名称框，名称 / Token 回车提交（已修）。
- TokenLimitField：输入 32K/64K/128K/256K、输出 8K/16K/32K/64K 预设，当前值点亮、再点清空、「默认」按钮禁用态、`N tokens` / 默认提示、只留数字（已修）。
- 校验：`validate_model_draft` 按名称 trim → Provider → 输入 Token → 输出 Token 顺序；报 `modelNameRequired` / `modelProviderRequired`；超 `i64` 的 Token 按 DAO 校验句拒绝（已修）。
- 保留的偏离：页头用壳层标题 + `guiSummaryModels`（ADR-061）；搜索保留四档属性过滤与 `Input` cleanable（源是文字清空按钮）；空态保留表头；提供商下拉沿用 `名字 · 协议`（ADR-080）；表单 / 删除确认是窗口级模态层（ADR-079），无源 `busy` 态与右上角关闭；服务器错误显示在表单内；名称非粗体、是/否沿用正文 / 次要灰、表头不吸顶；行末多「查看」（ADR-326）；无 Provider 早退的 `modelProviderRequired` 显示在页内错误行（源只设状态但未渲染）。

## MCP 页已核对清单（ADR-350）

- 标题栏：刷新 MCP → 新增 MCP（已一致；刷新重读列表并清待确认删除）；`NGY_PAGE=mcp` 可直达（已具备）。
- 搜索与列表：保留源 `ManagerSearch` 的占位符 `mcpSearchPlaceholder` 与 `managerSearchResult` 计数并补放大镜；保留 ADR-085 传输方式 / 搜索范围两枚过滤下拉（记偏离）；名称列加粗、传输方式用 `mcpTransportLabel` 并等宽、目标列等宽、删除键用 `modelDelete`；列宽 160 / 160 / 340 + 弹性下限 285 = 977（已修）。
- 表单：顺序 名称 → 描述 → 传输方式 → 命令或 URL；标题 / 字段 / 占位符 / 保存 / 更新改用源 `mcpForm*` 键；传输方式改下拉并显示 `mcpTransportLabel`，目标占位符随传输方式切换；打开新建 / 编辑即聚焦名称框，三个单行框回车提交；`normalize_mcp_draft` 先 trim 再按名称 → 目标校验，错误只显示在模态内（模态打开时页内不重复绘制，已修）。
- 探测弹窗：`Modal wide` 920 宽；hint 用 `name · transportLabel · target` 与 `mcpProbeHint`；右上关闭键 `dialogClose`；状态徽标 + 耗时、服务端 `name version` / 协议缺省 `-`、失败错误块缺省 `mcpProbeFailed`；工具为空只显示 `mcpProbeToolsEmpty`，非空才画三列表头，工具行可点且「测试」阻止冒泡（已修）。
- 工具试调：运行中结果框显示 `toolTestEmpty`（「运行中…」只在按钮上），结果框 120–320 高；参数归一、错误 / 成功 / 截断继续沿用 ADR-267（已修）。
- 查看 / 移除：保留 ADR-334 查看层（传输方式按 `mcpTransportLabel`）与模态确认 `mcpDeleteConfirm (名字)`（记偏离）。
- 保留的偏离：页头用壳层标题 + `guiSummaryMcp`（ADR-061）；搜索前两枚过滤下拉（ADR-085）与行末「查看」（ADR-334）为桌面扩展；空态保留表头；表单 / 移除确认是窗口级模态层（ADR-079/085/108），无源 `busy` 态、右上角关闭与 Escape；工具行无源 `title` 提示与键盘 Enter；表格次要列沿用 `muted_foreground`；工具参数卡 / 下拉沿用桌面组件；写失败显示在模态内 / 页内；工具试调沿用探测时保存的 transport / target 与 ADR-267 的截断 / 超时。

## 提供商页已核对清单（ADR-351）

- 标题栏：刷新 Provider → 新建 Provider（已一致；刷新重读提供商与模型并清待确认删除）；`NGY_PAGE=providers` 可直达（已具备）。
- 搜索与列表：搜索补 `SearchIcon`，保留 `providerSearchPlaceholder` 与 `匹配 m/n`；保留 ADR-065/068 的范围下拉与十行分页（记偏离）；表头名称改 `providerListName`，名称列加粗，协议 / 地址 / RPM / 模型数等宽；行末「查看 / 编辑 / 删除」，删除改用源 `modelDelete` 红字红框；空态保留表头（记偏离）。
- 表单：标题 / 提交 / 字段 / 占位符改用源 `providerForm*` 键（编辑提交用 `modelFormUpdate`）；顺序为 名称 → 协议下拉 → 地址 → API Key（+ 密钥状态 / 清除）→ RPM（独占一行）→ `providerRpmHint` → 错误 → 按钮；协议按 `PROVIDER_PROTOCOL_OPTIONS` 列四项并追加库中已有未列协议；API Key 输入遮挡，编辑不回显存储值；名称框打开聚焦，四个单行框回车提交；`normalize_provider_draft` 先 trim 再按名称 → 必填地址 → RPM 校验，错误只显示在模态内（模态打开时页内不重复绘制，已修）。
- 删除 / 查看：保留源 `providerDeleteConfirm (名字)` 模态确认与 ADR-332 只读查看层；API Key 查看层只显示配置状态与长度。
- 保留的偏离：页头用壳层标题 + `guiSummaryProviders`（ADR-061），标题栏按钮不是 `btn-primary`；搜索前范围下拉（ADR-065/068）、输入框 320 px、`Input` cleanable、十行分页与行末「查看」（ADR-332）为桌面扩展；协议 / 地址 / RPM / 模型数等宽字沿用 `muted_foreground` 而非源 `accent-text`，表头不吸顶；表单 / 删除确认是窗口级模态层（ADR-068/071/091），无源 `busy` 态、右上角关闭与 Escape；API Key 不回显已存值、改用状态与清除 chip（ADR-037）；RPM 非法值本地按 DAO 校验句拒绝；刷新 `reload_llm` 同时重读模型并同步限流器；查看层为桌面新增（ADR-332）。

## 全局配置页已核对清单（ADR-352）

- 标题栏 / 刷新：五个面板改源式 `panel-titlebar`（标题 + `当前来源: 数据库 / 默认值 / 环境变量` + 独立 `sidebarQuickRefresh*` 刷新按钮）；刷新重读五项配置并只把被点面板写回控件（已修）。顶部保留桌面新增的版本控制默认视图卡（ADR-139）。
- 面板齐全与顺序：全局最大步数 → 深度思考翻译 → AGENTS.md 项目指令 → 工具确认 → 保留设置，与源 `App.jsx` 一致；删除源没有的 `settings.*` 键行（已修）。
- 字段 / 提示 / 保存键：改用源键 `maxStepsSet` / `translationModelLabel` / `agentsMdEnabled` + `agentsMdEnabledOn` / `agentsMdEnabledOff` / `agentsMdMaxBytes` / `permissionModeSet` / `retentionSetDays`；提示改 `translationHint` / `permissionModeHint` / `retentionHint`；保存键改各面板 `*Save`；保存按钮改主按钮 `Button::primary()`（已修）。
- 未变更禁用：`config_changed` 按源规则比较草稿与当前配置，未变更 / 空数字框禁用保存；数字框去掉自造 placeholder，保留 `Input` cleanable（已修）。
- 回车提交：三个数字框订阅 `InputEvent::Change`（重画禁用态）与 `PressEnter`（仅在 `changed` 时调用 `save_config`，源禁用提交按钮时不会隐式提交）；源无 `autoFocus`，未加自动聚焦（已修 / 已核对）。
- 范围与校验：沿用 ADR-031 的 `parse_int_input` + DAO 校验：最大步数 1–10000、AGENTS.md 1024–1048576、保留天数 ≥ 0、权限模式严格三档、翻译模型必须存在；错误显示在出错面板表单下方，不静默 clamp（已核对）。
- 翻译下拉：当前 `model_id` 不在模型列表时保留该 id 作为选项，照源 `!known && current`（已修）。
- 空态 / 缺数据：缺行时装载器返回代码默认值 + `default` 来源，与源一致；无 `busy` / 保存中态、无保存回执（源也无回执）。
- 保留的偏离：页头用壳层标题 + `guiSummaryConfig`（ADR-061）；字段与保存按钮同一行、数字框为桌面 `Input`（源 `.form-grid` 纵向 + 原生 `type="number"`）；越界拒绝而非源 JS clamp，且不强制 `step=1024`；空串 / 小数由 `parse_int_input` 拒绝；无 `busy` / `*Saving` 态；错误在面板内而非全局横幅；三个下拉用桌面 `config_dropdown`（ADR-073）且不接管 Enter；保留 ADR-097 隐藏字节上限框；进入页面不重复拉取、live-updates 不覆盖草稿；模型无名时回退 id；无「恢复默认」入口。

## 白名单页已核对清单（ADR-353）

- 标题栏：刷新 `sidebarQuickRefreshPermissionRules` 在桌面扩展「新增批准」左侧；刷新调 `reload_policies` 重读白 / 黑名单并清待确认删除（已修）。
- 搜索：补源 `ManagerSearch` 的放大镜前缀，沿用 `permissionRulesSearchPlaceholder`、`managerSearchResult` 的 `匹配 m/n` 与 `managerSearchNoMatch`；搜索订阅只在 `InputEvent::Change` 时回第 1 页（已修）。
- 工具筛选：从 chip 行改回源式下拉，首项 `全部命令 (总数)`，其余为按整份列表计数的 `tool (n)`，切换回第 1 页；新增 `permission_filter_label`（已修）。
- 列表与行：删掉源没有的顶部统计磁贴；保留 ADR-103 桌面表格，工具名 `SEMIBOLD`、目标等宽 + `theme.primary`；行末「编辑 / 移除」中移除改红字红框（已修）。
- 空态与提示：`permissionRulesEmpty` / `managerSearchNoMatch` 两分支；底部先源 `permissionRulesHint` 再桌面数据库备份说明；模态打开时页内错误不重复绘制（已修）。
- 分页：10 条 / 页、两端禁用、`>1` 页才画、页码夹紧；俄语 `guiPageOf` 改回 `Страница {} / {}`（已修）。
- 表单：标签改源 `permissionTool` / `permissionTarget`，打开聚焦工具框，工具框回车提交（目标多行回车换行）；保存主按钮在必填为空 / 编辑未改时禁用，输入变化清旧错误（已修）。
- 源核对：`PermissionRulesManager.jsx` 没有表头、编辑 / 新建表单、删除确认、批量 / 导入，也没有 effect / priority / note；后端只有 GET / POST / DELETE，无 update 路由；`permissionOptions.js` 是权限模式标签，本页不引用。
- 保留的偏离：页头用壳层标题 + `guiSummaryPermissions`（ADR-061），数据库迁移后不显示源 `规则文件` 路径（ADR-205）；保留桌面表格、编辑按钮、表单与删除确认（ADR-077/103）；工具是自由文本而非下拉；搜索清空用 `Input` cleanable X，工具下拉用桌面 `dropdown_button`，空态用 `empty_note`；无 `busy` 态；失效工具筛选丢弃、页码下界夹 1（ADR-044）；纯空白工具本地拒绝（源路由会 500）。

## 黑名单页已核对清单（ADR-354）

- 标题栏：刷新 `sidebarQuickRefreshDenyList` 在桌面扩展「新增规则」左侧；刷新调 `reload_policies` 重读两张策略表并清待确认删除（已修）。`NGY_PAGE=denylist` 与旧 `deny` 均可直达（已修）。
- 页面主体：删掉源没有的「规则 / 无法解析」统计磁贴，`denyListHint` 回到列表下方并后接桌面 `guiDenyListWriteHint`；无法解析条目用红色边框 + 等宽正文；模态打开时页内错误不重复（已修）。
- 表格行：无参数条件用源 `denyListWholeTool`；参数名等宽强调；行末「编辑 / 移除」保留编辑、移除改回源 `denyListRemove` 红字红框（已修）。
- 表单：工具 / 理由 / 参数条件标签与空选项 / 占位改回源 `denyListTool` / `denyListReason` / `denyListArgs` / `denyListToolSelect` / `denyListArgFieldSelect` / `denyListToolPlaceholder` / `denyListArgField` / `denyListArgValue` / `denyListReasonPlaceholder`；空工具错误改 `denyListToolRequired`；提交改主按钮；工具提交前按源 trim（已修）。
- 参数行与回车：参数移除按钮常显 `×`、只剩一行时禁用；工具 / 理由 / 参数单行框回车都提交（源 `<form onSubmit>`）（已修）。
- 源核对：`DenyListManager.jsx` 只 import React，没有引用 `shared.jsx` / `permissionOptions.js`；源没有搜索框、工具 / 参数筛选、分页、批量、导入或查看层；源只有 `onCreate` / `onDelete`，没有编辑。
- 保留的偏离：页头用壳层标题 `menuDenyList` + `guiSummaryDenylist`（ADR-061），SQLite 迁移后无 `denyListPath`（ADR-205/263）；表单 / 删除确认是窗口级模态层（ADR-075），编辑是桌面扩展；规则是 ADR-102 五列表格（多出匹配方式徽标、`field =`、理由 `-`、编辑按钮）；表单字段顺序沿用 ADR-076、参数行是块布局；两个选择器与匹配方式用 `dropdown_button`（ADR-078/095/096）；参数行无 `denyListArgMatch` aria-label；保留桌面工具提示 `guiDenyToolHint` / `guiDenyToolRegexHint`，不再显示 `guiDenyArgsHint` 补充句；有取消、清空按钮与模态内错误；无 `busy` / `denyListSubmitting` 态；无法解析条目用红色（源 warning）、空态用 `empty_note`；刷新重读两表，进入页面不重读而靠启动加载 + live updates + 手动刷新；删除失败红字留页内；源无搜索 / 过滤 / 分页。

## 任务台页已核对清单（ADR-355）

- 入口与状态来源：源 `App.jsx` 的 `TaskConsole` / `TaskDetailPage` / `TaskList` / `TaskDetail` 持有会话、任务、事件、选中任务、页签、搜索、分页、批量勾选与 composer；分拆组件 `SessionTabs`、`TaskToolbarActions`、`TaskRowActions`、`TaskPromptPanel`、`TaskResultPanel`、`TaskChangesDialog`、`TaskBoardPanel`、`TodoPanel`、`TaskComposer`、`AgentPicker`、`SkillPicker`、`ContextMeter`、`EventTimeline`、`EventFilterBar`、`EventDetail`、`EventFriendlyView`、`EventTextBlock`。Rust 对应 `Shell` + `TaskPaneState` + `pages/tasks/`（含并行拆分后的 `composer_mention` / `composer_pickers` / `event_toolbar` / `console_selection`）、`event_window.rs`、`task_window.rs`、`forms/mod.rs` 与 `shell/construct*.rs`。
- 标题栏 / 任务列表：批量删除在未勾选时禁用（源 `disabled={selectedCount === 0}`，已修）；刷新 / 批量删除 / 桌面「折叠全部」保留；搜索、每页 12 条、页尾全选与已选计数、行首勾选、行内「⋯」六项菜单、运行中禁用编辑 / 重跑 / 分支 / 撤销、删除确认与批量删除确认均已对齐；单页隐藏 pager、行内无事件数（ADR-148）、标题截断 / 时间 / 状态胶囊与源不同，记为偏离（ADR-357 已补智能体图标、query tooltip、复制提示词回执与搜索放大镜）。
- 任务详情 / 结果 / 计划 / 任务板：基础 / 运行时事实、可折叠提示词、结果渲染 / 源码、Tokens 与耗时、复制 / 全屏 / 新窗口 / 查看变更、待办完成数与清空、任务板排序与阻塞 / 负责人均已核对；结果复制态保持、结构化结果统一文本化、Monaco 换 `code_block` / Markdown 子集、待办 / 任务板紧凑标记与 UTC 原文时间，记为偏离（ADR-357 已补 `todoPanelOpen` 持久化、待办 / 任务板 aria 与 tooltip、详情智能体图标与事件数回退）。
- 输入区：空提示词 / 超长时禁用发送并实时显示 `taskFormQueryTooLong (len/8000)`（已修，渲染与 `send_composer` 共用 `composer_prompt_state`）；`Ctrl/Cmd+Enter` 提交（已修，两处构造入口同步）；智能体选择器显示图标、内置译名与「+ 创建智能体」入口（已修），权限选择器始终显示；引用 chip 替代源内联展开块、取消编辑为图标按钮、无读数时显示空上下文环，记为偏离（ADR-357 已补 SkillPicker 搜索 / 描述 / 导入入口与源工具栏顺序）。
- 事件日志 / 事件详情：无事件用 `taskEventsNoRecords`（已修）；页脚始终画「加载更多」按钮，无下一页时禁用并附「没有更多」（已修）；事件全屏标题栏补分类徽章与时间（已修）；友好展示在无字段 / 分区时显示 `noDetails`、空字符串字段显示 `—`（已修）；类别菜单内联、批量按钮仅图标、翻译按钮在面板标题栏、原始文本按视口定高、友好展示纯文本，记为偏离（ADR-357 已补折叠卡全屏入口、事件 / 任务面板 / 结果全屏 Esc、类别清空禁用与事件搜索放大镜）。
- 会话列：工作区分组 / 作用域条 / 排序 / 10 行「查看更多」/ 右键五项菜单 / 重命名与删除模态 / 复制根路径回执 / 任务组 / 两个搜索框均已核对；源当前行是名称 + 数量徽标、无日期，Rust 按 ADR-088/090 显示日期并去掉徽标；源「工作空间 N」可点进管理页，Rust 按 ADR-166 改为新建入口；组头菜单合并 / 悬停显示（ADR-150/177/179）、复制回执位置（ADR-112）、搜索为桌面新增（ADR-248/254），均记偏离。
- 保留的桌面形态：合并单面板 + Accordion（ADR-121/122/149/151）、会话列 / 停靠 / 文件列可拖宽、任务面板全屏 / 新窗口、事件 / 任务独立快照窗口（ADR-121/157/336）、检查点变更内联列表 + diff 页签（ADR-222）、`ContextMeter` 空环（ADR-259）、源时间戳本地化而桌面显示 UTC 原文（ADR-020/021）等。
- 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --no-fail-fast` 全绿（根包 550 项，全工作区 1087 项）；新增 `tests/tasks_audit.rs` 6 项并完成三处变红验证；release + 临时库副本实拍中文默认窗与 1009×600 俄语窄窗，覆盖任务列表 / 详情 / 结果 / 计划 / 任务板 / 事件 / 无详情 / 禁用页脚 / 智能体创建入口；临时实例与目录已清理，真实库未写。

## 任务台页补遗（ADR-357）

- 选择与页码：`select_console_session` / `open_workspace` / 启动默认会话 / `reload_console` 在无选中或选中项消失时自动落到该会话最新任务（`latest_task_id`）；`select_task`、刷新与搜索变化用 `page_of_task` 跟到选中任务所在页；`task_search_query` 同步任务搜索文本，工作区打开与编程模式绑定时一并清空（已修）。
- 搜索与分页：任务搜索框补放大镜，订阅只在 `InputEvent::Change` 时回第 1 页并跟随选中任务；任务分页改用源 `taskListPrev` / `taskListPage` / `taskListNext`，白名单 / 提供商仍用原键（已修）。
- 输入区：`SkillPicker` 改受控 `Popover`，含搜索、首字徽标、技能名 / 描述、空态与 `skillImport`（打开现有添加技能模态）；工具栏顺序改智能体 → 模型 → 技能 → 桌面附件（已修）。
- 任务行：标题补 query tooltip，智能体徽标补图标，`⋯` 菜单去掉多余分隔线，复制提示词空 prompt 禁用并在 1600ms 内显示 `taskCopyPromptDone`；GPUI 菜单点击必收起，列表下方同时保留「已复制」回执（已修 + 偏离）。
- 友好展示：标题改 `theme.foreground`，`success` / `warning` / `danger` 只用于左侧描边（已修）。
- 全屏与 Esc：事件 / 任务面板 / 结果全屏共用 `overlay_focus` + `focus_trap`，打开取得焦点、Esc 关闭并补 `aria_label`；事件卡折叠时保留全屏入口；结果空按钮改用 `.disabled(true)`（已修）。
- 待办 / 任务板 / 详情：`UiPrefs` 增 `todoPanelOpen` 写 `ui.json`，启动恢复；待办面板补 `aria_label`、`aria_expanded`、折叠 / 展开 tooltip、列表 `tab_index(0)` 与逐项状态 tooltip；任务板补面板 aria / `taskBoardHint` tooltip 与逐项 description + 状态 tooltip；详情智能体补图标，事件数为 0 回退 `events_total`（已修）。
- 日志与弹窗：类别清空在无筛选时禁用，事件搜索补放大镜，类别按钮补 tooltip / accessibility label / `aria_expanded`；权限 `scopes` 为空回退完整三档，权限目标改等宽强调色，提问选项标签加粗且 Other 输入移入选项行；`TASK_PROMPT_WIDTH` 与 `EVENT_CLEAN_WIDTH` 按源 `Modal wide` 设为 920（已修）。
- 保留偏离：ADR-355 的合并 Accordion、会话行日期 / 去数量、工作区头改造、重命名 / 删除确认模态、单页隐藏分页、行内变更、富输入 chip、空上下文环、翻译按钮 / Alert、友好展示纯文本、类别菜单内联、事件文本工具、原始文本自适应高度均保留；新增记录启动自动选最新任务（覆盖 ADR-170 的「不重开任务详情」旧约定）、复制菜单因组件必收起、剪贴板失败不可检测、结构化结果统一文本化导致页签恒显示、待办偏好写 `ui.json`、权限 / 提问无 `busy` 态等。
- 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --no-fail-fast` 全绿（根包 568 项，全工作区 1105 项），`tests/tasks_audit.rs` 15 项；`permission_scope_offered` 变异验证命中并恢复；`cargo build --release --offline` 通过；临时库副本实拍中文默认窗 / 自动选最新与 2/2 分页 / SkillPicker / Agent 菜单 / 事件全屏与 Esc / 结果全屏与 Esc / 权限与提问弹窗 / Todo 折叠持久化 / 1009×600 俄语窄窗（`shots/tasks_357_*.png`，未提交），真实库 27 会话 / 33 任务 / 4732 事件与 SHA-256 未变，临时实例与目录已清理。

## 编程模式页已核对清单（ADR-356）

- 入口与状态来源：源 `CodeModePage.jsx` 持有 `view` / `sideOpen` / `aiOpen` / `terminalOpen` / 宽度 / `tabMenu` / `revealRequest` / `treeReload` / 工作区表单，`useCodeFiles` 持页签与未保存态，`useCodeTerminal` 持真实 shell；Rust 对应 `Shell` + `CodeMode`（`pages/code/mod.rs`）+ `page.rs`（整页装配）+ `explorer` / `explorer_menu` / `search` / `source` / `editor` / `editor_close` / `editor_tabs` / `tab_menu` / `terminal` / `agent_pane` / `preview` / `image_view` / `media_player` / `archive` / `web` / `live_preview` / `untitled` / `open_with` / `task_diff` / `modals`，以及 `crates/code-rs` / `terminal-rs` / `media-rs` / `archive-rs`。
- 活动栏与侧栏：资源管理 / 搜索 / 版本控制 / 终端四项；点已展开的当前视图折叠侧栏、侧栏收起时再点重新展开（已修）；终端是独立开关（已一致）；侧栏 300（200–480 可拖）、AI 列 340（280–640 可拖）、编辑器保底 320、活动栏 44（源 42，记偏离）。
- 顶栏：返回（未保存先确认）、工作区标签 + 下拉 + `+` + 根路径、全屏；右侧顺序改回 AI 标签 + 开关 → 终端开关 → 全屏，三个开关打开时高亮（已修）；同工作区不重建、切区 / 新建工作区先问 `codeLeaveWithChanges`（已修）；工作区下拉沿用共享 `dropdown_button`（无根路径副标题，记偏离）；全屏映射窗口全屏（ADR-275）。
- 资源管理器：懒加载树、页头 `⋯`（刷新 / 实时预览，ADR-219）、行右键（新建文件 / 文件夹、打开、打开方式…、实时预览、添加到当前对话、系统定位、复制相对 / 绝对路径、重命名、删除）；当前行高亮跟随当前页签、目录 `▾` / `▸` 箭头、定位滚动 + 2.6s 高亮、目录双击忽略第二次 click、新建文件即打开（已修）；普通打开自动展开祖先、刷新保留展开目录（记偏离）。
- 搜索：标题 + 命中总数、输入框 + 按钮、空查询 / 搜索中禁用、搜索中标签、完整路径分组、截断提示在分组前（已修）；点文件分组打开第一条带行号命中、点命中行跳到对应行并尽量居中（已修）；空查询 / 搜索中保留上次结果（已修）；`line == 0` 文件名命中只用于分组跳转、不画命中行（补遗）。
- 版本控制：树形 / 列表 / 刷新收在 `⋯` 菜单（记偏离）；刷新保留旧状态只在首次加载显示加载（已修）；树形目录先于文件、目录带子树改动数（ADR-118），同层排序沿用 git 输出顺序（记偏离）；列表显示完整路径、徽标原样显示 `status`（已修）；点改动打开文件（已一致）。
- 编辑区：页签条（folder 样式、文件图标、固定图钉、未保存圆点、关闭按钮、横向滚动、右键菜单）、面包屑（路径段 + 打开方式下拉 + 语言 / 类型）、正文（文本编辑器 / 媒体 / 归档 / 二进制信息卡 / 网页 / diff）、错误条、空态、保存按钮；错误条关闭按钮、空态根路径、保存按钮未修改禁用、状态栏完整路径与 `Ctrl+S 保存` 提示（已修）；搜索命中跳行（已修）；打开失败不误跳上一页签，错误条关闭与终端三按钮带可访问名称（补遗）。
- 终端：真实 shell、隐藏保留会话、清屏 / 重启 / 隐藏三按钮、头部启动中 / 已退出 / 失败状态点与文案、错误单独一行（已修）；高度固定 200 不可拖、退出码不写缓冲（记偏离）。
- 智能体列：标题 + 任务列表（会话切换器 ADR-277）+ 任务详情 / 日志 + composer，拖动列宽；与源 `CodeModePage` 传入的 `aiTaskList` / `aiDetail` / `aiComposer` 同构，保留桌面「智能体」标题行（记偏离）。
- 保留的偏离：工作区下拉无根路径 / 勾选、顶栏多一条分隔线、AI 列标题行；资源管理器刷新 / 打开自动展开、定位高亮无描边、上下文菜单桌面扩展；版本控制 `⋯` 菜单、树形顺序、文件夹计数、非仓库文案布局；页签条 folder 样式与图标、无目录后缀、面包屑与打开方式下拉、二进制信息卡、`Ctrl+W` 仅编辑区、Monaco 换 `EditorState`、整文件加入聊天；终端高度固定与 VT 屏幕 / 主题 token；媒体 / 图片原生 ffmpeg 与像素变换；未命名页签、网页页签、实时预览、archive、任务 diff、工作区外确认、拖放、检查点等桌面新增均保留。
- 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --offline -- -D warnings`、`cargo test --workspace --no-fail-fast --offline` 全绿（根包 568 项，全工作区 1105 项）；新增 `tests/code_audit.rs` 9 项并完成三处变红验证；`cargo build --release --offline` 通过；release + 临时库副本实拍中文默认窗与 1009×600 俄语窄窗，覆盖资源管理器 / 打开文件 / 搜索计数与跳行 / 版本控制 / 脏页签关闭确认 / 切工作区确认 / 侧栏折叠 / 终端头部，截图存 `shots/code_356_*.png`（未提交）；真实库未写，临时实例 / 临时库副本 / worktree 已清理。补遗复核：fmt / clippy / 全工作区测试全绿（568 / 1105）、release 构建与 `code_select_view_target` 变红验证通过，补拍版本控制列表视图 `shots/code_356_zh_source_list.png`。
