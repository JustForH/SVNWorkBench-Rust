# v0.7.0 界面重构报告：Winc 主题、图标体系与 TortoiseSVN 工作流深化

- 日期：2026-12-17
- 版本：`0.7.0`
- 范围：放弃旧 10 套皮肤；主题直接对齐 Winc 四套配色；重做主窗口布局与交互；接入完整线性图标；统一入口 + 命令面板；补齐 TortoiseSVN 核心操作。

## 1. 主题：直接采用 Winc 原始令牌

### 1.1 四套内置主题

`svnwb-core::theme` 重写为 Winc 令牌模型：每套主题保存 `frame / card / popup / text / muted / dim / accent / accent_fill / selection / error / warning / git[5]`，再由统一规则派生边框、悬停、选中、禁用与差异色。

| 主题 | 类型 | frame | card | popup | accent | accent_fill | selection |
|---|---|---|---|---|---|---|---|
| 晴昼（默认） | 浅色 | `#E9EBEF` | `#FBFBFC` | `#FFFFFF` | `#2B66D2` | `#2B66D2` | `#C9DCFA` |
| 宣纸 | 暖浅色 | `#EAE6DE` | `#F7F4EE` | `#FCFAF6` | `#2A62C8` | `#2A62C8` | `#D6E0EE` |
| 夜航 | 深色 | `#15171C` | `#1B1E24` | `#23272E` | `#78AEF2` | `#3D6FC4` | `#2C4468` |
| 远山 | 深色 | `#1E2127` | `#252930` | `#2C3038` | `#7DB2F2` | `#4472C2` | `#35496B` |

语义状态色同样沿用 Winc 的 Git 状态色（修改 / 新增 / 删除 / 冲突 / 未跟踪），差异视图新增绿色底、删除中性灰底、hunk 蓝色等取自 Winc 的 DiffShade 思路。所有四套主题通过对比度约束测试：正文 ≥ 7:1、主按钮文字 ≥ 3.5:1、状态色 ≥ 3.5:1、选中行正文 ≥ 4:1。

### 1.2 与 CPUI 的映射

- `Theme.background = frame_bg`，`Theme.surface = popup_bg`（对话框/菜单/输入框用浮层底色，卡片用 `card_bg` 手绘）；
- `Theme.accent = accent_fill`（主按钮）、`Theme.accent_foreground = on_accent`；
- 圆角对齐 Winc：`radius_sm=4 / radius=6 / radius_lg=12`；`control_height=30`、`row_height=32`；
- `motion = 0.12`：菜单、对话框、主题切换带轻量过渡（测试需要多推进几帧 / `settle()`）；
- `selection` 使用 Winc 选区色；`danger/success/warning` 使用主题语义色。

### 1.3 迁移与自定义主题

- 旧配置中的内置主题名在加载时自动迁移：`晴空/青野/暖阳/青竹 → 晴昼`、`素纸/原木 → 宣纸`、`深空/极光 → 夜航`、`雾灰/暗金 → 远山`。
- JSON 自定义主题（8 个基础色键）仍支持，由同一套 Winc 规则派生完整色板；主题菜单中 4 套内置 + 自定义按名称排序显示，当前主题用勾选图标标记。

## 2. 主窗口重构

### 2.1 外壳

- 窗框底线 `frame` 上放置 **两张大圆角卡片**：左侧 220px 侧栏卡片 + 右侧主内容卡片（12px 圆角、1px 细边），移除了旧版表单卡片 + 大工具条堆叠。
- **顶栏**：品牌圆角块（分支图标）+ 名称/版本；当前仓库摘要 pill；右侧仅保留图标按钮：刷新（随页面切换为刷新工作副本或当前仓库目录）、命令面板（`Ctrl+K`）、主题（太阳/月亮）、账号管理、更多操作。
- **左侧栏**：
  - 仓库标识块（强调色圆角图标 + 仓库简称 + 工作副本名 + 工作副本设置按钮）；
  - 导航：`工作副本`（带未提交数量徽标）、`仓库浏览`、`显示日志`，当前页有强调色柔和底；
  - 快速操作：`更新`、`添加`、`还原`、`删除`；
  - 底部：`信任自签名证书` 复选框与主题说明。
- **状态栏**：高度降至 32px，左侧状态点 + 状态文案，右侧结果 pill（成功/警告/错误语义图标 + 文本）与取消任务按钮。

