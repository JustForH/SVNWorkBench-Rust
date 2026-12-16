# 阶段 6 报告：凭据管理、343 项回归映射与 Linux 打包

- 日期：2026-12-16
- 状态：**完成**（全部 6 个阶段结束）
- 版本：`0.6.0`

## 1. 本阶段实现

### 1.1 登录凭据管理（“账号管理”）

- 顶栏“账号管理”打开窗口内模态“SVN 登录凭据”对话框（`credentials`）：
  - 显示 `SVNWB_SUBVERSION_DIR` / `~/.subversion` 下的 `auth/svn.simple` 缓存目录；
  - 列表三列：用户名（空显示“（未记录）”）、凭据名称（`svn:realmstring`，空则退回用户名/文件名）、缓存文件；
  - 单击选中高亮，未选中时“删除所选…”禁用；`刷新` 重新读取列表；`关闭`/Esc 关闭；
  - “删除所选…”先弹出危险确认框“删除登录凭据”，正文展示将删除的凭据名称与影响（svn 下次连接会重新询问用户名/密码）；确认后删除对应文件、立即刷新列表并在弹窗内提示“已删除 N 条…（剩余 M 条）”，失败项逐条列出并标红提示；取消不删除。
- 复用 `svnwb-core::auth`（`list_credentials` / `delete_credential`）并暴露 `WorkbenchApp::with_auth_dir` 供测试隔离真实 `~/.subversion`。
- 真窗口截图：`docs/images/stage6-credentials.png`。

### 1.2 检出选择框补齐批量操作

- 检出/更新对话框新增“全部勾选 / 全部取消 / 反选”与“已勾选 n/总数”计数，配合原有文件级勾选与懒加载树；不改变既有逐行点击行为。

### 1.3 343 项原回归测试逐条映射

`docs/test-mapping.md` 已按源脚本顺序逐条枚举为 343 个稳定 ID（`E2E-001`…`THM-056`），每项给出源断言内容、Rust 测试或实现落点、状态与备注：

| 源脚本 | 源项数 | auto | partial | manual | adapted |
|---|---:|---:|---:|---:|---:|
| `tests/test_e2e.py` | 60 | 44 | 15 | 0 | 1 |
| `tests/test_repo_browser.py` | 133 | 62 | 56 | 0 | 15 |
| `tests/test_log_view.py` | 31 | 14 | 16 | 0 | 1 |
| `tests/test_dialogs.py` | 50 | 24 | 16 | 0 | 10 |
| `tests/test_browse.py` | 4 | 0 | 0 | 0 | 4 |
| `tests/test_shortcuts.py` | 9 | 1 | 0 | 0 | 8 |
| `tests/test_theme.py` | 56 | 35 | 9 | 0 | 12 |
| **合计** | **343** | **180** | **112** | **0** | **51** |

- `auto`：已有 Rust 自动测试直接覆盖等价行为；
- `partial`：核心逻辑/主路径已自动测试，剩余为 Tk 专属交互细节、特定环境分支或重构后未单列断言的路径（逐条在备注注明）；
- `adapted`：Tk/Tkinter 专属实现（独立 Toplevel/transient/ttk/PhotoImage/Combobox/Tk Menu/`_root`/zenity 封装等）在 CPUI 重构中不适用，由 CPUI 原生能力或单窗口/页内模态/打包方案等价替代；
- `manual`：本版因单窗口与页内模态重构，原 WM 依赖项并入 `adapted`，并以真窗口冒烟覆盖。

阶段 6 新增/补齐的自动化测试：

- `ui_stage6::credentials_dialog_lists_confirms_and_deletes_cached_credentials`：凭据列表/三列内容、未选中禁用、删除确认展示名称、取消保留、确认删除并刷新保留未选中项、关闭。
- `ui_stage6::text_input_ctrl_a_selects_all_and_typing_replaces`：CPUI 文本输入 Ctrl+A 全选后输入替换（对应 `KEY-001/008/009`）。
- `ui_real_workflow::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` 增补“全部取消 → 全部勾选 → 单行取消”断言（对应 `RB-096`）。

