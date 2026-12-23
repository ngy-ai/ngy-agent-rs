# AGENTS.md

## 范围

`E:\projects\ngy-py-agent`（FastAPI Web Admin + React，46.7k 行 Python）的**纯 Rust 原生 GUI 重写**
产物，界面基于 `gpui-kit`。原仓库只作行为参照、不参与运行；它下面的 `rust/` 是指到本仓库的
junction，两边看到的是同一批文件（ADR-002）。

产品形态、等价性标准、范围排除、GUI 验收方式都在 `docs/adr/`（ADR-001 起，只追加不重编号；索引在 `DECISIONS.md`）。
本文件只写**怎么做**。

| 位置 | 是什么 |
|---|---|
| `src/main.rs` | 只剩 `mod` 声明、`use` 和 `fn main`——开窗口，别的都在下面 |
| `src/shell/` | 窗口的框架：`mod.rs` 是 `Shell` 的状态与导航，`construct.rs` 是四种开法，`chrome.rs` 是侧栏与页头，`task_pane.rs` 是任务台窗口状态类型 |
| `src/scheduler.rs` | 定时任务的后台时钟（每 2 秒 tick）、「立即运行」入口（ADR-211），以及启动任务恢复与每小时保留期清理（ADR-225） |
| `src/pages/` | 14 个页面，一页一文件；页面只画，读模型在 `dao-rs`、纯函数在 `search/` |
| `src/forms/` | 写模式的表单：草稿、输入框、提交前的检查，一个表单一个文件 |
| `src/ui/` | 两个以上页面共用的东西：表格框、卡片、徽章、分页、点击手感 |
| `src/search/` | 关键词的语义，以及各页的字段清单 |
| `src/prefs.rs` · `src/layout.rs` · `src/types.rs` | 窗口自己的偏好 · 所有布局数字 · 页面之间传的值类型 |
| `src/tests.rs` + `src/tests/` | 窗口的测试，一页或一件事一个文件 |
| `src/i18n.rs` + `locales/` | 六份语言包（从 `web-admin/src/locales/` 原样搬来，末尾补 18 个 `gui*` 键） |
| `dao-rs/` | SQLite 读写：原 `dao/` 的查询，加 `routes/` 落在服务层的校验、文案与写事务 |
| `crates/pycompat/` | Python 运行时语义：`str()`/`repr()`、float repr、`json.dumps`、key 归一 |
| `crates/cron-rs/` | 五字段 cron 的解析、匹配与下次运行时间 |
| `crates/skill-rs/` | 技能目录——第一条**读文件系统而不是库**的数据线 |
| `crates/policy-rs/` | 白名单 / 黑名单 / 全局文件访问策略的规则形状与解析校验（存储已迁到 `dao-rs` 的表与 `settings` 行；旧 JSON 只由 `dao-rs::legacy_policy_import` 为极旧库一次性导入，ADR-205/209/263/308） |
| `crates/mcp-probe/` | MCP 客户端与运行期工具桥接：stdio / Streamable HTTP / 旧式 SSE、握手 / 工具 / 图片块、`McpBridge`、`vault:<key>` 请求头解析、`call_server_tool` 工具试调与测试用 stdio fixture server（ADR-221/266/267） |
| `crates/checkpoint-rs/` | 任务检查点：工作区外私有 git 仓库、任务基线 / 分支 / 快照、变更 / 差异 / 冲突 / 撤销与清理（ADR-222） |
| `usage-rs/` | 移植单元 3 的 pyo3 扩展，不参与 GUI 构建，只作等价性证据；**不在 workspace 里** |
| `tools/shot.py` | Windows 截图 / 点击 / 取色，ctypes 手写，不依赖 Pillow 或 `Add-Type` |
| `tools/gen_icon.py` · `tools/package.ps1` · `tools/installer.iss` · `tools/signing.ps1` · `tools/release.ps1` · `tools/release_smoke.ps1` · `tools/release_smoke_lib.ps1` · `tools/self_sign_smoke.ps1` | 按源 favicon 生成 `assets/icon.png` / `icon.ico` · 构建 release 并打包 `dist/ngy-agent-<version>-windows-x64.zip`（`-Dist <目录>` 可改输出目录）；有 Inno Setup 时顺带编六语界面的 `dist/ngy-agent-<version>-windows-x64-setup.exe`；可选 Authenticode 签名（`NGY_SIGN_CERT` 指纹或 `.pfx`、`NGY_SIGN_PASS`、`NGY_SIGN_TIMESTAMP`、`NGY_SIGNTOOL`，先签 exe 再压 zip、编完 setup 再签、最后写清单）；两者之后写更新清单 `dist/latest.json`（签名时带 `signer` 证书指纹，自动更新据此核对下载产物的 Authenticode 签名者；应用侧可用 `NGY_UPDATE_SIGNER` 固定期望指纹，清单缺 `signer` 或不同即拒绝，ADR-313；设 `NGY_UPDATE_SIGN_KEY` 时用 Ed25519 给清单加 `signature`，应用侧 `NGY_UPDATE_PUBLIC_KEY` 固定公钥，缺签名 / 篡改 / 错钥匙都在检查阶段拒绝，ADR-335）；`release_smoke.ps1` 复核清单、zip、签名一致性、便携版自动更新（合成下一版本 zip、换 exe、重启、`.old` 清理）、签名段（同证书重签合成 exe / setup，`WinVerifyTrust` + `NGY_UPDATE_SIGNER` 正向与错 pin / 缺 `signer` / 未签名产物三种拒绝，ADR-314）、清单签名段（签名清单正向更新 + 篡改 / 缺签名 / 错钥匙三种拒绝，ADR-335）、安装器六语安装 / 覆盖升级 / 跨版本升级 / 卸载与真实安装器的自动更新端到端（`NGY_UPDATE_AUTO=1`，签名发布时再验证安装版错 pin / 清单缺 `signer` / 未签名安装包三种拒绝，ADR-317 / ADR-318）；`release.ps1` 一键发布：版本一致性（`Cargo.toml` / `Cargo.lock` / `installer.iss`）→ `check.ps1` → `package.ps1` → `release_smoke.ps1`，透传 `-NoInstaller` / `-Notes` / `-Dist`，签名仍由 `NGY_SIGN_CERT` 决定（ADR-319）；签名助手在 `tools/signing.ps1`、冒烟助手在 `tools/release_smoke_lib.ps1`；`self_sign_smoke.ps1` 一条命令建临时证书与 Ed25519 密钥、打到临时 dist、跑签名冒烟并清理（ADR-316 / ADR-335）（ADR-283 / ADR-298 / ADR-299 / ADR-301 / ADR-302 / ADR-303 / ADR-304 / ADR-305 / ADR-307 / ADR-312 / ADR-313 / ADR-314 / ADR-316 / ADR-317 / ADR-318 / ADR-319 / ADR-335） |
| `src/bin/update-sign.rs` | 根包第二个 bin：`update-sign keygen / public-key / sign / verify`，给打包与冒烟脚本生成 Ed25519 密钥、签 / 验 `latest.json`（ADR-335） |
| `MAP.md` · `DECISIONS.md` · `docs/adr/` · `docs/page-audit.md` · `GLOSSARY.md` | 单元进度 · ADR 索引与约定 · 单条 ADR（一文件一条） · 页面 × 源组件对照台账 · 术语与命名硬约束 |
| `.github/workflows/ci.yml` | GitHub Actions：push `main` / PR / `workflow_dispatch` 在 `windows-latest` 上并行跑质量门（`tools/check.ps1`）与完整自签冒烟（`tools/self_sign_smoke.ps1`，先断言 Inno Setup 可用），固定 Rust 1.100.1（ADR-320） |