### 2.2 工作副本页

- 页头标题「本地改动」+ 工作副本路径；
- 改动列表卡片（浮层底色 + 8px 圆角）：状态列改为 **语义图标 + 短标签**（修改/新增/删除/冲突等），路径前按文件扩展名显示文件类型图标；无改动时显示成功图标 +「工作副本干净」空状态；
- 提交区整合为底部输入条：提交说明输入框 + 已勾选计数 + 右侧主按钮「提交」。

### 2.3 仓库浏览页

- 页头标题 + 当前路径摘要 + 集合根徽标；
- 地址输入（前置文件夹图标）+ 主按钮「转到」+「最近」历史菜单；
- 操作条：「检出到…」「导出到…」「查看内容」+ 图标化「仓库更多操作」（刷新节点 / 复制地址）；
- 双卡片：左侧目录树（236px，箭头/展开图标、文件夹图标、集合根警告色）与右侧文件列表（文件类型图标、名称、后缀、版本、作者、大小、日期格式化）；空目录/加载中/读取失败均有独立图标空状态。

### 2.4 图标体系（`crates/svnwb-app/src/icons.rs`）

- 文件图标：目录（Folder）、代码/标记（FileCode）、图片（FileImage）、压缩归档（FileArchive）、配置（FileConfig）、JSON、Markdown、文本、二进制、字体、音频、视频、默认文件（File）；
- SVN 状态图标：修改（Edit）、新增（Plus）、删除（Trash）、冲突（Alert）、缺失/阻碍（Alert）、未版本化（FilePlus）、忽略（EyeOff）、正常（Check）、外部（Check）、未知（Circle）；
- 主题明暗图标：Sun / Moon；所有按钮、菜单、列表行、差异行、日志与状态栏统一使用 CPUI 线性图标。

### 2.5 统一入口与命令面板

- 顶栏「更多操作」收入：**工作副本与仓库设置…、更新到版本…、切换 / 重定位…、创建分支 / 标签…、清理工作副本…、解决冲突…、信任/取消信任自签名证书、展开/收起运行日志**。（v0.8.0 起移除“日志文件位置”及所有日志文件功能。）
- `Ctrl+K` 或顶栏搜索按钮打开 **命令面板**：输入过滤（13 项命令覆盖页面导航、刷新/更新、提交历史、全部新工作流、凭据、主题轮换），`↑/↓` 选择、`Enter` 执行、`Esc` 关闭；点击行同样执行。

## 3. TortoiseSVN 核心工作流深化

| 工作流 | SVN 命令 | 校验/行为 | 入口 |
|---|---|---|---|
| 更新到版本 | `svn update --accept postpone -r REV --depth={infinity,immediates,files,empty}` | REV 仅接受 HEAD 或非负整数；成功后刷新状态 | 更多操作、命令面板、提交历史「更新到该版本」 |
| 清理工作副本 | `svn cleanup [--vacuum-pristines]` | 可选压缩原始副本；完成后刷新状态 | 更多操作、命令面板 |
| 解决冲突 | `svn resolve --accept {working,base,mine-full,theirs-full,merged} -- PATHS` | 自动收集冲突条目并列出，无冲突时提示；完成后刷新状态 | 更多操作、命令面板 |
| 切换 | `svn switch --accept postpone URL` | 成功后回写/反查新地址、记入最近地址并刷新 | 更多操作、命令面板 |
| 重定位 | `svn relocate FROM TO` | 拒绝相同地址；完成后重新反查地址并刷新 | 更多操作「切换 / 重定位…」 |
| 创建分支 / 标签 | `svn copy --parents FROM TO -m MESSAGE` | 服务器端 URL 复制；可选“创建后切换工作副本到新地址” | 更多操作、命令面板 |
| 撤销版本改动 | `svn merge --accept postpone -c -N URL` | 从提交历史选中版本 → 危险确认框 → 仅修改本地工作副本并提示待提交 | 提交历史弹窗 |
| 工作副本与仓库设置 | 保存路径/地址 → `svn info` 反查 → `svn status` | 校验本地目录存在；留空地址可由工作副本自动读取 | 侧栏设置按钮、更多操作、命令面板 |