### 1.4 打包与发行物

- 新增 `assets/svnworkbench.svg` 图标（512 标量，rsvg 可转 256 PNG）、`assets/svnworkbench.desktop`（通过 `desktop-file-validate`）、`NOTICE`（MIT + 第三方 CPUI/Apache-2.0 与 Rust crates 声明）。
- `scripts/build-deb.sh`：`cargo build --release --locked -p svnwb` 后用 `dpkg-deb --root-owner-group`（旧版回退 `fakeroot`）生成 `.deb`；内容：
  - `/usr/bin/svnworkbench`
  - `/usr/share/applications/svnworkbench.desktop`
  - `/usr/share/icons/hicolor/scalable/apps/svnworkbench.svg` 与 `256x256/apps/svnworkbench.png`
  - `/usr/share/doc/svnworkbench/{copyright,LICENSE,NOTICE}`
  - 依赖：`libc6 (>= 2.28)`、`libgcc-s1 | libgcc1`、`libfontconfig1`、`libxkbcommon0`、`libwayland-client0`、`libx11-6`、`subversion | svn`；推荐 `zenity, meld`。
- `scripts/build-appimage.sh`：生成 `SVNWorkBench.AppDir`（`AppRun`、`usr/bin/svnworkbench`、desktop、svg/png 图标、许可文档）并用 `appimagetool` 打包；本机无工具时下载 AppImageKit continuous 工具到 `target/tools/` 并解包执行（`--appimage-extract`，不依赖 FUSE）。
- 本机已构建产物（已被 `.gitignore` 忽略，可由脚本重新生成）：

```text
dist/svnworkbench_0.6.0-1_amd64.deb                       3,253,500 B
  sha256 554b48371e2d23090a38e263341b2e0e2ea450e86afd9e35473aa9084319b829
dist/SVNWorkBench-0.6.0-x86_64.AppImage                   4,789,440 B
  sha256 5efbb34f1d8359e6ea28e8c7aee31224e99a208992e837f1516b621f461fef98
```

- `.github/workflows/ci.yml` 新增 `package` job（`needs: test`）：x64（ubuntu-24.04）与 arm64（ubuntu-24.04-arm）分别构建 `.deb` 与 AppImage 并通过 `actions/upload-artifact@v4` 上传；现有 `test`（x64/arm64）与 `linux-smoke`（Xvfb + headless Weston）保留。

## 2. 验证记录

```text
cargo fmt --all -- --check                            通过
cargo clippy --workspace --all-targets -- -D warnings 通过
cargo test --workspace --locked                       154 项通过
  svnwb-core 单元测试                 88
  svnwb-config 单元测试                9
  svnwb-svn 单元测试                  16
  svnwb-svn 集合根 HTTP 集成测试        3
  svnwb-svn 假 svn 集成测试            6
  svnwb-svn 真实 svn 集成测试          7
  svnwb-app 单元测试                  10
  svnwb-app 阶段 1 无窗口 UI 测试       8
  svnwb-app 阶段 6 无窗口 UI 测试       2
  svnwb-app 真实工作流 UI 测试          5
```

真窗口与打包冒烟记录：

- **X11（本机 DDE/KWin，DISPLAY=:0）**：release 二进制启动真实工作副本，`SVNWB_FIRST_FRAME_MS=694.70`、`SVNWB_FIRST_UPDATE_MS=694.64`；“账号管理”弹窗列表正确显示 `alice` / `<https://svn.example.com:8443> Ex…` / `aaaa`（截图 `docs/images/stage6-credentials.png`）。
- **Wayland（嵌套 `kwin_wayland --virtual --socket wayland-svnwb`）**：`SVNWB_BENCH_QUIT=1` 启动退出 0，`SVNWB_FIRST_FRAME_MS=972.25`、`SVNWB_FIRST_UPDATE_MS=972.18`。
- **.deb 冒烟**：`dpkg-deb -x` 解出后 `usr/bin/svnworkbench --version` 输出 `svnworkbench 0.6.0`；`dpkg-deb -I` 控制信息与文件清单正确。
- **AppImage 冒烟**：`SVNWorkBench-0.6.0-x86_64.AppImage --version` 输出 `svnworkbench 0.6.0`；`APPIMAGE_EXTRACT_AND_RUN=1` 在 X11 下输出首帧打点。
- `desktop-file-validate assets/svnworkbench.desktop` 通过。