## 规则

### 证据：一律由真实现跑出

- **fixture 是快照，不是手写期望值**。生成器放 `<crate>/fixtures/gen_*.py`（Python 逻辑）或
  `gen_*.mjs`（只在 JS 里存在的逻辑），从**原 Python 仓根**运行：
  ```
  cd E:\projects\ngy-py-agent
  ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_settings.py
  node rust/dao-rs/fixtures/gen_permission_search.mjs
  ```
  每个生成器头部写清「为什么只能这么取证据」——它同时是留给下一个人的论证。
- Python 侧用真 `TestClient` / 真 `_SqliteTaskStore` / 真 `_load_*` 装载器；JS 侧用 node 求值
  真 `.jsx`（按文本切出 `useMemo` 语句、注入 `matchesKeyword` 等原函数），不重写一遍再比。
- 生成物提交进库：`fixtures/*.json`、`dao-rs/fixtures/overview.sql`（概览查询的冻结输入库，
  ADR-264），以及由 `fixtures/gen_catalog.py` 生成的 `dao-rs/src/catalog/`（一个分类一个
  文件，`TOOLS` 按注册顺序排在 `mod.rs`）。
  **不要手改生成文件**——它有测试比回 fixture；要改就改生成器再重跑。
- 边界必须有用例：坏 JSON、越界数值、坏正则、空串/纯空白、`null` 的三种语义、库满、不存在
  的 id。源里「不可达」的分支也要记一条（ADR-031 的 clamp）。
- 新测试要能红：故意改坏实现再跑一次（ADR-043/044/045 都这么验过）。
- 涉及外部库/平台措辞的差异（正则编译错误、pydantic 的 422 正文）只比状态码或稳定前缀，并在
  ADR 里写明。

