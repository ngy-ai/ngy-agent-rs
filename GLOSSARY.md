# GLOSSARY — ngy-py-agent → ngy-rust-agent

原仓库的领域术语、含义、以及在新项目里的名字。每引入一个单元就补一条，保证同一个东西
永远叫同一个名字。

| 原术语 | 含义 | Rust 侧名字 |
|---|---|---|
| task | 一次 ReAct agent 运行，落库为一行任务记录 | `Task` / `task::Task` |
| task status | 任务生命周期状态（running / completed / failed / interrupted …） | `TaskStatus` |
| event | 任务运行中产生的一条时间线记录（消息、工具调用、思考…） | `Event` / `events::Event` |
| agent | 一个可配置的 agent 定义（模型、工具集、提示词、模式） | `Agent` |
| provider | LLM 端点记录（展示名 `name` + 协议 `provider_protocol`） | `Provider` / `ProviderRecord` |
| provider_protocol | wire 协议（openai / anthropic / anthropic_compatible…），**不得**与 `provider_name` 混用 | `ProviderProtocol` |
| provider_name | 端点的展示名，仅指记录字段 | `provider_name: String` |
| model | 某个 provider 下可选的具体模型 | `Model` |
| tool | agent 可调用的能力，一个工具一个包，包名 = 模型可见工具名 | `Tool` trait / `tools::<name>` |
| skill | 可加载的行为包（SKILL.md + 资源） | `Skill` / `skill::Skill` |
| workspace | 用户项目目录，agent 的读写根 | `Workspace` |
| session | 一次会话，可含多个 task | `Session` |
| schedule | 定时任务定义（cron） | `Schedule` |
| memory | 跨会话的长期记忆条目 | `Memory` |
| checkpoint | 任务运行中的状态快照，可回滚 | `Checkpoint` |
| workflow | 工作流运行时中的编排单元 | `Workflow` |
| event stream | 事件流（WebSocket/SSE），推进前端时间线 | `EventStream`（GUI 内改为 channel） |
| app event | 资源变更广播（哪个资源组被写了） | `AppEvent` / `ResourceTopic` |
| retention sweep | 定期清理旧任务的后台线程 | `retention::Sweeper` |
| span attribute | 遥测属性，需脱敏与截断 | **dropped**（ADR-012，整个 telemetry 不移植） |
| sensitive key | 名字里含凭据语义的段（token/secret…），其值必须打码 | **dropped**（ADR-012，随 `attributes.py` 撤销） |
| dropdown row | 侧栏脚部一行「标签 · 当前值 ▾」，点开是选项列表、当前项带 ✓、向上展开 | `ui::select::dropdown_row`（ADR-063） |
| dropdown button | 页面里的一枚下拉，收起写当前值、向下展开；与 dropdown row 共用菜单装配 | `ui::select::dropdown_button`（ADR-068，配置页三行见 ADR-073） |
| attribute filter | 管理页搜索框前属性下拉的一档，收起写「列名 · 当前档」；三态档顺序为 全部 → 是 → 否 | `ModelFlagFilter` / `ProviderScope`（ADR-067/072） |
| pager | 表格底下的「上一页 / 页码 p / n / 下一页」，两端禁用而不隐藏 | `ui::pager::pager`（ADR-044/068） |
| modal layer | 挂在窗口根上的绝对定位遮罩 + 居中卡片；页面内的 `absolute` 会被滚动容器裁掉。遮罩是卡片**兄弟节点**、可点掉（卡片自己 `occlude`，否则点击冒泡会自己关窗） | `Shell::provider_modal`（ADR-068，可点遮罩见 ADR-079/091） |
| delete confirmation layer | 删除前的确认层：遮罩挡整页、问句带行名（`providerDeleteConfirm (名字)`），按钮「取消 / 确认」；点行上的「移除」只开层不落库 | `Shell::provider_delete_modal`（ADR-071，黑名单同形见 ADR-075） |
| same-id replace | 编辑不另开写路径：把原 id 带回同一张表单，`POST` 的语义是「同 id 替换」，代价是改过的规则会挪到表末尾 | `Store::add_deny_rule` + `deny_editing`（ADR-075/205） |
| policy tables | 白名单 `permission_rules`（`(tool, target)` 主键，保留 `kind` / `created_at`）与黑名单 `deny_rules`（`id` 主键，`args` 存 JSON）两张表；首次启动从旧 `data/*.json` 一次性导入（`settings.policy_legacy_imported` 与规则同事务写入），之后页面只读写数据库 | `dao_rs::policies` / `Store::prepare_policy_storage`（ADR-205） |
| file access policy | 全局文件访问策略（`deny_dirs` / `deny_files` / `allow_dirs`）：原先在 `data/file_access.json`，现在存 `settings.file_access_config`，由文件工具执行；deny 优先于 allow，`allow_dirs` 非空时只允许其内路径，`glob` / `grep` 不列出被拒条目 | `policy_rs::file_access::FileAccessConfig` + `Store::file_access_config` + `agent_rs::file_access::FileAccess`（ADR-209） |
| prompt broker | 每个运行中任务的两条用户输入通道：确认（有 120s 超时，超时/停止/无通道都拒绝，可记本任务或永久白名单）与 `ask_user_question`（无超时，返回数据，停止/无通道返回空答案集）；worker 在 Mutex + Condvar 上等，界面直接 resolve | `agent_rs::prompts::PromptBroker` + `PermissionRequest` / `QuestionRequest`（ADR-210） |
| ask_user_question | 模型向用户提问的工具（`permission: none`，不经过确认门禁）：`questions` 校验、header 40 字回退、结果 `{"answers": {"<id>": {"answers": [...]}}}`，事件为 `user_question` / `user_answer`，选项由客户端弹窗选择并自动追加自由输入 | `agent_rs::tools::ask_user_question` + `agent_rs::prompts::{normalize_questions, validate_answers}` + `pages/tasks/prompt.rs`（ADR-210） |
| write mode | 窗口的唯一打开方式：读写连接 + 启动时 `VACUUM INTO` 备份；没有只读态 | `prefs::open_store` → `OpenedStore`（ADR-069） |
| backup bar | 调度页顶部那一行，只说备份到哪（绿）或为什么没备成（红） | `ui::write_bar`（ADR-069） |
| chip | 直接摊开的可点选项（ADR-044/061 用它替代过 `<select>`；脚部两项、配置页三行、黑名单工具与参数名 picker 已改下拉） | 无类型，`div().click(..)` |
| tool dropdown | 黑名单表单里选工具的那一枚：收起写当前工具名，空选项在第一行（回到「没选」） | `ui::select::dropdown_button` 的 `deny-tool-dropdown`（ADR-078） |
| argument field dropdown | 黑名单参数条件行里选参数名的那一枚：收起写当前参数名或「选择参数」，空选项在第一行 | `ui::select::dropdown_button` 的 `deny-field-{index}`（ADR-095） |
| matcher dropdown | 黑名单表单里选「精确 / 正则」的那一枚（工具一行、每条参数条件一行），收起写当前档 | `ui::select::dropdown_button` 的 `deny-tool-kind` / `deny-arg-kind-{index}`（ADR-096） |
| workspace context menu | 任务台会话列工作区分组头的分组菜单：右键与行尾「⋯」下拉共用同一份七项（折叠 / 展开、新建会话、编程模式 / 重命名 / 查看根路径 / 复制根路径 / 删除工作空间），每项前带图标；无工作区的「任务」组没有右键，下拉只有折叠 / 展开、新建会话两项 | `fill_group_menu` / `group_menu_entries` / `WorkspaceMenuEntry::icon` / `WorkspaceMenuState`（ADR-112/177/178） |
| editor breadcrumbs | 编辑器页签条与正文之间的路径行：工作区名 / 目录 / 文件分段 + 右端语言模式；工作区外文件按绝对路径只读展示，窄编辑区横向滚到文件名 | `pages/code/breadcrumbs.rs` 的 `code_breadcrumbs` / `Shell::code_breadcrumbs_bar`（ADR-192） |
| task window (composer) | 任务台任务列表底下的输入区：提示词 + 智能体 / 模型 / 权限模式三枚下拉；「编辑」预填进编辑态，发送经 `prepare_launch` 建任务并交后台执行器跑循环，编辑态不执行（ADR-100 后已有执行器） | `Shell::composer_*`（ADR-086/100） |
| rich composer | 任务窗口的富输入：文件 / 图片 / 文件行范围 / 技能以 `Textarea` 内联 token chip 存在；`@` 选文件与图片、行首 `/` 选技能；发送时文件保持 `@路径:起-止` 紧凑清单，技能展开为「使用技能 …」，图片变成 `image_url` 消息部分 | `pages/tasks/composer_rich.rs` + `composer_rich_ui.rs` + `agent-rs/src/vision.rs`（ADR-194） |
| composer file chip | 任务窗口输入区里指代一个文件 / 图片的原子 chip：`@` 选整文件、回形针、粘贴与资源管理器右键「添加到当前对话框」共用 `composer_file_item` 生成同一形状（工作区内相对路径、工作区外绝对路径，整文件 `from = to = 0`）；点击在编辑区打开（工作区外先确认），带行范围的 chip 仍只打开文件；文件 / 图片 chip 悬停显示手型，技能 chip 保持箭头 | `ComposerToken::File { path, .. }` / `Shell::add_code_file_to_composer` / `Shell::open_composer_token` / `composer_token_chip_cursor`（ADR-194/196/217） |
| event payload | 一条事件的 `data` 列载荷，按需读、按类别挑子对象后 pretty JSON 展示；键「存在」即胜（`null` 也算） | `dao_rs::event_payload`（ADR-086） |
| executor | 任务台创建任务后的后端执行器：校验落任务行 → 后台线程跑 ReAct 循环（provider 流式解析、工具调用、事件落库）→ 收尾状态 | `crates/agent-rs`：`launch::prepare_launch` + `runner::run_prepared_task` + `loop_run`（ADR-100） |
| schedule clock | 定时任务的后台时钟：窗口打开后每 2 秒执行 `tick`，按 `last_fired` 分钟标记与条件 UPDATE 认领到点排程，再在独立线程跑其任务；同一分钟最多触发一次，单次排程成功后暂停 | `agent_rs::scheduling::{tick, fire_schedule, spawn_scheduled_run}` + `src/scheduler.rs`（ADR-211） |
| memory tools | 跨会话记忆的读写工具（`permission: none`）：`memory_search` 按关键词给名称 / 描述 / 正文打分并只回正文，`memory_save` 先校验类型 / 长度 / scope / 临时措辞 / 重复正文，再按 slug upsert；库上限 200 条、单次结果上限 6000 字，无 Store 时用内存库 | `agent_rs::tools::{memory_notes, memory_tools}` + `ToolEnv::memories`（ADR-213） |
| memory index | 系统提示词里的记忆索引块：位于 todo 之后，只列 `- [type] name: description`（按设置预算截断并给出未显示数量），正文不进入提示词；非空时发 `Recalled memories` debug 事件 | `agent_rs::prompt::append_memory_context` + `agent_rs::tools::memory_notes::render_memory_index` + `run_prepared_task` 的 `memory_config` 读取（ADR-213） |
| task board tools | 工作区任务板的六个模型工具（`task_create` / `task_update` / `task_list` / `task_get` / `task_claim` / `task_complete`，`permission: none`）：依赖只能加在 pending 且无主的任务上、禁止自依赖与环，认领按 `(board_id, task_id)` 条件 UPDATE 原子落库，完成只报告本次新解锁的任务；无工作区时用 `session:<id>` 板 | `agent_rs::tools::{task_board, task_tools}` + `dao_rs::BoardTask` / `Store::*_board_task`（ADR-213） |
| read ledger | 本任务内已完整读过的文件台账（mtime_ns + size），是覆盖写/删除前必须对得上的前置守卫 | `agent_rs::tools::ToolEnv::ledger`（ADR-100） |
| tool outcome | 工具结果的两半：喂给模型的 `model_text`，以及需要另发事件的 `event_category` / `event_title` / `details` | `agent_rs::tools::ToolOutcome`（ADR-100） |
| tool test | 工具详情模态层右侧的一次性试调：表单输入 → `build_tool_arguments` → （非 `none` 权限先确认）→ 后台调用 `/api/tools/{name}/test` 的 Rust 等价运行器 → `ok/result/details/error/truncated/duration_ms`；只对 `IMPLEMENTED_TOOLS` 中已移植的工具有控件 | `agent_rs::tool_test::run_tool_test` + `src/tool_test.rs` + `Shell::tool_test`（ADR-101/110） |
| tool detail modal | 工具页行末「详情」按钮打开的窗口根模态层：标题栏圆点 + 工具名 +「工具详情」+「关闭」，960×560 居中卡片，左栏元信息 / 描述 / 参数 schema，右栏测试结果 + 测试输入；遮罩为兄弟节点、点遮罩 `close_tool_detail` 即收起、卡片 `occlude` | `Shell::tool_detail_modal` + `tool_detail` + `src/pages/tool_detail_modal.rs`（ADR-110） |
| gated tool test confirmation | 工具测试遇到非 `none` 权限时的窗口根确认层：说明测试会跳过确认框，取消不执行、确定才启动后台运行 | `Shell::tool_test_confirm_modal` + `tool_test.confirm`（ADR-101） |
| skill root | 技能扫描的根文件夹列表：每行等宽路径 + `默认` 徽标或 `设为默认` + `移除`；添加 / 移除 / 设为默认各自即时保存并重扫（首个根自动为默认，最后一个不可移除，空输入静默忽略） | `skill_rs::SkillRoot` / `data.skill_roots` + `added_skill_root` / `removed_skill_root` / `default_skill_root`（ADR-105） |
| add-skill dialog | 标题行右端「添加技能」打开的模态层：`选择添加方式` 三张卡——使用 Agent 创建（需求写入 composer 并切任务台）、本地上传（原生选择文件夹或 ZIP）、GitHub URL 导入（后台抓取），成功重扫并关层 | `Shell::skill_add_modal` + `SkillAddStep` + `src/pages/skills_add.rs`（ADR-105） |
| skill install | 把一组 `SkillFile`（相对 POSIX 路径 + 字节）写进默认根文件夹：名字 / 路径 / 大小 / 不覆盖校验，写失败清理半成品；对应 `files.py` 的 `POST /api/skills/install` | `skill_rs::install_skill_files` / `install_into_roots` + `SourceError`（ADR-105） |
| multi-skill GitHub directory | GitHub tree URL 指向一个目录、其下多个子目录各有顶层 SKILL.md；逐个目录各成一条技能（名字取目录名），批量安装全有或全无 | `skill_rs::github_url_to_skills` + `install_skills_into_roots`（ADR-107） |
| agent modal | 智能体页新建/编辑与移除确认两个窗口级模态层：标题行右端「新建智能体」开表单层，行内「移除」开确认层（带名字问句）；遮罩为兄弟节点、点遮罩即收起、卡片 `occlude` | `Shell::agent_modal` / `agent_delete_modal` + `agent_delete_pending` + `src/pages/agents.rs`（ADR-108） |
| task detail tab | 任务台右侧的「任务详情 / 任务日志」双页签（默认详情，提交任务切日志）：详情含基础 / 运行时事实卡、可折叠提示词与结果阅读器，上方常显待办与任务板 | `TaskTab` / `TaskPaneState` + `pages/tasks/detail.rs` / `result.rs` / `panels.rs`（ADR-109） |
| task usage | 一条任务的用量与耗时：所有 `llm_response` 事件 `raw_response.usage` 求和 + `created_at`→`updated_at` 墙钟；运行中耗时按当前时钟计 | `dao_rs::TaskUsage` + `Store::task_usage` / `elapsed_since_now`（ADR-109） |
| task result | 一条任务的结果文本：按 id 倒序最新非空 `debug.result`，非字符串按 Python `json.dumps(ensure_ascii=False)` 分隔输出 | `Store::task_result` + `pages/tasks/result.rs`（ADR-109） |
| task board | 会话所见任务板：有工作区读 `workspace:<id>`、否则 `session:<id>`；`ready` / `blocked_by_subjects` / `incomplete_blockers` / `owner_name` 由 Rust 一次算出 | `dao_rs::BoardTaskView` + `Store::session_board` + `task_board_panel`（ADR-109） |
| todo panel | 回合计划面板：完成数/总数、进度条、逐项状态；全部完成时可「清空待办」（删 `session_todos`） | `Shell::todo_panel` + `Store::clear_session_todos`（ADR-109） |
| markdown renderer | 任务结果用的块级 / 行内 Markdown 子集解析与绘制（标题、段落、围栏代码、公式、引用、列表、表格、分隔线；加粗 / 斜体 / 行内代码 / 链接 / 删除线 / 转义） | `src/markdown.rs` + `src/ui/markdown.rs::markdown_view`（ADR-109） |
| coding mode | 从任务台工作区分组头打开的整窗代码工作台：资源管理器、搜索、版本控制、编辑器页签、ConPTY 终端、状态栏与三个模态层 | `Shell::code_page` + `CodeMode` + `src/pages/code/*`（ADR-111） |
| code workspace sandbox | 编程模式所有文件路径的边界：展开 `~` / 环境变量求根目录，相对路径归一化并拒绝 `..` / 绝对路径 / 越界链接 | `code_rs::workspace_root` / `resolve_in_workspace`（ADR-111） |
| workspace terminal | 编程模式终端：Windows ConPTY 起真实交互 shell，输出喂给小型 VT 屏幕，键盘经映射写回 | `crates/terminal-rs`：`Terminal` / `TerminalScreen` / `input_for_key`（ADR-111） |
| workbench shell | 默认任务台工作台壳层：无左侧导航、底部状态栏、左侧工作台开关与右侧配置 / 工具按钮 | `WorkbenchState` + `src/shell/workbench.rs`（ADR-115） |
| workbench dock | 工作台最右侧停靠面板区（默认 320px，分隔线可拖动调宽 240 至「窗口宽 − 会话列 − 中间任务台最小宽度」）：资源管理、搜索、版本控制、终端；启动默认展开资源管理，点击状态栏对应图标展开或收起 | `WorkbenchPanel` + `Shell::workbench_dock` / `toggle_workbench_panel` / `open_default_workbench_dock`（ADR-115/119/128/140） |
| workbench console min width | 拖动工作台停靠 / 文件列 / 会话列分隔线时中间任务台正文保住的屏幕物理宽度 300px（按窗口缩放因子折成 gpui 逻辑像素后参与夹取；左侧下限只计实际显示的会话列宽度，收起时为 0；停靠分隔线夹取还要扣掉文件列当前占宽） | `WORKBENCH_CONSOLE_PANE_MIN_WIDTH` + `workbench_mins` + `workbench_left_reserved` + `Shell::workbench_file_column_reserved`（ADR-140/143/145/146/147/188） |
| workbench panel min width | 文件编辑列与右侧停靠面板的最小宽度：同样按屏幕物理像素 300（125% 下 240 逻辑像素）折算 | `WORKBENCH_FILE_MIN_WIDTH` / `WORKBENCH_DOCK_MIN_WIDTH` + `WorkbenchMins`（ADR-147） |
| workbench dock handle | 停靠面板左边缘的拖动手柄：`resize_handle` + `HandleEdge::Leading`，画分隔线与悬停 / 拖动指示条，拖动宽度经 `clamp_dock_width` 写回 `WorkbenchState::dock_width` | `DockDrag` + `clamp_dock_width` + `render.rs::on_drag_move`（ADR-119） |
| task home button | 状态栏最左侧的任务台（主页）图标按钮（`House`）：以提示语 `menuTasks` 标识，点击打开任务台首页并保留工作台区域显隐状态 | `status-home` + `Shell::open_task_home` / `WorkbenchState::enter_task_home`（ADR-117/120） |
| workbench session pane | 任务台左侧会话列（工作区 / 会话列表）的显示状态，只由状态栏左侧工作台按钮切换；打开任务台页面时保留该状态不强制展开 | `WorkbenchState.session_pane_visible` + `Shell::toggle_workbench_session_pane`（ADR-116/120） |
| workbench session column | 任务台左侧「工作台」列：像右侧终端一样独占窗口左侧一整列（默认 240px、整高、独立滚动），由非管理页任务台 + 工作台按钮显隐条件挂在正文之外；右缘分隔线可拖动调宽 200 至「窗口宽 − 右侧固定列 − 任务台正文下限」 | `Shell::workbench_session_column` + `workbench_session_column_visible` + `clamp_session_pane_width` + `Shell::session_pane_right_budget`（ADR-125/136） |
| workbench session handle | 会话列右边缘的拖动手柄：`resize_handle` + `HandleEdge::Trailing`，画分隔线与悬停 / 拖动指示条，拖动宽度经 `clamp_session_pane_width` 写回 `WorkbenchState::session_pane_width`，右侧任务台弹性让出 / 收回空间 | `SessionPaneDrag` + `clamp_session_pane_width` + `pages/tasks/mod.rs::on_drag_move`（ADR-136） |
| merged task panel | 任务台合并面板：会话列右侧的整块区域，上边是可滚动的任务列表，选中 / 展开的任务详情与任务日志直接插在该任务项下边，底部是 composer；同一时间只有一个任务项展开，列表标题右侧按钮可全部折叠 | `TaskPaneState.expanded_task` + `task_detail_panel` + `pages/tasks/mod.rs`（ADR-121） |
| task detail window | 任务详情 / 任务日志标题栏「在新窗口中打开」开出的独立快照窗口（760×640），窗口内可切详情 / 日志页签；与全屏遮罩层同为当前内容的快照 | `src/task_window.rs::TaskWindow` + `Shell::open_task_window`（ADR-121） |
| result standalone window | 任务结果标题栏「在新窗口打开」开出的独立快照窗口（900×660）：抄下当前结果文本、渲染 / 源码视图与任务标题，窗口内可切渲染 / 源码页签；原生标题「结果 — 任务名」，不跟随主窗更新 | `src/result_window.rs::TaskResultWindow` + `Shell::open_task_result_window`（ADR-206） |
| workbench agents button | 状态栏最右侧的智能体（星芒 `Sparkles`）图标按钮：点击显示 / 隐藏任务台的合并任务面板（任务列表 + 任务窗口），会话列开关不受影响；打开任务台页面保留显隐状态 | `status-agents` + `WorkbenchState.console_pane_visible` / `Shell::toggle_workbench_console_pane`（ADR-123） |
| workbench file column | 停靠态打开文件时插在正文与右侧面板之间的文件列（默认 400、最窄 240，左边缘分隔线可拖动调宽）：复用编程模式编辑区，按页签类型显示文本编辑器、图片、音视频卡片或二进制信息卡 | `Shell::workbench_file_column` + `clamp_file_column_width` + `workbench_file_column_visible` + `FileColumnDrag` + `pages/code/preview.rs`（ADR-124/135） |
| code tab content | 一个文件页签的内容四态：`Text { editor }` 可编辑文本、`Media(CodeMediaKind)` 图片 / 音频 / 视频、`Archive(Box<CodeArchiveTab>)` 由字节确认的 pak / asar、`Binary` 二进制或非 UTF-8 文件的信息卡 | `CodeTabContent` + `CodeMediaKind` + `code_editor_profile`（ADR-191 / ADR-193 / ADR-201） |
| binary file card | 无法按 UTF-8 文本显示的文件页签（前 8 KiB 含 NUL、任意 NUL 或非法 UTF-8）：不再有损解码成乱码，显示文件名、`codeBinaryUnsupported` 提示、大小 / MIME 类型 / 路径与「用系统默认应用打开 / 在文件资源管理器中打开」；面包屑与状态栏标「二进制」，不显示打开方式下拉、不参与保存与加入聊天 | `pages/code/preview.rs::code_binary_view` + `code_binary_facts` + `CodeTabContent::Binary`（ADR-201） |
| chromium resource pack | Chromium `data_pack`（grit 生成）：v5 为 12 字节头 + `(u16 id, u32 offset)` 索引与哨兵 + 别名表 + 资源字节；没有文件名，文本资源多为 gzip | `crates/archive-rs/src/pak.rs`（ADR-193） |
| electron asar | Electron 归档：两层 Pickle 包 JSON 目录树 + 未压缩文件字节，`unpacked` 条目在 `<archive>.unpacked/`；只按字节确认，不看后缀 | `crates/archive-rs/src/asar.rs`（ADR-193） |
| archive tab | 编辑区里由 `archive-rs` 确认字节后的 pak / asar 页签：头部事实、筛选、`uniform_list` 索引与 256 KB 只读预览，不解包到磁盘 | `pages/code/archive.rs` + `archive_rows.rs` + `CodeArchiveTab` + `Shell::code_archive_view`（ADR-193） |
| archive split | 归档页签列表与底部只读预览之间的上下分隔线：`resize_handle`（`Axis::Vertical`）画细线与拖动手柄，拖动改 `CodeArchiveTab.preview_height`，预览与列表各保 96 逻辑像素下限，窗口变矮时先缩预览 | `CodeArchiveDrag` + `clamp_code_archive_preview_height` + `CodeArchiveTab.preview_height`（ADR-197） |
| archive standalone window | 归档条目预览的独立快照窗口：预览标题栏关闭按钮左侧的「在新窗口打开」按钮打开（仅文件内容预览出现），900×660，只读编辑器展示当前条目的文本 / 十六进制预览；不跟随主窗切换、不写回归档 | `CodeArchiveWindowPayload` + `CodeArchiveWindow` + `Shell::open_code_archive_window`（ADR-200） |
| native media player | 音视频页签的内置播放器（ADR-184）：音频上方是文件与音频元数据、下方是进度 / 播放暂停 / 静音 / 音量原生控制条；视频是信息头 + `RenderImage` 画面舞台 + 同一控制条；两种页签头部都有信息图标按钮打开详情层（ADR-186 / ADR-187）；不使用 WebView2，解码与输出交给 `media-rs` | `pages/code/media_player.rs` + `pages/code/media_control.rs` + `crates/media-rs`（ADR-184，取代 ADR-175） |
| media session | 当前活动媒体页签的会话：后台 ffprobe 探测、播放器、进度、视频帧与 Slider 实体；切页签 / 关文件 / 离开代码上下文即停止并丢弃 | `CodeMediaSession` + `CodeMediaPhase` + `Shell::{sync_code_media_for_active_tab,stop_code_media_session}`（ADR-184） |
| media details | 音视频页签头部信息按钮打开的原生详情层（ADR-186 / ADR-187）：窗口根模态卡片，正文用 gpui-kit `TabBar` / `Tab` 分段展示概览与全部视频 / 音频 / 字幕 / 其他流；只生成有轨道的页签，字段取自 `MediaMetadata`，支持滚动、Esc / 遮罩 / 关闭按钮与焦点恢复；详情标题按媒体类型区分音频 / 视频 | `pages/code/media_player/info.rs` + `info/sections.rs` + `CodeMediaInfoTab` + `Shell::code_media_info_modal`（ADR-186 / ADR-187） |
| terminal cursor cell | 终端块状光标：当前字符或行尾占位空格上的反色高亮，仅在会话存活且屏幕 `?25h` 可见时出现 | `TerminalScreen::cursor_render_position` + `terminal_display`（ADR-126） |
| terminal style run | 终端每行按 SGR 属性（前景 `AnsiColor`、粗体 / 暗色 / 斜体 / 下划线 / 反显）分段的文本；用来把 PSReadLine 预测提示与已输入文本区分开 | `StyledLine` / `StyledSpan` / `CellStyle` + `TerminalScreen::render_styled_lines`（ADR-126） |
| appearance & language tab | 侧栏「系统」分组末尾的一页（`Page::Appearance`）：右栏用三张 / 六张选项面板铺开全部外观档位与语言，选中项主色边框、`accent` 底色与 `Check` 图标，点选立即应用并写 `ui.json`；语言面板标题下附一行说明（该语言名在其它五种语言里的写法） | `pages/appearance.rs::Shell::appearance_page` + `APPEARANCE_OPTION_WIDTH` + `Lang::other_language_notes`（ADR-129 / ADR-130 / ADR-138，取代 ADR-127 的脚部下拉） |
| material file icons | 资源管理 / 版本控制面板条目前的 Material Icon Theme 图标：按完整文件名 → 最长扩展名 → 通用回退选择 180 个嵌入 SVG，文件夹折叠 / 展开两套表，带多色填充与命名文件夹专属图标 | `src/assets/material_icons/` + `assets/material-icons/` + `dao-rs/fixtures/gen_material_icons.mjs`（ADR-132 / ADR-133） |
| editor grammar | 编辑区传给 `EditorState::language` 的 gpui-component tree-sitter 语法 id；与状态栏显示的源 Monaco 语言 id 是两套词汇，`plaintext` 表示不着色 | `code_grammar_for_path` + `GRAMMAR_BY_LANGUAGE`（ADR-134） |
| code tab context menu | 编辑器页签的右键菜单：关闭 / 其它 / 左侧 / 右侧 / 全部、复制路径 / 相对路径、重新打开编辑器的方式子菜单（文本编辑器 / 图片查看器 / 媒体播放器 / 系统默认应用）、添加到聊天、系统文件管理器 / 资源管理器定位、固定 / 取消固定；按渲染时快照填项，动作投回 `Shell` | `pages/code/tab_menu.rs::fill_code_tab_menu` + `CodeTabMenuState` + `ContextMenuExt::context_menu`（ADR-137） |
| pinned code tab | 固定的编辑器页签：显示 `Pin` 图标并稳定排在最左，批量关闭（其它 / 左 / 右 / 全部）跳过它，单个关闭与切换仍可用 | `CodeTab.pinned` + `Shell::toggle_code_tab_pin` + `code_tab_close_targets`（ADR-137） |
| chat reference block | 「将文件添加到聊天」追加到 composer 的文本引用：`path:1-N`（单行 `path:1`）+ 三反引号围栏 + 原文，复刻源 `composerBlocks.js::formatReferencePrompt` | `code_chat_reference` + `Shell::add_code_tab_to_chat`（ADR-137） |
| git view default | 版本控制面板打开时的默认排布：`GitViewChoice::Tree`（默认）/ `List`，存 `ui.json` 的 `gitView`，在全局配置页窗口偏好卡修改；面板菜单切换只影响当前会话 | `GitViewChoice` + `UiPrefs.git_view` + `Shell::git_view_default` + `pages/config.rs::config_git_view_card`（ADR-139） |
| tab strip reveal | 编辑器页签条像 VS Code 一样横向滚动：`ScrollHandle::scroll_to_item(当前页签)` 把激活页签滚进视口，溢出时显示细横向滚动条；激活页签 `tab_active` 底 + 顶边 `primary` 强调线，未激活悬停 `secondary_hover` | `CodeMode.tabs_scroll` + `Shell::reveal_active_code_tab` + `editor.rs` 页签条 + `ClickTo::click_with`（ADR-141） |
| session group alignment | 任务台会话列的分组标题与分组行左边界对齐列顶「工作台」标题（同为 `session_column` 的 `p_3` 12px）：行容器覆写 `.px_0()`、折叠按钮 16px 宽；「任务」组与「工作空间」并列，不画文件夹图标 | `pages/tasks/sessions.rs::session_workspaces_header` / `session_group_header`（ADR-144） |
| code agent column | 编程模式最右侧的「智能体」列：标题 + 任务列表（窄列用 `Compact` 两行行排布）+ 任务窗口 composer，宽 340 默认、280–640、编辑器保底 320，左缘可拖动；顶栏「AI 面板」关闭 / 展开 | `pages/code/agent_pane.rs::Shell::code_agent_pane` + `clamp_code_ai_width` + `CodeAiDrag` + `pages/code/mod.rs`（ADR-149） |
| narrow task row | 工作台「智能体」任务台变窄时的任务行排布：内容宽不足 500 逻辑像素时收起状态 / 时间 / 模型 / 智能体徽标，只留展开 / 勾选 / 标题 / 「⋯」；点行首展开后在标题下一行显示元信息组，宽时仍用 `Inline` 单行排布 | `layout.rs::TASK_ROW_INLINE_META_MIN_WIDTH` + `task_row_inline_meta` + `pages/tasks/task_list.rs::TaskRowLayout`（ADR-151） |
| preview dock inset | 停靠态文件列里 HTML 预览（原生 WebView2 子窗口）让开文件列左缘 5px 拖动手柄带的左边距：`!code.open` 时预览容器加 `pl(FILE_COLUMN_HANDLE_BAND_WIDTH)`，避免子窗口盖住 `resize_handle` 命中带 | `layout.rs::FILE_COLUMN_HANDLE_BAND_WIDTH` + `pages/code/doc_preview.rs::code_html_preview_body`（ADR-155） |
| raw editor fit height | 独立事件窗口「原始文本」编辑器按文本实际行数定高（等宽字号 × 1.5 + 输入框上下内边距边框 18，封顶 450），切到 Raw 时同时把窗口视口缩到编辑框 + 固定头部 + 一点底部留白 | `layout.rs::raw_editor_fitted_height` + `EVENT_WINDOW_RAW_CHROME_HEIGHT` + `event_window.rs::EventWindow::select_tab`（ADR-158） |

