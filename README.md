# SVNWorkBench

[English](README.en.md)

<img src="assets/svnworkbench-128.png" width="88" height="88" align="right" alt="SVNWorkBench 应用图标">

**国产 Linux 上没有 TortoiseSVN，我写了一个。**

SVNWorkBench 是面向 **UOS / 麒麟 / deepin** 等国产 Linux 的原生 Subversion 桌面工作台，把 TortoiseSVN 那套完整流程搬了过来：工作副本改动勾选提交、仓库浏览与稀疏检出、内置双栏差异对比、提交历史与反向合并撤销，还有文件管理器右键菜单（UOS/deepin、麒麟 Caja、麒麟 SP1 Peony 都适配）。使用 Rust 与 [CPUI](https://github.com/DEEIX-AI/cpui) 构建（X11 与 Wayland 都支持），所有 SVN 操作调用系统 `svn` 命令行。

![工作副本主界面](docs/images/workspace-light.png)

## 下载

最新版 **v0.12.0**，Linux x86_64 / ARM64 都有 `.deb` 和 AppImage，macOS 提供 aarch64 / x86_64 的 `.app` zip，Windows 提供 x86_64 zip：

- GitHub Releases：https://github.com/JustForH/SVNWorkBench-Rust/releases
- Gitee 镜像（国内下载快）：https://gitee.com/JustFor_H/SVNWorkBench-Rust

以 glibc 2.23 为基线构建，麒麟 V10、UOS 20 可直接用。运行需要系统装有 `svn` 和 `curl`（`sudo apt install subversion curl`）；macOS 需安装 `svn`（如 `brew install subversion`），macOS 包未经作者真机验证（作者没有 macOS 设备），已有用户反馈可正常运行，欢迎实测反馈。Windows 提供 x86_64 zip 安装包，需安装 TortoiseSVN（勾选命令行工具）或 SlikSVN，并确保 `svn.exe` 在 `PATH` 中。

## 为什么做这个

单位换国产系统后，SVN 还在用，顺手的图形客户端没了。命令行能干活，但改动勾选、看差异、查历史这些日常操作，还是图形界面快。于是用 Rust 写了这个，所有 SVN 操作调用系统 `svn` 命令行，不自带协议实现，行为和命令行一致。

## 主要功能

- **工作副本**：改动列表按状态分组显示，勾选后批量添加/提交/还原/删除/更新，提交说明与已勾选计数整合在底部输入条；支持提交说明历史、工作副本快速切换与别名、文件锁定/解锁
- **仓库浏览**：懒加载目录树 + 条目列表，搜索、排序、检出/导出、稀疏检出（按深度勾选）；认证失败时弹身份验证窗口重试
- **差异对比**：独立非模态窗口的只读双栏 diff，逐字/逐词行内高亮、修改点跳转、跨行选中复制，不依赖外部 meld
- **SVN 终端**：底部终端直接输入 svn 子命令，快速补全、命令历史、可放大占满右侧区域，图形界面没覆盖的冷门命令不用再切出去
- **提交历史**：版本列表、改动文件、整版本/单文件对比、反向合并撤销某个版本
- **TortoiseSVN 风格工作流**：更新到版本、清理、冲突解决（五种策略）、切换/重定位、创建分支/标签
- **右键菜单**：UOS/deepin 文件管理器、麒麟 Caja、麒麟 SP1 Peony 三套集成
- **界面**：四套内置明暗主题 + 自定义 JSON 主题，Ctrl+K 命令面板，X11 与 Wayland 都支持；主窗口使用无边框自绘标题栏，顶栏空白处可拖动、双击最大化、右键打开窗口菜单，最小化 / 最大化（还原）/ 关闭按钮融入顶栏右侧

![仓库浏览](docs/images/repository-browser.png)

![差异对比](docs/images/diff-dialog.png)

## 功能详情

### 工作副本与本地改动

- 启动后自动通过 `svn info` 反查工作副本地址，并以 `svn status --xml --no-ignore` 刷新本地改动；失效的工作副本配置会自动清理回写，也支持命令行直接传入工作副本目录。启动、刷新或切换工作副本期间，状态栏、左上角下拉框与工作副本页都会显示明确的动画加载提示（旋转指示器、不确定进度条与「正在读取工作副本…」「正在切换到「xxx」并刷新状态…」等文案），完成后给出「工作副本已就绪」「已切换到「xxx」」反馈，避免界面看起来像卡住。
- 切换工作副本路径时立即清空旧改动列表、勾选/选区与右键菜单状态；若新路径不是 SVN 工作副本，`svn info` 探测失败后显示「当前路径不是 SVN 工作副本」提示与错误详情，不再残留上一个工作副本的改动；切回有效工作副本后自动恢复刷新。
- 工作副本快速切换与别名：成功探测工作副本或检出完成后自动记录到 `wc_entries`（路径 + 别名 + 置顶，与旧 `recent_wc_paths` 同步并自动迁移旧配置）；侧栏左上角合并为唯一工作副本下拉选择器（显示当前别名，未设置别名时显示文件夹名，小字附完整路径，带下拉箭头/置顶标记/加载图标），不再保留独立设置小图标；点击展开下拉菜单列出全部工作副本（名称 + 完整路径），选择即切换并重新探测地址、刷新改动列表，同时提供「选择其他本地目录…」直接调起目录选择并切换、「工作副本与仓库设置…」手动填写路径/SVN 地址；右键选择器或展开下拉菜单的「管理工作副本」子菜单可修改别名、置顶/取消置顶、移除，置顶项始终排最前且不会被最近上限挤掉。工作副本页头「最近」按钮和设置弹窗「最近使用」按钮同样提供下拉切换，当前路径带勾选标记，菜单内可清除最近记录（保留置顶项）；设置弹窗内选中后自动填入路径并清空旧 SVN 地址，保存后执行探测与刷新。
- 改动列表按状态图标 + 标签显示修改、新增、删除、替换、冲突、缺失、未版本控制、忽略等状态，并按文件类型显示图标；勾选与高亮选区完全独立，支持 Ctrl/Shift 多选、空格勾选、键盘导航与右键菜单。
- 页头「快速勾选」下拉菜单：全部勾选、全部取消、反选，以及按当前列表实际存在的状态动态勾选（例如「勾选修改（1 项）」「勾选未版本控制（1 项）」）。
- 提交输入条整合提交说明与已勾选计数；添加、提交、还原、删除、更新仅操作已勾选条目，并提供可滚动确认框、危险操作确认、空勾选/空说明拦截与提交成功结果常驻；提交成功后自动记录最近提交说明（去重、最新在前、最多 20 条并持久化到 `commit_message_history`），聚焦提交说明输入框时直接显示历史列表并随输入内容实时过滤，点击可一键填入并继续编辑，支持删除单条与清空历史，失败或取消的提交不记录。
- 本地改动列表右键菜单新增「更新 / 添加 / 还原 / 删除」快速操作（与左侧快速操作区功能一致，仍作用于已勾选条目）；左侧快速操作按钮保留不变。右键菜单另提供「用默认程序打开」：Linux 调用系统 `xdg-open`，macOS 使用 `open`，Windows 通过 Shell `ShellExecuteExW` 打开本地文件；缺失/已删除条目自动禁用，打开失败会在提示与终端中显示原因。
- 文件锁定 / 解锁：支持通过左侧快速操作「锁定 / 解锁」、改动列表右键菜单与命令面板锁定或解锁已纳入版本控制的文件。锁定时可填写可选说明，锁定与解锁均支持 `--force` 强制抢占或解除他人锁；`svn status --xml` 解析 `<lock>` 元数据，干净但已锁定的文件会以「无改动」行显示并带锁图标，已修改的锁定文件保留修改状态与锁标记；未勾选条目时可在弹窗中手动输入相对工作副本路径（便于锁定干净文件），成功后自动刷新状态，失败原因显示在提示与终端中。
- 窗口内模态的认证与服务器证书确认弹窗：支持用户名/密码（可显示）、记住密码、记住证书信任；密码不写入日志，取消会终止等待中的任务。

### 仓库浏览器与检出/更新

- 主窗口内切换仓库浏览页：地址栏（支持 `%XX` 编码地址解码显示与最近地址下拉）、刷新、左侧懒加载目录树与右侧六列条目列表（名称/后缀/版本/作者/大小/日期）；列宽按可用宽度等比分配并填满面板，可拖动列分隔线调整相邻两列、双击分隔线恢复默认列宽。
- 右侧列表上方提供「搜索当前目录」：按名称大小写不敏感过滤当前目录条目，显示匹配计数；支持 `Ctrl+F` 聚焦搜索框、`↑`/`↓` 切换当前匹配、`Enter` 打开当前匹配、`Esc` 或清除按钮恢复完整列表；进入其他目录或重新转到地址时自动清空搜索，刷新当前目录时保留搜索并重新过滤。
- 右侧列表首行为「返回上一层」：双击返回上级目录（不越过当前浏览根，位于根时置灰）；右侧空白区域可右键，提供返回上一层、查看提交记录、刷新当前目录、复制当前地址。
- 右侧列表的列标签（名称/后缀/版本/作者/大小/日期）可点击排序：首次点击升序，再次点击切换降序，活动列显示排序箭头，同值按名称升序稳定排列。
- 「最近」下拉框宽度自适应：左缘与地址输入框对齐，右缘与「最近」按钮对齐。
- 左侧目录树支持双击展开/加载子目录（同时切换右侧列表），也支持右键菜单：检出到…、导出到…、查看提交记录、刷新此节点、复制地址；从右侧进入目录时左侧树自动展开祖先链并滚动高亮当前目录。
- 仓库浏览键盘导航：无搜索词时可用 `↑`/`↓` 切换选中条目、`Enter` 打开当前条目、`Backspace` 或 `Alt+←` 返回上一层；搜索框内有内容时保持原有匹配定位行为。
- 左侧目录树与右侧列表之间可拖拽分隔条调宽（限制在 160–460px，宽度持久化），支持一键折叠/展开目录树；折叠后右侧列表占满全宽，状态同样持久化。
- 仓库集合根：`svn list` 识别为集合根时回退 HTTP(S) 网页索引（curl，2 MiB / 30 秒上限，复用同源缓存凭据并支持信任证书）；集合根禁止检出、导出与查看记录。
- 操作条与右键菜单：检出到…、导出到…（目标已存在时确认 `--force`）、查看内容、刷新节点、复制解码后的地址、查看提交记录。
- 检出/更新选择框：文件级勾选、文件夹/文件类型图标、20px 自绘复选框（28px 点击热区）、懒加载展开、全部勾选/全部取消/反选、排除/恢复清单、同源工作副本状态初始化勾选、异源/文件占用/非空非工作副本校验；通过逐层 `set-depth`（exclude/immediates/infinity）执行检出与增量更新。
- 查看内容：`svn cat` 原始字节 → 自动识别编码并支持手动切换、二进制提示、2 万行截断、只读等宽文本显示；按文件扩展名/shebang 轻量识别 C/C++、Python、Rust、Java、Go、JavaScript/TypeScript、C#、Kotlin、Swift、Shell、JSON/JSONC、XML、HTML、CSS/SCSS/Less、SQL、YAML、TOML、INI/CFG/CONF/Properties 并按当前主题进行语法高亮；支持放大/还原（放大后随应用窗口尺寸自适应，底部按钮不被裁切）；支持 `Ctrl+F` 聚焦搜索框，ASCII 大小写不敏感（中文等非 ASCII 精确匹配）、全部匹配高亮与当前匹配强调（匹配区间保留搜索背景与默认前景，避免与语法色叠加影响可读性）、Enter/Shift+Enter 或上/下一个循环定位并滚动到匹配处。

### 提交历史与差异

- 提交历史弹窗：`svn log --xml -v -l N -r HEAD:1`（条数可改 1..2000、刷新），版本列表（修订/作者/时间/说明首行，最新在前）、完整提交说明与改动文件列表；入口覆盖工作副本页「显示日志」、改动列表右键「查看提交历史」和仓库浏览器右键「查看提交记录」（含右侧空白区域菜单）。
- 从提交历史打开整版本/单文件对比后，关闭对比窗口会自动恢复提交历史弹窗，并保留原来的版本与文件选中状态。
- 提交历史「改动文件」行右键菜单提供「对比改动」，直接比较该文件在所选版本的改动；关闭对比窗口后自动恢复提交历史弹窗并保留文件选中状态。
- 内置只读双栏差异视图：左右对照、各自独立行号、删除/新增/修改行及行内差异高亮——配对修改行按中文单字、英文整词计算行内差异，只高亮真正变化的片段，整行保留较淡底色；超长行（超过 1024 字符）、单行计算量超限或单文档累计预算耗尽时自动退回整行着色，避免大文件卡顿；修改点计数与上一个/下一个跳转（首尾禁用、不循环，也可用 `Alt+↑` / `Alt+↓`），修改点以左右双侧柔和指示条标识，跳转时目标自动居中并让目标修改块整行柔和闪烁两次后淡出为普通修改点样式；支持 2 万行截断提示、搜索与匹配高亮/按行循环定位、放大/还原（放大后随应用窗口尺寸自适应）、Esc/关闭。
- 差异内容与文件预览窗口一样可以直接选中复制：鼠标拖选（可跨行选择同一侧栏文本，也支持反向拖选与 Shift 点击扩展）、双击选词、三击整行、右键菜单（复制/全选）、`Ctrl+A` 全选当前侧栏（macOS 为 `Cmd+A`），以及 `Ctrl+C`（macOS 为 `Cmd+C`）；选区背景按整行高度连续覆盖，与文件预览窗口一致，窗口仍保持只读。`Esc` 依旧直接关闭差异窗口（右键菜单打开时先关闭菜单）。
- 整版本对比（`svn diff --internal-diff -c N`）与单文件对比（按仓库地址对比，避免本地节点缺失报错）；改动列表双击或右键「对比改动」打开工作副本差异。
- 新增/未版本控制文件直接读取本地内容合成新增文件双栏差异；二进制文件只显示提示行。差异对比完全内置，不依赖外部 `meld`，也不再有对比方式配置。

### TortoiseSVN 风格工作流

- **更新到版本**：`svn update --accept postpone -r REV --depth {infinity,immediates,files,empty}`，支持 HEAD 或版本号与四种递归深度。
- **清理工作副本**：`svn cleanup [--vacuum-pristines]`，完成后自动刷新状态。
- **解决冲突**：自动收集冲突条目并列出，支持 `working / base / mine-full / theirs-full / merged` 五种处理方式。
- **切换 / 重定位**：`svn switch --accept postpone URL` 与 `svn relocate FROM TO`，成功后回写/反查地址并记入最近地址。
- **创建分支 / 标签**：仓库内 URL 复制 `svn copy --parents FROM TO -m MESSAGE`，可选创建后自动切换工作副本。
- **撤销版本改动**：提交历史中选中版本后反向合并 `svn merge --accept postpone -c -N URL`，仅修改本地工作副本并提示待提交。
- **工作副本与仓库设置**：选择/填写工作副本目录与 SVN 地址，保存后自动执行 `svn info` 反查并刷新；更改工作副本时同步刷新侧栏、顶栏摘要、配置与仓库浏览页。

### 系统文件管理器右键菜单

- 三套互相独立的文件管理器集成脚本位于 `scripts/right-menu/`：
  - **UOS / deepin（dde-file-manager）**：写入两个系统级菜单扩展（右键文件夹 `SingleDir` + 右键空白处 `EmptyArea`），支持 `%F` / `%p`；
  - **Kylin V10 / MATE（Caja）**：写入用户级脚本 `使用SVNWorkBench打开`，在 右键 → 脚本 中使用；
  - **Kylin V10 SP1（Peony / UKUI）**：现场编译 Qt5 原生菜单插件 `libsvnworkbench-peony-plugin.so`，挂载到文件/桌面视图右键菜单，不提供预编译 `.so`。
- 右键目录打开该目录；右键普通文件（Caja / Peony）打开其所在目录；右键空白处打开当前目录；启动参数即工作副本目录。
- 安装脚本自动查找已安装的 `svnworkbench`（`.deb` 安装后直接命中）、工程 `target/{release,debug}/svnworkbench` 或 `dist` 中较新的 AppImage，也支持 `SVNWB_BIN` 或第一个参数显式指定程序路径；每个系统脚本均提供配套卸载脚本。

### 界面、主题与终端

- 应用图标：蓝色渐变圆角底 + 白色分支工作流节点图形；内嵌 128px PNG 作为窗口/任务栏图标，`assets/svnworkbench.svg` 用于 hicolor 图标主题与 `.deb`/AppImage 打包，`assets/svnworkbench.icns` 用于 macOS 应用包，桌面标识统一为 `svnworkbench`。
- 四套内置主题：**晴昼**（默认浅色）、**宣纸**（暖色浅色）、**夜航**（默认暗色）、**远山**（柔和暗色）；支持 `~/.config/SVNWorkBench/themes/*.json` 自定义主题，运行时即时切换且不丢失输入、选区与勾选状态。
- 顶栏（品牌标识、限宽仓库摘要 pill、命令面板、更多操作、分组竖线与最小化/最大化/关闭窗口按钮；刷新、主题、账号管理以及完整工作流入口收进「更多操作」菜单，版本号也移入其中）＋左侧圆角侧栏卡片（工作副本选择与导航、快速操作、证书信任）＋主内容圆角卡片；提交说明与提交按钮整合为底部输入条。左侧导航栏可折叠为图标栏：折叠时图标放大一号并居中，悬停显示名称 tooltip，选中项以强调色块突出，底部切换按钮带柔和过渡动画并持久化折叠状态。
- 线性图标体系统一覆盖文件类型、SVN 状态、主题明暗与操作按钮；`Ctrl+K` 命令面板可筛选并执行页面导航、刷新/更新、历史、工作流、凭据管理与主题切换等命令。
- 弹窗按内容分级加宽（差异对比默认 1080 并可放大至窗口可用区域、查看内容默认 880 并可放大至窗口可用区域、提交历史 880、检出/凭据 780 等），正文 15px / 小号 13px / 标题 18px，控件与列表行高同步放大，支持四套主题与窗口宽度自适应。
- 底部抽屉式终端（替代原运行日志面板，输出与错误统一进入终端，不写入任何日志文件）：
  - ``Ctrl+` `` 呼出/收起并自动聚焦输入框；输入框固定带 `svn` 前缀，工作目录自动取当前工作副本。
  - 回车或点击「执行」直接运行任意 `svn` 子命令：输入先拆分为参数数组，支持单双引号与反斜杠转义，**不经过 shell**；空命令、未闭合引号、空字符会明确报错，不会静默失败。
  - 终端采用原始模式：完全按输入参数执行，不自动附加 `--non-interactive`、证书或凭据参数，也不触发认证/证书重试；输入框固定在前的 `svn` 仅作为前缀展示。
  - 输入时自动弹出常用命令补全：支持子命令及别名（如 `st` → `status`、`co` → `checkout`）、各子命令常用选项（如 `commit -m`、`status --show-updates`）与 `--depth`、`--accept`、`--show-item`、`-r` 等取值；`Tab` 接受候选、再按在多个候选间轮换，可直接点击候选，`Esc` 仅关闭补全浮层。
  - 输出与错误都显示在终端并自动换行、滚动跟随，成功（绿色）、失败（红色）、警告（黄色）、命令（强调色）按语义着色；执行失败同时给出状态栏提示，命令成功后后台静默刷新状态列表（不会在终端中显示内部 `status --xml` 命令）。
  - 输出区支持鼠标拖选（可跨行、双击选词、Shift 点击扩展）与 `Ctrl+C`（macOS 为 `Cmd+C`）复制，也可右键选择「复制 / 全选」或用 `Ctrl+A` 全选终端文本；长行按终端宽度自动换行，复制时仍保留原始逻辑行。
  - 终端标题栏放大图标后提供「滚动到底部」按钮，一键跳回最新输出并恢复自动跟随。
  - 命令历史按上下键翻阅（最新在前、去重、上限 50 条并持久化到 `command_history`），并暂存/恢复当前草稿输入。
  - 终端可放大占满右侧工作区或还原到底部；标题栏提供清空终端与「在系统终端打开当前工作副本」兜底入口（Linux 自动尝试 `$TERMINAL`/常见终端并回退 `xdg-open`，macOS 使用 `Terminal`，Windows 优先 Windows Terminal 再回退 `cmd.exe`）。
  - GUI 发起的 SVN 任务仍自动展开终端、任务链结束后自动折叠；用户手动打开或主动提交命令后保持展开，以用户操作为准。
- 后台任务通过线程事件通道驱动，保持单任务执行并支持取消；GUI 发起的 SVN 任务统一使用 `--non-interactive`、证书/凭据装饰并在日志中对密码打码，终端手动命令则保持原始参数。

## 截图

| 晴昼 · 工作副本 | 仓库浏览 | 夜航 · 暗色 |
|---|---|---|
| ![晴昼工作副本](docs/images/workspace-light.png) | ![仓库浏览](docs/images/repository-browser.png) | ![夜航](docs/images/workspace-dark.png) |

![SVN 终端](docs/images/terminal.png)

![快速勾选](docs/images/quick-check.png)

![命令面板（Ctrl+K）](docs/images/command-palette.png)

![提交历史弹窗](docs/images/history-dialog.png)

| 查看内容窗口 | 差异对比独立窗口（逐字高亮） | 检出内容树 |
|---|---|---|
| ![查看内容](docs/images/cat-dialog.png) | ![差异对比](docs/images/diff-dialog.png) | ![检出内容](docs/images/checkout-dialog.png) |

## 运行

环境要求：Linux x86_64 或 ARM64（amd64 / arm64）、glibc ≥ 2.23、X11 或 Wayland，或 Windows 10/11 x86_64、macOS x86_64 / Apple Silicon；Rust 1.100.1（`rust-toolchain.toml` 已固定；MSRV 1.89）；运行 SVN 功能需要系统 `svn` 命令行，仓库集合根网页索引需要 `curl`，`zenity` / `kdialog` 为可选的目录选择对话框（测试还需 `svnadmin`）。

> 首次运行前请确认系统已安装 `svn` 与 `curl`（Debian/Ubuntu 可执行 `sudo apt install subversion curl`）。使用 AppImage 时还需系统提供 X11/Wayland 相关图形库（如 `libxkbcommon-x11`）；缺少这些依赖时，SVN 功能不可用，应用也可能无法打开窗口。

```bash
cargo run -p svnwb --bin svnworkbench
cargo build -p svnwb && ./target/debug/svnworkbench
./target/debug/svnworkbench /path/to/wc
```

| 变量 | 说明 |
|---|---|
| `SVNWB_CONFIG_DIR` | 覆盖配置目录（默认 Linux `$XDG_CONFIG_HOME/SVNWorkBench` 或 `~/.config/SVNWorkBench`；macOS `~/Library/Application Support/SVNWorkBench`；Windows `%APPDATA%\SVNWorkBench`） |
| `SVNWB_LEGACY_SETTINGS` | 覆盖旧配置迁移源（默认可执行文件旁 `configs/_settings.json`） |
| `SVNWB_SUBVERSION_DIR` | 覆盖 Subversion 配置根目录（凭据缓存解析用；默认 Unix `~/.subversion`、Windows `%APPDATA%\Subversion`） |
| `SVNWB_THEME` | 启动时临时指定主题名（调试/演示） |
| `SVNWB_TRACE_STARTUP` | 输出首帧/首次 update 耗时打点 |

## 打包

```bash
./scripts/build-deb.sh        # → dist/svnworkbench-linux_<version>-1_<arch>.deb
./scripts/build-appimage.sh   # → dist/SVNWorkBench-<version>-linux-<arch>.AppImage
./scripts/build-macos.sh      # → dist/SVNWorkBench.app、dist/SVNWorkBench-<version>-macos-<arch>.zip（需 macOS）
./scripts/build-windows.ps1   # → dist/SVNWorkBench-<version>-windows-x86_64.zip（需 Windows）
```

- `.deb` 依赖系统 `svn`/`subversion`、`curl`、glibc ≥ 2.23 与 X11/Wayland/fontconfig 运行库（`libgcc-s1 | libgcc1`、`libfontconfig1`、`libx11-6`、`libx11-xcb1`、`libxcursor1`、`libxi6`、`libxkbcommon0`、`libxkbcommon-x11-0`、`libxrandr2`、`libwayland-client0`）；推荐 `zenity | kdialog`。安装后提供 `svnworkbench` 命令、应用菜单项（`svnworkbench.desktop`）、hicolor 图标与 `/usr/share/svnworkbench/right-menu/` 右键菜单安装/卸载脚本。
- 打包脚本同时把右键菜单脚本复制到 `dist/right-menu/`（与 `.deb` / AppImage 同目录）；AppImage 用户可把 AppImage 路径作为脚本第一个参数传入。
- AppImage 内含 `AppRun`、二进制、desktop、SVG/PNG 图标、右键菜单脚本与许可文档；不内嵌 glibc、libgcc 或 Subversion，仍依赖系统 `svn`、`curl` 与可选图形工具。运行需要 `libfuse2`，无 FUSE 时可使用 `./SVNWorkBench-<version>-linux-<arch>.AppImage --appimage-extract-and-run`。若本机没有 `appimagetool`，脚本会把 AppImageKit continuous 工具下载到 `target/tools/` 并解包执行（不依赖 FUSE）。
- 已在 Ubuntu 16.04 glibc 2.23 基线环境生成并冒烟：amd64 的 `dist/svnworkbench-linux_0.12.0-1_amd64.deb`、`dist/SVNWorkBench-0.12.0-linux-x86_64.AppImage`，以及 arm64 的 `dist/svnworkbench-linux_0.12.0-1_arm64.deb`、`dist/SVNWorkBench-0.12.0-linux-aarch64.AppImage`。
- macOS 包为 `SVNWorkBench.app`（内含可执行文件、`Info.plist`、`svnworkbench.icns` 图标与许可文档），并打包为 `dist/SVNWorkBench-<version>-macos-<arch>.zip`；使用 ad-hoc 签名，未做 Developer ID 签名与公证，首次从网络下载后需在「系统设置 → 隐私与安全性」中放行。运行仍需系统提供 `svn`（例如 `brew install subversion`）与 `curl`。脚本可用 `SVNWB_MACOS_ARCH=aarch64|x86_64` 指定目标架构，与宿主架构不同时自动交叉编译（例如在 Intel macOS 上构建 Apple Silicon 包）。
- Windows 包为 `dist/SVNWorkBench-<version>-windows-x86_64.zip`（含 `svnworkbench.exe`、`LICENSE` 与 `NOTICE`），在 `windows-latest` 原生构建；运行需系统提供 `svn.exe`（TortoiseSVN 命令行工具或 SlikSVN），`curl.exe` 由 Windows 10/11 自带。
- CI 的 `package`、`package-macos` 与 `package-windows` job 分别在 Linux（x64 / arm64，`.deb` + AppImage）、macOS（aarch64 / x86_64，`.app` zip）与 Windows（x86_64，`.exe` zip）构建产物并作为 artifact 上传；macOS job 统一在 `macos-15-intel` 上运行，其中 `aarch64` 产物通过交叉编译生成，避开 macOS arm64 runner 排队/容量限制。

### GitHub Release 自动构建

`.github/workflows/release.yml` 在推送 `v*` 标签或手动触发（填写已有 tag，例如 `v0.12.0`）时运行：

1. 校验 tag 与 `Cargo.toml` 的 workspace 版本一致（`v<version>`）。
2. 在 `ubuntu-24.04`（amd64）与 `ubuntu-24.04-arm`（arm64）runner 上，用原生架构的 `ubuntu:16.04` 容器调用 `scripts/release-baseline-build.sh`，以 glibc 2.23 为基线构建 `.deb` 与 AppImage；旧版 Ubuntu 16.04 根证书过期时使用 runner 提供的最新 CA 证书。
3. 在 `macos-15-intel` runner 上调用 `scripts/build-macos.sh` 构建 `x86_64` 与交叉编译的 `aarch64` 两套 `SVNWorkBench.app` 并打包为 zip，校验 `Info.plist`、ad-hoc 签名、产物架构，并在本机架构上校验 `--version`。
4. 在 `windows-latest` runner 上调用 `scripts/build-windows.ps1` 构建 `SVNWorkBench-<version>-windows-x86_64.zip`，校验 PE x86_64 与 `--version`。
5. 自动校验：二进制最高 GLIBC 符号版本 ≤ 2.23、`--version` 输出、`.deb` 内三套右键菜单、`desktop-file-validate`、`dpkg -i` 安装与命令检查，以及 AppImage 解包运行 `--version` 与 Xvfb 无头首帧冒烟。
6. 汇总 `amd64` / `arm64` / macOS / Windows 产物，生成 `svnworkbench-right-menu-<version>-linux.tar.gz` 与 `SHA256SUMS`，创建或更新 GitHub Release。

Release 资产：

- `svnworkbench-linux_<version>-1_amd64.deb`
- `svnworkbench-linux_<version>-1_arm64.deb`
- `SVNWorkBench-<version>-linux-x86_64.AppImage`
- `SVNWorkBench-<version>-linux-aarch64.AppImage`
- `SVNWorkBench-<version>-macos-aarch64.zip`（macOS Apple Silicon）
- `SVNWorkBench-<version>-macos-x86_64.zip`（macOS Intel）
- `SVNWorkBench-<version>-windows-x86_64.zip`（Windows x86_64）
- `svnworkbench-right-menu-<version>-linux.tar.gz`（完整 `right-menu/` 脚本树）
- `SHA256SUMS`

说明：同一份 amd64 / arm64 产物以 glibc 2.23 为下限构建，可直接用于 Kylin V10（glibc 2.23、libxcb 1.11）与 UOS 20（glibc 2.28、libxcb 1.13）；目标机仍需外部 `svn`、`curl` 与可选 `zenity` / `kdialog`。

## 配置与自定义主题

配置保存在 `~/.config/SVNWorkBench/_settings.json`（尊重 `XDG_CONFIG_HOME`）：

```json
{
  "svn_url": "",
  "dst": "",
  "excludes": [],
  "trust_server_cert": false,
  "theme": "晴昼",
  "recent_repo_urls": [],
  "recent_wc_paths": [],
  "wc_entries": [],
  "migrated": true
}
```

自定义主题放进 `~/.config/SVNWorkBench/themes/*.json`（运行示例见 `examples/themes/`）：

```bash
mkdir -p ~/.config/SVNWorkBench/themes
cp examples/themes/*.json ~/.config/SVNWorkBench/themes/
```

内置主题：`晴昼`（默认浅色）、`宣纸`（暖色浅色）、`夜航`（默认暗色）、`远山`（柔和暗色）。配置中历史主题名在加载时会自动归一。

规则：8 个颜色键必填且为 `#RRGGBB`；`name` 不与内置主题重名、最长 32 字符；单文件 ≤ 64 KiB；明暗由 `panel` 亮度推断，派生结果遵循统一的卡片/选中/状态色层次。

## 测试与检查

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
```

当前共 **197 项自动化测试**，覆盖核心逻辑、配置读写、SVN 命令参数与真实 `svn` 集成，以及无窗口 UI 和真实仓库工作流。真实 SVN 测试在缺少 `svn`/`svnadmin` 时会打印跳过；CI 已安装 `subversion`。

## 目录结构

```text
.
├── crates/
│   ├── svnwb-core/     纯逻辑：主题/JSON 主题、状态模型、改动列表状态机、XML/编码/URL/凭据/还原计划
│   ├── svnwb-config/   _settings.json、旧配置迁移、原子写入
│   ├── svnwb-svn/      SvnOp 参数与校验、Runner 执行/重试/日志、单任务 Hub、事件/结果类型
│   ├── svnwb-app/      CPUI 应用：内置主题/图标体系、侧栏+卡片外壳、工作副本/仓库/历史/差异/命令面板/弹窗
│   └── svnwb/          可执行入口（二进制名 svnworkbench）
├── assets/             SVG/PNG 应用图标与 desktop 元数据
├── scripts/            .deb / AppImage 打包脚本与 right-menu/ 文件管理器右键集成
├── dist/               打包脚本输出（.deb / .AppImage，已被 .gitignore 忽略）
├── docs/images/        当前界面截图
├── examples/themes/    JSON 自定义主题示例
├── vendor/cpui/        本地补丁的 CPUI 0.3.0（Dialog/DropdownMenu 宽度、标题字号与文本框前景色范围，见 PATCHES.md）
├── vendor/cpui-render/ 本地补丁的 cpui-render 0.3.0（Wayland memfd 改用 SYS_memfd_create 兼容 glibc 2.23）
├── vendor/x11rb/       本地补丁的 x11rb 0.13.2（旧版 libxcb 缺少 FD 传递符号时回退 xcb_send_fd + xcb_send_request64）
├── NOTICE              MIT + 第三方许可声明
└── .github/workflows/  CI（测试、X11/Wayland 冒烟、打包）与 Release（glibc 2.23 基线发布）
```

## 许可证

MIT，见 [`LICENSE`](LICENSE)。界面依赖 CPUI（Apache-2.0），发行时随附第三方许可与 NOTICE。
