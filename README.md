# SVNWorkBench（Rust / CPUI）

将 Python/Tkinter 的 [SVNWorkBench](https://github.com/JustForH/SVNWorkBench) 迁移为仅 Linux 的 Rust 桌面应用：界面使用 [CPUI](https://github.com/DEEIX-AI/cpui) 0.3.0（Winit + 软件渲染，X11 与 Wayland），视觉目标对齐 Winc 的扁平、克制、清晰的质感；功能复刻 TortoiseSVN 核心工作流。

> **当前进度：阶段 1（骨架与 UI 基础）已完成。** 改动列表目前是**示例数据**，还没有调用 `svn`；真实 SVN 命令层将在阶段 2 接入。技术选型见 [`docs/stage-0-tech-selection.md`](docs/stage-0-tech-selection.md)，阶段 1 验证记录见 [`docs/stage-1-report.md`](docs/stage-1-report.md)。

## 阶段 1 已实现

- 基于 CPUI 0.3.0 的 Linux 原生窗口（X11 实测 + 虚拟 KWin Wayland 实测）
- 10 套内置主题（色值与派生算法逐项对齐原版）+ JSON 自定义主题，运行时即时切换、不重建状态、不丢输入/选区/勾选
- 扁平化主题令牌：1px 细边框、`control_height = 32`、小圆角、无立体浮雕、状态色保持语义（修改蓝/新增绿/删除红/冲突橙）
- 中文界面、等宽字体栈（Noto Sans Mono CJK SC 等）、状态栏常驻结果、默认折叠的运行日志
- 基础控件：按钮、单行输入框、复选框、下拉菜单、确认对话框、文件/目录选择对话框、toast 提示
- 自绘 `ChangeList`：虚拟列表、状态着色、独立勾选框命中区、**行选择与勾选完全分离**、Ctrl/Shift 多选、空格批量勾选、键盘移动、右键菜单
- 提交确认框演示（空勾选/空说明拦截，取消/Esc 关闭）
- 无窗口测试（`cpui-test` 0.3.0）覆盖选择/勾选、主题切换保持状态、连续切换、JSON 自定义主题、确认框

### 界面截图

| 晴空（默认） | 樱雾（JSON 自定义） | 深海夜（JSON 自定义 · 暗色） |
|---|---|---|
| ![晴空](docs/images/stage1-clear.png) | ![樱雾](docs/images/stage1-sakura.png) | ![深海夜](docs/images/stage1-ocean.png) |

## 运行

环境要求：Linux x86_64（或 ARM64）、glibc ≥ 2.28、X11 或 Wayland、Rust 1.100.1（`rust-toolchain.toml` 已固定；MSRV 1.89）。

```bash
# 首次构建（依赖较多，需几分钟）
cargo run -p svnwb --bin svnworkbench

# 或先构建再运行
cargo build -p svnwb
./target/debug/svnworkbench

# 带工作副本目录参数（阶段 1 只填入输入框）
./target/debug/svnworkbench /path/to/wc
```

首次运行需要能访问 crates.io 拉取依赖。常用参数与环境变量：

| 变量 | 说明 |
|---|---|
| `SVNWB_CONFIG_DIR` | 覆盖配置目录（默认 `$XDG_CONFIG_HOME/SVNWorkBench` 或 `~/.config/SVNWorkBench`） |
| `SVNWB_THEME` | 启动时使用的主题名（内置或自定义，例如 `深空`） |
| `SVNWB_TRACE_STARTUP` | 设为任意值时在标准错误输出去首帧耗时 `SVNWB_FIRST_FRAME_MS=…` |

## 自定义 JSON 主题

把主题文件放进 `~/.config/SVNWorkBench/themes/*.json`（或 `$SVNWB_CONFIG_DIR/themes/`），在界面右上角 **主题** 菜单点击“重新加载自定义主题”即可看到。

示例见 [`examples/themes/sakura.json`](examples/themes/sakura.json)（浅色）与 [`examples/themes/ocean-night.json`](examples/themes/ocean-night.json)（暗色）：

```bash
mkdir -p ~/.config/SVNWorkBench/themes
cp examples/themes/*.json ~/.config/SVNWorkBench/themes/
```

```json
{
  "name": "樱雾",
  "bg": "#FBF4F6",
  "panel": "#FFFFFF",
  "primary": "#D6557A",
  "primary_active": "#B94466",
  "accent": "#7C6FD6",
  "text": "#2B1B22",
  "text_dim": "#8A7079",
  "border": "#EAD5DC"
}
```

规则：8 个颜色键必填且必须是 `#RRGGBB`；`name` 不能与内置主题重名、最长 32 字符；单文件不超过 64 KiB；明暗属性由 `panel` 亮度自动推断。坏文件会在菜单里提示数量，原因写入日志，不影响其他主题。

## 测试与检查

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

阶段 1 的无窗口 UI 测试在 `crates/svnwb-app/tests/ui_stage1.rs`，核心逻辑（主题、JSON 主题、状态模型、改动列表状态机、路径）单测在 `crates/svnwb-core`。

## 目录结构

```text
.
├── crates/
│   ├── svnwb-core/     纯逻辑：主题色板/对比度、JSON 主题校验、状态模型、改动列表状态机、路径
│   ├── svnwb-app/      CPUI 应用：主题令牌映射、主题注册表、自绘改动列表、主窗口
│   └── svnwb/          可执行入口（二进制名 svnworkbench）
├── docs/               阶段报告与截图
├── examples/themes/    可复制的 JSON 自定义主题示例
├── .github/workflows/  CI（x86_64 + ARM64 测试、X11 + Wayland 冒烟）
└── scripts/            （阶段 6 起）打包与基线校验脚本
```

依赖方向：`svnwb-core` ← `svnwb-app` ← `svnwb`。后续阶段新增 `svnwb-config`、`svnwb-svn`。

## 路线图

- [x] 阶段 0：调研与决策（[报告](docs/stage-0-tech-selection.md)）
- [x] 阶段 1：骨架与 UI 基础
- [ ] 阶段 2：核心 SVN 层（命令封装、XML/编码解析、任务调度、配置、凭据）
- [ ] 阶段 3：主工作副本页（真实改动列表、提交/还原/添加/删除/刷新）
- [ ] 阶段 4：仓库浏览器与检出/更新（懒加载树、集合根索引、set-depth、导出、查看内容）
- [ ] 阶段 5：差异与提交历史（内置差异、编码、meld、版本对比）
- [ ] 阶段 6：凭据/证书、完整 343 项回归测试迁移、AppImage 与 .deb 打包

## 许可证

MIT，见 [`LICENSE`](LICENSE)。原 SVNWorkBench 版权归 JustForH 所有；界面依赖 CPUI（Apache-2.0），发行时随附第三方许可与 NOTICE。SVNWorkBench 名称与图标沿用原项目（MIT）。