| media playback engine | 原生音视频内核：ffprobe 读容器 / 流 / 标签；ffmpeg 音频解码为双声道 `f32le` 进 cpal 环形缓冲，视频解码为定帧率 BGRA 帧按音频或墙上时钟发布；ffmpeg / ffprobe 路径可用环境变量覆盖 | `crates/media-rs/src/{probe,player}` + `pages/code/media_control.rs`（ADR-184） |
| editor file drop | 从系统资源管理器拖进编辑区的文件：绝对路径解析后按工作区相对路径走 `open_code_file`，目录跳过，工作区外文件进确认层（ADR-181）；悬停时落点淡底色 | `code_rs::relative_from_absolute` + `code_drop_plan` + `Shell::drop_code_files` + `ExternalPaths`（ADR-180 / ADR-181） |
| outside file confirmation | 打开工作区外文件前的确认层：未记住时弹「是否要允许打开工作区之外的文件？」模态卡（路径列表 + 记住决定勾选框 + 取消 / 打开），点打开前不读；勾选后写 `ui.json` 的 `openOutside` 直接放行；页签记正斜杠绝对路径，读写 / 媒体 / 系统打开 / 定位走 `code-rs` 的 `*_absolute_*` 变体；整页编程模式与停靠编辑区共用这一层 | `CodeOutsidePrompt` + `UiPrefs.open_outside` + `pages/code/outside.rs` + `shell/render.rs` + `code_rs::{read,stat,write}_absolute_file`（ADR-181 / ADR-183） |
| explorer copy drop | 系统文件拖到资源管理器文件夹行即复制进该文件夹，拖到面板空白处复制进工作区根；目录跳过，同名 / 批内重名写前 409 不覆盖，成功后展开并重载目标目录 | `code_rs::copy_files_into` + `CodeCopy` + `Shell::drop_code_files_into` + `pages/code/explorer.rs`（ADR-182） |
| docked workspace retarget | 任务台切换工作区时停靠编辑区只换根与文件树、保留页签：旧工作区页签转正斜杠绝对路径，保存 / 重读仍指向原文件 | `CodeMode::retarget_tab_paths` + `Shell::retarget_docked_code_workspace` + `code_tab_path_after_workspace_change`（ADR-185） |
| context meter tooltip | 任务台输入区右下角上下文徽章的悬停明细：首行 `百分比 · 已用 / 上限 上下文已使用`，下两行为输入 / 输出与上限来源 / 模型；数据来自 `ContextUsage`，没有读数时不弹 | `pages/tasks/composer.rs::context_meter_view` / `context_meter_tip` + `effective_model_id`（ADR-189） |
| whole-file open | 打开文件不再按体积或 NUL 嗅探拒绝：整份读入，只有分配内存失败才算打不开；二进制 / 非 UTF-8 文件不进编辑器而显示文件信息卡，10 MB 以上文本只关高亮 / 折叠 / 软换行 | `code_rs::read_text_at` + `CodeFile.binary` + `code_editor_profile` + `CodeTabContent::Binary`（ADR-191 / ADR-201） |
| preview document protocol | HTML 预览正文不经过 WebView2 `NavigateToString`（Windows 上限 2 MB），改走 `ngypreview` 自定义协议：共享缓冲区保存编辑器 HTML，`http://ngypreview.localhost/index.html?rev=N` 返回 `text/html; charset=utf-8` + `Cache-Control: no-store`，编辑后递增 rev 刷新 | `pages/code/doc_preview.rs::{preview_document_url, preview_protocol_response}`（ADR-198） |
| editor open mode | 编辑器文本页签当前的读法：文本编辑器、HTML 预览、MD 预览、MD 混合（左编辑器右预览）或 SVG 图片查看器；存在 `CodeTab.open_mode`，由面包屑右端的打开方式下拉切换并带当前项勾选；单读法文件仍显示语言模式 | `pages/code/open_with.rs::CodeOpenMode` + `Shell::code_open_with_control` + `Shell::set_code_open_mode`（ADR-199） |
| web search tool | 联网搜索工具（`permission: read`）：校验查询 / 域名过滤 / 结果数 / 搜索深度 / 上下文上限，按配置调用 DuckDuckGo HTML 或 DeepSeek / Tavily / Serper / Bing，统一成 `SearchHit` 后本地过滤、去重并渲染 Markdown；`ask` 模式按任务询问一次（target=`web_search`），结果可落盘供 `read_file` 回读 | `agent_rs::tools::web_search` + `web_config::search_backend`（ADR-215） |
| web fetch tool | 网页读取工具（`permission: read`）：仅接受无内嵌凭据的 http/https URL，手写同 host 最多 5 跳重定向（跨 host 返回 `redirect_to`），HTML 转 Markdown、文本按 BOM/charset 解码、二进制原样落盘；可切内置或 DeepSeek Fetch 后端 | `agent_rs::tools::web_fetch` + `web_urls` + `web_encoding` + `web_config::fetch_backend`（ADR-215） |
| web output store | 两个联网工具共享的结果预算与落盘：超过 `max_input_tokens`（缺省 25k）或字节边界时写入临时 scratch 目录并返回预览、`persisted_path`、`original_tokens`，runner 把目录登记为只读根 | `agent_rs::output_store` + `token_budget` + `ToolEnv::{max_tokens, scratch_dir}`（ADR-215） |
| editor default open mode | 编辑器按文件类别记住的默认读法：`UiPrefs.open_with` 存进 `ui.json` 的 `openWith`（键 `html` / `markdown` / `svg`，缺省文本编辑器），在面包屑「打开方式」菜单底部的子菜单或侧栏「文件编辑器配置」页修改；新建文本页签按它选初始 `CodeTab.open_mode`，已打开页签保持各自读法 | `CodeOpenFamily` + `code_default_open_mode_for` + `UiPrefs.open_with` + `Shell::set_code_default_open_mode`（ADR-218 / ADR-229） |
| file editor config page | 侧栏「系统」末尾的「文件编辑器配置」页（`Page::FileEditors`）：按 `CodeOpenFamily::ALL` 列出 `*.{html,htm}` / `*.{md,markdown}` / `*.svg` 及各自的默认编辑器下拉，点选即调用 `Shell::remember_code_default_open_mode` 写 `ui.json` 的 `openWith`；本次运行后续打开文件与下次启动都按新默认值，已打开页签保留当前读法 | `pages/file_editors.rs` + `Page::FileEditors` + `Shell::remember_code_default_open_mode`（ADR-229） |
| live preview | 资源管理器「⋯」菜单 / HTML 文件右键菜单 / 打开方式里的实时预览：WebView2 通过 `ngylive` 自定义协议加载工作区 HTML 及其相对资源，`notify` 监视工作区变化后每 400ms 轮询 `revision` 并用带 `live=<rev>` 的 URL 重载（保留子页面）；不监听端口；右键菜单仅在 HTML 文件（`.html` / `.htm`）的「打开」下方出现并直接预览该文件 | `crates/code-rs/src/live_preview.rs` + `pages/code/live_preview.rs` + `CodeOpenMode::LivePreview` + `CodeExplorerMenuEntry::LivePreview`（ADR-219 / ADR-224） |
| provider protocol | 模型端点的线协议：`openai`（含 openai-compatible / ollama 别名）、`anthropic`、`anthropic_compatible`、`gemini`、`bedrock`（源占位，仅报未实现）；`build_provider_for` 按规范协议选适配器，未知协议报 `Unsupported provider: ...` | `agent_rs::provider::{build_provider, build_provider_for, anthropic, gemini, bedrock}`（ADR-220） |
| provider tool schema shape | 同一批工具参数按协议换形状的 `tools` 数组：OpenAI 函数形状、Anthropic `input_schema`、Gemini `parameters`、Bedrock `toolSpec`（以及 MCP 形状）；OpenAI 之外都不含 `strict` | `agent_rs::tools::{ToolRegistry::with_schema_protocol, schema_key_for}`（ADR-220） |
| RPM throttle | 进程级每端点请求预算：键为规范协议 + 适配器实际 URL（`dao_rs::bucket_key`），60 秒滑动窗口，等待超过 60 秒报 `RpmLimitError`；等待会以 `LLM rate limit wait Step N` debug 事件上报 | `agent_rs::rate_limit::{ProviderThrottle, provider_throttle, RpmLimitError}`（ADR-220） |
| MCP runtime | 任务运行期的 MCP 客户端与桥接：按 agent 选中的 presets 依次握手（2025-06-18、`clientInfo` 为 `ngy-py-agent`）、列工具（最多 20 页）、转发 `tools/call`，失败 preset 只记状态不失败任务；支持 stdio / Streamable HTTP / 旧式 SSE 与 `mcp__<server>__<tool>` 动态工具 | `mcp_probe::{McpBridge, McpSession, session, transport, bridge}` + `agent_rs::tools::mcp`（ADR-221） |
| MCP remote tool name | 远程工具在注册表里的唯一名称：`mcp__<server slug>__<tool slug>`，只含字母数字 / `_` / `-`、总长 <=64，冲突追加 `_2` 等后缀；权限类别为 `mcp`，target 取第一个分隔段（server slug），黑名单仍按完整工具名匹配 | `mcp_probe::names::{tool_name, server_of, remote_of}` + `tools::gate`（ADR-221） |
| tool screenshot attachment | 工具结果里的 `ToolImage`：仅当模型 `supports_image_input` 且 provider 与 OpenAI 兼容时，在工具批次后追加一条 `user` 消息（文本标签、图片路径与 data URL `image_url`），并发布 `Attached screenshots`；否则发布 `Screenshots not attached` 与原因 | `agent_rs::vision::{ToolImage, build_tool_image_message}` + `loop_run.rs` + `ToolOutcome.images`（ADR-221） |
| checkpoint store | 工作区外私有 git 历史：每工作区一个 bare 仓库（`CHECKPOINT_ROOT`，默认 cwd `data/checkpoints`），每任务 `cp/<id>` 与 `cp/<id>-base` 分支；首次改动前取磁盘基线、按工具路径或整树提交，`Change` / `RevertResult`、逐文件冲突、`RevertLog` 与 `forget` 均在 `checkpoint-rs` | `checkpoint_rs::{CheckpointStore, snapshot::SnapshotWriter, layout, git, records}`（ADR-222） |
| task checkpoint changes | 任务变更门面与内联列表：`task_changes` / `task_change_diff` / `revert_task`，完整干净撤销才写 `reverted` 并追加 `Task reverted` debug 事件；结果区「查看变更 (N)」展开文件行（状态 / 增删数 / 冲突 / diff / 撤销），点文件在编辑区打开内容或只读快照，点 diff 图标打开只读 diff 页签 | `agent_rs::checkpoints` + `pages/tasks/changes.rs` + `pages/code/task_diff.rs`（ADR-222） |
| checkpoint editor view | 任务检查点在停靠编辑区里的只读视图：文件页签用稳定 key，diff / 快照页签带 `read_only` 与 `checkpoint_view`（不可保存或改名），删除文件用检查点文本快照，diff 默认并排显示完整前后文本（ADR-226），可切回单栏 | `CodeTab::{key, read_only, checkpoint_view}` + `pages/code/editor_tabs.rs` + `pages/code/task_diff.rs`（ADR-222 / ADR-226） |
| task diff layout | 任务 diff 页签的两种呈现：默认 `DiffMode::Split` 左右并排（左原始、右改后，完整 `before`/`after` 生成单 hunk，首帧后滚到首处变更，两列共享滚动联动），编辑器标签栏按钮经 `DiffState::set_mode` 切回 ADR-222 的单栏 `Unified` | `pages/code/task_diff.rs::full_file_task_diff` + `pages/code/editor_tabs.rs`（ADR-226） |
| edit / rerun truncation | 编辑发送与重新执行前的会话截断：先按文件撤销并删除目标轮（冲突则保留任务与编辑态），再把同会话后续轮次落成 `stopped` 并删除，之后用编辑后的或原提示词发起新任务 | `agent_rs::checkpoints::truncate_session_from_task` + `Shell::{send_composer, rerun_task}`（ADR-222） |
| task recovery | 启动时对 `running` / `waiting` 任务的恢复扫描：从事件日志重建 `ResumePlan`（`restart` / `continue` / `settle`），已记录工具结果复用、未记录结果的调用写入中断提示不重放，终态直接结算，无可用日志或已删模型标 `failed`；重试上限默认 3，有进展重置计数 | `agent_rs::recovery::{build_resume_plan, resume_interrupted_tasks}` + `PreparedTask.resume`（ADR-225） |
| background task services | 任务运行期的后台命名与记忆提取：新任务独立线程按查询生成短名，首轮任务同时命名会话；成功后另一线程从模型回复解析最多 3 条候选，经 `parse_record` / 去重 / 200 条上限保存并发布 `Memories updated` | `agent_rs::{naming, memory_extract}` + `runner.rs`（ADR-225） |
| retention sweep | 按数据库 `task_retention_days` 清理过期任务及其事件：`<=0` 不清理，启动时与之后每小时各扫一次，删除行时重读任务台 | `dao_rs::Store::purge_expired_tasks` + `agent_rs::purge` + `src/scheduler.rs`（ADR-225） |
| context compaction | ReAct 循环的四步压缩：`snip_compact` 保留有界消息窗口并归档 transcript，`result_budget` 落盘单批超大工具结果，`micro_compact` / `fit_tool_results` 在有字符上限压力时缩短已读或预览未读结果，`compact_history` 最后调用模型摘要旧历史；归档与结果都在 `.ngy-agent` 下可回读且写工具只读 | `agent_rs::context::{snip_compact, result_budget, micro_compact, compact_history}` + `loop_run.rs`（ADR-225） |
| todo reminder | 当允许工具表包含 `todo_write` 时，连续 3 轮未更新计划就把 `<reminder>Update your todos.</reminder>` 附在本轮最后一个 tool 结果末尾 | `agent_rs::context::todo_reminder` + `RunSpec.todo_reminder`（ADR-225） |
| workbench file pane toggle | 状态栏左侧「文件编辑区」开关：显示或隐藏停靠态文件列（`WorkbenchState.file_pane_visible`），按实际可见性切换；收起时释放列宽、保留页签与未保存内容并藏起 HTML 预览 WebView2，重新打开文件自动展开，右侧停靠面板全收起时点击会先重开资源管理面板 | `shell/workbench/{geometry,state}.rs` + `Shell::{toggle_workbench_file_pane, show_workbench_file_pane}` + `status-file-pane` + `workbench_file_column_visible`（ADR-230） |
| live preview buffer overlay | 实时预览的编辑器文本覆盖层：`LivePreviewState.buffers` 按规范化（正斜杠、小写）工作区相对路径保存未保存文本，`ngylive` 协议优先返回覆盖正文（MIME 按磁盘扩展名），没有覆盖时读取磁盘；编辑器 `InputEvent::Change` 与磁盘 `notify` 都递增同一版本，400ms 轮询按 `CodeHtmlPreview::live_revision()` 判断重载；实时预览相对链接经桥脚本上报 `code-live-preview-navigate` 由编辑器打开或切换目标 HTML 实时预览 | `code_rs::LivePreviewState` + `pages/code/{live_preview,preview_protocol,doc_preview}.rs`（ADR-231） |
| untitled editor tab | 没有对应磁盘路径的空白文本页签（类 VS Code Untitled）：`path` 为空、`key` 为 `untitled:<序号>`（关闭不回收），标题六语 `guiUntitledFile`；输入后显示未保存圆点，`Ctrl+S` / 保存按钮异步弹出原生另存为（默认文件名取标题、默认目录为工作区根），写盘后页签键与路径换成新文件的相对 / 绝对路径并刷新资源管理器 | `pages/code/untitled.rs` + `CodeMode::{untitled_serial, untitled_save_pending}` + `code_tab_is_untitled` + `code_tab_file_name` + `Shell::{ensure_file_editor_tab, open_untitled_code_tab, begin_save_untitled_code_tab, finish_save_untitled_code_tab}` + `dialogs::save_file`（ADR-232） |
| reasoning translation | 深度思考译文：`event_translations(event_id, locale)` 存译文与模型；六档 locale 名称表、按段落 3000 字分块、RPM 预算内逐条翻译、每条成功即落库；`deferred` 表示因端点 RPM 用尽留待下次，`skipped` 为已有译文，`force` 重译；任务结束有模型时自动跑一轮，工具栏按钮手动触发，事件页签在译文 / 原文间切换 | `dao_rs::Translation` + `agent_rs::reasoning_translate` + `pages/tasks/translation.rs`（ADR-234） |
| background session / `write_stdin` | `exec_command(run_in_background=true)` 留下的长命令会话：8 位 `session_id`、pid、日志路径与 stdin 管道，归属 `(task_id, workspace)`，每任务最多 8 个、30 分钟 TTL；`write_stdin` 输入 / 轮询 / Ctrl-C 中断并读取日志增量；会话退出后在下一次模型请求前以 `<task_notification>` 用户消息通报退出码与日志尾部（`Background command finished` 事件） | `agent_rs::tools::{process_sessions, background, write_stdin}`（ADR-235） |
| custom file editor suffix rule | 文件编辑器配置页右上角「添加」创建的自定义后缀规则：后缀归一化小写（接受 `tpl` / `.tpl` / `*.tpl`，只允许字母数字与 `_`、`-`、`+`，内置三类后缀不可重复添加），由文件类型（文本 / HTML / Markdown / SVG）和默认编辑器组成；存 `ui.json` 的 `openWithSuffixes`（键 `*.tpl`、值 `{"kind":"html","mode":"html-preview"}`），优先级高于内置 `CodeOpenFamily`；打开文件、面包屑「打开方式」子菜单与重命名校验共用查询，自定义 HTML 后缀的实时预览经 `LivePreviewState.set_html_suffixes` 返回 `text/html` | `pages/code/open_with/rules.rs` + `CodeOpenKind` + `CodeOpenRule` + `UiPrefs.open_with_suffixes` + `pages/file_editors.rs` + `LivePreviewState::set_html_suffixes`（ADR-233） |
| process-tree containment / `tty` | 命令级进程树与伪终端：Windows Job Object（`KILL_ON_JOB_CLOSE`、默认 64 进程 / 2048 MB、`EXEC_ACTIVE_PROCESS_LIMIT` / `EXEC_JOB_MEMORY_LIMIT_MB` 可覆盖）或 POSIX 进程组，失败降级为 `plain`；`exec_command(tty=true)` 在前台与后台都接真实 ConPTY / pty（合并 stderr、模型看 LF、落盘保留 CRLF、后台泵入日志），`write_stdin` 经终端输入并报告 `tty`；`containment` 如实报告 `job-object` / `process-group` 与限额，凭据样式环境变量默认剔除（`EXEC_PASS_SECRET_ENV=1` 放行） | `agent_rs::tools::{process_group, pty, process_sessions}` + `exec_command` / `write_stdin`（ADR-240） |
| file editor focus / Ctrl+W | 文件编辑区容器 `code-editor-pane` 统一跟踪焦点并处理 `Ctrl+W`：正文编辑器 / diff 可聚焦子元素保留自身焦点，图片 / 二进制 / 归档 / 原生预览等点击后焦点落到容器；只有焦点位于编辑区子树内才关闭当前页签并消费按键，关闭后焦点交给新的文本编辑器或编辑区容器，停靠文件列与整页根不再重复监听，终端 / 搜索框 / 智能体输入框的 `Ctrl+W` 保持原行为 | `CodeMode.file_editor_focus` + `pages/code/editor.rs::{code_editor_pane, close_active_code_tab, focus_active_code_editor}` + `code_open_mode_uses_text_editor`（ADR-236） |
| web tab | 文件编辑区里的网页页签：`CodeTabContent::Web(CodeWebTab)`，键 `web:<序号>`、无磁盘路径，最多保留页面标题 / 当前地址和一个独立 WebView2 子窗口；`http(s)` / 协议相对链接经 `open_code_web_tab` 新建或复用（同地址切回），页内链接同页导航、`window.open` / `_blank` 新开编辑区页签；切换页签 / 模态层 / 收起文件编辑区时隐藏，关闭或切换工作区时保留 / 释放，右键菜单禁用无路径文件操作 | `pages/code/web.rs` + `pages/code/doc_preview/webview.rs` + `CodeTabContent::Web` + `CodeMode.web_serial` + `pages/code/doc_preview.rs::code_preview_link_target`（ADR-238） |

## 命名硬约束（来自原仓库 AGENTS.md）

- `provider_protocol` 与 `provider_name` 不得互换；事件与 API 里既有的键名 `provider` 保持原样。
- 一个工具一个包，包名 = 模型可见工具名；实现细节不跨包暴露。
- 代码与注释用英文。
