# 阶段 4 报告：仓库浏览器、检出/更新与查看内容

- 日期：2026-12-16
- 状态：**完成**（主流程可用；认证/证书弹窗用于集合根 HTTP 的自动登录留待阶段 6 打磨）。
- 版本：`0.4.0`。

## 1. 本阶段实现

### 1.1 核心层（`svnwb-core` / `svnwb-svn`）

- `svnwb-core::download`：
  - `Depth { Exclude, Immediates, Infinity }`、`TreeDecision`（排除 / 中间展开 / 整棵递归）与 `tree_decision(rel, excludes)`；
  - `classify_local_kind`（none/fresh/same/other/unknown/file）、`restore_roots`、`exclude_paths`。
- `svnwb-svn::local`：`read_local_kind`（快速 `svn info`，毫秒级）、`read_status_have`（`svn status -v --xml`）、`local_dirs`、`safe_join`（拒绝 `..`/绝对路径）、`existing_rel_path`。
- `svnwb-svn::collection`：通过系统 `curl` 读取 mod_dav_svn 网页索引（`--max-time 30`、2 MiB 上限、`--write-out` 状态码）；401/403 先复用 `svn.simple` 同源缓存凭据重试；证书失败返回 `CertError`；`trust_cert` 时 `-k`；非索引/404 返回明确错误。凭据通过 curl stdin 配置传入，不上命令行参数。
- `SvnOp::Download { url, dst, excludes, restore }` + `TaskResult::Downloaded { updated, dst }`：
  - 目标不存在/空目录：`checkout --depth=immediates` → 遍历本地非隐藏子目录：
    命中排除 → `update --set-depth=exclude`；其下有排除子项 → `--set-depth=immediates` 后递归；其余 → `--set-depth=infinity`；最后对排除清单里的单个文件 `--set-depth=exclude` 收尾；
  - 同源工作副本：`update` 整树增量 → 先对 `restore` 顶层化逐项 `--set-depth=infinity` 拉回 → 再对 `excludes` 中存在本地的条目 `--set-depth=exclude`；
  - 异源工作副本：拒绝并展示现有来源与本次来源；普通文件占用：Hub 校验直接拒绝；非空非工作副本目录：任务失败并提示；
  - 日志记录 `[EXCLUDE]`、`[恢复]`、逐条 `update --set-depth=...` 命令。

### 1.2 仓库浏览（主窗口内页面）

- 入口：工作副本页“SVN 地址”行“仓库浏览”按钮打开浏览页（`返回工作台` 收起，状态保留；不干扰主任务 Hub）。
- 独立后台 `BrowserService`（mpsc 线程）：`svn list --xml`、`svn cat`；复用同源缓存凭据与信任证书参数；不占用主 Hub、不触发 BusyError。
- 地址栏：可编辑输入框 + `转到` + `最近` 下拉（最近 10 条，来自配置 `recent_repo_urls`；只有点“转到”/回车/选历史且**读取成功**才记录；支持“清除最近记录”）；`刷新`；`返回工作台`。
- 左侧懒加载目录树：根节点（集合根显示“仓库列表”，否则显示 URL 末段）；点击箭头展开才请求子目录；右侧双击目录/选中树节点导航。
- 右侧条目列表：名称（目录带 `▸` 前缀）、后缀、版本、作者、大小、日期六列；空目录、加载中、读取失败状态；长文本截断。
- 仓库集合根：`svn list` 报“URI 不含仓库名”类错误时自动回退 `BrowserService` 的集合根 HTTP 索引，条目作为仓库目录列出；集合根自身禁止检出/导出/查看提交记录。
- 操作条 + 右键菜单：`检出到…`（目录且非集合根）、`导出到…`（非集合根）、`查看内容`（文件）、`刷新节点`、`复制地址`（复制解码后的可读 URL）、`查看提交记录`（阶段 5 占位）。
- 导出：选择父文件夹 → 目标 `<父目录>/<节点名>`；目标已存在时弹覆盖确认框（`--force` 只覆盖同名文件）；导出走主 Hub（可取消/有日志），成功后 toast“导出完成：路径”，不关浏览页、不写配置。

### 1.3 检出/更新选择对话框

- 打开时加载目标目录的子项（`BrowserService::list`）；行 = 缩进 + 展开箭头 + ☑/☐ + 名称（目录强调色加 `/`）；懒加载子目录；读取失败显示占位。
- 单击名称/行只选中；点 ☑/☐ 切换勾选（作用整棵已加载子树；勾选子项自动补齐祖先）；点箭头或双击目录展开/折叠并懒加载。
- 本地目录输入：每帧仅在文本变化时校验（`read_local_kind`），提示状态：
  - 不存在/空目录 → `开始下载`；同源工作副本 → 读取 `svn status -v --xml` 的 `have` 集合重算勾选，按钮 `更新到所选`（恢复清单 = 已勾选且本地没有的顶层路径）；异源/非空非工作副本/文件占用 → 禁用确认并显示原因。
  - 新检出的初始排除来自配置 `excludes`。
- 确认后：`SvnOp::Download` 走主 Hub（确认后关闭对话框）；成功后回写 `svn_url`、`dst`、`excludes` 到配置，收起仓库浏览回到工作台，toast“下载完成/更新完成，已按所选条目对齐工作副本”，自动刷新状态。

### 1.4 查看内容

