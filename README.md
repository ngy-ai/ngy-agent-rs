# NGY Agent（Rust 原生桌面版）

纯 Rust + `gpui-kit` 的 NGY Agent 桌面应用，替代原 `ngy-py-agent` 的 FastAPI Web Admin：
同一份 SQLite 数据库、同样的工具与运行期能力，但不监听 HTTP、不启动 Python 服务。
原 Python 仓只作行为参照；除 `code_interpreter` 工具会按需启动系统 Python 子进程外，
应用本身不依赖 Python 运行时。

## 快速开始

需要 Windows + MSVC 与 Rust stable（1.100.1）。

```powershell
cargo build
.\target\debug\ngy-rust-agent.exe
```

第一次启动会打开（或新建）数据库、先做一次 `VACUUM INTO` 备份，再建表 / 迁移旧库；
空库会自动写入默认会话与内置 `build` / `ask` / `plan` 智能体，不需要先跑 Python 端。

测试与静态检查：

```powershell
cargo test --workspace
cargo check --workspace --all-targets
```

一条命令跑完 `cargo fmt --all -- --check`、`cargo check --workspace --all-targets`、
`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 与 `cargo build`：

```powershell
powershell -ExecutionPolicy Bypass -File tools\check.ps1
```

## 持续集成

GitHub Actions 工作流 `.github\workflows\ci.yml`（ADR-320）在 push 到 `main`、Pull Request 和手动
`workflow_dispatch` 时运行两个 `windows-latest` job：

- `Quality gate`：固定 Rust 1.100.1，跑 `tools\check.ps1`（fmt / check / clippy `-D warnings` /
  test / build）。
- `Signed release smoke`：先确认 runner 上有 Inno Setup 7（没有就下载官方 7.1.1 并校验
  SHA-256 后静默安装；runner 自带的 Inno Setup 6 缺少中文语言包），把找到的 `ISCC.exe`
  写入 `NGY_ISCC`（避免 `package.ps1` 先命中 PATH 里的 Inno 6），再跑完整的
  `tools\self_sign_smoke.ps1`（临时自签证书、签名打包、便携版与安装版自动更新、六语安装 / 升级 /
  卸载与签名拒绝用例）。

两个 job 都带 Cargo 缓存；工作流只有 `contents: read` 权限，不发布产物，也不上传 `dist\`。
`.gitattributes` 把 `*.sql` 固定为 LF，避免 Windows checkout 的 `core.autocrlf=true` 改写
`dao-rs\fixtures\overview.sql` 里字符串的换行。

## 数据与配置

- **数据库**：按以下顺序选择，`NGY_DB` 指定路径时最优先：
  1. **便携模式**：`ngy-rust-agent.exe` 同目录有 `monitor_tasks.db`，或放着
     `portable.txt` 标记文件，就用 exe 旁的 `monitor_tasks.db`。发布 zip 自带
     `portable.txt`，解压到任意可写目录即可使用，数据库、`backups/`、`.env`、
     `ui.json` / `composer.json` / `attachments/`、技能、检查点、保险柜与
     `data/ds-tokenizer` 都随目录走；删掉 `portable.txt` 则回到第 3 步的用户数据目录。
  2. 仓库同级的 `..\ngy-py-agent\` 目录存在时，继续用它下面的 `monitor_tasks.db`
     （兼容原 Python 端已有数据）。
  3. 当前用户的数据目录：`%LOCALAPPDATA%\ngy-rust-agent\monitor_tasks.db`（其他平台为
     `$XDG_DATA_HOME/ngy-rust-agent` 或 `~/.local/share/ngy-rust-agent`）。
- **备份**：每次启动先 `VACUUM INTO` 到库文件同目录的 `backups/`，文件名带时间戳；
  备份失败不拦写，只在界面提示。
- **DeepSeek 分词器缓存**：`DEEPSEEK_TOKENIZER_PATH` 指定目录时优先；否则同级
  `..\ngy-py-agent\` 存在就共用它的 `data\ds-tokenizer`（与源一致），没有就落到
  `%LOCALAPPDATA%\ngy-rust-agent\data\ds-tokenizer`；便携模式下固定在
  `<exe>\data\ds-tokenizer`。首次使用从 HuggingFace 下载
  `tokenizer.json`；`DEEPSEEK_TOKENIZER_OFFLINE=1` 时只用本地文件，缺失则退回字节估算。
- **`.env`**：与数据库同目录的 `.env` 在启动时加载（不覆盖已有环境变量）。
- **界面偏好**：`%APPDATA%\ngy-rust-agent\ui.json`（主题、语言、版本控制默认视图等），
  `NGY_UI` 可覆盖路径；便携模式下放在 exe 旁（`composer.json` 与 `attachments\`
  同目录）。
- **语言**：`NGY_LANG`（`zh-CN` / `zh-TW` / `en` / `fr` / `de` / `ru`）盖过界面里的选择。

常用环境变量：

| 变量 | 作用 |
|---|---|
| `NGY_DB` | 数据库路径 |
| `NGY_UI` | 界面偏好文件路径 |
| `NGY_LANG` | 界面语言 |
| `PERMISSION_MODE` | 权限模式：`ask` / `auto_approve` / `deny_all` |
| `WEB_SEARCH_PROVIDER` / `WEB_SEARCH_API_KEY` / `WEB_SEARCH_BASE_URL` | 搜索后端 |
| `WEB_FETCH_PROVIDER` / `WEB_FETCH_API_KEY` / `WEB_FETCH_BASE_URL` | 网页抓取后端 |
| `SKILLS_ROOT` | 技能根目录 |
| `VAULT_SECRETS_PATH` | 保险柜文件路径 |
| `DEEPSEEK_TOKENIZER_PATH` / `DEEPSEEK_TOKENIZER_OFFLINE` | DeepSeek 分词器位置 / 离线模式 |
| `CODE_INTERPRETER_PYTHON` | `code_interpreter` 使用的 Python 解释器 |
| `CUA_DRIVER_BIN` | 桌面控制工具 `cua-driver` 可执行文件 |
| `NGY_UPDATE_URL` | 更新清单 `latest.json` 的地址（http(s) 或本地路径）；不设则不检查更新 |
| `NGY_UPDATE_SIGNER` | 应用侧固定的更新签名证书指纹（40 位 SHA-1）；设了它，清单必须带相同的 `signer`，否则拒绝更新 |
| `NGY_UPDATE_PUBLIC_KEY` | 应用侧固定的清单 Ed25519 公钥（64 位十六进制）；设了它，清单必须带有效的 `signature`，否则拒绝更新 |
| `NGY_UPDATE_AUTO` | 走查钩子：`1` 时自动走完更新条的「下载并安装」→「重启并安装」（`tools\release_smoke.ps1` 端到端冒烟用） |

## 打包发布

日常发版直接跑一键脚本（ADR-319）：

```powershell
powershell -ExecutionPolicy Bypass -File tools\release.ps1
```

它依次做版本一致性检查（`Cargo.toml`、`Cargo.lock` 与 `tools\installer.iss` 的默认 `AppVersion`
必须一致且为 `MAJOR.MINOR.PATCH`）、质量门 `tools\check.ps1`（fmt / check / clippy `-D warnings` /
test / build）、`tools\package.ps1` 与 `tools\release_smoke.ps1`；`-NoInstaller`、`-Notes`、`-Dist`
原样透传。签名仍由 `NGY_SIGN_CERT` 决定：设了就构建签名包并在冒烟里验证签名更新，没设就做未签名
发布。发布前先关掉正在运行的窗口。

也可以单跑打包脚本：

```powershell
powershell -ExecutionPolicy Bypass -File tools\package.ps1
```

产出 `dist\ngy-agent-<version>-windows-x64.zip`（`ngy-rust-agent.exe` + 本 README +
`portable.txt` 便携标记：数据库、备份、`.env`、界面偏好、技能与分词器缓存都落在
exe 同目录）。release 构建嵌入了应用图标（`assets/icon.ico`）、Windows 版本资源与以体积为优先的
profile（`Cargo.toml` 的 `[profile.release]`：`opt-level = "s"` + thin LTO + 去符号，exe 约 99 MiB、
zip 约 24 MiB，ADR-338）。图标由 `tools/gen_icon.py` 从原
`web-admin/public/favicon.svg` 的几何重绘生成，只有重新生成图标时才需要 Pillow + numpy。
`-Dist <目录>` 可把 zip / setup.exe / `latest.json` 写到另一个目录（默认 `dist\`）。

装了 [Inno Setup](https://jrsoftware.org/isinfo.php) 7 时，同一条命令还会用
`tools\installer.iss` 编出 `dist\ngy-agent-<version>-windows-x64-setup.exe`：

- 默认按当前用户装到 `%LOCALAPPDATA%\Programs\ngy agent`（向导里可改「所有用户」），
  带开始菜单快捷方式、可选桌面快捷方式与卸载项；覆盖安装同一 `AppId` 即升级。
- 安装版**不带** `portable.txt`：数据库、备份、`.env`、界面偏好、附件、技能与分词器缓存
  落在 `%LOCALAPPDATA%\ngy-rust-agent` / `%APPDATA%\ngy-rust-agent`；卸载只删程序文件与
  快捷方式，不删这些用户数据。
- 安装器界面提供与应用相同的六种语言：English / 简体中文 / 繁體中文 / Français / Deutsch /
  Русский。按系统 UI 语言自动选择（英文排第一作未匹配回退），六种都不匹配时才弹出选择框；
  静默安装可用 `/LANG=en|zh_CN|zh_TW|fr|de|ru` 指定。
- `ISCC.exe` 不在 PATH 时，设 `NGY_ISCC` 指向它；找不到就只跳过安装器并打印提示，
  也可以加 `-NoInstaller` 显式跳过。
- 可选 Authenticode 签名（ADR-307）：设 `NGY_SIGN_CERT` 为代码签名证书的 SHA-1 指纹
  （`CurrentUser\My` 或 `LocalMachine\My`）或 `.pfx` 路径，PFX 有密码时设 `NGY_SIGN_PASS`；
  `signtool.exe` 依次从 `NGY_SIGNTOOL`、PATH、Windows Kits 目录查找。默认用
  `http://timestamp.digicert.com` 做 RFC 3161 时间戳（`NGY_SIGN_TIMESTAMP` 可换地址，`none`
  关闭）。先签 exe 再打 zip、编完 setup 后再签，最后才写 `latest.json` 的摘要；签名时清单还会带上
  `signer`（证书 SHA-1 指纹，供自动更新核对签名者）。不设 `NGY_SIGN_CERT` 时照旧跳过并打印提示。
  签名发布后跑 `release_smoke.ps1`（证书在证书存储里，或用 `NGY_SIGN_CERT` 指定）还会用同一证书
  重签合成的下一版本 exe / setup，走通 `WinVerifyTrust` 与 `NGY_UPDATE_SIGNER` 的正向和拒绝路径
  （ADR-314）。
