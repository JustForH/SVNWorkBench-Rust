# 阶段 0：调研与技术选型报告

- 日期：2026-12-16
- 目标：把 Python/Tkinter 的 SVNWorkBench 迁移为仅 Linux 的 Rust 桌面应用，视觉与交互质感对齐 参考编辑器，功能复刻 TortoiseSVN 核心工作流。
- 本阶段只做调研与决策，不写业务代码。

## 0. 结论摘要

**推荐路径 A：新建 Rust 工作区，直接使用已发布的 CPUI 0.3.0（`cpui` crate）构建界面，不 Fork 参考编辑器。**

核心理由：

1. **CPUI 已经可以独立使用。** 2026-12-16 调研时，`cpui`、`cpui-render`、`cpui-icons`、`cpui-test`、`cpui-desktop`、`cpui-notify` 均已发布到 crates.io，版本 `0.3.0`（2026-12-12 发布），许可证 Apache-2.0，MSRV Rust 1.89，Linux 基线 glibc 2.28，X11 与 Wayland 都走 winit + softbuffer。
2. **参考编辑器 本身并没有直接依赖完整的 `cpui`。** 参考编辑器 只依赖 `cpui-render` 与 `cpui-icons`，窗口、布局、主题、输入、菜单、对话框全部写在 `refeditor-app` 中（约 31.5 万行 Rust）。参考编辑器 工作区约 51.6 万行 Rust、20 个 crate，Fork 后要花大量精力裁剪编辑器功能，且必须继承 GPL-3.0-or-later。
3. **CPUI 0.3.0 覆盖了大部分所需基础能力**：多窗口、父子窗口、窗口居中、窗口内模态对话框、虚拟列表/表格/树、右键菜单、多行输入框、密码框、toast、文件选择对话框、运行时切换主题、无窗口测试 harness（`cpui-test`）。
4. **需要自建的部分边界清晰**：SVN 命令行层、XML/编码/差异解析、配置与凭据、改动列表（选择与勾选分离）、懒加载仓库树、差异查看器、JSON 自定义主题加载、打包脚本。这些正是 SVNWorkBench 已有、可逐项翻译并用测试锁住的部分。

