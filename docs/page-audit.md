# 页面 × 源组件 对照走查

把桌面端页面逐页与源 Web 端（`E:\projects\ngy-py-agent\web-admin\src`）对照：差异要么修齐、要么在 ADR 里记偏离。ADR-341 起按本表推进，避免重复和遗漏。

状态：`已对照` = 逐项对过（差异已修或已记）；`待对照` = 还没有系统对过（只有零散 ADR 覆盖过某些点）。

| 页面 | Rust 入口 | 源组件 | 状态 | 证据 |
|---|---|---|---|---|
| 概览 | `src/pages/overview.rs` + `src/ui/overview_cards.rs` | `pages/OverviewPage.jsx` | **已对照**（2026-12-23） | ADR-341 |
| 任务台 | `src/pages/tasks/` | `App.jsx`（TaskConsole / TaskDetailPage）+ `components/Task*`、`Event*`、`SessionTabs` | 待对照 | ADR-086/087/088/162 等零散 |
| 定时任务 | `src/pages/schedules.rs`、`schedules_modal.rs` | `pages/ScheduledTasksPage.jsx` + `components/scheduled/*` | 待对照 | ADR-021/325/327/331/334 |
| 工作区 | `src/pages/workspaces.rs` | `components/admin/WorkspaceManager.jsx` | 待对照 | ADR-018/083/332 |
| 智能体 | `src/pages/agents.rs` | `components/admin/AgentManager.jsx` + `AgentDetail` / `AgentCheckList` | 待对照 | ADR-036/332 |
| 工具 | `src/pages/tools.rs` | `components/admin/ToolsPage.jsx` + `ToolManager` / `WebSearchManager` / `WebFetchManager` | 待对照 | ADR-019/025/060/337 |
| 技能 | `src/pages/skills.rs` | `components/admin/SkillManager.jsx` + `AddSkillDialog` | 待对照 | ADR-042/105/332 |
| 记忆 | `src/pages/memories.rs` | `components/admin/MemoryManager.jsx` | 待对照 | ADR-020/032/321/334 |
| MCP | `src/pages/mcp.rs` | `components/admin/McpServerManager.jsx` + `McpProbeDialog` / `McpToolTestView` | 待对照 | ADR-221/266/267/334 |
| 模型 | `src/pages/models.rs` | `components/admin/ModelManager.jsx` | 待对照 | ADR-072/079/080/326 |
| 提供商 | `src/pages/providers.rs` | `components/admin/ProviderManager.jsx` | 待对照 | ADR-065/067/071/332 |
| 全局配置 | `src/pages/config.rs` | `components/admin/SettingsPanels.jsx` | 待对照 | ADR-073 等零散 |
| 白名单 | `src/pages/policies.rs` | `components/admin/PermissionRulesManager.jsx` | 待对照 | ADR-034/075 |
| 黑名单 | `src/pages/policies_deny.rs` | `components/admin/DenyListManager.jsx` | 待对照 | ADR-034/075/078 |
| 外观与语言 | `src/pages/appearance.rs` | 桌面端新增（源 `ThemeToggle.jsx` / `i18n.js`） | 桌面端新增，不对照 | ADR-051/054/061/063/330 |
| 文件编辑器配置 | `src/pages/file_editors.rs` | 桌面端新增 | 桌面端新增，不对照 | ADR-218 |
| 编程模式 | `src/pages/code/` | `pages/CodeModePage.jsx` + `components/code/*` | 待对照 | ADR-111 起 |

## 概览页已核对清单（ADR-341）

- 统计磁贴：五块都是按钮 → 任务台 / 智能体 / 工具 / 模型 / 提供商（已修）。
- 工作区区块：标题「工作区」+ `overviewWorkspacesHint` + 「管理工作区」按钮；空态 `overviewWorkspacesEmpty` + 「新建工作区」按钮（已修）。
- 工作区卡片：主区打开编程模式；页脚会话数 + 「任务台」「编程模式」（已修）。
- 全局任务区块：标题「全局任务」+ `overviewGlobalTasksHint` + 「查看全部」按钮；空态 `overviewGlobalTasksEmpty`（已修）。
- 全局会话卡片：整卡打开会话；标题 `name || query_preview || 未分组`；摘要 `query_preview || result_preview || 暂无任务摘要`；页脚「N 个任务 + 打开该会话」（已修）。
- 运行环境：健康 / 工作区数 / MCP 数（已一致）。
- 保留的偏离：统计磁贴无图标（源有 `NAV_ICONS`）；运行环境副标题沿用 `guiOverviewSystemHint`（源无副标题）；会话摘要先 `shorten(…, 90)` 再省略（源交给 CSS）；`guiGlobalSessions` 等 5 个旧键留在语言包里未删。