- 可选清单签名（ADR-335）：设 `NGY_UPDATE_SIGN_KEY` 为 Ed25519 私钥文件路径（先用
  `target\release\update-sign.exe keygen <文件>` 生成，或任意 PKCS#8 Ed25519 私钥），打包脚本会在
  写完 `latest.json` 后追加 `signature` 字段（对整个清单的规范 JSON 签名，签名覆盖版本、说明、
  `signer` 与各产物的地址 / SHA-256 / 大小），并打印对应的公钥（64 位十六进制），把它填进
  应用侧的 `NGY_UPDATE_PUBLIC_KEY` 即可固定。不设 `NGY_UPDATE_SIGN_KEY` 时清单保持未签名。
- 没有正式证书时，可以一键验证整条签名链路（ADR-316）：

  ```powershell
  powershell -ExecutionPolicy Bypass -File tools\self_sign_smoke.ps1
  ```

  脚本会临时创建一张自签代码签名证书和一把 Ed25519 清单密钥，用 `package.ps1 -Dist <临时目录>`
  把签名发布包打到临时目录，再对这份临时产物跑 `release_smoke.ps1`（含签名更新与
  `NGY_UPDATE_SIGNER` 段、Ed25519 清单签名与拒绝段），最后删除证书、密钥与临时目录；真实 `dist\`
  与已有的 `NGY_SIGN_CERT` / `NGY_UPDATE_SIGN_KEY` 等环境变量不受影响。
  加 `-NoInstaller` 可跳过安装器段。

发布前可跑一条冒烟脚本核对 `dist\` 产物（约 1.5 分钟）：

```powershell
powershell -ExecutionPolicy Bypass -File tools\release_smoke.ps1
```

它校验 `latest.json` 的版本 / 大小 / SHA-256 与可选的 `signer` 指纹、便携 zip 的文件集与 exe 版本资源、
安装器声明的六种语言（若产物带 Authenticode 签名，还核对清单 `signer`、zip 内 exe 与安装器的签名者一致；
未签名则报告 `ok unsigned release` 且清单不得带 `signer`）；随后用合成的下一版本便携 zip 跑一次**便携版自动更新**：把当前 exe 尾部追加标记字节
（哈希改变、仍是可运行的 PE）并改动 README 以证明它被刷新，经 `NGY_UPDATE_AUTO=1` 启动临时
便携副本，核对 zip 下载校验到 `<便携目录>\updates`、exe 被换下、`README.md` 更新为合成版本、
`.old` 在新实例启动时清理、`portable.txt` / `monitor_tasks.db` 仍留在 exe 旁、进程重启后不循环。
若产物带 `signer` 且本机有对应证书，再跑签名段：用同一证书重签合成的下一版本 exe（清单带 `signer`），
验证正确 `NGY_UPDATE_SIGNER` 经 `WinVerifyTrust` 完成更新，而错 pin、清单缺 `signer`、未签名产物都被
拒绝且不换 exe；安装版自动更新的合成 setup 同样重签并带 `signer`，正向升级后再分别用错误 pin、
缺 `signer` 的清单和未签名安装包启动安装版：前两种在检查阶段拒绝、不下载，未签名包在下载校验后
被拒绝，三种都不退出、不升级、不启动安装助手（ADR-317 / ADR-318）。脚本失败时也会停掉临时目录下
的进程与更新助手，并重试删除临时目录（重试期间再次停止，防止失败路径被更新助手重新拉起）。安装器部分
再对六种 `/LANG=` 逐一静默安装（卸载键里的 `Inno Setup: Language` 必须等于请求语言，开始菜单
快捷方式必须指向临时安装的 exe）、对 `en` 做一次不带 `/DIR` 的覆盖安装（验证沿用上次目录 /
语言且只有一个卸载项），最后逐一静默卸载并确认安装目录、卸载键与快捷方式清空。随后（找得到
`ISCC.exe` 时）用同一份 `tools\installer.iss` 临时编一个下一版本（如 `0.1.0` → `0.1.1`）的
安装器，做一次跨版本升级：按自动更新助手的实参 `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`
覆盖升级，核对 `DisplayVersion`、目录 / 语言沿用与单一卸载项。再装一份当前版本，用
`NGY_UPDATE_AUTO=1` 启动并把 `NGY_UPDATE_URL` 指向这个下一版本的本地清单，走一遍真实自动更新：
下载校验到临时 `LOCALAPPDATA\ngy-rust-agent\updates`、助手调真实 Inno 安装器原地升级、旧进程
退出后新进程自动重启（下载校验通过后把清单版本改回当前版本，避免合成的下一版安装器反复触发
更新）。`-NoInstaller` 跳过安装器相关部分（便携版自动更新仍会跑）；`-Dist <目录>` 可指向复制
出来的另一份 dist。脚本要求本机没有正在运行的 `ngy-rust-agent`，安装器部分还要求没有已安装的
`ngy agent` 或残留的 `ngy agent.lnk` 开始菜单快捷方式；所有安装与便携副本都落在唯一临时目录，
不碰真实库与用户数据目录（安装会临时建出开始菜单快捷方式，卸载时随之删除）。

## 自动更新

打包脚本会在 `dist\latest.json` 写出更新清单（版本、说明、可选的证书指纹 `signer`，以及 zip / setup.exe 的
相对地址、SHA-256 与大小；`-Notes "..."` 可带一句更新说明）。把整个 `dist\` 放到
任意静态文件服务或共享目录，再把 `NGY_UPDATE_URL` 指向 `latest.json`（环境变量，或
与数据库同目录的 `.env`）即可：

- 启动时自动检查一次；侧栏脚部的版本号旁有「检查更新」可手动重查。外观与语言页的「更新」区可关掉
  启动检查（`ui.json` 的 `updateCheck`），关掉后只保留手动入口。
- 发现新版本后正文顶部出现更新条：**下载并安装** → 后台下载并按清单校验 SHA-256 →
  **重启并安装**。清单 `notes` 非空时更新条还有「查看更新说明」，打开只读模态层看完整更新日志
  （更新条本身仍只显示第一行摘要）。
- 清单带 `signer`（打包时设了 `NGY_SIGN_CERT`）时，下载后会先核对产物的 Authenticode 签名者：
  安装版核对 `setup.exe`，便携版核对 zip 里的 `ngy-rust-agent.exe`；签名无效或指纹不符就拒绝安装并
  显示原因。未设 `signer` 的清单按原行为只校验 SHA-256。
- 还可以在应用侧固定期望的证书指纹：设 `NGY_UPDATE_SIGNER`（环境变量，或与数据库同目录的 `.env`）
  为 40 位 SHA-1 指纹后，清单必须带相同的 `signer`；清单缺 `signer`、指纹不符或 pin 格式不对都会在
  检查阶段直接拒绝并在更新条显示原因，不会开始下载。这样即使清单被篡改、`signer` 被删掉，也换不了证书。
- 要防「清单本身被整体替换」，给清单加 Ed25519 签名（ADR-335）：打包时设 `NGY_UPDATE_SIGN_KEY`
  （私钥文件），`latest.json` 会多出 `signature` 字段，签名覆盖除 `signature` 外的全部字段
  （版本、说明、`signer`、各产物地址 / SHA-256 / 大小；规范 JSON：键递归排序、无多余空白，
  所以只改格式或调换键顺序不影响验签，改任何值都会失效）。应用侧设 `NGY_UPDATE_PUBLIC_KEY`
  （64 位十六进制公钥，环境变量或 `.env`）后，清单缺 `signature`、签名格式不对、被篡改或不是这把
  钥匙签的，都会在检查阶段直接拒绝并在更新条显示原因，不会开始下载。两者可与 `NGY_UPDATE_SIGNER`
  同时使用。
- 安装版（没有 `portable.txt`）把下载好的 `setup.exe` 交给等待本进程退出的助手脚本，
  用 `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART` 静默升级（沿用上次的安装目录与权限模式），
  装完自动重新启动应用。
- 便携版下载 zip，取出其中的 `ngy-rust-agent.exe` 与正在运行的 exe 换位（旧文件先改名
  为 `ngy-rust-agent.exe.old`，新实例启动时清理），同时用包里的 `README.md` 刷新说明文件；
  `portable.txt` 与数据库等用户数据保持不动，随后重新启动应用。
- 校验失败或清单不合法时不安装，更新条显示原因并可重试；应用与安装器默认未签名，设
  `NGY_SIGN_CERT` 可让打包脚本签名（见「打包发布」）。

## 开发文档

| 文件 | 内容 |
|---|---|
| `AGENTS.md` | 怎么做：目录职责、证据与移植规则、界面与提交约定 |
| `DECISIONS.md` | ADR 约定与索引：编号规则、新 ADR 落点与全部 ADR 的标题 / 状态 / 日期 |
| `docs/adr/` | 为什么：从 ADR-001 起的全部架构与行为决定，一条一个文件（只追加） |
| `MAP.md` | 单元进度与验证证据 |
| `GLOSSARY.md` | 术语与命名硬约束 |

界面走查用 `tools/shot.py`（Windows 截图 / 点击 / 取色，不依赖 Pillow）：

```powershell
python tools/shot.py "ngy agent" shots\x.png --scale 0.62
```

走查与生成器一律在数据库**副本**上做（`NGY_DB` 指过去），不要直接写真实库。
