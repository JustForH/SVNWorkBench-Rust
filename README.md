# SVNWorkBench（Rust / CPUI）

将 Python/Tkinter 的 [SVNWorkBench](https://github.com/JustForH/SVNWorkBench) 迁移为仅 Linux 的 Rust 桌面应用：界面使用 [CPUI](https://github.com/DEEIX-AI/cpui) 0.3.0（Winit + 软件渲染，X11 与 Wayland），**v0.7.0 起采用四套内置明暗主题令牌与圆角卡片式布局**（窗框 + 侧栏卡片 + 主内容卡片），并继续深化 TortoiseSVN 核心工作流。

> **当前版本：v0.9.1。** 在 v0.9.0 弹窗宽度分级、检出内容图标与整体字号提升基础上：检出/更新内容树的复选框改为 20px 自绘方框（28px 命中区、悬停高亮），不再使用偏小的字符复选框。
>
> 文档：[v0.9.0 界面报告](docs/v0.9-report.md) · [v0.8.0 变更](docs/v0.8-report.md) · [界面重构报告](docs/redesign-report.md) · [阶段 0 技术选型](docs/stage-0-tech-selection.md) · [阶段 1](docs/stage-1-report.md) · [阶段 2](docs/stage-2-report.md) · [阶段 3](docs/stage-3-report.md) · [阶段 4](docs/stage-4-report.md) · [阶段 5](docs/stage-5-report.md) · [阶段 6](docs/stage-6-report.md) · [343 项测试迁移映射](docs/test-mapping.md)

## 已实现

### v0.9.1：检出窗口复选框放大

- 检出/更新内容树的自绘复选框：20px 圆角方框（勾选为强调色底 + 白色对勾，未勾选为细边框）+ 28px 点击热区，悬停高亮；支持主题明暗与选中行底色，点击逻辑与 `☑/☐` 无障碍名称保持不变。提示文案更新为「点复选框或展开箭头」。
- 更新截图 `docs/images/v09-checkout-dialog.png`，并在真实仓库 UI 测试中新增复选框命中区宽度断言（≥ 26px）。

### v0.9.0：弹窗宽度分级、检出内容图标与整体字号提升

- **弹窗宽度统一检查**：本地补丁 `vendor/cpui` 为 `Dialog` 增加 `Dialog::w(width)`（未调用保持 512px）。按内容分级放大全部模态弹窗：差异对比 920、查看内容/提交历史 880、检出/更新/凭据 780、分支标签 680、命令面板/解决冲突/切换重定位 640、工作副本设置/确认框 620、认证证书 580、更新到版本/清理/对比方式 560；同步调整列表高度与弹窗标题字号。
- **检出内容图标**：检出/更新内容树每行显示文件夹（折叠/展开）或按扩展名映射的文件类型图标（`icons::checkout_row_icon`）。
- **整体字号提升**：正文 13.5→15px、小号 12→13px、标题 16→18px、大标题 21→23px；控件与行高同步增大；自绘侧栏/改动列表/顶栏/状态栏字号与行高上调；仓库浏览日期列等元数据列加宽不再截断。
- **截图**：更新 `redesign-light-workspace.png`、`redesign-light-repo.png`、`redesign-dark-workspace.png`、`redesign-command-palette.png`、`redesign-log-dialog.png`、`v08-quick-check.png`；新增 `v09-cat-dialog.png`、`v09-diff-dialog.png`、`v09-checkout-dialog.png`。

### v0.8.0：无日志文件、运行日志自动开合与快速勾选

- **彻底移除日志文件**：`svnwb-svn` 的 Hub/Runner 不再创建或写入任何日志文件，`Event::Done` 不再携带 `log_path`，`HubOptions` 移除 `log_dir`；`svnwb-core::paths` 与 `svnwb-config::AppPaths` 移除日志目录；移除 `SVNWB_LOG_DIR` 环境变量、运行日志面板的「日志文件」按钮和「更多操作 → 日志文件位置」。日志仍通过 `Event::Log` 内存事件实时显示在运行日志面板（最多保留 2000 行，可用「清空显示」清除），不落盘。
- **运行日志自动展开/折叠**：任何真实 SVN 命令（含启动反查、刷新、更新、提交、检出、导出、日志、差异、清理、切换、分支等及链式 status 刷新）启动时自动展开运行日志栏；整条任务链全部完成后自动折叠。若执行前用户已手动展开运行日志栏，则任务结束后保持展开不自动折叠；手动开合后以用户操作为准。仓库浏览页底部也保留同一运行日志栏。
- **快速勾选**：工作副本页头新增「快速勾选」菜单：全部勾选、全部取消、反选，并按当前列表实际存在的状态动态列出「勾选修改（n 项）」「勾选未版本控制（n 项）」等；只改勾选不改高亮选区，状态栏显示数量反馈。
- 面板提示文案更新为「执行 SVN 命令时自动展开，完成后自动折叠」；「清空显示」提示不再提及日志文件。

### v0.8.1：切换工作副本刷新与品牌字样清理

- 修复“工作副本与仓库”设置：更改工作副本路径且未手动改 SVN 地址时，自动清空旧地址并由新工作副本反查；侧栏左上角仓库/工作副本名称、顶栏摘要 pill、右上角仓库输入框、配置与仓库浏览缓存同步更新。
- 仓库浏览页打开状态下切换工作副本：重建浏览列表并加载新仓库根目录；旧仓库缓存与最近跳转状态清理，不残留旧仓库内容。
- 源码、界面、桌面文件、README 与当前报告移除外部参考项目品牌字样（UI 底部改为「极简主题 · 简洁工作台」）。

### v0.8.2：仓库浏览地址解码显示

- 仓库浏览地址栏：进入中文/含空格子目录后显示解码后的可读 URL；补全/转到手工粘贴的 `%XX` 编码地址后地址栏也解码显示，实际 SVN 读取仍正常执行。
- 检出/更新对话框、查看内容弹窗中展示的节点地址同样显示解码文本；复制地址保持解码。
- 新增真实仓库 UI 测试 `repo_browser_address_bar_decodes_percent_encoded_paths`。

### v0.7.0：内置主题、界面重构与 TortoiseSVN 工作流深化

- **主题**：内置四套配色原始令牌（晴昼 / 宣纸 / 夜航 / 远山）：窗框 `frame`、卡片 `card`、浮层 `popup`、细边框、强调色与语义状态色；旧配置中的旧主题名自动迁移（如 `晴空`→`晴昼`、`深空`→`夜航`、`暖阳`→`宣纸`、`暗金`→`远山`）。JSON 自定义主题仍保留（8 个基础色键按统一主题规则派生）。
- **界面重构**：顶栏（品牌标识、仓库摘要 pill、图标化刷新/命令面板/主题/账号/更多操作）＋左侧圆角侧栏卡片（仓库标识、导航、快速操作、证书信任）＋主内容圆角卡片；改动列表带状态图标/文件图标与柔和选中态；提交说明与提交按钮整合为底部输入条；仓库浏览采用目录树 + 文件列表双卡片，目录/文件图标按类型映射；运行日志折叠条与状态栏轻量化。
- **图标体系**：`crates/svnwb-app/src/icons.rs` 统一映射文件类型（代码/图片/归档/配置/Markdown/文本/二进制/字体/音视频等）、SVN 状态（修改/新增/删除/冲突/未版本控制/忽略等）和主题明暗图标；所有按钮、菜单项、树/列表行、差异行、日志和状态栏均接入图标。
- **统一入口与命令面板**：顶栏「更多操作」收纳更新到版本、切换/重定位、创建分支/标签、工作副本设置、清理、解决冲突、证书信任、日志开关/文件位置；`Ctrl+K` 或搜索按钮打开命令面板，可筛选并执行全部主要操作。
- **TortoiseSVN 工作流新增**：
  - **更新到版本**（`svn update --accept postpone -r REV --depth …`，支持 HEAD/版本号与四种深度）；
  - **清理工作副本**（`svn cleanup [--vacuum-pristines]`）；
  - **解决冲突**（`svn resolve --accept working/base/mine-full/theirs-full/merged -- …`）；
  - **切换 / 重定位**（`svn switch --accept postpone` / `svn relocate`）；
  - **创建分支 / 标签**（仓库内 URL 复制 `svn copy --parents … -m`，可创建后自动切换）；
  - **提交历史**中的“撤销此版本改动”（反向合并 `svn merge -c -N`，确认后执行）与“更新到该版本”；
  - **工作副本与仓库设置**对话框（浏览/填写工作副本路径与 SVN 地址，校验后保存并刷新）。
- **截图**：`docs/images/redesign-light-workspace.png`、`redesign-light-repo.png`、`redesign-log-dialog.png`、`redesign-command-palette.png`、`redesign-dark-workspace.png`（均已按 v0.9.0 界面重新采集）。

### 阶段 6：凭据管理、343 项映射与打包

- “账号管理”→“SVN 登录凭据”窗口内模态框：列出 `~/.subversion/auth/svn.simple`（`SVNWB_SUBVERSION_DIR` 可覆盖）缓存的用户名/凭据名称/文件名；选中后“删除所选…”弹出危险确认框并展示凭据名称，确认删除文件并立即刷新列表，取消不删；窗口内错误/剩余数量提示。
- 检出/更新选择框补齐“全部勾选 / 全部取消 / 反选”与勾选计数。
- `docs/test-mapping.md`：将原 7 个 Python 回归脚本的 **343 项**断言逐条编号映射（`auto` 180 / `partial` 112 / `manual` 0 / `adapted` 51），每条注明 Rust 测试或实现落点与差异。
- 打包：`scripts/build-deb.sh`（`.deb`）与 `scripts/build-appimage.sh`（AppImage；无 appimagetool 时下载 AppImageKit continuous 到 `target/tools/`）；`assets/svnworkbench.svg`、`assets/svnworkbench.desktop`、`NOTICE`；CI 新增 x64/ARM64 `package` job 上传产物。
- 本机已生成并冒烟：`dist/svnworkbench_0.9.1-1_amd64.deb`、`dist/SVNWorkBench-0.9.1-x86_64.AppImage`。
- 截图：`docs/images/stage6-credentials.png`。

### 阶段 5：提交历史、内置差异视图与 meld 对比

- 提交历史弹窗：`svn log --xml -v -l N -r HEAD:1`（条数可改 1..2000、刷新）、版本列表（修订/作者/时间/说明首行，最新在前）、完整提交说明、改动文件列表；入口覆盖工作副本页“显示日志”、改动列表右键“查看提交历史”、仓库浏览器右键“查看提交记录”。
- 内置差异视图：新增/删除行数与变更块统计、虚拟化等宽彩色差异行（`+` 绿 / `-` 红 / `@@` 蓝）、2 万行截断提示、复制全部、Esc/关闭。
- 整版本对比（`svn diff --internal-diff -c N`，始终内置）与单文件对比（按仓库地址，避免本地节点缺失报错）。
- meld 对比：`svn cat -r N-1@N-1` / `-r N@N` 导出两版原始内容到临时文件（缺失侧写空文件），后台启动 meld；改动列表新增/未版本控制文件走内置 `+` 行差异或“左空文件”meld；对比方式 `ask` / `meld` / `builtin` 与“记住我的选择”持久化。
- 截图：`docs/images/stage5-diff.png`。

### 阶段 4：仓库浏览器、检出/更新与查看内容

- 仓库浏览页（主窗口内切换）：地址栏 + 转到 + 最近地址下拉（成功转到才记录，最多 10 条，可清除）、刷新、返回工作台；左侧懒加载目录树，右侧六列条目列表（名称/后缀/版本/作者/大小/日期）。
- 仓库集合根：`svn list` 识别为集合根时回退 HTTP(S) 网页索引（curl，2 MiB/30 秒上限，复用同源缓存凭据，支持信任证书）；集合根禁止检出/导出/查看记录。
- 操作条与右键菜单：检出到…、导出到…（目标存在时确认 `--force`）、查看内容、刷新节点、复制解码后地址、查看提交记录（阶段 5 接入提交历史弹窗）。
- 检出/更新选择框：文件级勾选、懒加载展开、排除/恢复清单、同源工作副本读取 `svn status -v --xml` 初始化勾选、异源/文件占用/非空非工作副本校验；逐层 `set-depth`（exclude/immediates/infinity）检出与增量更新。
- 查看内容：`svn cat` 原始字节 → 编码自动识别 + 手动编码切换、二进制提示、2 万行截断、只读等宽文本。
- 截图：`docs/images/stage4-browser.png`。

### 阶段 3：真实工作副本页

- 启动首帧后自动 `svn info` 反查地址再 `svn status --xml --no-ignore` 刷新列表；失效配置路径自动清理并回写；支持命令行传入工作副本目录（先清空地址再反查）。
- 真实添加 / 提交 / 还原 / 删除 / 更新，全部只操作勾选条目：确认框（清单限高可滚动、提交说明、整棵还原警告、危险删除按钮）、空勾选/空说明拦截、提交成功清空说明并常驻结果、还原按状态分 `--depth=empty` 与 `--depth=infinity` 两批、删除 `--force`。
- 认证/证书窗口内模态弹窗：用户名/密码（`PasswordInput`、可显示）、记住密码、记住证书信任；密码打码不写日志，取消/关闭会终止等待。
- 后台事件轮询（50ms，空闲不重绘）、可取消任务、实时运行日志（内存事件，不落盘；v0.8.0 起执行 SVN 命令自动展开、完成后自动折叠）、状态栏常驻结果。
- 真实工作流截图见下方 `docs/images/stage3-real.png`。

### 阶段 2：核心 SVN 层与配置

- `svnwb-core`：`status/info/log/list` XML 解析、仓库集合根索引解析、排除规则与顶层化算法、提交版本号中英文解析、UTF-8/GB18030/Big5/Shift-JIS/EUC-KR/Latin-1 与 UTF-16/UTF-32 编码识别、差异正文按文件段解码、`cat` 展示截断、`svn.simple` 凭据解析与同源匹配、还原计划（单节点 vs 整棵子树）。
- `svnwb-config`：`_settings.json` 原子读写、旧版 `configs/_settings.json` 一次性迁移、字段规范化、自定义主题名保留、最近地址管理。
- `svnwb-svn`：类型化 `SvnOp`（info/status/update/add/revert/delete/commit/diff/cat/log/list/export）、统一装饰（`--non-interactive`、证书、凭据、记住密码的 `servers:global:store-plaintext-passwords=yes`）、密码打码、取消、认证/证书重试（最多 3 次，探测 `--trust-server-cert-failures` 并支持旧版 `--trust-server-cert`）、单任务 Hub（Busy 拒绝并发）、线程事件通道与运行日志落盘。
- 主界面：`_settings.json` 持久化主题、对比方式、信任证书选项，重启自动恢复；修复右键菜单跨帧保持；兼容 `SVNWB_THEME` 调试覆盖与启动参数工作副本目录。

### 阶段 1：骨架与 UI 基础

- CPUI 0.3.0 原生窗口（X11 实测 + KWin 虚拟 Wayland 实测），冷启动首帧（release、缓存已热）约 133–186 ms（X11）。
- 10 套内置皮肤 + JSON 自定义主题；运行时即时切换，不丢输入/选区/勾选（v0.7.0 起内置皮肤替换为四套内置主题，见上）。
- 基础控件：按钮、输入框、复选框、下拉菜单、窗口内模态确认框、目录选择、toast/状态栏、默认折叠日志。
- 自绘 `ChangeList`：虚拟列表、状态着色、独立勾选命中区、选择与勾选完全分离、Ctrl/Shift 多选、空格批量勾选、键盘导航、右键菜单。

### 截图

| 晴昼 · 工作副本 | 晴昼 · 仓库浏览 | 夜航 · 暗色 |
|---|---|---|
| ![晴昼工作副本](docs/images/redesign-light-workspace.png) | ![仓库浏览](docs/images/redesign-light-repo.png) | ![夜航](docs/images/redesign-dark-workspace.png) |

![命令面板（Ctrl+K）](docs/images/redesign-command-palette.png)

![提交历史弹窗](docs/images/redesign-log-dialog.png)

| 查看内容弹窗（880） | 差异对比弹窗（920） | 检出内容树（文件夹/文件图标） |
|---|---|---|
| ![查看内容](docs/images/v09-cat-dialog.png) | ![差异对比](docs/images/v09-diff-dialog.png) | ![检出内容](docs/images/v09-checkout-dialog.png) |

阶段 1 历史截图：

| 晴空（阶段 1 界面） | 樱雾（JSON 自定义） | 深海夜（JSON 暗色） |
|---|---|---|
| ![晴空](docs/images/stage1-clear.png) | ![樱雾](docs/images/stage1-sakura.png) | ![深海夜](docs/images/stage1-ocean.png) |

![阶段 2：配置持久化与右键菜单](docs/images/stage2-context.png)

![阶段 3：真实工作副本页（本地 file:// 仓库）](docs/images/stage3-real.png)

![阶段 4：仓库浏览器](docs/images/stage4-browser.png)

![阶段 5：内置差异视图（整版本对比）](docs/images/stage5-diff.png)

![阶段 6：SVN 登录凭据管理](docs/images/stage6-credentials.png)

## 运行

环境要求：Linux x86_64（或 ARM64）、glibc ≥ 2.28、X11 或 Wayland、Rust 1.100.1（`rust-toolchain.toml` 已固定；MSRV 1.89）；运行 SVN 功能需要系统 `svn` 命令行（测试还需 `svnadmin`）。

```bash
cargo run -p svnwb --bin svnworkbench
cargo build -p svnwb && ./target/debug/svnworkbench
./target/debug/svnworkbench /path/to/wc
```

| 变量 | 说明 |
|---|---|
| `SVNWB_CONFIG_DIR` | 覆盖配置目录（默认 `$XDG_CONFIG_HOME/SVNWorkBench` 或 `~/.config/SVNWorkBench`） |
| `SVNWB_LEGACY_SETTINGS` | 覆盖旧配置迁移源（默认可执行文件旁 `configs/_settings.json`） |
| `SVNWB_SUBVERSION_DIR` | 覆盖 `.subversion` 根目录（凭据缓存解析用） |
| `SVNWB_THEME` | 启动时临时指定主题名（调试/演示） |
| `SVNWB_TRACE_STARTUP` | 输出首帧/首次 update 耗时打点 |

## 打包

```bash
./scripts/build-deb.sh        # → dist/svnworkbench_<version>-1_<arch>.deb
./scripts/build-appimage.sh   # → dist/SVNWorkBench-<version>-<arch>.AppImage
```

- `.deb` 依赖系统 `svn`/`subversion`、glibc ≥ 2.28 与 X11/Wayland/fontconfig 运行库；安装后提供 `svnworkbench` 命令、应用菜单项（`svnworkbench.desktop`）与 hicolor 图标。
- AppImage 内含 `AppRun`、二进制、desktop、SVG/PNG 图标与许可文档；未内嵌 Subversion 客户端，仍调用系统 `svn`。若本机没有 `appimagetool`，脚本会把 AppImageKit continuous 工具下载到 `target/tools/` 并解包执行（不依赖 FUSE）。
- CI 的 `package` job 在 x64 与 arm64 上分别构建 `.deb` 与 AppImage 并作为 artifact 上传。

## 配置与自定义主题

配置保存在 `~/.config/SVNWorkBench/_settings.json`（尊重 `XDG_CONFIG_HOME`）：

```json
{
  "svn_url": "",
  "dst": "",
  "excludes": [],
  "trust_server_cert": false,
  "diff_tool": "ask",
  "theme": "晴昼",
  "recent_repo_urls": [],
  "migrated": true
}
```

自定义主题放进 `~/.config/SVNWorkBench/themes/*.json`（运行示例见 `examples/themes/`）：

```bash
mkdir -p ~/.config/SVNWorkBench/themes
cp examples/themes/*.json ~/.config/SVNWorkBench/themes/
```

内置主题：`晴昼`（默认浅色）、`宣纸`（暖色浅色）、`夜航`（默认暗色）、`远山`（柔和暗色）。旧版主题名在加载配置时自动迁移；`_settings.json` 中若仍写旧名也会按映射归一。

规则：8 个颜色键必填且为 `#RRGGBB`；`name` 不与内置主题重名、最长 32 字符；单文件 ≤ 64 KiB；明暗由 `panel` 亮度推断，派生结果遵循统一的卡片/选中/状态色层次。

## 测试与检查

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
```

当前 **172 项测试**：core 88、config 9、svn 单元 17、集合根 HTTP 集成 3、假 svn 集成 7、真实 `svn`/`svnadmin` 集成 9、app 单元 12、无窗口 UI 19（阶段 1 预览 8 + 阶段 6 凭据/快捷键 2 + 界面重构 6 + Tortoise 工作流 3）、真实工作流 UI 7、切换工作副本与解码地址 UI 2。真实 SVN 测试在缺少 `svn`/`svnadmin` 时会打印跳过；CI 已安装 `subversion`。

## 目录结构

```text
.
├── crates/
│   ├── svnwb-core/     纯逻辑：主题/JSON 主题、状态模型、改动列表状态机、XML/编码/URL/凭据/还原计划
│   ├── svnwb-config/   _settings.json、旧配置迁移、原子写入
│   ├── svnwb-svn/      SvnOp 参数与校验、Runner 执行/重试/日志、单任务 Hub、事件/结果类型
│   ├── svnwb-app/      CPUI 应用：内置主题/图标体系、侧栏+卡片外壳、工作副本/仓库/历史/差异/命令面板/弹窗
│   └── svnwb/          可执行入口（二进制名 svnworkbench）
├── assets/             SVG 图标与 desktop 元数据
├── scripts/            .deb / AppImage 打包脚本
├── dist/               打包脚本输出（.deb / .AppImage，已被 .gitignore 忽略）
├── docs/               各阶段报告、界面重构报告、v0.9 界面报告、测试迁移映射（343 项逐条）、截图
├── examples/themes/    JSON 自定义主题示例
├── vendor/cpui/        本地补丁的 CPUI 0.3.0（Dialog::w 宽度与标题字号，见 PATCHES.md）
├── NOTICE              MIT + 第三方许可声明
└── .github/workflows/  CI：x86_64 + ARM64 测试、X11/Wayland 冒烟、打包上传
```

## 路线图

- [x] 阶段 0：调研与决策（[报告](docs/stage-0-tech-selection.md)）
- [x] 阶段 1：骨架与 UI 基础（[报告](docs/stage-1-report.md)）
- [x] 阶段 2：核心 SVN 层与配置存储（[报告](docs/stage-2-report.md)）
- [x] 阶段 3：真实工作副本页（[报告](docs/stage-3-report.md)）
- [x] 阶段 4：仓库浏览器、检出/更新与查看内容（[报告](docs/stage-4-report.md)）
- [x] 阶段 5：差异与提交历史（[报告](docs/stage-5-report.md)）
- [x] 阶段 6：凭据管理、343 项映射与打包（[报告](docs/stage-6-report.md)）
- [x] v0.7.0：内置主题、图标体系、界面重构与 TortoiseSVN 工作流深化（[报告](docs/redesign-report.md)）
- [x] v0.8.0：无日志文件、运行日志自动开合与快速勾选（[报告](docs/v0.8-report.md)）
- [x] v0.8.1：修复更改工作副本后的侧栏/顶栏/仓库浏览刷新并清理品牌字样
- [x] v0.8.2：仓库浏览地址栏与弹窗节点地址解码显示
- [x] v0.9.0：弹窗宽度分级、检出内容图标与整体字号提升（[报告](docs/v0.9-report.md)）
- [x] v0.9.1：检出/更新窗口复选框放大为 20px 自绘方框

## 许可证

MIT，见 [`LICENSE`](LICENSE)。原 SVNWorkBench 版权归 JustForH 所有；界面依赖 CPUI（Apache-2.0），发行时随附第三方许可与 NOTICE。