需要用户拍板的 5 个决策见 [§10](#10-需要你拍板的决策点)。在收到确认前不进入阶段 1。

---

## 1. 调研对象与版本基线

| 对象 | 版本 / 快照 | 许可证 | 备注 |
|---|---|---|---|
| SVNWorkBench（本地仓库） | `e0eece8`，v5.0 | MIT | `/home/Yue10/Code/SVNWorkBench`，约 8.4k 行生产 Python，7 个测试脚本，文档声明合计 343 项 `check` 断言 |
| 参考编辑器（GitHub 浅克隆） | `39708a82c42cf3058e91746882860c12159f3b74`，2026-12-16 | GPL-3.0-or-later | 20 个 workspace crate，约 51.6 万行 Rust；`refeditor-app` 约 31.5 万行 |
| CPUI（GitHub 浅克隆） | `b4294f741f21e4056ec64e379d629a7cdc27f576`，2026-12-16 | Apache-2.0 | crates.io 最新版 `0.3.0`（2026-12-12）；仓库 `b4294f7` 含 `0.3.0` 之后未发布的修复 |
| 本机环境 | UOS 20 / Linux 4.19 / x86_64 / glibc 2.28.36 | — | X11 `DISPLAY=:0`；无 Wayland 会话；`svn` 1.10.4；**未安装 rustc/cargo**；有 `dpkg-deb`、`fakeroot`、`desktop-file-validate`；无 `linuxdeploy`/`appimagetool` |

说明：参考编辑器 与 CPUI 的相关结论来自源码、文档与 crates.io 元数据；本机尚未安装 Rust，因此“CPUI 在本机编译并出首帧”的验证放在阶段 1 第一个任务。

---

## 2. 参考编辑器 源码结构结论

### 2.1 crate 划分

| Crate | 行数（约） | 职责 |
|---|---:|---|
| `refeditor` | 8 | 可执行入口 |
| `refeditor-app` | 314,941 | 应用状态、窗口、布局、视图绘制、输入、快捷键、设置、Git 集成等；自带一套即时模式界面层 |
| `refeditor-editor` | 64,141 | 编辑器模型、文档、撤销、光标等 |
| `refeditor-preview` | 30,863 | Markdown/图片/PDF/Office 等预览 |
| `refeditor-config` | 26,044 | 配置、主题/插件 schema、状态 |
| `refeditor-vim` | 15,889 | Vim 模式 |
| `refeditor-pty` | 12,917 | 终端 PTY 辅助进程 |
| `refeditor-core` | 9,870 | 文本内核（无 IO、无线程）：位置换算、选区、编辑、撤销 |
| `refeditor-syntax` | 9,707 | 语法高亮 |
| `refeditor-typeset` | 9,586 | 排版 |
| `refeditor-backend` | 8,818 | 本地/远程文件系统后端 |
| `refeditor-lsp` | 6,890 | LSP 客户端 |
| `refeditor-search` | 4,789 | 搜索 |
| 其余 | 约 5k | `refeditor-i18n`、`refeditor-emoji`、`refeditor-watch`、`refeditor-server`、`refeditor-version` 等 |

### 2.2 界面实现方式

- 参考编辑器 的根 `Cargo.toml` 只声明 `cpui-render = "0.3.0"` 与 `cpui-icons = "0.3.0"`，**没有 `cpui` 依赖**。
- `refeditor-app` 自己实现了一整套即时模式 UI：`view/` 负责逐帧绘制，`layout/` 负责几何，`app/` 负责交互与状态，`field.rs` 负责单行输入，`theme.rs` 维护 `Palette`。
- 窗口由 winit 管理，`refeditor/src/refeditor.rs` 实现 `ApplicationHandler`，支持一个进程内多窗口，每个窗口各自持有 `App` 状态。
- 渲染由 `cpui-render` 在 CPU 上完成（文字整形、字形光栅化、软件合成）；Linux 使用 softbuffer，X11/Wayland 都可用。
- 视觉特征：圆角卡片/岛屿、细边框、克制的阴影、大行高、等宽字体用于代码/差异、强调色只用于主操作/选中/焦点；动画克制。参考编辑器 的“质感”来自这套自绘细节，而不是某个现成主题包。

### 2.3 为什么不适合直接 Fork 参考编辑器（路径 B）

- **体量与耦合**：参考编辑器 是完整的代码编辑器，编辑区、标签页、终端、LSP、Git、预览、Vim、插件、远程开发等与主界面状态深度耦合；SVN 工作台只需要其中很小一部分。
- **许可证**：参考编辑器 是 GPL-3.0-or-later，Fork 后整个衍生应用必须保持 GPL。SVNWorkBench 原项目是 MIT，若希望保持宽松许可，路径 B 不兼容。
- **没有现成的 SVN 能力**：参考编辑器 只有 Git 集成；SVN 命令层、XML 解析、检出/排除算法、凭据/证书流程都要新写。
- **界面范式不同**：参考编辑器 的编辑器布局（侧栏 + 编辑区 + 标签 + 底部面板）与 SVN 工作台（路径/地址表单 + 改动列表 + 提交说明 + 折叠日志 + 状态栏 + 多个辅助窗口）差异明显，保留 参考编辑器 外壳反而要大量改造。
- 只有在“必须复用 参考编辑器 编辑器内核/插件生态，且接受 GPL”的前提下，路径 B 才有意义。

---

## 3. CPUI 独立可用性评估

### 3.1 发布状态（2026-12-16 核实）

| Crate | 最新版本 | 说明 |
|---|---|---|
| `cpui` | 0.3.0 | 即时模式 UI 框架：布局、组件、主题、输入、窗口、无障碍 |
| `cpui-render` | 0.3.0 | 渲染层：文字整形、字形光栅化、CPU 合成（由 参考编辑器 渲染层拆分而来） |
| `cpui-icons` | 0.3.0 | 线性图标几何数据 |
| `cpui-test` | 0.3.0 | 无窗口 UI 测试 harness：按角色/名称查找组件、模拟点击/键盘、快照对比 |
| `cpui-desktop` | 0.3.0 | 单实例、全局快捷键、托盘（按需使用） |
| `cpui-notify` | 0.3.0 | 系统通知（按需使用） |

CPUI 仓库根 `Cargo.toml` 中 `publish = false`，但 `crates/cpui/Cargo.toml` 显式 `publish = true`，crates.io 已可正常解析 0.3.0。`cpui` 依赖 `cpui-render` 与 `cpui-icons` 的 0.3.0 版本，文档的快速开始就是 `cpui = "0.3.0"`。

### 3.2 需求覆盖矩阵

| 需求 | CPUI 支持情况 | 需要自建 / 注意 |
|---|---|---|
| Linux X11 + Wayland | winit 0.30 + softbuffer；上游文档声明 glibc 2.28 已验证 | 本机只有 X11，阶段 1 需实测；Wayland 需嵌套合成器或 CI 验证 |
| 扁平化、1px 细边框、强调色 | `Theme` 暴露颜色/圆角/间距/行高/控件高度/动效令牌；组件默认走主题 | CPUI 默认偏圆角与轻阴影；需用 `Theme { radius, shadow, ... }` 调成扁平、1px 边框风格，并在自绘组件里统一取主题令牌 |
| 明/暗主题 + 运行时切换不丢状态 | `Theme::light()/dark()`，`ui.set_themes(light, dark)` 全窗口即时生效；应用状态归应用所有 | 10 套皮肤 + JSON 自定义主题的加载、校验、映射由我们实现 |
| 等宽字体、行高加大、按钮/输入框等高 | `Options::mono_font(FontSpec::...)`、`FontSet`；主题有 `control_height`/`row_height` | 中文字体回退依赖系统 fontconfig（如 Noto Sans CJK / Noto Sans Mono CJK） |
| 按钮、输入框、复选框 | 内置 `button`、`text_input`（支持 `multiline`、`mono`、`no_wrap`、`read_only`、`password`、`revealable`）、`checkbox`、`select`、`combobox` 等 | 样式统一在主题/自定义控件里处理 |
| 改动列表：选择与勾选分离 | `table`/`list`/`tree` 支持虚拟化与多选，但表格行点击会同时改变行选择 | **自建改动列表控件**（行选择状态机 + 勾选框命中区 + 右键菜单），用 `ui.list`/画布承载，行数多也不卡 |
| 键盘导航、Ctrl/Shift 多选、空格批量勾选 | 输入事件与修饰键接口完备 | 状态机放在 `svnwb-core` 或 `svnwb-app::state`，不依赖窗口即可测试 |
| 右键菜单 | `ui.context_menu(&response)`、`menu_item`、子菜单、快捷键 | 菜单项启用/禁用、空白处菜单按需求接入 |
| 仓库浏览懒加载树 | `ui.tree` 虚拟化，支持 `expanded` 外部控制、多选 | 懒加载请求、占位“加载中/空目录”、集合根切换为仓库列表由应用状态驱动 |
| 仓库条目列表（名称/后缀/版本/作者/大小/日期） | `ui.table` 支持列、可调宽、虚拟化、滚轮 | 图标 + 缩进列、右对齐/左对齐按 SVNWorkBench 规则；目录在前文件在后 |
| 模态确认/认证/证书/差异方式选择 | 内置 `dialog`/`alert_dialog`：遮罩、焦点约束、Esc/点击遮罩关闭、窗口内居中 | 对话框固定约 512px 基准宽；大尺寸“检出/更新”勾选树建议用自定义窗口内面板或受控子窗口，阶段 1 做原型确认 |
| 非模态辅助窗口（仓库浏览/提交历史/差异/查看内容） | `open_window(Window::named(...), Options::new(...).parent(Window::MAIN).centered().size(920, 560))` | 父窗口关系在 X11/Wayland 生效；Wayland 下 `centered/position` 由合成器决定，无法强制坐标 |
| 子窗 transient 压父窗 | `Options::parent(parent)`：保持在父窗之上、随父窗最小化、随父窗关闭 | X11/Wayland/macOS/Windows 行为由 CPUI 平台层实现；需真窗口验证 |
| 模态窗最小化防护 | 窗口内 `dialog` 不存在独立最小化按钮；`Options::parent` 的子窗口默认移除最小化按钮并随父窗最小化 | 仍需在 DDE/KWin 与 Wayland 合成器上验证边界行为 |
| 状态栏常驻结果、通知类失败不弹阻塞框 | toast/提示组件 + 状态栏自绘；没有“系统 messagebox 式阻塞” | 失败通知统一进状态栏常驻区 + 运行日志，只有需要决策的流程弹模态 |
| 差异查看器（彩色、编码、2 万行截断） | 多行 `text_input` 只做纯文本，不是差异组件 | **自建虚拟化差异视图**（行号、增删底色、hunk 头、横向滚动、复制/全选），基于 `ui.list`/画布 |
| 文件/目录选择 | `FileDialog::open_folder()`，Linux 走桌面门户/zenity/kdialog | 若系统三者都不可用则返回 Unavailable，需在界面提示并允许手输路径 |
| 无窗口测试 | `cpui-test` 0.3.0：查找组件、点击、键盘、快照 | 主要覆盖单个应用窗口内的组件；多窗口 WM 行为仍需真窗口/手动测试 |

### 3.3 CPUI 的风险与不足

1. **非常年轻**：0.1.0 于 2026-11-28 发布，0.3.0 于 2026-12-12 发布；0.x 次版本可能含 Breaking change。必须锁定版本并提交 `Cargo.lock`；升级按次版本评估。
2. **crates.io 0.3.0 与仓库 HEAD 有差异**：仓库 CHANGELOG 的 Unreleased 已包含 Linux 无变化帧不重绘、双击打开对话框的修复等。建议先用 crates.io `=0.3.0`；若遇到阻塞性 bug，再评估固定 git rev（`b4294f7...`）并随源码记录原因。
3. **默认外观不是 参考编辑器 的纯扁平风**：CPUI 组件默认圆角、轻阴影、动效；需要通过主题令牌与自绘控件把圆角、阴影、边框、行高、间距统一到目标风格。可以做到同一渲染层的观感，但不宣称像素级复刻 参考编辑器。
4. **Wayland 限制**：`Options::centered/position` 在 Wayland 会被合成器忽略；`hide_window` 在 Wayland 窗口显示后无效；`always_on_top` 无效。窗口内模态框不受影响；独立子窗口的居中在 Wayland 上只能交给合成器。
5. **对话框宽度固定**：CPUI 内置 `dialog` 基准宽度约 512px。确认/认证/证书/凭据等足够；检出/更新勾选树需要更宽的内容区，需用自定义窗口内面板或受控子窗口实现（阶段 1 验证）。
6. **本机缺少验证环境**：当前只有 X11、x86_64、无 Rust 工具链；Wayland 与 ARM64 验证方案需确认（见 D5）。

### 3.4 备选 UI 方案（若不用 CPUI）

| 方案 | 优点 | 缺点 |
|---|---|---|
| iced | 成熟、Elm 架构、内置控件多 | 默认观感与 参考编辑器 差距较大，深度定制需大量自绘；CPU 渲染后端性能与内存不如 CPUI/参考编辑器 路线 |
| egui | 即时模式、上手快 | 默认风格偏工具化，字体/主题/细节达到 参考编辑器 质感需要大量改造 |
| Fork 参考编辑器（路径 B） | 直接得到 参考编辑器 全部界面细节与编辑器内核 | 体量巨大、GPL、编辑器耦合、无 SVN 层；不建议 |
| 自绘（winit + cpui-render） | 完全可控，理论上最接近 参考编辑器 | 等于重写 CPUI 已有的布局、输入、无障碍、控件与测试设施，成本最高 |

**结论**：CPUI 0.3.0 是目前最贴合“对齐 参考编辑器 质感 + 快速可靠交付 SVN 工作台”的选择。

---

## 4. 路径 A / 路径 B 对比

| 维度 | 路径 A：新建工作区 + CPUI 0.3.0（推荐） | 路径 B：Fork 参考编辑器 |
|---|---|---|
| 起点 | 新 workspace，引入 `cpui = "0.3.0"`；翻译 SVNWorkBench 逻辑与测试 | 克隆 参考编辑器，裁剪编辑器模块，替换界面 |
| 代码复用 | SVNWorkBench 的纯逻辑、命令流程、测试用例可逐项翻译；CPUI 提供 UI 基础设施 | 可复用 参考编辑器 的渲染、输入、主题、窗口框架和部分编辑器组件；SVN 逻辑仍需全写 |
| 与需求匹配度 | 高：工作台式布局、多窗口、模态框、列表/树/差异都按 SVN 场景设计 | 低：需要把编辑器外壳改造成 SVN 工作台 |
| 许可证 | 自选（建议 MIT，依赖 CPUI Apache-2.0 兼容） | 必须 GPL-3.0-or-later |
| 体量与工期 | 可控；主要工作量在 SVN 层、状态机、自绘控件、测试与打包 | 大；仅理解并裁剪 参考编辑器 就是高成本，后续升级 参考编辑器 也困难 |
| 风险 | CPUI 年轻、需自建若干控件；Wayland/ARM64 待验证 | 编辑器耦合、GPL、上游同步成本；UI 质感未必更贴近 SVN 工作台 |
| 结论 | **推荐** | 不推荐 |

> 说明：你原文的路径标签写作“路径 A【路径 B：Fork 参考编辑器…】/【路径 A：从零新建…】”，括号与标签相互嵌套，无法确定你实际选的是哪一个。本报告统一按**内容**命名：**A = 新建 Rust 项目 + CPUI**，**B = Fork 参考编辑器**。请以 D1 的选项确认。

---

## 5. 推荐架构

### 5.1 工作区与 crate 组织

```text
SVNWorkBench-Rust/
├── Cargo.toml                 # workspace，resolver = 3，edition 2024，rust-version = 1.89
├── Cargo.lock                 # 提交，--locked 构建
├── rust-toolchain.toml        # 固定 Rust 版本 + rustfmt + clippy
├── rustfmt.toml / clippy.toml
├── docs/
│   ├── stage-0-tech-selection.md
│   └── test-mapping.md        # 343 项回归测试逐条映射（阶段 2 起维护）
├── crates/
│   ├── svnwb-core/            # 纯逻辑，无 IO、无 UI、无进程
│   ├── svnwb-config/          # 配置、路径、迁移、JSON 主题加载、原子写
│   ├── svnwb-svn/             # svn CLI 封装、进程/任务调度、凭据、集合根 HTTP
│   ├── svnwb-app/             # CPUI 应用、状态机、视图、自绘控件、窗口
│   └── svnwb/                 # 薄可执行入口（main）
├── scripts/                   # 构建、验证 glibc、打包（AppImage / deb）
├── packaging/linux/           # desktop、AppRun、图标、deb 元数据模板
└── tests/                     # 跨 crate 集成测试与公共夹具（或放在各 crate tests/）
```

依赖方向：`svnwb-core` ← `svnwb-config`、`svnwb-svn` ← `svnwb-app` ← `svnwb`（可执行）。

| Crate | 职责 | 关键依赖 |
|---|---|---|
| `svnwb-core` | 领域模型；status/info/log/list/仓库索引/凭据文件解析；URL 规范化与最近地址；排除/顶层化/还原分类；文本与差异编码识别；差异统计/截断；主题色板与对比度计算；纯状态机（改动列表、检出树） | `roxmltree`、`encoding_rs`、`url`、`serde`（少量） |
| `svnwb-config` | `_settings.json` 读写与旧配置迁移；`SVNWB_*` 环境变量覆盖；配置/日志/auth 路径；JSON 自定义主题解析与校验；原子写 | `serde`、`serde_json`、`svnwb-core` |
| `svnwb-svn` | 类型化 `SvnCommand`、统一装饰（非交互/证书/凭据）、子进程执行（日志/缓冲/原始字节/落盘四种 sink）、取消、认证/证书重试、单任务 Hub、独立浏览 worker、日志落盘、`svn.simple` 凭据列表/删除/同源凭据复用、集合根 HTTP GET 索引 | `svnwb-core`、`svnwb-config`、`url`、HTTP+TLS 客户端（阶段 4 锁定，倾向 `ureq` + rustls） |
| `svnwb-app` | `cpui::App` 实现：应用状态、窗口路由、首页/仓库浏览/提交历史/差异/查看内容/凭据管理、模态框、自绘改动列表/检出树/差异视图、主题映射、事件泵接入、文件选择 | `cpui`、`cpui-icons`、`svnwb-core`、`svnwb-config`、`svnwb-svn` |
| `svnwb` | 解析启动参数（可选工作副本目录）、初始化、启动 CPUI 事件循环、首帧计时打点 | `svnwb-app`、`cpui` |

工程约束落地：

- Rust edition 2024，`rust-version = "1.89"`（CPUI 的最低要求）；`rust-toolchain.toml` 固定到具体稳定版并带 `rustfmt`、`clippy`。
- 工作区 lints：`unsafe_code = "deny"`，clippy `dbg_macro`、`todo`、`unwrap_used`（测试外）等按需开启，CI 使用 `cargo clippy --workspace --all-targets -- -D warnings`。
- 不引入 libsvn 绑定；不依赖 Python/Tkinter；不引入 GPL 依赖。
- UI 文案沿用 SVNWorkBench 的中文风格；错误、状态、日志中文一致。

### 5.2 SVN 调用层设计

```text
┌──────────────────────────── UI 线程（CPUI App） ────────────────────────────┐
│ HomeView / RepoBrowser / LogView / DiffView / CatView / Dialogs            │
│   │ 命令请求、取消、认证答复                   ▲ 事件（log/ask_*/done）      │
│   ▼                                             │                           │
│ Controller ──► Hub（主任务单并发）        drain_events() ◄── mpsc ◄── Waker │
│   │                │                                                         │
│   └──────────► BrowseWorker（独立队列，不触发 BusyError）                    │
└────────────────────┬──────────────────────────────────┬────────────────────┘
                     ▼                                  ▼
             SvnRunner 线程                     LsWorker 线程
                     │                                  │
                     ├─► svn status/info/update/...     ├─► svn list/cat/status -v
                     │   （统一 decorate、重试、日志）   └─► HTTP(S) 集合根索引
                     ▼
              系统 svn 命令行（不经 shell）
```

关键设计：

1. **统一装饰 `decorate`**：所有 svn 命令经同一函数追加 `--non-interactive`、证书信任参数、凭据参数。
   - 凭据：`--username`；密码非空时 `--password`；不记住时追加 `--no-auth-cache`；记住时追加 `--config-option servers:global:store-plaintext-passwords=yes`（必须三段式）。
   - 证书：首次需要信任时用 `svn help checkout` 探测是否支持 `--trust-server-cert-failures`，支持则用 `unknown-ca,cn-mismatch,expired,not-yet-valid,other`，否则退回 `--trust-server-cert`；探测结果缓存。
   - 密码打码只在命令转显示文本的函数里处理：`--password` 后值替换为 `******`；真实 `Command` 参数不落日志。
2. **类型化命令 + 四种输出 sink**：
   - `Log`：stdout/stderr 合并逐行写运行日志（默认）。
   - `Buffer`：逐行收集 stdout（XML 解析用），stderr 单独收集并写 warn。
   - `Bytes`：保留原始字节（`svn diff`、`svn cat`），供编码识别，**绝不先按 UTF-8 解码**。
   - `File`：stdout 原样写入目标文件（`svn cat -r BASE` / 两版 meld 临时文件），二进制保真、不写日志。
3. **取消与超时**：任务线程持 `AtomicBool` + 子进程句柄；取消时先 terminate，必要时 kill，统一返回“已取消”结果。浏览 `svn list` 有 120 秒看门狗（等待用户输入凭据的时间不计入）。
4. **认证/证书重试**：错误文本命中 `AUTH_HINTS` 或 `CERT_HINTS` 时发起 `ask_auth`/`ask_cert` 事件，工作线程阻塞等待答复通道；最多 4 次尝试，超过报“多次验证未通过”。取消或窗口关闭视为拒绝。主任务与浏览 worker 的请求带来源 id，由 UI 路由回复，避免嵌套弹窗。
5. **单任务 Hub**：主工作流（状态/更新/检出/提交/还原/添加/删除/导出/日志/版本差异/meld 准备）同一时刻只允许一个任务；运行中启动新任务返回 Busy 并走状态栏通知。仓库浏览使用独立 worker，不占用 Hub，不写主运行日志。
6. **运行日志**：每个主任务一个文件，位于 `/tmp/SVNWorkBench-<user>/logs/<时间戳>_<目标名>_<mode>.log`；目标名经安全文件名过滤；启动时可清理旧的临时日志目录。日志区 UI 只保留最近 2000 行并限流刷新。
7. **事件接入 CPUI**：后台线程通过 `mpsc` 发送事件并调用 `cpui::Waker::wake()`；`App::update()` 在重绘前 drain 全部事件、更新状态、触发必要的对话框或重绘；不依赖 80ms 定时轮询。输入框本地校验（检出目标目录）用 `request_repaint_after` 做 400ms 防抖。
8. **解析层全部放在 `svnwb-core`**：
   - `svn status --xml --no-ignore` → 改动项，按 `STATUS_SORT_ORDER` 排序（异常状态在前，未版本控制/忽略在最后）。
   - `svn info --xml` → 工作副本 URL / 仓库根 URL。
   - `svn log --xml -v -l N -r HEAD:1` → 提交列表与仓库根相对路径；工作副本目标必须显式 `-r HEAD:1`。
   - `svn list --xml` → 条目（目录在前、文件在后，含 size/date）。
   - 仓库集合根 `<svn><index>` → 仓库列表（带 `base` 属性的 index 不是集合根；只认无命名空间前缀或去命名空间后的本地名）。
   - `svn.simple` 凭据文件 K/V 长度前缀格式解析、同源匹配、列表与删除。
   - 提交版本号匹配英文 `Committed revision N.` 与中文 `提交后的版本为 N`。
   - 子进程统一用 `std::process::Command`（不经 shell），CWD 与路径参数显式传递。
9. **集合根 HTTP 索引**：`svn list` 返回集合根错误（E175009/E130003/190001 等）时回退到对同地址的 HTTP(S) GET；限制 2 MiB、30 秒；401 先复用 `svn.simple` 同源明文凭据，再弹登录；证书错误走证书确认；成功解析为仓库列表后，仅展示索引实际列出的仓库。TLS 客户端选型在阶段 4 锁定并记录（要求支持忽略证书校验与 Basic Auth，且不把 A 服务器密码发给 B 服务器）。

### 5.3 核心算法与不变量（从 SVNWorkBench 逐条翻译）

- **改动列表**：
  - 状态排序：`conflicted, missing, obstructed, incomplete, modified, replaced, added, deleted, external, normal, none, ignored, unversioned`，同组按路径字典序。
  - 默认一条都不勾选；列表范围固定为本地改动（`--no-ignore`，不带 `-u`）。
  - 行高亮选区与勾选集合完全独立；单击正文只改选区；点击勾选框命中区只改勾选；多行高亮时点其中任一勾选框，对整个选区同步为同一状态；带修饰键点勾选框仍只处理勾选。
  - 空格：有高亮选区时全勾/全取消（全已勾则全取消，否则全勾）；无选区时作用于当前行。
  - Ctrl/Shift 多选、Shift+方向键扩展、Ctrl+A 全选只改高亮；右键点在选区内保留多选，否则先选中该行；空白处清空选区并弹出空白菜单。
  - 默认点击空白清空高亮；双击正文触发对比；不因悬停改变鼠标光标。
- **提交/还原/添加/删除**：
  - 只操作勾选条目；空选拦截并提示；提交说明为空拦截；确认框展示清单/说明，可滚动限高。
  - 添加：`svn add --force --parents <paths>`。
  - 删除：`svn delete --force <paths>`。
  - 还原：普通修改用 `--depth=empty`；`added/replaced/deleted/missing/obstructed/incomplete` 的目录按顶层化后 `--depth=infinity` 整棵恢复；先单节点后深恢复，避免 E155038。
  - 提交：`svn commit -m <msg> <paths>`；成功后清空提交说明并刷新。
- **检出/更新（set-depth）**：
  - 目标不存在：`svn checkout --depth=immediates <url> <dst>`，然后逐层遍历本地目录：命中排除项 → `svn update --set-depth=exclude <rel>`；其下有排除子项 → `--set-depth=immediates` 后递归；其余 → `--set-depth=infinity`。最后对排除清单里的单个文件补 `exclude`。
  - 目标是同源工作副本：先 `svn update`，再对 `restore` 顶层化后逐项 `--set-depth=infinity` 拉回，最后对 `excludes` 逐项 `--set-depth=exclude`（顺序不可颠倒）。
  - 目标是异源工作副本：拒绝并展示两个来源；目标是文件：拒绝。
  - 排除/恢复清单都支持文件与目录；`checked_to_excludes` 取最上层未勾选项；`topmost_paths` 浅者优先、同深度字典序。
  - 本地状态后台补读：`svn status -v --xml` 判断已下载集合 `have`；读取期间禁用确认；`read_local_kind` 区分 none/fresh/same/other/unknown/file。
- **差异与编码**：
  - `decode_text`：BOM（UTF-32/UTF-8/UTF-16）→ 无 BOM UTF-16 嗅探 → 二进制判定（BOM 排除后 NUL 或控制字符占比）→ 严格 UTF-8 → GB18030 → Big5 → Shift-JIS → EUC-KR → Latin-1。GB18030 排在 Big5 之前；失败时按 UTF-8 替换解码保证可显示。
  - `decode_diff_output`：整份先试 UTF-8；失败按 `Index: ` 分文件段，仅对 hunk 正文（`@@`/`##` 后以空格/`+`/`-` 开头行）探测编码，文件头按 UTF-8；整段失败逐行兜底；每行去掉行尾 CR。
  - 内置差异最多 20,000 行，超出截断并显示提示；版本对比 `svn diff --internal-diff -c N` 始终内置；单文件可选 meld：导出 rN-1 与 rN 两版原始字节，左侧上一版、右侧本版；路径在该版本不存在时写空文件（仅 W160013/E200009 视为不存在）。
  - 文件内容查看 `svn cat` 用 Bytes sink；`CAT_MAX_LINES = 20000`；二进制只提示不渲染；手动切换编码保留原始字节重新解码。
- **提交历史**：
  - `svn log --xml -v -l N -r HEAD:1`；默认 50 条、范围 1..2000。
  - 选中条目显示完整提交说明（3 行高、可滚动、只读可复制）和该版本改动文件列表（按仓库路径排序）。
  - 单文件对比一律按仓库地址（`file_url`），避免本地节点不存在导致 E155010；`repo_path_to_url(repo_root, path)` 用 `svn info --xml` 的仓库根拼接。
- **URL 与配置**：
  - URL 百分号解码后保存与显示；最近地址按解码后去重、去尾斜杠、最新在前、最多 10 条；只有地址栏“转到/回车/选历史”且读取成功才写最近记录。
  - 工作副本路径反查成功才写配置；失效路径启动时清理；旧版 `configs/_settings.json` 一次性迁移并标记 `migrated`。

### 5.4 配置、日志与路径

| 项目 | 默认位置 | 环境变量覆盖（保留以复用测试思路） |
|---|---|---|
| 配置 | `$XDG_CONFIG_HOME/SVNWorkBench/_settings.json`，缺省 `~/.config/SVNWorkBench/_settings.json` | `SVNWB_CONFIG_DIR` |
| 旧配置迁移源 | 程序目录旁 `configs/_settings.json` | `SVNWB_LEGACY_SETTINGS` |
| 运行日志 | `/tmp/SVNWorkBench-<user>/logs/` | `SVNWB_LOG_DIR` |
| SVN 凭据缓存 | `~/.subversion/auth/svn.simple/` | `SVNWB_SUBVERSION_DIR` |
| 自定义主题（新增） | `$XDG_CONFIG_HOME/SVNWorkBench/themes/*.json` 或配置字段 `custom_theme` | 测试可用 `SVNWB_CONFIG_DIR` |

- 配置字段与 Python 版保持兼容：`svn_url`、`dst`、`excludes`、`trust_server_cert`、`diff_tool`（`ask`/`meld`/`builtin`）、`theme`、`recent_repo_urls`、`migrated`；新增字段一律 `#[serde(default)]`，未知字段忽略不报错。
- 写入原子化：同目录 `.tmp` 文件写入、`sync_all()`、rename 覆盖。配置目录按用户私有权限创建（0700 视 umask 调整）。
- 日志目录按用户名隔离；启动时清理陈旧日志（符合“重启即清”的语义），任务日志逐行 flush。

### 5.5 UI 结构与主题

- **窗口**：
  - `Window::MAIN`：主工作副本页（路径/地址行、操作行、改动列表、提交说明、可折叠运行日志、常驻状态栏）。
  - 具名子窗口（非模态、`parent(Window::MAIN)`）：仓库浏览器、提交历史、内置差异、查看内容、凭据管理（若采用窗口形态）。X11 上 `.centered()` 相对父窗居中；Wayland 交给合成器。
  - 模态流程（确认、对比方式、认证、证书、检出/更新选择）：优先使用 CPUI 窗口内 `dialog`/`alert_dialog`，天然遮罩、焦点约束、Esc、居中、无独立最小化按钮。检出/更新的勾选树需要大宽度，阶段 1 原型二选一：自定义窗口内模态面板（推荐）或受控子窗口 + 主窗输入门禁。
- **自绘控件**（`svnwb-app::widgets`）：
  - `ChangeList`：虚拟列表，行 = 勾选框命中区 + 状态文字/徽标 + 修订 + 路径；状态色语义（修改蓝/新增绿/删除红/冲突橙/忽略与未版本控制灰），整行浅色底；悬停、当前行、选中底色分层；右键菜单。
  - `CheckoutTree`：虚拟列表/树，行 = 展开箭头 + 勾选框 + 缩进名称；占位行“加载中/空目录”；翻转勾选只重算影响行且保持滚动位置；键盘 ←/→/空格/上下/PgUp/PgDn/Home/End。
  - `DiffView`：虚拟化行渲染，行号/增删标记/前缀色、hunk 头、文件头；menlo/等宽字体；支持横向滚动、点击聚焦、Ctrl+A/Ctrl+C、右键复制；2 万行截断。
  - `LogBody`：等宽日志行按 tag 着色（cmd/ok/err/warn/info），最多 2000 行，贴底才自动滚动。
- **主题**：
  - 保留 SVNWorkBench 的 10 套皮肤（青野、晴空、深空、暖阳、素纸、极光、原木、青竹、雾灰、暗金），默认“晴空”；每套 8 个基础键映射到一整套 CPUI `Theme` 令牌与派生语义色（沿用 `mix`、`ensure_contrast`、`readable_on`、`tint_for_text` 算法及状态色对比度下限）。
  - 扁平化：`radius*` 取小值（如 2–4），卡片/对话框不依赖重阴影，边框统一 1px，`control_height = 32`，列表行高 34–36，重点用强调色实底/细焦点环表达。
  - 切换主题：`ui.set_themes(theme, theme)` 即时生效（同一皮肤同时填入明暗槽位，锁定外观，避免跟随系统把它们换掉）；所有状态都在 `WorkbenchApp` 中，不重建控件、不丢输入/选区/滚动/勾选/运行中任务。
  - JSON 自定义主题：单独 schema（基础色 8 键或完整 CPUI 令牌 + 可选 `base: light|dark`），加载时校验颜色格式、补全派生色、计算对比度，失败回退“晴空”并在状态栏提示；完全兼容可放入 `themes/` 目录。
  - 字体：正文用系统界面字体，列表/差异/查看内容/提交说明按需用 `FontSpec::Name("Noto Sans Mono CJK SC")` 等候选的等宽栈；`Options::mono_font` 追加候选，交由 fontconfig 回退。

### 5.6 性能目标

- 冷启动到首帧 < 200ms：首帧只读配置与构建基础界面；`svn info/status` 等全部延后到首帧之后由后台任务触发；避免启动时同步扫描仓库或字体目录以外的 IO。
- 列表/树虚拟化：`ui.list`/`ui.tree` 只构建可见行；改动列表在 Rust 侧保留扁平排序数组，勾选/选区为 `BTreeSet`/`HashSet`，每帧不重新解析 XML。
- 大差异：解析后截断至 20,000 行，仅对可见行做文字整形与绘制；后台线程完成 `svn diff` 与编码解码。
- 日志限流：最多保留 2000 行；批量事件合并后再请求重绘。
- 验收方式：阶段 1 用真窗口打点测量（release 构建、X11 与 Wayland 各测）；若 AppImage 的 FUSE 启动开销影响指标，分别报告 AppImage 与 deb 数据，并保持应用本体开销在预算内。

---

## 6. 阶段计划与可验证产出（阶段 1–6）

| 阶段 | 范围 | 可运行/可验证产出 |
|---|---|---|
| 0 | 调研与决策（本报告） | 技术选型报告 + 待拍板决策；不写业务代码 |
| 1 | 工具链、workspace、CPUI 空窗口、主题系统、基础控件与自绘原型 | `cargo run` 出真窗口（X11 实测；Wayland 尽量嵌套验证）；`ChangeList`/`CheckoutTree` 原型可交互；明/暗 + 10 皮肤 + JSON 主题切换不丢状态；首帧耗时打点；`cargo test`/clippy/fmt 通过 |
| 2 | 核心 SVN 层与配置层 | `svnwb-core`/`svnwb-svn`/`svnwb-config` 完成；status/info/log/list/index/auth/编码/主题/配置单元测试；真实 `svnadmin` 本地仓库的集成测试骨架；任务/取消/认证重试事件流测试 |
| 3 | 主工作副本页 | 路径浏览与反查、改动列表完整交互、添加/还原/删除/提交/更新/刷新、确认框、运行日志折叠、状态栏常驻结果、Meld/内置选择；对应 e2e 回归测试 |
| 4 | 仓库浏览器与检出/更新 | 懒加载树 + 列表、地址栏历史、集合根 HTTP 索引、检出/更新勾选树与 set-depth、导出、查看内容；对应 repo_browser 回归测试 |
| 5 | 差异与提交历史 | 内置差异视图（编码/截断/复制）、单文件 Meld 两版、提交历史窗口与版本对比、完整提交说明区；对应 log_view/diff 回归测试 |
| 6 | 凭据/证书/打磨与打包 | 认证/证书对话框、凭据管理、10 皮肤+JSON 主题完整验收、模态/transient/Wayland 细节验证；343 项映射补齐；AppImage 与 `.deb` 构建脚本（x86_64 实测，ARM64 方案落地）；glibc 2.28 校验 |
| 7（规划） | 打包与交付 | 可复现构建脚本、校验和、desktop/图标、安装说明、已知问题清单 |

每个阶段结束都要求：`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 通过；阶段产出附运行方式与验证记录。

---

## 7. 测试策略与 343 项回归测试迁移

SVNWorkBench 的 `tests/` 是普通 Python 脚本，不用测试框架；每个脚本用 `check(cond, msg)` 累计“项”。据其 README/AGENTS，合计如下：

| 脚本 | 项数 | 覆盖重点 | Rust 迁移落点 |
|---|---:|---|---|
| `test_e2e.py` | 60 | 真实 file:// SVN 仓库；检出、排除/恢复、status 排序与忽略文件、键盘/多选/勾选分离、添加、还原（目录整棵子树）、删除、提交、双击对比、Meld/内置、GBK 差异、更新、配置迁移、启动参数与失效清理、日志折叠/常驻提示、取消、单任务拒绝并发 | `svnwb-core` 单测 + `svnwb-svn` 集成测试（真实 `svnadmin` + `svn`）+ `svnwb-app` 状态机测试 |
| `test_repo_browser.py` | 133 | 列表/索引/本地状态解析、懒加载、集合根（HTTP 200/401/403/404、缓存凭据）、右键菜单与守卫、最近地址、列与图标、查看内容与编码、差异编码、导出、检出树（文件级勾选、键盘、校验、后台补读、滚动稳定）、窗口装饰/父子/transient | 解析与状态逻辑：`svnwb-core`/`svnwb-svn` 自动测试；UI 交互：`svnwb-app` 无窗口测试；WM 行为：手动/真窗口 |
| `test_log_view.py` | 31 | log 解析、与上一版本语义、单文件按地址、Meld 两版/内置/记住选择/取消/截断、地址目标、完整提交说明、子窗 transient | `svnwb-core` log 单测 + `svnwb-svn` logdiff 集成 + `svnwb-app` 状态机/无窗口 UI 测试 |
| `test_dialogs.py` | 50 | 确认框/对比方式/弹窗宽度、日志折叠与常驻结果、通知不阻塞、模态防护、地址反查与刷新、非法路径不写配置、日志文件、认证/证书、凭据窗口、父子居中与 transient | 对话框状态机 + `svnwb-svn` 认证/证书测试自动；窗口属性与 WM 行为标记手动/真窗口脚本 |
| `test_browse.py` | 4 | 目录选择（假 zenity / 取消 / 回退） | 目录选择封装的可注入假命令测试 + 系统对话框手动验证 |
| `test_shortcuts.py` | 9 | Entry/TEntry/Text/Combobox 的 Ctrl+A、复制粘贴等 | CPUI `TextInput` 无窗口测试 + 我们自绘只读视图的快捷键单测 |
| `test_theme.py` | 56 | 10 套皮肤、默认晴空、非法回退、持久化与重启、实时换色与状态保持、状态色语义与对比度 | `svnwb-core` 色板/对比度单测 + `svnwb-config` 持久化单测 + `cpui-test` 主题切换状态保持测试 |
| **合计** | **343** | | |

迁移原则：

1. **逐条可追踪**：从阶段 2 起维护 `docs/test-mapping.md`，为 343 项源断言分配 ID（如 `E2E-014`、`RB-072`），记录 Rust 测试名/位置/类别（单元、集成、无窗口 UI、手动）。不合并、不丢失语义。
2. **纯逻辑优先**：status/log/info/list/index/auth/编码/差异/set-depth/排除/还原/主题/配置必须在 `svnwb-core`/`svnwb-svn`/`svnwb-config` 有自动测试，不依赖图形环境。
3. **CLI 集成测试**：用 `tempfile` + `svnadmin create` 建本地 `file://` 仓库（测试结束清理），用真实 `svn` 1.10.4 执行完整工作流；与 Python 版相同的“测试临时目录 / 配置 / 日志 / .subversion”环境变量隔离，绝不污染真实用户目录。
4. **无窗口 UI 测试**：能用 `cpui-test` 驱动的对话框、列表键盘/勾选、主题切换全部自动化；多窗口/WM 行为（transient 压父窗、居中、dialog 类型防最小化）保留 `#[ignore]` 真窗口测试或人工清单，在阶段 1/6 于 DDE/KWin、Wayland 合成器上执行并记录结果。
5. **测试框架**：普通 `#[test]` + `cargo test`；不引入行为树/Bdd 框架。允许测试内使用 `expect`/`unwrap`（工作区 lint 只对非测试代码收紧）。需要真实桌面环境的手动用例集中在 `docs/manual-tests.md`。

---

## 8. 打包与平台

- **目标**：Linux x86_64 + ARM64，glibc ≥ 2.28，X11 与 Wayland。
- **构建基线**：
  - 参考 参考编辑器 的 `release/linux/baseline.env` 与 `baseline.sh`：在 `manylinux_2_28` 容器中编译（x86_64 与 aarch64 各自原生构建，不交叉编译），或在与基线一致的构建机（本机 glibc 2.28.36）上编译。
  - `rust-toolchain.toml` 固定 Rust 版本；提交 `Cargo.lock`，使用 `cargo build --release --locked`。当前稳定版为 1.100.1（2026-11-27 发布），CPUI MSRV 1.89；阶段 1 已固定为 1.100.1。
  - 用 `objdump -T`/脚本检查产物引用的最高 GLIBC 符号版本不超过 2.28（复用 参考编辑器 的 `verify-baseline.sh` 思路）。
- **`.deb`**：
  - `dpkg-deb --root-owner-group --build`，包名 `svnworkbench`，架构 `amd64`/`arm64`。
  - `Depends: libc6 (>= 2.28), libgcc-s1, fontconfig, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxrandr2, libwayland-client0, subversion`。
  - `Recommends: meld, fonts-noto-cjk`。`subversion` 放 Depends 是因为应用的核心功能完全依赖系统 `svn` 命令；`meld` 可选。
  - 安装 `/usr/bin/svnworkbench`（二进制名待 D4 确认）、`/usr/share/applications/svnworkbench.desktop`、多尺寸图标、`/usr/share/doc/svnworkbench/`（LICENSE、NOTICE、第三方许可）。
- **AppImage**：
  - 用 `linuxdeploy` + `appimagetool` 打包，固定工具版本与校验和；`AppRun` 设置 `LD_LIBRARY_PATH` 并 `exec`；参考 参考编辑器：排除 `libwayland-*` 避免与宿主合成器冲突，使用系统 Wayland 客户端库。
  - desktop 文件 `Exec=svnworkbench %F`、`MimeType=inode/directory;`（文件管理器右键打开工作副本）；`StartupWMClass` 与 `Options::app_id` 一致。
  - AppImage 不捆绑 `svn` 命令；首次启动/任务失败时若未找到 `svn`，给出明确中文提示与安装建议。
- **复现性**：版本号单一来源（workspace `Cargo.toml`）；固定工具下载版本与 SHA-256；`SOURCE_DATE_EPOCH` 控制时间戳；产物输出到 `target/<triple>/release/bundle/{deb,appimage}/`；提供 `scripts/build-linux.sh [x86_64|aarch64]`；CI 可按架构原生矩阵执行（需 D5 确认环境）。
- **本机现状**：x86_64、glibc 2.28.36、`dpkg-deb`/`fakeroot`/`desktop-file-validate` 已具备；`linuxdeploy`/`appimagetool` 未安装（脚本负责下载固定版本）；无 ARM64 构建机与 Wayland 合成器。

---

## 9. 风险与缓解

| 风险 | 影响 | 缓解 |
|---|---|---|
| CPUI 0.3.0 很新、API 可能变化 | 升级返工、行为回归 | 锁定 `=0.3.0` + `Cargo.lock`；自建控件依赖的 CPUI 接口收口到 `widgets/`，升级只改适配层；保留切换到固定 git rev 的选项 |
| CPUI 默认外观不够“扁平/1px 边框” | 质感不达标 | 统一主题令牌 + 自绘列表/差异/状态栏；阶段 1 先做视觉样张与真窗口对照，确认后再铺开 |
| Wayland 无法强制窗口居中/置顶 | 子窗口位置与 X11 不同 | 模态流程走窗口内 dialog（不依赖 WM 摆位）；独立子窗口设 `parent` 并以 X11 居中为佳、Wayland 交由合成器；文档明确说明 |
| 大尺寸检出树与 CPUI 512px 对话框不匹配 | 交互局促 | 阶段 1 做自定义模态面板/受控子窗口原型，按真实数据验证后再定 |
| 冷启动 < 200ms 受 Linux 字体扫描/AppImage FUSE 影响 | 指标不达标 | 首帧前不做 svn/磁盘扫描；延迟加载非主窗口资源；release 构建 + 实测；分别报告 deb/AppImage |
| 本机 4GB 内存 + fat LTO 链接压力 | 构建慢/OOM | 开发构建依赖开 opt-level 2、自身 crate 0；release 用 `opt-level = 2`、`lto = "thin"` 起步并实测，必要时调 job 数 |
| 编码识别与 Python 结果不一致（Big5/GB18030 重叠） | 文件乱码回归 | 以 Python `decode_text`/`decode_diff_output` 为规范写对照测试向量；编码识别逻辑集中在 `svnwb-core::text`，可手动切换兜底 |
| svn 版本/语言环境差异 | 提交版本号、错误识别失败 | 优先 `--xml`；错误提示/版本号同时匹配中英文；认证/证书 hints 可配置集中维护；以 svn 1.10.4 为最低实测基准 |
| 343 项中部分依赖 Tk 内部行为 | 无法一比一自动迁移 | 按“行为等价”映射到 CPUI，如 Tk grab/dialog 类型 → CPUI modal/child window；WM 相关列手动/真窗口清单并记录验证结果 |
| ARM64 与 Wayland 无本机验证条件 | 交付风险 | 需要 D5 决定提供 CI/真机或嵌套合成器验证；在完成前不宣称已验证 |

---

## 10. 需要你拍板的决策点

| 编号 | 决策 | 选项 | 我的推荐 | 影响 |
|---|---|---|---|---|
| **D1** | 实现路径 | **A. 新建 Rust workspace + CPUI 0.3.0**；B. Fork 参考编辑器（GPL，裁剪编辑器）；C. 新建但不用 CPUI（iced/egui/自绘） | **A** | 决定整个架构、许可证与后续所有阶段 |
| **D2** | 项目许可证 | **A. MIT（继承 SVNWorkBench，保留原版权声明）**；B. Apache-2.0；C. MIT OR Apache-2.0；D. GPL-3.0-or-later（与 参考编辑器 一致） | **A. MIT**（依赖 CPUI 为 Apache-2.0，兼容；发行物附第三方许可/NOTICE） | 决定发行条款与是否可复用 GPL 代码；路径 A 无需 GPL |
| **D3** | 是否包含代码编辑器功能 | **A. 不包含**：只做 SVN 工作台 + 只读内容查看/差异/Meld；B. 包含编辑器（相当于在 SVN 工作台里再做部分 参考编辑器 编辑器能力） | **A** | B 会把范围扩大数倍，且与“复刻 TortoiseSVN 核心工作流”无直接关系 |
| **D4** | 应用标识与配置兼容 | **A. 保持 `SVNWorkBench` 身份**：desktop/app_id `SVNWorkBench`，二进制 `svnworkbench`，配置沿用 `~/.config/SVNWorkBench/_settings.json`，日志 `/tmp/SVNWorkBench-<user>/logs/`，自动读取并迁移 Python 版配置；B. 使用新标识（如 `svnworkbench-rs`）与独立配置目录 | **A** | 决定能否无缝接管旧用户配置、desktop 文件名、打包名与日志路径 |
| **D5** | ARM64 与 Wayland 的验证环境 | **A. 提供/允许 GitHub Actions（或其它 CI）**：x86_64 + ARM64 原生机跑构建/测试，本机补嵌套 Wayland 合成器（weston/sway headless）做冒烟；B. 你提供 ARM64 与 Wayland 真机；C. 只做 x86_64 + X11 本地验证，ARM64/Wayland 仅交付脚本并标记未验证 | **A（若有 CI）**；否则 **B**；不建议 C 作为最终交付状态 | 决定阶段 6 能否声称满足“x86_64 + ARM64、X11 + Wayland”验收 |

非阻塞默认项（如无异议，收到 D1–D5 后按此执行，不再单独询问）：

- CPUI 以 crates.io `=0.3.0` 起步并提交 `Cargo.lock`；如遇阻塞缺陷再评估固定 git rev。
- 保留 10 套 SVNWorkBench 皮肤 + 新增 JSON 自定义主题，默认“晴空”；不额外做“跟随系统明暗”开关（同一皮肤同时填明暗槽位）。
- 内置差异为只读统一差异视图（带行号/语义色/hunk/文件头），整版本对比始终内置；单文件对比可选 meld（两版原始文件左右对比）。
- `.deb` 将 `subversion` 列入 `Depends`，`meld` 列入 `Recommends`。
- 应用图标可基于 SVNWorkBench 原有图标（MIT）矢量化/重绘，随仓库放入 `packaging/linux/`。

---

## 11. 本机环境现状与阶段 1 前置条件

| 项 | 现状 | 阶段 1 动作 |
|---|---|---|
| Rust 工具链 | **未安装**（`rustc`/`cargo` 不存在） | 通过 rustup 安装固定稳定版 1.100.1（MSRV 1.89；阶段 1 已完成），装 `rustfmt`、`clippy` |
| 网络 | GitHub、crates.io、static.rust-lang.org 均可访问 | 拉取 CPUI 0.3.0 依赖并锁定 `Cargo.lock` |
| 显示 | X11 `DISPLAY=:0`（UOS/DDE + KWin）；无 Wayland 会话 | 先 X11 实测空窗口/主题/控件；嵌套 Wayland 方案待 D5 |
| SVN | 1.10.4，`svnadmin` 可用（与测试需求一致） | 阶段 2 起用本地 `file://` 仓库做集成测试 |
| 打包工具 | `dpkg-deb`、`fakeroot`、`desktop-file-validate` 有；`linuxdeploy`/`appimagetool` 无 | 阶段 6 写下载/校验/打包脚本 |
| 资源 | 约 188 GB 可用磁盘、3.8 GB 内存、5.9 GB swap | 编译控制并发，先验证 release 链接内存 |

收到决策后，阶段 1 的第一个验证目标是：**在本机 X11 上编译运行 CPUI 空窗口并出首帧，记录耗时；随后提交主题与控件样张。**

---

## 附录：调研证据索引

- SVNWorkBench：`README.md`、`AGENTS.md`、`svnwb/core.py`、`svnwb/runner.py`、`svnwb/hub.py`、`svnwb/config_store.py`、`svnwb/dialogs.py`、`svnwb/app.py`、`svnwb/repo_browser.py`、`svnwb/log_view.py`、`tests/test_*.py`。
- 参考编辑器：根 `Cargo.toml`、`crates/refeditor-app/Cargo.toml`、`crates/refeditor-app/src/lib.rs`、`view.rs`、`refeditor.rs`、`theme.rs`、`release/linux/baseline.env`、`release/linux/package.sh`、`README.zh-CN.md`。
- CPUI（克隆于 `/tmp/opencode/research/cpui`）：`README.zh-CN.md`、`Cargo.toml`、`NOTICE`、`docs/zh-CN/{design,testing,theming,performance,versioning,distribution}.md`、`crates/cpui/src/{app,window,theme,file_dialog}.rs`、`crates/cpui/src/ui/{popup,table,tree,list,text_input,canvas}.rs`、`CHANGELOG.md`。
- crates.io API：`cpui`、`cpui-render`、`cpui-icons`、`cpui-test`、`cpui-desktop`、`cpui-notify` 元数据（2026-12-16 查询）。
