# 阶段 5 报告：提交历史、内置差异视图与 meld 对比

- 日期：2026-12-16
- 状态：**完成**
- 版本：`0.5.0`

## 1. 本阶段实现

### 1.1 SVN 层

- `SvnOp::LogDiff { rev, target }`（`LogDiffTarget::{Whole, File}`）：
  - 整版本：`svn diff --internal-diff -c N [url | 工作副本]`，始终走内置差异窗口；
  - 单文件：一律用仓库地址 `svn diff --internal-diff -c N <file_url>`，避免本地节点不存在导致 E155010。
- `SvnOp::MeldPair { url, rev, left, right }` + `TaskResult::Pair { left, right }`：
  - 通过 `svn cat -r N-1@N-1` / `svn cat -r N@N` 把两版原始内容导出到临时文件；
  - 本版本新增文件（上一版侧 160013/E200009 不存在）写空文件；其他错误清理临时文件并上抛。

### 1.2 提交历史弹窗（`提交历史 · 标签`）

- 入口：工作副本页“显示日志”；改动列表右键“查看提交历史”（有仓库地址且文件已版本控制时按文件 URL，否则回退工作副本）；仓库浏览器右键“查看提交记录”（集合根禁用）。
- `svn log --xml -v -l N -r HEAD:1`：N 可在弹窗内修改（1..2000，默认 50）后“刷新”；显示仓库 URL、记录条数/上限。
- 提交列表：`r<修订>  作者  日期(前16字符)  说明首行`，等宽字体、最新在前；单击选中，双击对比整版本。
- 下半区：完整提交说明只读文本区、改动文件列表（`M /path` 等，单击选中高亮，双击对比单文件）。
- “对比改动”：有选中文件行时按对比方式比较单文件；否则对比整版本。“关闭”/Esc 关闭。

### 1.3 内置差异视图

- 标题 `差异对比 · <说明>`，状态行 `新增 N 行 · 删除 M 行 · K 个变更块`；
- 虚拟化行列表（行高 20）：`+++ / --- / Index:` 弱化色、`@@` 蓝色、`+` 绿色、`-` 红色、正文默认色，等宽字体，横向截断；
- 超过 20000 行截断并显示 `差异过大，仅显示前 20000 行（共 N 行）`提示；
- “复制全部”复制完整差异文本到剪贴板并更新状态栏；“关闭”/Esc 关闭；
- 真实工作流截图：`docs/images/stage5-diff.png`（整版本 r1 对比 r0）。

### 1.4 对比方式与 meld

- 沿用配置 `diff_tool`：`ask` / `meld` / `builtin`；找不到 `meld` 时自动回退内置窗口。
- 改动列表双击/右键“用内置窗口对比” / “用 meld 对比”：
  - 新增/未版本控制/忽略文件：内置视图直接生成 `+` 行差异（二进制提示不显示正文）或 meld 左空文件右本地文件；
  - 已版本控制文件：内置 `SvnOp::Diff`；meld 先用 `SvnOp::Cat` 导出 BASE 临时文件（`MeldBaseline`），再启动 `meld <base> <local>`。
- 提交历史单文件对比：`ask` 时弹“选择对比方式”窗口（勾选“记住我的选择”会写回配置并持久化），可选内置或 meld；整版本对比不询问。
- 启动 meld 后异步回收子进程（不阻塞 UI），运行日志记录左右临时文件路径；启动失败 toast 报错。
- 临时文件统一放在 `$TMPDIR/SVNWorkBench-<user>-tmp/`，文件名带标签/PID/序号/安全化目标名。

## 2. 验证记录

```text
cargo fmt --all -- --check                            通过
cargo clippy --workspace --all-targets -- -D warnings 通过
cargo test --workspace --locked                       152 项通过
  svnwb-core 单元测试                 88
  svnwb-config 单元测试                9
  svnwb-svn 单元测试                  16
  svnwb-svn 集合根 HTTP 集成测试        3
  svnwb-svn 假 svn 集成测试            6
  svnwb-svn 真实 svn 集成测试          7（新增 LogDiff/MeldPair 1）
  svnwb-app 单元测试                  10
  svnwb-app 阶段 1 无窗口 UI 测试       8
  svnwb-app 真实工作流 UI 测试          5（新增日志/差异 1）
```

阶段 5 新增测试要点：

- `hub_real_svn::log_diff_and_meld_pair_diff_a_commit_against_its_parent`：
  - 整版本对比 r2 相比 r1 包含 `+v2` 与 `+brand new`，stats 为新增 2 行/2 个变更块；
  - 单文件对比只含 `a.txt`，不含 `new.txt`；
  - meld 两版内容：left = r1 内容、right = r2 内容；本版本新增文件左侧为空文件。
- `ui_real_workflow::change_list_diff_log_whole_and_file_diff_workflow`（真实 repo + 无窗口驱动）：
  - 本地修改 `a.txt` → 双击改动列表行 →（若弹对比方式选择则选内置）→ 差异弹窗标题 `a.txt`，含 `+local change`，关闭；
  - 点“显示日志”→ 弹窗 `提交历史 · wc`，修订列表 `["2", "1"]`；
  - 未选文件点“对比改动”→ 整版本 `r2 相比上一版本 r1` 含 `+line2`，关闭；
  - 重开日志 → 单击文件行 `M /a.txt`（选中态持久）→ “对比改动”→ 单文件差异标题含 `r2 相比上一版本 r1` 与 `a.txt`，只含该文件改动，关闭。

## 3. 已知限制

1. 内置差异视图目前是虚拟化只读行列表，支持复制全部；单行/选区复制与右键菜单复制留待阶段 6 或后续版本。
2. 整版本对比始终使用内置窗口（与原版一致），不提供整版本 meld 入口。
3. `meld` 启动为 fire-and-forget，等待子进程退出仅用于回收资源；临时文件不自动清理（位于 `/tmp` 下按用户隔离目录，阶段 6 可增加过期清理）。
4. 日志“条数”输入非法时回退默认 50 并夹紧到 1..2000；过于频繁刷新仍复用主 Hub 的单任务限制（任务进行中显示忙碌提示）。
5. 提交历史文件路径按仓库根拼接 URL；对于 `svn log` 返回的非仓库根相对路径（极少见的 old-style）会回退整版本对比并提示。

## 4. 阶段 6 计划

1. 凭据管理窗口（读取 `svn.simple` 同源缓存凭据、删除/查看，不泄露密码）。
2. 343 项 Python 回归测试逐条映射清点（`E2E-001`…`THEME-056`），补齐可在无窗口/真实 `svn` 环境自动覆盖的缺口。
3. 打包：`dist/` 生成 `.deb`（`dpkg-deb`）与 AppImage（有 `appimagetool`/`linuxdeploy` 时构建，否则提供脚本并在 CI 构建）；desktop 文件、图标、许可与 NOTICE。
4. 本机 X11 冒烟、KWin 虚拟 Wayland 冒烟、CI 复核（x86_64 + ARM64、X11/Wayland、打包产物）。
5. 最终报告与发布说明。