### 移植：对齐优先于「更合理」

- 行为与源实现不一致就是差异，必须写进 ADR；不得默默修正。允许的偏离样例：桌面端没有 live
  state 所以写后重读（ADR-031）、`page` 0 夹到 1 而源会显示空页（ADR-044）。
- **没有执行器的功能不要画按钮**。「立即运行」做成读模型 `ManualRunPlan` 并把失败句话显示在
  卡片上，而不是落一条永远 `started` 的任务行（ADR-041）；MCP probe、工具试调同理（ADR-037/048）。
- Python 的输出按**字节**复刻：`json.dumps` 的分隔符与 `ensure_ascii`、`str(x or "")` 对
  `false`/`0`/`[]` 的结果、`os.path.normcase(normpath(..))`、`dict` 的声明顺序。读不回来的顺序
  另存一份 fixture 钉住（ADR-047 的 `tool_parameters.json`）。
- `pycompat` 只放**通用**语义，不放任何单元专有逻辑——`gate` 会把 path dependency 的 `src/`
  算进单元行数（ADR-006）。
- 时间戳保持数据库原文的 `String`，不经 chrono 往返（ADR-014）。

### 写操作

- 窗口只有写模式（ADR-069）：启动即读写打开，每次启动先 `VACUUM INTO` 备份到 `<db>/backups/`；
  备份失败只是调度页顶一行红字，不拦写、也不再有只读态可以退。
- 只在**副本**上验证：复制库到临时目录、`NGY_DB` 指过去。生成器/探针前后对真实库做只读行数
  比对，不等就退出——ADR-045 真的误写过一次真实库。
- 端到端探针是一次性的：跑完删掉，不提交；结论写进 ADR。

### 界面

- 一页一个 `*_page` 函数，放在 `src/pages/` 里那一页的文件；**纯函数与读模型放 crate**
  （`layout_budget`、过滤、写入校验都在那里测）。`src/main.rs` 自己只留 `mod`/`use`/`fn main`。
- 可点元素只走 `ClickTo::click`（手型 + 悬停 + 按下，ADR-050），不要手写 `on_click`。
- 颜色：填色 token 不当字色（ADR-052）；字用正文色或 `red`；琥珀色档位不互换（ADR-057）。
- 固定列宽有预算：内容宽 977 = 1280 − 侧栏 255 − 留白 24×2。加列/加操作列要更新
  `layout_budget`，不是放宽预算（ADR-027）。
- 文本密度高的行补 `min_w(0)`，否则 `text_ellipsis_*` 永不触发、整列被静默裁掉（ADR-049/056）。
- 语言与文案走 `i18n::tr(lang, "键")`；缺键会退回英文再退回键名，所以键集一致的测试必须绿。

### 文件大小：超过约 700 行就拆

- 大文件既难阅读也难修改，工具读一次就吃掉上下文。
- **单个源码文件不得超过约 700 行。**
- **超过就按职责拆成子模块，不要继续往上堆**：新增代码时如果目标文件已经接近这个上限，
  先拆再改。
- **拆完先 commit**：拆分与功能改动不放进同一个提交（「拆完」和「实现」两件事各自可回滚）。
- 拆分沿用现有形状：`lib.rs` 只留类型定义与 `mod` 声明，一个职责一个模块
  （`dao-rs` 的 `write.rs` / `store.rs` / `read.rs`，生成物 `catalog/<分类>.rs`）；窗口侧
  一页一个文件，`src/tests/` 与 `dao-rs/src/tests/` 里一件事一个文件。
- 一个模块被拆成文件后，父模块用 `pub(crate) use 子模块::*;` 把它放回 `crate::*` 能够到的
  位置；只装 `impl` 块的子模块没有名字可导出，就只 `mod` 不 `use`。
- 现状（2026-12-23）：全部在 700 行以内，最大的是 `src/types.rs`（699）、`crates/agent-rs/tests/web_network_test.rs`（698）、
  `crates/agent-rs/tests/compaction_test.rs` 与 `crates/agent-rs/src/update.rs`（各 697）——已经在边界上，再往里加东西之前先拆。
- 行数守卫：`src/tests/file_size.rs` 扫描 `src/`、`crates/`、`dao-rs/`、`usage-rs/` 的 `.rs` 文件，超过 700 行 `cargo test` 直接失败（ADR-339）。

### 文档与提交

- 文档（本文件、`MAP.md`、`DECISIONS.md`、`docs/adr/`、`GLOSSARY.md`）用中文。crate 的 `//!` / `///` 与
  Python 源同语（英文），窗口侧（`src/pages/`、`src/forms/`、`src/ui/` …）用中文讲「为什么」
  ——两种都是现状，跟着文件走。