## 3. 已知限制（全项目汇总）

1. **后台事件仍未直接接入 `cpui::Waker`**：采用 50ms 轮询 `drain_hub_events`/`drain_browser_events`（空闲不重绘），功能正确但任务完成提示最多延迟约 50ms。
2. **失焦/外部目录变化自动反查未接入**：工作副本页启动时反查、手动“刷新”与任务后自动刷新已实现；原版“窗口激活时自动反查地址并刷新”未自动触发。
3. **仓库集合根 HTTP 认证/证书弹窗重试未接入浏览流程**：401 无缓存凭据/403/证书失败返回明确错误提示；主 Hub 的认证/证书重试已完整实现，浏览服务尚未复用同一弹窗链路。
4. **检出/更新对话框同源工作副本的本地状态同步读取**：`read_status_have` 在目录变化时同步执行，大工作副本可能有数百毫秒停顿；原版后台补读优化未移植。对话框仍受 CPUI 内置 512px 宽度限制，深层路径会截断。
5. **界面重构差异**：仓库浏览为主窗口内页面；提交历史、差异、查看内容、检出、凭据均为窗口内模态；不保留 Tk 的子 Toplevel、transient、可撕下菜单、ttk 样式表与 Combobox 下拉实现。原版“行选区/右键复制”在内置差异与查看内容弹窗中简化为“复制全部/关闭”（日志区只读不可选中，可打开日志文件复制）。
6. **临时文件清理**：meld 两版内容与 BASE 导出放在 `/tmp/SVNWorkBench-<user>-tmp/`，不随退出递归清理（保持 meld 仍可读取）；阶段 6 未加定时清理。
7. **`partial` 映射项**：112 项 partial 的逐条缺口见 `docs/test-mapping.md` 备注，主要是 Tk 专属菜单/快捷键/滚动/窗口行为在 CPUI 单窗口设计中的对应差异或未单列 UI 断言的路径；不宣称 343 项全部为逐像素自动等价。
8. **打包产物未入库**：`dist/*.deb`、`dist/*.AppImage` 由脚本生成并被 `.gitignore` 忽略；本机已实际产出并冒烟。AppImage 内含二进制与桌面元数据，仍依赖系统的 glibc、X11/Wayland 库、fontconfig 与 `svn` 命令行；未内嵌 Subversion 客户端。
9. **CI 未在 GitHub 实际运行**：本地仓库无远端，`test`/`linux-smoke`/`package` workflow 尚未由 GitHub 触发验证；本机已验证 x64 的打包脚本与冒烟命令。ARM64 打包依赖 `ubuntu-24.04-arm` runner 与 AppImageKit 的 aarch64 工具下载。
10. **大差异与 2 万行截断**：核心 `cat_display` 截断有单测；差异弹窗 `truncate_lines` 的 20000 行截断未单列自动断言。

## 4. 交付清单

- 代码：`crates/svnwb-core`、`svnwb-config`、`svnwb-svn`、`svnwb-app`、`svnwb`，版本 `0.6.0`。
- 测试：154 项全通过（含真实 `svn`/`svnadmin`、假 svn、集合根 HTTP、无窗口 CPUI UI、真实工作流）。
- 文档：阶段 0–6 报告、`docs/test-mapping.md`（343 项逐条）、README、截图（阶段 1–6）。
- 发行：`assets/` 图标与 desktop、`NOTICE`、`scripts/build-deb.sh`、`scripts/build-appimage.sh`、`dist/` 已生成的 `.deb` 与 `.AppImage`、CI 打包 job。
