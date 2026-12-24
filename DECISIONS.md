# DECISIONS — ngy-rust-agent

每一节是一条 ADR，按编号顺序追加，永不重编号。被推翻的决定写一条新的 ADR 并标注 supersedes。

ADR 正文拆分在 [`docs/adr/`](docs/adr/)：每条 ADR 一个文件，文件名 `ADR-<编号>.md`；本文件只保留约定与索引。

## 约定

- 新 ADR 取当前最大编号 + 1，新建 `docs/adr/ADR-<编号>.md`（首行 `# ADR-<编号> — <标题>`，正文沿用 `Status:` / `Context:` / `Decision:` / `Consequences:` 结构），并在下面索引表追加一行。
- 编号一经使用不再改号；被推翻的决定在新 ADR 中写 `supersedes ADR-xxx`，旧文件保持原样。
- 历史上有三个编号被重复使用过：ADR-132（2 条）、ADR-133（2 条）、ADR-158（3 条）。为保留原编号，重复条目按出现顺序以 `-2` / `-3` 文件后缀区分（如 `ADR-158-3.md`）。

## 索引

| ADR | 标题 | 状态 | 日期 |
|---|---|---|---|
| [ADR-001](docs/adr/ADR-001.md) | 纯 GUI 形态，不保留 HTTP server | accepted | 2026-12-10 |
| [ADR-002](docs/adr/ADR-002.md) | 移植产物全部落在 ngy-rust-agent | accepted | 2026-12-10 |
| [ADR-003](docs/adr/ADR-003.md) | 等价性标准 = JSON 结构等价 | accepted | 2026-12-10 |
| [ADR-004](docs/adr/ADR-004.md) | GUI 验收 = gpui-kit headless 集成测试 + 手工走查 | accepted | 2026-12-10 |
| [ADR-005](docs/adr/ADR-005.md) | 范围排除 | accepted | 2026-12-10 |
| [ADR-006](docs/adr/ADR-006.md) | Python 运行时语义抽成共享 crate `pycompat` | accepted | 2026-12-10 |
| [ADR-007](docs/adr/ADR-007.md) | 不可观察的错误分支记为已知限制（supersedes ADR-003 最后一条的部分适用） | accepted | 2026-12-10 |
| [ADR-008](docs/adr/ADR-008.md) | `js_only` 的类由手工移植承载，不进入 record/diff | accepted | 2026-12-10 |
| [ADR-009](docs/adr/ADR-009.md) | 基目录由应用注入，19 个用例记为 known-diffs | accepted | 2026-12-10 |
| [ADR-010](docs/adr/ADR-010.md) | `agent/telemetry/config.py` 的 size 上限放宽到 6x | superseded by ADR-011 | 2026-12-10 |
| [ADR-011](docs/adr/ADR-011.md) | 模型拆成独立 crate；size 决策文件在 junction 下不可用（supersedes ADR-010） | accepted | 2026-12-10 |
| [ADR-012](docs/adr/ADR-012.md) | `agent/telemetry/` 的 opentelemetry 适配层整体不移植（用户决定，2026-12-10） | accepted | 2026-12-10 |
| [ADR-013](docs/adr/ADR-013.md) | G0 不建 Cargo workspace；工具链升到 1.100.1（用户批准，2026-12-10） | accepted | 2026-12-10 |
| [ADR-014](docs/adr/ADR-014.md) | `dao/` 层用 fixture 比对验证，不走 record/diff | accepted | 2026-12-11 |
| [ADR-015](docs/adr/ADR-015.md) | 概览页的五个计数，四个查库、一个查代码目录 | accepted | 2026-12-11 |
| [ADR-016](docs/adr/ADR-016.md) | 事件日志的 fixture 只导出元数据 | accepted | 2026-12-11 |
| [ADR-017](docs/adr/ADR-017.md) | 侧栏照抄原信息架构，数据已就绪的页面先只读 | accepted | 2026-12-11 |
| [ADR-018](docs/adr/ADR-018.md) | 工作区进入任务台，只过滤、不新建会话 | accepted | 2026-12-11 |
| [ADR-019](docs/adr/ADR-019.md) | 工具目录由 fixture 生成，不再手写名字 | accepted | 2026-12-11 |
| [ADR-020](docs/adr/ADR-020.md) | 记忆页读开关而不是读表，正文展开代替编辑对话框 | accepted | 2026-12-11 |
| [ADR-021](docs/adr/ADR-021.md) | 定时任务页读四张答案，`next_run_at` 由新 crate 算而不入库 | accepted | 2026-12-11 |
| [ADR-022](docs/adr/ADR-022.md) | 技能页读文件系统，fixture 里带的是文件树本身 | accepted | 2026-12-11 |
| [ADR-023](docs/adr/ADR-023.md) | 白名单与黑名单读两个 JSON 文件，坏条目"丢弃并报告"而不是整份降级 | accepted | 2026-12-11 |
| [ADR-024](docs/adr/ADR-024.md) | 全局配置页的五个答案都带 `source`，而 `source` 比数值更容易做错 | accepted | 2026-12-11 |
| [ADR-025](docs/adr/ADR-025.md) | 联网搜索 / 网页抓取是工具页的两个 tab，密钥只报状态不报内容 | accepted | 2026-12-11 |
| [ADR-026](docs/adr/ADR-026.md) | 记忆搜索的真理在 JS 里，证据要跑 JS 出 | accepted | 2026-12-11 |
| [ADR-027](docs/adr/ADR-027.md) | 布局用算术守，不靠截图 | accepted | 2026-12-11 |
| [ADR-028](docs/adr/ADR-028.md) | 写操作默认关闭，开关在启动时给，写前先备份 | accepted | 2026-12-11 |
| [ADR-029](docs/adr/ADR-029.md) | 新建与编辑是同一张表单，发出去的只有四个字段 | accepted | 2026-12-11 |
| [ADR-030](docs/adr/ADR-030.md) | 表单补齐五个字段，`Value(None)` 才是"解除绑定" | accepted | 2026-12-11 |
| [ADR-031](docs/adr/ADR-031.md) | 配置页五个 `PUT`，把"能不能存"与"存成什么"分开 | accepted | 2026-12-11 |
| [ADR-032](docs/adr/ADR-032.md) | 记忆页的增删改与三个开关——身份是名字，不是 id | accepted | 2026-12-11 |
| [ADR-033](docs/adr/ADR-033.md) | 技能根的唯一写接口——整体替换，路径的"同一个文件夹"由 normcase 决定 | accepted | 2026-12-11 |
| [ADR-034](docs/adr/ADR-034.md) | 黑白名单的写操作——四个端点重写同一个文件，字节必须一致 | accepted | 2026-12-11 |
| [ADR-035](docs/adr/ADR-035.md) | 技能的导入与删除——证据是文件树，不是行 | accepted | 2026-12-11 |
| [ADR-036](docs/adr/ADR-036.md) | 智能体的增删改——`PUT` 存的是"请求带的键"，不是"整条记录" | accepted | 2026-12-11 |
| [ADR-037](docs/adr/ADR-037.md) | 提供商与模型的增删改——同一个 `null`，五个意思 | accepted | 2026-12-11 |
| [ADR-038](docs/adr/ADR-038.md) | MCP 集市——建/改/删，不建连接 | accepted | 2026-12-11 |
| [ADR-039](docs/adr/ADR-039.md) | 智能体的 MCP 快照——两半的勾选，保存时重算 | accepted | 2026-12-11 |
| [ADR-040](docs/adr/ADR-040.md) | 记忆的批量删除——勾选不与筛选求交 | accepted | 2026-12-11 |
| [ADR-041](docs/adr/ADR-041.md) | 定时任务的「立即运行」不做按钮——把会失败的那句话提前印在卡片上 | accepted | 2026-12-11 |
| [ADR-042](docs/adr/ADR-042.md) | 技能页的搜索——四档范围，筛掉行但让分节跟着空就不画 | accepted | 2026-12-11 |
| [ADR-043](docs/adr/ADR-043.md) | 三张管理表的搜索——参数表就是过滤器，而且它只写在 .jsx 里 | accepted | 2026-12-11 |
| [ADR-044](docs/adr/ADR-044.md) | 白名单的搜索、工具筛选与分页——源页面唯一会翻页的一张表 | accepted | 2026-12-11 |
| [ADR-045](docs/adr/ADR-045.md) | 智能体页与工作区页的搜索——第一列不是列，是函数 | accepted | 2026-12-11 |
| [ADR-046](docs/adr/ADR-046.md) | 工具页的搜索与语言开关——一个描述字段装不下两种语言 | accepted | 2026-12-11 |
| [ADR-047](docs/adr/ADR-047.md) | 黑名单表单的两级联动——名字不是可以随便打的文本 | accepted | 2026-12-11 |
| [ADR-048](docs/adr/ADR-048.md) | 工具详情的只读半页——参数只有一句英文 | accepted | 2026-12-12 |
| [ADR-049](docs/adr/ADR-049.md) | 视觉走查：先修截图，再看窗口 | accepted | 2026-12-13 |
| [ADR-050](docs/adr/ADR-050.md) | 可点元素的三种状态：一个装配点，一句可量的话 | accepted | 2026-12-13 |
| [ADR-051](docs/adr/ADR-051.md) | 暗色：谁来决定，以及原生标题栏也得跟着 | accepted | 2026-12-13 |
| [ADR-052](docs/adr/ADR-052.md) | 描边徽章里该由谁承担色相 | — | — |
| [ADR-053](docs/adr/ADR-053.md) | 图上量的像素不是客户端逻辑像素 | — | — |
| [ADR-054](docs/adr/ADR-054.md) | 外观选择存在窗口自己的文件里 | — | — |
| [ADR-055](docs/adr/ADR-055.md) | 窄窗：先让侧栏，再谈列宽 | accepted | 2026-12-13 |
| [ADR-056](docs/adr/ADR-056.md) | 深色走查收尾，以及日志栏里被硬切的 URL | accepted | 2026-12-13 |
| [ADR-057](docs/adr/ADR-057.md) | 琥珀色的字有合规档位，只是没有人需要它 | — | — |
| [ADR-058](docs/adr/ADR-058.md) | info 徽章的深色——造一条运行中的定时任务才拍到 | — | — |
| [ADR-059](docs/adr/ADR-059.md) | 1009 以下的那半截不做——两条路都试过，都不成立 | — | — |
| [ADR-060](docs/adr/ADR-060.md) | 工具页那半截「网络访问」——撑高的是外层，不是列表 | accepted | 2026-12-14 |
| [ADR-061](docs/adr/ADR-061.md) | 六种语言：语言包原样搬过来，壳层先接上 | accepted | 2026-12-14 |
| [ADR-062](docs/adr/ADR-062.md) | 一个文件一个职责：按 700 行上限拆开 | accepted | 2026-12-14 |
| [ADR-063](docs/adr/ADR-063.md) | 侧栏脚部改下拉：外观与语言各一行 | accepted | 2026-12-14 |
| [ADR-064](docs/adr/ADR-064.md) | 正文六语化：键跟着源码走，按钮不能靠「看起来有」 | accepted | 2026-12-14 |
| [ADR-065](docs/adr/ADR-065.md) | 提供商页：刷新、只读也画写按钮、搜索范围五档 | accepted | 2026-12-14 |
| [ADR-066](docs/adr/ADR-066.md) | 页面标题行右端能挂按钮；只读提示写清楚怎么切 | accepted | 2026-12-14 |
| [ADR-067](docs/adr/ADR-067.md) | 模型页：刷新、只读也画写按钮、搜索框前的四档属性过滤 | accepted | 2026-12-14 |
| [ADR-068](docs/adr/ADR-068.md) | 提供商页：范围改下拉、表格分页、表单变模态层 | accepted | 2026-12-14 |
| [ADR-069](docs/adr/ADR-069.md) | 没有只读模式：启动即写，备份失败也不再退回去 | accepted | 2026-12-14 |
| [ADR-070](docs/adr/ADR-070.md) | 工具页的分类标题自带命中数：`桌面操作（2）` | accepted | 2026-12-14 |
| [ADR-071](docs/adr/ADR-071.md) | 提供商的删除走模态层确认，不再行内两击 | accepted | 2026-12-14 |
| [ADR-072](docs/adr/ADR-072.md) | 模型页的四档属性过滤改成下拉 | accepted | 2026-12-14 |
| [ADR-073](docs/adr/ADR-073.md) | 全局配置的三行 chip 改成下拉 | accepted | 2026-12-14 |
| [ADR-074](docs/adr/ADR-074.md) | 黑名单的「新增规则」挪到标题行右端 | accepted | 2026-12-14 |
| [ADR-075](docs/adr/ADR-075.md) | 黑名单：表单进模态层、删掉行内两击、补上编辑 | accepted | 2026-12-14 |
| [ADR-076](docs/adr/ADR-076.md) | 黑名单表单：工具匹配独占第一行 | accepted | 2026-12-14 |
| [ADR-077](docs/adr/ADR-077.md) | 白名单补上写模式：新增 / 编辑 / 移除都进模态层 | accepted | 2026-12-14 |
| [ADR-078](docs/adr/ADR-078.md) | 黑名单的工具选择器收成下拉 | accepted | 2026-12-14 |
| [ADR-079](docs/adr/ADR-079.md) | 模型页：新建/编辑进模态层，移除改确认层，遮罩点一下就收 | accepted | 2026-12-14 |
| [ADR-080](docs/adr/ADR-080.md) | 模型表单的提供商收成下拉 | accepted | 2026-12-14 |
| [ADR-081](docs/adr/ADR-081.md) | 记忆页的搜索范围收成下拉，并挪到输入框前边 | accepted | 2026-12-14 |
| [ADR-082](docs/adr/ADR-082.md) | 记忆页的「新增记忆」挪到标题行右端 | accepted | 2026-12-14 |
| [ADR-083](docs/adr/ADR-083.md) | 工作区补上增删改：表单与移除确认都进模态层 | accepted | 2026-12-14 |
| [ADR-084](docs/adr/ADR-084.md) | 记忆页：新建与移除都进模态层，「记忆设置」单独成层 | accepted | 2026-12-14 |
| [ADR-085](docs/adr/ADR-085.md) | MCP 页补上刷新 / 测试连接：搜索前加两枚下拉，表单与移除进模态层，探测落到 crates/mcp-probe | accepted | 2026-12-14 |
| [ADR-086](docs/adr/ADR-086.md) | 任务台补齐：工作区分组与下拉、任务列表搜索/分页、事件详情、底部任务窗口（编辑模式） | accepted | 2026-12-14 |
| [ADR-087](docs/adr/ADR-087.md) | 任务台的任务列表补上常显滚动条：三列不滚的根因是 `min-height: auto` | accepted | 2026-12-14 |
| [ADR-088](docs/adr/ADR-088.md) | 任务台的会话列表改成一个会话一行：标题贴左、日期贴右 | accepted | 2026-12-14 |
| [ADR-089](docs/adr/ADR-089.md) | 会话行去掉边框、行高再压一档：一条会话就是一列文字 | accepted | 2026-12-14 |
| [ADR-090](docs/adr/ADR-090.md) | 会话列：去掉工作区下拉、当前会话改加粗、行间距归零 | accepted | 2026-12-14 |
| [ADR-091](docs/adr/ADR-091.md) | 提供商页两张模态层的遮罩可以点掉 | accepted | 2026-12-14 |
| [ADR-092](docs/adr/ADR-092.md) | 任务台同步 Web 版工作台交互（排序/折叠/添加会话/行菜单/上下文用量/事件三视图） | accepted | 2026-12-14 |
| [ADR-093](docs/adr/ADR-093.md) | 定时任务页改成源页面的三 Tab（运行中的任务 / 定时任务 / 运行记录） | accepted | 2026-12-14 |
| [ADR-094](docs/adr/ADR-094.md) | 定时任务页：新建与删除进模态层，四个选项改下拉，Tab 顺序改为定时任务在前 | accepted | 2026-12-15 |
| [ADR-095](docs/adr/ADR-095.md) | 黑名单表单的参数名选择器收成下拉 | accepted | 2026-12-15 |
| [ADR-096](docs/adr/ADR-096.md) | 黑名单表单的精确 / 正则匹配方式收成下拉 | accepted | 2026-12-15 |
| [ADR-097](docs/adr/ADR-097.md) | 全局配置 AGENTS.md：「不读取」时隐藏单文件字节上限 | accepted | 2026-12-15 |
| [ADR-098](docs/adr/ADR-098.md) | 注册的组合资源源补上 `Sparkles` 与 `SendHorizontal` | accepted | 2026-12-15 |
| [ADR-099](docs/adr/ADR-099.md) | 事件「原始文本」页签用只读 JSON 编辑器，并修掉页签点击冒泡 | accepted | 2026-12-15 |
| [ADR-100](docs/adr/ADR-100.md) | 任务台创建任务的后端执行器：agent loop + 核心 tools 移植为 `agent-rs` | accepted | 2026-12-15 |
| [ADR-101](docs/adr/ADR-101.md) | 工具页的查看详情与测试：把 `/api/tools/{name}/test` 接到已移植的 8 个工具 | accepted | 2026-12-15 |
| [ADR-102](docs/adr/ADR-102.md) | 黑名单页的规则卡片改表格 | accepted | 2026-12-15 |
| [ADR-103](docs/adr/ADR-103.md) | 白名单页的规则列表补表头改表格 | accepted | 2026-12-15 |
| [ADR-104](docs/adr/ADR-104.md) | 技能页：搜索范围改下拉、列表合并为一张表、删除改确认模态层 | accepted | 2026-12-15 |
| [ADR-105](docs/adr/ADR-105.md) | 技能页：根文件夹回到源页面格式（即时保存），「添加技能」模态层补齐文件夹 / ZIP / GitHub 三条安装路径 | accepted | 2026-12-15 |
| [ADR-106](docs/adr/ADR-106.md) | GitHub 技能后台安装成功即使对话框已换代也要重扫列表 | accepted | 2026-12-15 |
| [ADR-107](docs/adr/ADR-107.md) | GitHub tree URL 指向含多个技能子目录的目录时逐个导入 | accepted | 2026-12-15 |
| [ADR-108](docs/adr/ADR-108.md) | 智能体页：新建按钮挪到标题行右端，表单与移除确认改窗口级模态层 | accepted | 2026-12-15 |
| [ADR-109](docs/adr/ADR-109.md) | 任务台右侧改成「任务详情 / 任务日志」双页签，补待办与任务板面板，结果按 Markdown 渲染 | accepted | 2026-12-15 |
| [ADR-110](docs/adr/ADR-110.md) | 工具详情改为带遮罩的模态层，点遮罩或「关闭」即收起 | accepted | 2026-12-15 |
| [ADR-111](docs/adr/ADR-111.md) | 编程模式：从任务台工作区进入的整窗代码工作台（code-rs / terminal-rs / pages/code） | accepted | 2026-12-15 |
| [ADR-112](docs/adr/ADR-112.md) | 任务台会话列工作区的右键菜单（ContextMenu / 重命名 / 查看根路径 / 复制根路径 / 删除） | accepted | 2026-12-15 |
| [ADR-113](docs/adr/ADR-113.md) | 壳层对齐源 AppTopbar / AppSidebar：顶栏外观语言、侧栏品牌、分组折叠、健康与系统时间 | accepted | 2026-12-15 |
| [ADR-114](docs/adr/ADR-114.md) | 任务台会话树与任务列表对齐源 SessionTabs / TaskList：工作区头、会话右键、预览折叠、批量选择与刷新 | accepted | 2026-12-15 |
| [ADR-115](docs/adr/ADR-115.md) | 工作台壳层：默认任务台无侧栏、底部状态栏、右侧停靠面板与配置入口 | accepted | 2026-12-16 |
| [ADR-116](docs/adr/ADR-116.md) | 状态栏工作台按钮改为只开合任务台左侧会话列 | accepted | 2026-12-16 |
| [ADR-117](docs/adr/ADR-117.md) | 状态栏最左侧加任务台（主页）图标按钮 | accepted | 2026-12-16 |
| [ADR-118](docs/adr/ADR-118.md) | 版本控制的树形视图改成真正的嵌套目录树 | accepted | 2026-12-16 |
| [ADR-119](docs/adr/ADR-119.md) | 工作台右侧停靠面板的分隔线可拖动调宽 | accepted | 2026-12-16 |
| [ADR-120](docs/adr/ADR-120.md) | 打开任务台页面时保留工作台区域显隐状态 | accepted | 2026-12-16 |
| [ADR-121](docs/adr/ADR-121.md) | 任务列表、任务详情与任务日志合并成单面板 | accepted | 2026-12-16 |
| [ADR-122](docs/adr/ADR-122.md) | 任务项压成单行，有限空间里多列几项 | accepted | 2026-12-16 |
| [ADR-123](docs/adr/ADR-123.md) | 状态栏右侧加智能体图标按钮，开关任务台的任务面板 | accepted | 2026-12-16 |
| [ADR-124](docs/adr/ADR-124.md) | 停靠面板左侧加文件列，按文件类型显示 / 编辑 / 播放 | accepted | 2026-12-16 |
| [ADR-125](docs/adr/ADR-125.md) | 工作台列移出页面正文，独占窗口左侧一列 | accepted | 2026-12-16 |
| [ADR-126](docs/adr/ADR-126.md) | 终端画块状光标、区分 SGR 样式，并让文本可选中复制 | accepted | 2026-12-16 |
| [ADR-127](docs/adr/ADR-127.md) | 外观与语言下拉从顶栏移回侧栏「系统」菜单下 | accepted | 2026-12-16 |
| [ADR-128](docs/adr/ADR-128.md) | 启动进入工作台时默认展开最右侧资源管理面板 | accepted | 2026-12-16 |
| [ADR-129](docs/adr/ADR-129.md) | 外观与语言改成「系统」菜单下的 Tab，右栏用面板列出全部选项 | accepted | 2026-12-16 |
| [ADR-130](docs/adr/ADR-130.md) | 语言选项面板下附「该语言名在其它五种语言里的写法」说明 | accepted | 2026-12-16 |
| [ADR-131](docs/adr/ADR-131.md) | 编辑器页签条固定单行：页签收缩省略而不换行 | accepted | 2026-12-16 |
| [ADR-132](docs/adr/ADR-132.md) | 保存按钮改成图标按钮，右侧加「其它页签」三点下拉菜单 | accepted | 2026-12-16 |
| [ADR-132 (2)](docs/adr/ADR-132-2.md) | 资源管理使用 VS Code 的 Material 文件图标主题 | accepted | 2026-12-16 |
| [ADR-133](docs/adr/ADR-133.md) | 页签文件名保持完整宽度，仅整行放不下时裁掉行尾 | accepted | 2026-12-16 |
| [ADR-133 (2)](docs/adr/ADR-133-2.md) | 版本控制面板复用 Material 文件图标 | accepted | 2026-12-16 |
| [ADR-134](docs/adr/ADR-134.md) | 编辑区按扩展名启用全部 tree-sitter 语法高亮 | accepted | 2026-12-16 |
| [ADR-135](docs/adr/ADR-135.md) | 文件列左侧分隔线可拖动调宽 | accepted | 2026-12-16 |
| [ADR-136](docs/adr/ADR-136.md) | 任务台左侧会话列分隔线可拖动调宽 | accepted | 2026-12-16 |
| [ADR-137](docs/adr/ADR-137.md) | 编辑器页签右键菜单 | accepted | 2026-12-16 |
| [ADR-138](docs/adr/ADR-138.md) | 语言选项面板说明不再重复本语言名 | accepted | 2026-12-16 |
| [ADR-139](docs/adr/ADR-139.md) | 版本控制默认树形视图，全局配置可设置默认值 | accepted | 2026-12-16 |
| [ADR-140](docs/adr/ADR-140.md) | 拖动分隔线时中间任务台最小宽度改为 350 | accepted | 2026-12-16 |
| [ADR-141](docs/adr/ADR-141.md) | 编辑器页签条横向滚动到当前页签并加 VS Code 激活样式 | accepted | 2026-12-16 |
| [ADR-142](docs/adr/ADR-142.md) | 停靠分隔线拖动改用整窗宽度夹取，中间任务台真正停在 350 | accepted | 2026-12-16 |
| [ADR-143](docs/adr/ADR-143.md) | 350 最小宽度按屏幕物理像素计，先按窗口缩放因子折成逻辑像素 | accepted | 2026-12-16 |
| [ADR-144](docs/adr/ADR-144.md) | 会话列分组头对齐「工作台」标题，「任务」组去掉文件夹图标 | accepted | 2026-12-16 |
| [ADR-145](docs/adr/ADR-145.md) | 中间任务台最小宽度由 350 改为 300 像素 | accepted | 2026-12-16 |
| [ADR-146](docs/adr/ADR-146.md) | 停靠分隔线夹取扣掉文件列宽度，文件列打开时中间任务台仍守住 300 | accepted | 2026-12-16 |
| [ADR-147](docs/adr/ADR-147.md) | 文件编辑列与右侧停靠面板的最小宽度也按 300 物理像素 | accepted | 2026-12-16 |
| [ADR-148](docs/adr/ADR-148.md) | 任务列表行去掉「事件数量」 | accepted | 2026-12-16 |
| [ADR-149](docs/adr/ADR-149.md) | 编程模式最右侧显示可调宽的「智能体」列 | accepted | 2026-12-16 |
| [ADR-150](docs/adr/ADR-150.md) | 会话列分组头去掉会话数 | accepted | 2026-12-16 |
| [ADR-151](docs/adr/ADR-151.md) | 智能体任务台变窄时收起任务行元信息，展开后在下一行显示 | accepted | 2026-12-16 |
| [ADR-152](docs/adr/ADR-152.md) | 会话列分组头「⋯」菜单默认向下展开，下方放不下才翻到上方 | accepted | 2026-12-16 |
| [ADR-153](docs/adr/ADR-153.md) | HTML 预览里的链接点击能跳转到对应文档 | accepted | 2026-12-16 |
| [ADR-154](docs/adr/ADR-154.md) | 任务日志事件卡合并为单行并去掉恒为 agent 的 source | accepted | 2026-12-16 |
| [ADR-155](docs/adr/ADR-155.md) | HTML 预览让开文件列左缘的拖动手柄带 | accepted | 2026-12-16 |
| [ADR-156](docs/adr/ADR-156.md) | HTML 预览在窗口根模态层 / 全屏覆盖层期间隐藏 | accepted | 2026-12-16 |
| [ADR-157](docs/adr/ADR-157.md) | 事件卡「全屏」改成盖满整窗，不再弹居中卡片 | accepted | 2026-12-16 |
| [ADR-158](docs/adr/ADR-158.md) | 事件全屏的「原始文本」编辑器吃掉整窗高度，随 resize 自适应 | accepted | 2026-12-16 |
| [ADR-158 (2)](docs/adr/ADR-158-2.md) | 独立事件窗口「原始文本」编辑框按内容定高并收紧窗口 | accepted | 2026-12-16 |
| [ADR-158 (3)](docs/adr/ADR-158-3.md) | 独立事件详情窗口去掉「任务日志」副标题 | accepted | 2026-12-16 |
| [ADR-159](docs/adr/ADR-159.md) | 任务台切换会话 / 工作区时右侧资源管理面板跟着换根目录 | accepted | 2026-12-16 |
| [ADR-160](docs/adr/ADR-160.md) | 独立事件窗口的原始文本编辑器随窗口尺寸自适应 | accepted | 2026-12-16 |
| [ADR-161](docs/adr/ADR-161.md) | 任务台页头随状态栏智能体按钮一起隐藏 | accepted | 2026-12-16 |
| [ADR-162](docs/adr/ADR-162.md) | 点会话时自动展开智能体面板 | accepted | 2026-12-16 |
| [ADR-163](docs/adr/ADR-163.md) | Token 用量明细改用 Popover 绘制 | accepted | 2026-12-16 |
| [ADR-164](docs/adr/ADR-164.md) | 事件字段列表改成两列表格 | accepted | 2026-12-16 |
| [ADR-165](docs/adr/ADR-165.md) | 任务详情重排成一条阅读脊柱 | accepted | 2026-12-16 |
| [ADR-166](docs/adr/ADR-166.md) | 工作空间标题行改为新建入口 | accepted | 2026-12-16 |
| [ADR-167](docs/adr/ADR-167.md) | 新建工作空间的根路径可点选文件夹 | accepted | 2026-12-16 |
| [ADR-168](docs/adr/ADR-168.md) | 工作台新建工作空间后落一条空会话并切过去 | accepted | 2026-12-16 |
| [ADR-169](docs/adr/ADR-169.md) | 根路径带出工作空间名称 | accepted | 2026-12-16 |
| [ADR-170](docs/adr/ADR-170.md) | 关闭时记住任务台会话，启动时恢复并折叠其它工作区 | accepted | 2026-12-16 |
| [ADR-171](docs/adr/ADR-171.md) | 新建工作区后只展开它并滚到组头 | accepted | 2026-12-17 |
| [ADR-172](docs/adr/ADR-172.md) | 智能体页头带上当前工作区名 | accepted | 2026-12-17 |
| [ADR-173](docs/adr/ADR-173.md) | 原生选择文件夹对话框改成主窗口的模态 | accepted | 2026-12-17 |
| [ADR-174](docs/adr/ADR-174.md) | 任务详情 / 任务日志全屏层补上常显竖直滚动条 | accepted | 2026-12-17 |
| [ADR-175](docs/adr/ADR-175.md) | 用 ffmpeg 备源 + WebView2 内嵌播放器播放音视频 | accepted | 2026-12-17 |
| [ADR-176](docs/adr/ADR-176.md) | 工作空间根路径必须唯一 | accepted | 2026-12-17 |
| [ADR-177](docs/adr/ADR-177.md) | 工作区右键菜单与分组头「⋯」下拉合并成同一份菜单 | accepted | 2026-12-17 |
| [ADR-178](docs/adr/ADR-178.md) | 分组头菜单项前添加图标 | accepted | 2026-12-17 |
| [ADR-179](docs/adr/ADR-179.md) | 工作区行右侧「⋯」只在悬停时显示 | accepted | 2026-12-17 |
| [ADR-180](docs/adr/ADR-180.md) | 系统文件拖进编辑区即打开 | accepted | 2026-12-17 |
| [ADR-181](docs/adr/ADR-181.md) | 打开工作区外文件前先确认（照 VS Code 的不受信任文件对话框） | accepted | 2026-12-17 |
| [ADR-182](docs/adr/ADR-182.md) | 文件拖到资源管理器文件夹上即复制到该文件夹 | accepted | 2026-12-17 |
| [ADR-183](docs/adr/ADR-183.md) | 停靠态编辑区也弹工作区外文件确认层 | accepted | 2026-12-17 |
| [ADR-184](docs/adr/ADR-184.md) | 音视频改为 GPUI 原生播放器（ffmpeg 解码 + cpal 输出） | accepted | 2026-12-17 |
| [ADR-185](docs/adr/ADR-185.md) | 切换工作台工作区时保留停靠编辑区 | accepted | 2026-12-17 |
| [ADR-186](docs/adr/ADR-186.md) | 视频播放器新增基于 TabBar/Tab 的详细信息层 | accepted | 2026-12-17 |
| [ADR-187](docs/adr/ADR-187.md) | 音频播放器同样提供详细信息按钮与详情层 | accepted | 2026-12-17 |
| [ADR-188](docs/adr/ADR-188.md) | 会话列收起时，三个面板下的智能体栏最小宽度回到 300 物理像素 | accepted | 2026-12-17 |
| [ADR-189](docs/adr/ADR-189.md) | 上下文徽章悬停显示 Token 明细，并让读数与所选模型同步 | accepted | 2026-12-17 |
| [ADR-190](docs/adr/ADR-190.md) | 任务台「智能体」列左右留白减半 | accepted | 2026-12-17 |
| [ADR-191](docs/adr/ADR-191.md) | 编辑器不再按体积或「二进制」拒绝打开文件 | accepted | 2026-12-17 |
| [ADR-192](docs/adr/ADR-192.md) | 编辑器页签条下面加一行路径面包屑与语言模式 | accepted | 2026-12-17 |
| [ADR-193](docs/adr/ADR-193.md) | 编辑区按字节确认并浏览 Chromium pak / Electron asar | accepted | 2026-12-17 |
| [ADR-194](docs/adr/ADR-194.md) | 任务窗口输入区改为内联 chip 的富输入框 | accepted | 2026-12-17 |
| [ADR-195](docs/adr/ADR-195.md) | 任务台会话日期在当年省略年份 | accepted | 2026-12-17 |
| [ADR-196](docs/adr/ADR-196.md) | 资源管理器右键把文件加入当前对话框，点击文件 chip 在编辑区打开 | accepted | 2026-12-17 |
| [ADR-197](docs/adr/ADR-197.md) | 归档页签的上下分隔线可拖动调整列表与预览高度 | accepted | 2026-12-17 |
| [ADR-198](docs/adr/ADR-198.md) | HTML 预览改走自定义协议，绕开 WebView2 的 2 MB 限制 | accepted | 2026-12-17 |
| [ADR-199](docs/adr/ADR-199.md) | 编辑器面包屑右端改「打开方式」下拉，补 MD 混合与 SVG 图片查看器 | accepted | 2026-12-17 |
| [ADR-200](docs/adr/ADR-200.md) | 归档条目预览可在独立窗口中打开 | accepted | 2026-12-17 |
| [ADR-201](docs/adr/ADR-201.md) | 二进制 / 非 UTF-8 文件在编辑区显示文件信息卡 | accepted | 2026-12-17 |
| [ADR-202](docs/adr/ADR-202.md) | 全局配置卡不再重复展示只读当前值 | accepted | 2026-12-17 |
| [ADR-203](docs/adr/ADR-203.md) | 状态栏配置按钮移到左侧智能体按钮之后 | accepted | 2026-12-17 |
| [ADR-204](docs/adr/ADR-204.md) | 全局配置页移除过时的「写模式」总提示 | accepted | 2026-12-17 |
| [ADR-205](docs/adr/ADR-205.md) | 白名单与黑名单从 JSON 文件迁入 SQLite | accepted | 2026-12-17 |
| [ADR-206](docs/adr/ADR-206.md) | 任务结果可在独立窗口中打开 | accepted | 2026-12-17 |
| [ADR-207](docs/adr/ADR-207.md) | 任务面板标题栏改用 gpui-kit 的 Tabs 组件 | accepted | 2026-12-17 |
| [ADR-208](docs/adr/ADR-208.md) | 任务日志页移除执行日志标题与查询摘要 | accepted | 2026-12-17 |
| [ADR-209](docs/adr/ADR-209.md) | 黑白名单与全局文件访问策略接入运行期 | accepted | 2026-12-17 |
| [ADR-210](docs/adr/ADR-210.md) | `ask` 模式确认弹窗与 `ask_user_question` 工具 | accepted | 2026-12-17 |
| [ADR-211](docs/adr/ADR-211.md) | 定时任务调度器与「立即运行」 | accepted | 2026-12-17 |
| [ADR-212](docs/adr/ADR-212.md) | 资源管理器右键菜单项统一加图标 | accepted | 2026-12-17 |
| [ADR-213](docs/adr/ADR-213.md) | 记忆工具与任务板工具接入运行期 | accepted | 2026-12-17 |
| [ADR-214](docs/adr/ADR-214.md) | 「添加到当前对话框」改用输入框技能按钮的 Sparkles 图标 | accepted | 2026-12-17 |
| [ADR-215](docs/adr/ADR-215.md) | 联网读写工具 `web_search` / `web_fetch` 接入运行期 | accepted | 2026-12-17 |
| [ADR-217](docs/adr/ADR-217.md) | 输入框里的文件 / 图片引用 chip 悬停显示手型 | accepted | 2026-12-17 |
| [ADR-218](docs/adr/ADR-218.md) | 打开方式菜单支持为文件类别设置默认编辑器 | accepted | 2026-12-17 |
| [ADR-219](docs/adr/ADR-219.md) | 资源管理器页头改「⋯」菜单并补 Live Preview | accepted | 2026-12-17 |
| [ADR-220](docs/adr/ADR-220.md) | 多 Provider 协议接入与端点 RPM 限流 | accepted | 2026-12-17 |
| [ADR-221](docs/adr/ADR-221.md) | MCP 运行期：三种传输、工具桥接与截图附件 | accepted | 2026-12-18 |
| [ADR-222](docs/adr/ADR-222.md) | 任务检查点：工作区外私有 git、变更查看 / 撤销、编辑重跑截断 | accepted | 2026-12-18 |
| [ADR-223](docs/adr/ADR-223.md) | 事件卡只在标题行切换展开 / 折叠 | accepted | 2026-12-18 |
| [ADR-224](docs/adr/ADR-224.md) | 资源管理器 HTML 文件右键菜单加「实时预览」 | accepted | 2026-12-18 |
| [ADR-225](docs/adr/ADR-225.md) | 任务恢复、后台命名 / 记忆提取、保留期清理与上下文压缩 | accepted | 2026-12-18 |
| [ADR-226](docs/adr/ADR-226.md) | 任务 diff 页签默认并排双栏与首处变更定位 | accepted | 2026-12-18 |
| [ADR-229](docs/adr/ADR-229.md) | 侧栏「系统」新增文件编辑器配置页，默认编辑器跨会话生效 | accepted | 2026-12-18 |
| [ADR-230](docs/adr/ADR-230.md) | 状态栏左侧新增文件编辑区按钮，显示或隐藏停靠态文件列 | accepted | 2026-12-18 |
| [ADR-231](docs/adr/ADR-231.md) | 实时预览改用编辑器文本优先、双向刷新与编辑器接管链接 | accepted | 2026-12-18 |
| [ADR-232](docs/adr/ADR-232.md) | 状态栏文件编辑区按钮无页签时打开未命名空白编辑器 | accepted | 2026-12-18 |
| [ADR-233](docs/adr/ADR-233.md) | 文件编辑器配置支持添加自定义后缀规则并在打开文件时生效 | accepted | 2026-12-18 |
| [ADR-234](docs/adr/ADR-234.md) | 深度思考翻译：事件译文存储、后台翻译任务与窗口切换 | accepted | 2026-12-18 |
| [ADR-235](docs/adr/ADR-235.md) | 后台命令会话、`write_stdin` 与 `<task_notification>` 注入 | accepted | 2026-12-18 |
| [ADR-236](docs/adr/ADR-236.md) | 文件编辑器获得焦点时 Ctrl+W 关闭当前页签 | accepted | 2026-12-18 |
| [ADR-237](docs/adr/ADR-237.md) | 智能体区与文件编辑区默认 1:1，最大化时按超半保留重分 | accepted | 2026-12-18 |
| [ADR-238](docs/adr/ADR-238.md) | 文件编辑区新增网页页签，内容里的链接在编辑区内打开 | accepted | 2026-12-18 |
| [ADR-239](docs/adr/ADR-239.md) | 运行中任务行菜单的编辑 / 重新执行 / 分支 / 撤销改为禁用置灰 | accepted | 2026-12-18 |
| [ADR-240](docs/adr/ADR-240.md) | TTY 伪终端与 Windows Job Object / POSIX 进程组 | accepted | 2026-12-18 |
| [ADR-241](docs/adr/ADR-241.md) | `skill_create` 工具与技能根解析 | accepted | 2026-12-18 |
| [ADR-242](docs/adr/ADR-242.md) | `vault_http` 与本地保险柜存储 | accepted | 2026-12-18 |
| [ADR-243](docs/adr/ADR-243.md) | 任务日志事件类别徽章按 debug / LLM / 工具 / 输入分色 | accepted | 2026-12-18 |
| [ADR-244](docs/adr/ADR-244.md) | `code_interpreter` 工具与子解释器运行路径 | accepted | 2026-12-18 |
| [ADR-245](docs/adr/ADR-245.md) | 编辑区页签条改为 gpui-kit folder 样式 | accepted | 2026-12-18 |
| [ADR-246](docs/adr/ADR-246.md) | 事件明细页签改用 gpui-kit 的 Tabs（Underline） | accepted | 2026-12-18 |
| [ADR-247](docs/adr/ADR-247.md) | `web_browser` 工具与 CDP 浏览器驱动 | accepted | 2026-12-18 |
| [ADR-248](docs/adr/ADR-248.md) | 会话列关键词搜索：会话名、任务文本与事件日志 | accepted | 2026-12-18 |
| [ADR-249](docs/adr/ADR-249.md) | 任务列表改用 gpui-kit 的 Accordion | accepted | 2026-12-18 |
| [ADR-250](docs/adr/ADR-250.md) | 深度思考翻译按钮移到任务面板标题栏 | accepted | 2026-12-18 |
| [ADR-251](docs/adr/ADR-251.md) | `subagent` 工具与嵌套 ReAct 循环 | accepted | 2026-12-18 |
| [ADR-252](docs/adr/ADR-252.md) | 任务详情 / 任务日志去边框并恢复列表滚动 | accepted | 2026-12-18 |
| [ADR-253](docs/adr/ADR-253.md) | 深度思考翻译提示改用内容区顶部 Alert | accepted | 2026-12-18 |
| [ADR-254](docs/adr/ADR-254.md) | 任务分组新增独立关键词搜索，与工作空间分区各自筛选 | accepted | 2026-12-18 |
| [ADR-255](docs/adr/ADR-255.md) | 任务详情「提示词 / 结果」改用 gpui-kit Collapsible | accepted | 2026-12-18 |
| [ADR-256](docs/adr/ADR-256.md) | `workflow` 工具与保存工作流运行期 | accepted | 2026-12-18 |
| [ADR-257](docs/adr/ADR-257.md) | `Task finished` 友好展示直显 result，空结果显示「无」 | accepted | 2026-12-18 |
| [ADR-258](docs/adr/ADR-258.md) | `team_*` 工具与常驻队友运行期 | accepted | 2026-12-18 |
| [ADR-259](docs/adr/ADR-259.md) | 任务台上下文占用圆环改用 gpui-kit ProgressCircle | accepted | 2026-12-18 |
| [ADR-260](docs/adr/ADR-260.md) | `computer_observe` / `computer_control` 与 cua-driver 桌面控制 | accepted | 2026-12-18 |
| [ADR-261](docs/adr/ADR-261.md) | 任务台实时更新总线替代秒级全量轮询 | accepted | 2026-12-18 |
| [ADR-262](docs/adr/ADR-262.md) | 系统 UI 语言识别补上 Windows 首选 UI 语言 | accepted | 2026-12-19 |
| [ADR-263](docs/adr/ADR-263.md) | 清理旧策略 JSON 读取与一次性导入 | accepted | 2026-12-19 |
| [ADR-264](docs/adr/ADR-264.md) | 概览夹具改用冻结数据库快照，止住真库漂移 | accepted | 2026-12-19 |
| [ADR-265](docs/adr/ADR-265.md) | 文件编辑补丁、确认预览与原子写入 | accepted | 2026-12-19 |
| [ADR-266](docs/adr/ADR-266.md) | MCP 预设的 `vault:<key>` 请求头解析 | accepted | 2026-12-19 |
| [ADR-267](docs/adr/ADR-267.md) | MCP 工具试调与探测弹窗的工具表单 | accepted | 2026-12-19 |
| [ADR-268](docs/adr/ADR-268.md) | 安装归档夹具钉住构建身份，止住 Elo 更新漂移 | accepted | 2026-12-19 |
| [ADR-269](docs/adr/ADR-269.md) | 按 task_id 停止运行中任务：进程级停止登记表 | accepted | 2026-12-19 |
| [ADR-270](docs/adr/ADR-270.md) | 文本编码：BOM / 显式 encoding / 建议与字节级编辑 | accepted | 2026-12-20 |
| [ADR-271](docs/adr/ADR-271.md) | 数据库 schema 自举与旧库迁移 | accepted | 2026-12-20 |
| [ADR-272](docs/adr/ADR-272.md) | 启动时加载数据库旁的 `.env` | accepted | 2026-12-20 |
| [ADR-273](docs/adr/ADR-273.md) | 任务日志分页、类别过滤、内容搜索与展开 / 折叠全部 | accepted | 2026-12-20 |
| [ADR-274](docs/adr/ADR-274.md) | 事件文本工具：变换与按参数清洗 | accepted | 2026-12-20 |
| [ADR-275](docs/adr/ADR-275.md) | 代码模式顶栏：工作区切换、新建工作区、全屏与左侧面板拖动 | accepted | 2026-12-20 |
| [ADR-276](docs/adr/ADR-276.md) | 任务输入区草稿与模型记忆 | accepted | 2026-12-20 |
| [ADR-277](docs/adr/ADR-277.md) | 编程模式智能体列的会话切换器 | accepted | 2026-12-20 |
| [ADR-278](docs/adr/ADR-278.md) | 图片查看器工具栏：适应 / 1:1、旋转、翻转、详细信息与删除 | accepted | 2026-12-20 |
| [ADR-279](docs/adr/ADR-279.md) | 真实 tokenizer：tiktoken / DeepSeek HuggingFace / 字节估算三级回退 | accepted | 2026-12-20 |
| [ADR-280](docs/adr/ADR-280.md) | 进程树挂接消除启动竞态，后台会话清扫按任务隔离 | accepted | 2026-12-20 |
| [ADR-281](docs/adr/ADR-281.md) | 跨进程实时更新：窗口连接监听 SQLite `data_version` | accepted | 2026-12-20 |
| [ADR-282](docs/adr/ADR-282.md) | Markdown 数学公式：源语义解析 + katex-native 本地排版 | accepted | 2026-12-20 |
| [ADR-283](docs/adr/ADR-283.md) | 发布打包：应用图标、Windows 版本资源与 release 压缩包 | accepted | 2026-12-20 |
| [ADR-284](docs/adr/ADR-284.md) | `read_file` 流式读取、受限读取字节预算与收尾清理 | accepted | 2026-12-20 |
| [ADR-285](docs/adr/ADR-285.md) | 独立运行：默认库路径回退到用户数据目录，首次启动建目录与 README | accepted | 2026-12-20 |
| [ADR-286](docs/adr/ADR-286.md) | 本地检查脚本与 clippy 清零 | accepted | 2026-12-20 |
| [ADR-287](docs/adr/ADR-287.md) | DeepSeek tokenizer 缓存目录回退到用户数据目录 | accepted | 2026-12-21 |
| [ADR-288](docs/adr/ADR-288.md) | 打开方式菜单的浏览器预览入口改称「在浏览器中打开」 | accepted | 2026-12-21 |
| [ADR-289](docs/adr/ADR-289.md) | 资源管理器右键「打开方式…」用 Command 命令面板列出编辑器 | accepted | 2026-12-21 |
| [ADR-290](docs/adr/ADR-290.md) | 便携模式：exe 旁的 `monitor_tasks.db` / `portable.txt` 优先 | accepted | 2026-12-21 |
| [ADR-291](docs/adr/ADR-291.md) | 全仓 rustfmt 与 fmt 质量门 | accepted | 2026-12-21 |
| [ADR-292](docs/adr/ADR-292.md) | 便携模式补齐界面偏好、附件与分词器缓存 | accepted | 2026-12-21 |
| [ADR-293](docs/adr/ADR-293.md) | 跨进程刷新覆盖全部资源组 | accepted | 2026-12-21 |
| [ADR-294](docs/adr/ADR-294.md) | 终端绘制 SGR 背景色并保留样式滚动历史 | accepted | 2026-12-21 |
| [ADR-295](docs/adr/ADR-295.md) | 数学公式的语义文本、可选中复制与无障碍节点 | accepted | 2026-12-21 |
| [ADR-296](docs/adr/ADR-296.md) | 编码探测：按源 3.4.9 语义接入 charset-normalizer 检测层与 CPython 试解码 | accepted | 2026-12-21 |
| [ADR-297](docs/adr/ADR-297.md) | 显式文件编码覆盖检测器可命名的全部 CPython codec | accepted | 2026-12-21 |
| [ADR-298](docs/adr/ADR-298.md) | Windows 安装器：Inno Setup 单文件 setup.exe | accepted | 2026-12-21 |
| [ADR-299](docs/adr/ADR-299.md) | 自动更新：latest.json 清单、校验下载与安装 / 便携两种替换 | accepted | 2026-12-21 |
| [ADR-300](docs/adr/ADR-300.md) | 显式编码补齐到 CPython 全部文本 codec | accepted | 2026-12-21 |
| [ADR-301](docs/adr/ADR-301.md) | 安装器六语本地化：对齐应用六种界面语言 | accepted | 2026-12-22 |
| [ADR-302](docs/adr/ADR-302.md) | 发布前冒烟脚本：清单、便携包与安装器六语安装 / 升级 / 卸载 | accepted | 2026-12-22 |
| [ADR-303](docs/adr/ADR-303.md) | 发布冒烟补跨版本升级，并修正 `/NOICONS` 的快捷方式假设 | accepted | 2026-12-22 |
| [ADR-304](docs/adr/ADR-304.md) | 自动更新端到端冒烟：真实 Inno 安装器 + 本地清单 + 走查钩子 | accepted | 2026-12-22 |
| [ADR-305](docs/adr/ADR-305.md) | 便携版自动更新端到端冒烟：合成下一版本 zip、换 exe、重启与 `.old` 清理 | accepted | 2026-12-22 |
| [ADR-306](docs/adr/ADR-306.md) | 任务台附件按钮改为异步打开原生选择器并换成加号图标 | accepted | 2026-12-22 |
| [ADR-307](docs/adr/ADR-307.md) | 可选 Authenticode 代码签名接入打包流程 | accepted | 2026-12-22 |
| [ADR-308](docs/adr/ADR-308.md) | 极旧数据库一次性兼容导入：旧 `data/*.json` 策略文件 | accepted | 2026-12-22 |
| [ADR-309](docs/adr/ADR-309.md) | 队友运行期测试在断言前先抓快照并关闭团队 | accepted | 2026-12-22 |
| [ADR-310](docs/adr/ADR-310.md) | 真实 cua-driver 只读冒烟按环境不可用稳定跳过 | accepted | 2026-12-22 |
| [ADR-311](docs/adr/ADR-311.md) | 便携版自动更新同时刷新 README.md | accepted | 2026-12-22 |
| [ADR-312](docs/adr/ADR-312.md) | 自动更新按清单 `signer` 核对 Authenticode 签名者 | accepted | 2026-12-22 |
| [ADR-313](docs/adr/ADR-313.md) | 应用侧固定更新签名者：`NGY_UPDATE_SIGNER` | accepted | 2026-12-22 |
| [ADR-314](docs/adr/ADR-314.md) | 发布冒烟补签名更新与 `NGY_UPDATE_SIGNER` 端到端校验 | accepted | 2026-12-23 |
| [ADR-315](docs/adr/ADR-315.md) | 便携更新 `.old` 清理在瞬时文件锁下后台重试 | accepted | 2026-12-23 |
| [ADR-316](docs/adr/ADR-316.md) | 一键自签冒烟：临时证书 → 临时 dist 签名打包 → 签名冒烟 → 清理 | accepted | 2026-12-23 |
| [ADR-317](docs/adr/ADR-317.md) | 安装版自动更新补错 pin 拒绝用例，并加固冒烟失败清理 | accepted | 2026-12-23 |
| [ADR-318](docs/adr/ADR-318.md) | 安装版自动更新补「清单缺 signer」「未签名安装包」拒绝用例 | accepted | 2026-12-23 |
| [ADR-319](docs/adr/ADR-319.md) | 一键发布脚本：版本一致性 → 质量门 → 打包 → 发布冒烟 | accepted | 2026-12-23 |
| [ADR-320](docs/adr/ADR-320.md) | GitHub Actions：Windows 质量门 + 完整自签冒烟 | accepted | 2026-12-23 |
| [ADR-321](docs/adr/ADR-321.md) | 记忆页查看改模态层、编辑表单名称与描述分行、`Recalled memories` 记忆名可点开查看 | accepted | 2026-12-23 |
| [ADR-323](docs/adr/ADR-323.md) | 任务日志 `Loaded AGENTS.md` 的 Root 文本按钮 | accepted | 2026-12-23 |
| [ADR-324](docs/adr/ADR-324.md) | 任务日志「原始文本」编辑器按日志视口红框自适应高度 | accepted | 2026-12-23 |
| [ADR-325](docs/adr/ADR-325.md) | 定时任务表单：周期运行才显示 crontab，并补预设、校验与下一次运行预览 | accepted | 2026-12-23 |
| [ADR-326](docs/adr/ADR-326.md) | 模型页行末增加「查看」按钮与只读详情模态层 | accepted | 2026-12-23 |
| [ADR-327](docs/adr/ADR-327.md) | 定时任务表单：智能体改下拉，名称独立一行置顶 | accepted | 2026-12-23 |
| [ADR-328](docs/adr/ADR-328.md) | DECISIONS.md 拆分为 docs/adr/ 单文件索引 | accepted | 2026-12-23 |
| [ADR-329](docs/adr/ADR-329.md) | 每个任务结束后用大模型更新会话名称 | accepted | 2026-12-23 |
| [ADR-330](docs/adr/ADR-330.md) | 自动更新体验增强：可关闭启动检查与完整更新说明模态层 | accepted | 2026-12-23 |
| [ADR-331](docs/adr/ADR-331.md) | 定时任务表单：模型改为必填 | accepted | 2026-12-23 |
| [ADR-332](docs/adr/ADR-332.md) | 提供商 / 技能 / 智能体 / 工作区页增加查看按钮与只读详情模态层 | accepted | 2026-12-23 |
| [ADR-333](docs/adr/ADR-333.md) | 侧栏品牌副标题「Web 控制台」改称「管理控制台」 | accepted | 2026-12-23 |
| [ADR-334](docs/adr/ADR-334.md) | MCP / 记忆 / 定时任务页增加查看按钮与只读详情模态层 | accepted | 2026-12-23 |
| [ADR-335](docs/adr/ADR-335.md) | 更新清单 Ed25519 签名与公钥固定 | accepted | 2026-12-23 |
| [ADR-336](docs/adr/ADR-336.md) | 独立事件窗口最大化时切页签保持窗口高度 | accepted | 2026-12-23 |
| [ADR-337](docs/adr/ADR-337.md) | 工具页行末操作按钮中文文案「详情」改称「查看」 | accepted | 2026-12-23 |
| [ADR-338](docs/adr/ADR-338.md) | 发布构建改用 opt-level = "s" 压缩 exe 体积 | accepted | 2026-12-23 |
| [ADR-339](docs/adr/ADR-339.md) | 拆回 700 行规则内并加源码行数守卫测试 | accepted | 2026-12-23 |
| [ADR-340](docs/adr/ADR-340.md) | glob 扫描顺序与上限对齐源实现，避免 .venv 挤掉项目源码 | accepted | 2026-12-23 |
| [ADR-341](docs/adr/ADR-341.md) | 概览页对齐源 OverviewPage，并起页面 × 源组件核对表 | accepted | 2026-12-23 |
| [ADR-342](docs/adr/ADR-342.md) | 定时任务页对齐源 ScheduledTasksPage 并补运行打开入口 | accepted | 2026-12-24 |
| [ADR-343](docs/adr/ADR-343.md) | 工具页对齐源 ToolsPage：可编辑的后端表单、刷新按钮与列表/详情细节 | accepted | 2026-12-24 |
| [ADR-344](docs/adr/ADR-344.md) | 工作区页对齐源 WorkspaceManager：刷新按钮、自动聚焦、回车提交与任务搜索清理 | accepted | 2026-12-24 |
| [ADR-345](docs/adr/ADR-345.md) | Windows 系统托盘：关闭主窗口隐藏到托盘，托盘菜单显示 / 隐藏 / 退出 | accepted | 2026-12-24 |
| [ADR-346](docs/adr/ADR-346.md) | 智能体页对齐源 AgentManager：图标选择器、勾选清单、详情层与译名搜索 | accepted | 2026-12-24 |
| [ADR-347](docs/adr/ADR-347.md) | 技能页对齐源 SkillManager / AddSkillDialog：根表单、搜索、删除名与三步对话框 | accepted | 2026-12-24 |
| [ADR-348](docs/adr/ADR-348.md) | 记忆页对齐源 MemoryManager：刷新、表单语义、配置回执与文案 | accepted | 2026-12-24 |
| [ADR-349](docs/adr/ADR-349.md) | 模型页对齐源 ModelManager：表单、Token 预设、行操作与无 Provider 状态 | accepted | 2026-12-24 |
| [ADR-350](docs/adr/ADR-350.md) | MCP 页对齐源 McpServerManager / McpProbeDialog / McpToolTestView：表单语义、探测结果与试调空态 | accepted | 2026-12-24 |
| [ADR-351](docs/adr/ADR-351.md) | 提供商页对齐源 ProviderManager：表单、校验、搜索表格与错误交互 | accepted | 2026-12-24 |
| [ADR-352](docs/adr/ADR-352.md) | 全局配置页对齐源 SettingsPanels：面板标题栏、刷新、字段与未变更禁用 | accepted | 2026-12-24 |
| [ADR-353](docs/adr/ADR-353.md) | 白名单页对齐源 PermissionRulesManager：刷新、搜索与工具下拉、行样式与表单收口 | accepted | 2026-12-24 |
| [ADR-354](docs/adr/ADR-354.md) | 黑名单页对齐源 DenyListManager：刷新、源键与占位、行样式、回车与移除按钮收口 | accepted | 2026-12-24 |
| [ADR-355](docs/adr/ADR-355.md) | 任务台页对齐源 TaskConsole / TaskDetailPage：批量删除禁用、输入区限制与快捷键、智能体选择器、事件空态与页脚、友好展示空详情 | accepted | 2026-12-24 |
| [ADR-356](docs/adr/ADR-356.md) | 编程模式页对照走查：侧栏折叠、工作区切换 / 关闭脏页签确认、搜索跳行与各面板收口 | accepted | 2026-12-24 |
| [ADR-357](docs/adr/ADR-357.md) | 任务台页对照补遗：会话自动选最新、页码跟随、搜索与分页、SkillPicker、任务行与全屏 / 弹窗细节 | accepted | 2026-12-24 |