- 文件双击或右键/操作条“查看内容” → `BrowserService::cat`（`svn cat` 原始字节）→ 弹窗：
  - 显示节点地址与等宽只读多行文本（`no_wrap`，可选复制）；
  - 编码自动识别（`cat_display`）与 `编码` 下拉手动切换（自动识别 + 8 种编码）；
  - 状态行显示行数/截断提示/编码/二进制提示（二进制不渲染正文）；
  - `关闭` 或 Esc 关闭；读取失败写状态栏 + 日志，不阻塞。

### 1.5 真窗口验证

- 本地 `file://` 仓库实测浏览页（`docs/images/stage4-browser.png`）：地址栏自动带入工作副本来源，左侧树根 `repo`，右侧列出 `src`（目录，版本/作者/日期）与 `readme.txt`（后缀 txt、大小 6 B）。

## 2. 验证记录

```text
cargo fmt --all -- --check                            通过
cargo clippy --workspace --all-targets -- -D warnings 通过
cargo test --workspace --locked                       150 项通过
  svnwb-core 单元测试                 88（新增 download 4）
  svnwb-config 单元测试                9
  svnwb-svn 单元测试                  16（新增 local 3、collection 1）
  svnwb-svn 集合根 HTTP 集成测试        3
  svnwb-svn 假 svn 集成测试            6
  svnwb-svn 真实 svn 集成测试          6（新增 Download 1）
  svnwb-app 单元测试                  10
  svnwb-app 阶段 1 无窗口 UI 测试       8
  svnwb-app 真实工作流 UI 测试          4（新增仓库浏览/检出 1）
```

阶段 4 新增测试要点：

- `hub_real_svn::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts`：
  - 首次检出排除目录 `lib/Win` 与单个文件 `docs/guide.md`：目录被 set-depth 排除、文件收尾排除，其他文件/目录完整；日志含 `checkout --depth=immediates`、`update --set-depth=immediates lib`、`--set-depth=exclude`；
  - 同源更新：先恢复 `lib/Win` 与 `docs/guide.md`（`--set-depth=infinity`），再排除 `lib/Mips`；
  - 单文件 `a.txt` 先排除（磁盘消失、其他保留）再恢复（内容回来）；
  - 异源仓库目标报错同时含两个来源；文件占位被 Hub 校验拒绝；非空非工作副本目录失败并提示。
- `collection.rs`（本地临时 HTTP 服务 + curl）：公开索引解析（含 `repo%20b` 地址）；401 无凭据返回 `NeedAuth`；写入同源 `svn.simple` 凭据后 Basic Auth 复用成功；异源凭据不匹配仍 `NeedAuth`；HTML 页/404 返回明确 `Failed`。
- `ui_real_workflow::repo_browser_lazy_tree_cat_and_checkout_with_exclusion`（真实 repo + 无窗口 CPUI 驱动）：
  - 启动 → 点“仓库浏览”→ 根列表 2 项（docs 目录 + readme.txt）；
  - 双击 docs 懒加载（sub 目录 + guide.md）；双击 guide.md 打开“查看内容”弹窗（状态“共 2 行”，编码菜单/关闭可用）；
  - 点树根回到根；选中 docs → “检出到…”→ 弹窗加载 2 行（2 个 ☑）→ 取消勾选 sub → 填本地目录 → 按钮可用 → “开始下载”；
  - 下载完成自动收起浏览、回到工作台、更新 `wc_path`/`svn_url`/配置，列表刷新为干净；磁盘仅 `guide.md`、`sub` 被排除；配置 `excludes=["sub"]`、`dst`/`svn_url` 正确。

## 3. 已知限制

1. 集合根 HTTP 遇到 401 且没有缓存凭据/403/证书错误时，当前返回明确错误信息（提示需要登录/证书信任），**尚未在浏览流程中弹出认证/证书对话框并重试**；Runner 的认证/证书重试已在主 Hub 完整实现，阶段 6 把浏览服务接入同一弹窗链路。
2. 左侧目录树点击节点只导航当前目录，不展开整棵树；展开/折叠由行首箭头控制；未做树节点右键菜单（右键菜单在右侧列表/操作条覆盖全部功能）。
3. 检出对话框的本地排除状态仍是在切换为同源工作副本时同步读取 `svn status -v --xml`（大工作副本可能阻塞数百毫秒）；Python 版的后台补读优化列入阶段 6 打磨。
4. 检出对话框宽度受 CPUI 内置 dialog 512px 限制，深层目录名会截断；阶段 6 可改为自定义宽面板。
5. 查看内容弹窗未设置焦点自动进入文本区快捷键（只读 TextInput 点击后可选中复制；右键菜单阶段 6 补齐）。
6. 导出文件/文件夹选择依赖系统文件对话框（portal/zenity/kdialog），无窗口 UI 测试未覆盖该选择分支；Hub 层 `Export` 已由真实 svn 测试覆盖。

## 4. 阶段 5 计划

1. 提交历史窗口/页面：`svn log --xml -v -l N -r HEAD:1`、提交列表（修订/作者/时间/说明首行）、完整提交说明区、改动文件列表、选中/双击对比。
2. 内置差异窗口：虚拟化彩色差异视图、编码自动识别、2 万行截断、复制/全选/右键复制；从改动列表双击与提交历史打开。
3. 单文件对比与 meld：按仓库地址 `svn diff -c N <file_url>`；meld 两版原始内容（`svn cat -r N-1@N-1` / `-r N@N`，缺失侧写空文件）；对比方式 ask/meld/builtin 与记住选择；“查看提交历史”从工作副本/仓库浏览器接入。
4. 继续扩充真实工作流 UI 测试与 `docs/test-mapping.md`。