新增/深化 UI 状态与结果处理：`PendingKind::{UpdateToRevision, Cleanup, Resolve, Switch, Relocate, BranchTag, ReverseMerge}`、`ConfirmAction::ReverseMerge`；检出/更新/提交/还原/删除等原有流程保持兼容。

## 4. 截图

| 浅色工作副本 | 浅色仓库浏览 |
|---|---|
| ![晴昼工作副本](images/redesign-light-workspace.png) | ![仓库浏览](images/redesign-light-repo.png) |

| 深色（Winc 夜航） | 命令面板 |
|---|---|
| ![夜航](images/redesign-dark-workspace.png) | ![命令面板](images/redesign-command-palette.png) |

![提交历史弹窗](images/redesign-log-dialog.png)

## 5. 验证

```text
cargo fmt --all -- --check                             通过
cargo clippy --workspace --all-targets -- -D warnings  通过
cargo test --workspace --locked                        168 项通过
  svnwb-core 单元测试           88（主题 8 项 Winc/对比度/迁移/自定义）
  svnwb-config 单元测试          9（旧主题名迁移、自定义名保留）
  svnwb-svn 单元测试            18（新增命令参数/校验 2 项）
  svnwb-svn collection 集成      3
  svnwb-svn 假 svn 集成          6
  svnwb-svn 真实 svn 集成        9（新增 2 项 Tortoise 工作流/冲突解决）
  svnwb-app 单元测试            12（新增图标映射 2 项）
  svnwb-app ui_stage1            8
  svnwb-app ui_stage6            2
  svnwb-app ui_redesign          5（Winc 外壳/命令面板/弹窗/暗色切换/图标）
  svnwb-app ui_tortoise          3（更新到版本/清理/分支/切换/日志撤销/冲突解决）
  svnwb-app ui_real_workflow     5
```

手工/真窗口冒烟：

- X11（DDE/KWin，`DISPLAY=:0`）release 构建 + 真实 `file://` 仓库：`SVNWB_FIRST_FRAME_MS=132.19`、`SVNWB_FIRST_UPDATE_MS=132.12`；浅色与夜航暗色截图（见上），仓库浏览、提交历史与命令面板显示正常。
- Wayland（嵌套 `kwin_wayland --virtual --socket wayland-svnwb7`）：`SVNWB_BENCH_QUIT=1` 启动退出 0，`SVNWB_FIRST_FRAME_MS=970.66`。
- 0.7.0 打包产物（`.gitignore` 忽略 `dist/` 产物，可由 `scripts/build-deb.sh` / `scripts/build-appimage.sh` 重新生成）：
  - `dist/svnworkbench_0.7.0-1_amd64.deb`（3.2 MB，sha256 `1d318e6cc68a6d77ac6f6534f7a05d0ba22114a2ac5739e5116cd0b9e1423493`），解包后 `svnworkbench --version` 输出 `0.7.0`；
  - `dist/SVNWorkBench-0.7.0-x86_64.AppImage`（4.7 MB，sha256 `38b6fcf5c984a3676304c6191541eae6c4767aacc342e64362be885d11e23a85`），`--version` 输出 `0.7.0`。

## 6. 已知限制

1. 对话框仍受 CPUI 内置 `dialog` 的 512px 宽度上限约束；主窗口、仓库浏览、命令面板不受影响。
2. 提交历史 / 差异 / 查看内容 / 检出 / 凭据仍为窗口内模态弹窗，而非独立页；`Esc` 可关闭。
3. 更新与切换后的地址刷新依赖 `svn info`，未做本地工作副本变更监听（需手动刷新或任务后刷新）。
4. 「解决冲突」先收集 `status` 中的冲突条目再统一执行 `resolve --accept`，不含逐文件三方合并编辑器集成；merge 冲突期间会保留冲突标记（`working` 模式）。
5. 「创建分支 / 标签」仅支持仓库内 URL 复制；重定位针对仓库根搬迁；不含完整 Cherry-pick / Reintegrate 合并向导、属性编辑（proplist/propset）与锁定/解锁。
6. 命令面板目前索引固定动作（不含工作副本内文件快速跳转）。
7. 旧的 `docs/test-mapping.md` 仍按阶段 6 口径保留 343 条源断言映射；其中引用的旧主题测试名与阶段 1 预览截图属于历史记录，当前实现以本报告与测试套件为准。