- 一轮工作收尾要同时更新三处：在 `docs/adr/` 新建 `ADR-<最大编号+1>.md` 并在 `DECISIONS.md`
  索引补一行、`MAP.md` 对应行追加「日期 + ADR 号 + 一句话证据」、新术语补 `GLOSSARY.md` 一行。
- 完成即提交，不用等提醒。提交信息是**中文一行**，说清「做了什么 + 为什么」，必要时带 ADR 号：
  ```
  ADR-054：外观选择存在窗口自己的文件里
  白名单的搜索、工具筛选与分页：源里唯一会翻页的那张表
  ```
  不 `push`、不 `--amend`；只提交本次涉及的文件（必要时 `git commit -- <paths>`）。
- 不提交：`target/`、`audit.jsonl`、`.workbuddy/`（走查截图的草稿）、临时探针。
- 新 crate 要登记到根 `Cargo.toml` 的 `[workspace] members`，否则 `cargo test -p <crate>` 会拒跑
  「有 dev-dependency 却不是成员」的包。`usage-rs` 自带 `[workspace]` 表，故意不在这棵树里
  （pyo3 不该进二进制的依赖）；`crates/pycompat` 被 `dao-rs` 用路径依赖引用，所以自动是成员。
  新依赖先看是否已在依赖树里（同版本不会多编译一次）。

## 快速校验

```powershell
cargo build                      # 根 package（GUI 二进制）
cargo test                       # 只跑根 package：界面逻辑 + 各页 fixture 比对
cargo test --workspace           # 加上 dao-rs / cron-rs / skill-rs / policy-rs / pycompat
cargo test -p dao-rs             # 只跑某一层；dao-rs 有若干用例要读真实库，库不在会跳过
cargo test --manifest-path usage-rs/Cargo.toml   # pyo3 那一份证据，自带 workspace
python tools/shot.py "ngy agent" shots/x.png --scale 0.62
python tools/shot.py "ngy agent" shots/x.png --probe X,Y --pixel X,Y
powershell -ExecutionPolicy Bypass -File tools/package.ps1   # release + dist zip（ADR-283）
powershell -ExecutionPolicy Bypass -File tools/release_smoke.ps1   # 发布前冒烟：清单 + zip + 便携版 / 安装版自动更新（签名发布再验 WinVerifyTrust + NGY_UPDATE_SIGNER）+ 六语安装 / 覆盖升级 / 跨版本升级 / 卸载（ADR-302/303/304/305/314）
powershell -ExecutionPolicy Bypass -File tools/check.ps1     # 本地质量门：check + clippy -D warnings + test + build（ADR-286）
```

- 跑 `cargo build` / `cargo test` 前先关掉正在运行的窗口，否则目标 exe 被占用、链接失败。
- 界面验收 = 实拍，不是读源码：`--resize` 看窄窗（最小 1009×600）、`--probe` 验悬停是真的、
  `--pixel` 取色算对比度、`--from-shot` 啃从缩放截图读来的坐标。
- 环境变量可把一次走查钉死：`NGY_DB`（库路径）、`NGY_UI`（外观文件）、`NGY_LANG`（语言）。

## 环境说明

- Windows + MSVC，stable **1.100.1**；不设 `rust-toolchain.toml`，仓库里也不放
  `.cargo/config.toml`（ADR-013）——镜像只在命令行或环境变量里用，别把镜像偏好固化进项目。
- 原 Python 仓 `E:\projects\ngy-py-agent`，解释器 `./.venv/Scripts/python.exe`；只有生成器需要它。
- JS 证据链用 node，fnm 管理：`fnm use v26.8.1`（部分生成器还要 esbuild 打包 `.jsx`）。
- 应用数据：库默认在同级 `<原repo>/monitor_tasks.db`（同级 `ngy-py-agent` 目录存在时），否则落到
  `%LOCALAPPDATA%\ngy-rust-agent\monitor_tasks.db`；exe 同目录有 `monitor_tasks.db` 或
  `portable.txt` 标记时进便携模式，库、`backups/`、`.env`、`ui.json` / `composer.json` /
  `attachments/`、技能、检查点、保险柜与分词器缓存都跟着 exe 走（ADR-290 / ADR-292）；
  `NGY_DB` 覆盖，**别直接写**；窗口自己的偏好（外观）默认在
  `%APPDATA%\ngy-rust-agent\ui.json`（`NGY_UI` 覆盖，ADR-054）；DeepSeek tokenizer 缓存默认
  回退到 `%LOCALAPPDATA%\ngy-rust-agent\data\ds-tokenizer`（ADR-287）。
- 窗口 1280×800，标题 `ngy agent`，最小 1009×600（977 + 两侧窄留白）。
