# 阶段 1 报告：骨架与 UI 基础

- 日期：2026-12-16
- 决策依据：D1-A（新建 workspace + CPUI）、D2-A（MIT）、D3-A（不含编辑器）、D4-A（沿用 SVNWorkBench 身份）、D5-A（CI + 本机 Wayland 冒烟）
- 状态：**完成**。本阶段交付可运行窗口、主题系统与基础控件；改动列表为示例数据，SVN 命令层从阶段 2 接入。

## 1. 交付物

| 路径 | 内容 |
|---|---|
| `Cargo.toml` / `Cargo.lock` / `rust-toolchain.toml` | Rust workspace，edition 2024，MSRV 1.89，工具链固定 `1.100.1`，CPUI 锁定 `=0.3.0` |
| `crates/svnwb-core` | 纯逻辑：10 套内置主题与派生色板、对比度计算、JSON 主题解析与校验、状态模型、改动列表交互状态机、配置/主题目录约定 |
| `crates/svnwb-app` | CPUI 应用：主题令牌映射、主题注册表、自绘 `ChangeList`、阶段 1 主窗口、无窗口 UI 测试 |
| `crates/svnwb` | 可执行入口，二进制名 `svnworkbench`，支持 `--help` / `--version` / 可选工作副本目录参数 |
| `examples/themes/` | JSON 自定义主题示例：`sakura.json`（浅色）、`ocean-night.json`（暗色） |
| `.github/workflows/ci.yml` | x86_64 + ARM64 测试；X11（Xvfb）与 headless Wayland（Weston）冒烟 |
| `docs/images/stage1-*.png` | 真窗口截图：晴空、樱雾（JSON 自定义）、深海夜（JSON 自定义暗色） |
| `README.md` | 运行、测试、自定义主题与阶段路线图 |

## 2. 实现要点

### 2.1 主题系统

- **10 套内置皮肤**：青野、晴空、深空、暖阳、素纸、极光、原木、青竹、雾灰、暗金；色值、固定顺序、默认“晴空”与原 SVNWorkBench 一致。
- **派生算法逐项移植**：`mix`、`luminance`、`contrast_ratio`、`is_dark`、`readable_on`、`ensure_contrast`、`tint_for_text` 用 `f64` 与 Python round-half-even 对齐；状态色保持语义（修改蓝/新增绿/删除红/冲突橙/灰），深色皮肤自动提亮。
- **对比度契约**：单测锁定正文/面板 ≥ 3.5、主色上文字 ≥ 2.8、选中行/正文 ≥ 2.2、状态色/面板 ≥ 3.49。
- **JSON 自定义主题**：8 个基础键；严格校验 `#RRGGBB`、名称非空且不与内置重名、最长 32 字符、文件 ≤ 64 KiB；坏文件跳过并记录原因，不影响其他主题；明暗由 `panel` 亮度自动推断。
- **运行时切换**：皮肤名与状态都在 `WorkbenchApp` 中；切换只调用 `ui.set_theme`，不重建控件；输入文本、选区、勾选、当前行与日志均保持。主题切换在下一帧开头应用，避免菜单事件尚未结束时的重入；同时把映射主题的 `motion` 设为 `0.0`，满足“立即生效”，也规避了 CPUI 0.3.0 在主题淡入后再次打开同一触发器菜单的交互问题。
- **CPUI 主题映射**：1px 细边框 `border`、`control_height = 32`、小圆角（2/3/6）、`row_height = 32`、等宽字体栈；主操作/选中/焦点用强调色，不用立体阴影。

### 2.2 基础控件与主窗口

- 顶栏：标题、版本、`自动刷新` 与 `信任自签名证书` 复选框、`主题` 下拉菜单（10 套 + 自定义 + 重新加载）、`账号管理`。
- 工作副本表单：`工作副本` 路径输入 + 浏览（CPUI `FileDialog::open_folder`，不可用时状态栏提示）+ 刷新；`SVN 地址` 输入 + 仓库浏览 + 显示日志；操作行 `全选 / 全不选 / 添加 / 还原 / 删除 / 更新`。
- 改动列表：自绘虚拟列表（36px 行高）+ 列头；勾选列、状态、修订、路径；状态着色与浅底色；悬停/选中分层；已勾选计数。
- 提交行：`提交说明` 输入、`已勾选 N / M`、主按钮 `提交`；空勾选或空说明只写状态栏 toast，不弹阻塞框；校验通过后打开窗口内模态 `确认提交`（遮罩、焦点约束、Esc/取消关闭、滚动清单、只读提交说明）。
- 运行日志：默认折叠、任务启动不自动展开的占位行为；展开显示最近 6 行带语义色日志；`清空显示`、`日志文件`（占位提示）。
- 状态栏：左侧状态文本 + 右侧常驻结果（ok/warn/error/info 语义色，仅下一条结果覆盖）+ 禁用的 `取消任务` 按钮（验证禁用态样式）。

### 2.3 改动列表状态机（`svnwb-core::change_list` + `svnwb-app::widgets::change_list`）

- 状态机与绘制分离：点击、键盘、右键只产生状态变更；自绘层用 `Canvas` 行 + `aria_role(ListItem)`/`aria_label` 暴露给辅助技术与无窗口测试。
- 已实现并与原版对齐的规则：
  - 默认全不勾选；普通单击正文只改高亮选区；勾选框热区 `0..46px`；
  - Ctrl 增/减单行；Shift 从锚点整段选择；Ctrl+Shift 追加；Shift 不移动锚点；
  - 勾选区内任一勾选框：整个选区同步勾选/取消（选区不变）；选区外勾选框只切换自己、不扩选；
  - 空格：有选区时全勾/全取消（全已勾则全取消），无选区时切换当前行；
  - 方向键 / PgUp / PgDn / Home / End 移动当前行，Shift+方向键从锚点扩展；Ctrl+A 全选高亮（不动勾选）；
  - 右键：选区内保留多选，选区外单选该行；菜单“勾选所选条目/取消勾选所选条目”作用于选区；对比方式三档单选；双击正文提示进入阶段 5 差异窗口。
- 列表刷新后默认全不勾选（`reset`）。

### 2.4 阶段 1 的刻意占位

- 添加/还原/删除/更新/刷新/仓库浏览/显示日志/对比/Meld/日志文件等只更新状态栏与日志，明确写“阶段 X 接入”，不会伪装成已执行 SVN 操作。
- 主题选择与 `自动刷新`/`信任自签名证书` 尚未落盘（阶段 2 的 `svnwb-config` 负责；当前可用 `SVNWB_THEME` 指定启动主题）。

## 3. 验证记录

### 3.1 静态检查与自动化测试

```text
cargo fmt --all -- --check                          通过
cargo clippy --workspace --all-targets -- -D warnings  通过
cargo test --workspace --locked                     57 项通过
  svnwb-core 单元测试        40
  svnwb-app 单元测试         10
  svnwb-app 无窗口 UI 测试    7（cpui-test 0.3.0）
```

无窗口 UI 测试（`crates/svnwb-app/tests/ui_stage1.rs`）覆盖：

1. 列表条目按状态排序、通过无障碍角色/名称暴露；
2. 真实指针事件下的选择/勾选分离、Shift 连选、选区内同步勾选、选区外单点勾选、空格批量切换；
3. 普通点击 + 空格切换当前行；
4. 晴空 → 深空 → 暖阳 连续切换：菜单自动关闭、主题为暗/亮、输入框文本、勾选与选区保持不变；
5. 从临时目录加载 JSON 自定义主题“樱雾”，运行时切换并保持勾选，颜色为 `#d6557a`；
6. 提交确认框：空勾选拦截、空说明拦截、正常打开、取消保留状态、再次确认并写入结果 toast；
7. 运行日志默认折叠、展开显示正文、清空显示。

### 3.2 X11 真窗口（UOS 20 / DDE+KWin / 2306×1248）

release 二进制 `target/release/svnworkbench`（约 8.8 MB）在 `DISPLAY=:0` 下实测：

- 5 次启动打点（`SVNWB_TRACE_STARTUP=1`）：

  | 次数 | 首帧 `SVNWB_FIRST_FRAME_MS` |
  |---:|---:|
  | 1 | 176.17 ms |
  | 2 | 142.94 ms |
  | 3 | 186.34 ms |
  | 4 | 133.30 ms |
  | 5 | 144.46 ms |

  中位数约 144 ms，5 次均 < 200 ms。说明：这是依赖已驻留页缓存、字体缓存已热的重复启动；在刚完成链接后的第一次启动曾测得约 0.9 s（磁盘/页缓存冷、4 GB 内存的 UOS 虚拟机环境），冷盘首次启动不在 200 ms 保证内，后续阶段继续用更早的骨架渲染优化。窗口映射早于首帧绘制，因此外部 `xwininfo` 看到窗口的时间不能替代此打点。
- `xdotool` 模拟真实鼠标/键盘，截图核对（截图见 `docs/images/`）：
  - 单击第 1 行正文 → 仅第 1 行高亮；Shift 点第 3 行 → 第 1–3 行高亮、0 项勾选；
  - 点第 2 行勾选框 → 第 1–3 行同时勾选，高亮区不变；点第 5 行勾选框 → 仅第 5 行勾选，高亮区仍为第 1–3 行（表头 4/9）；
  - 点第 4 行正文后按空格 → 仅切换当前行（第 4 行）的勾选（表头 5/9），随后打开提交确认框显示这 5 项；
  - 填写提交说明点“提交” → 窗口内模态“确认提交”（居中、遮罩），Esc 关闭后状态栏显示“已取消提交”，勾选与说明保留；
  - 更细的“选区内同步取消 / 选区外不扩选 / 空格批量取消 / 连续多次主题切换”等由无窗口 UI 测试覆盖（见 3.1）；
  - 主题菜单选择“深空”“樱雾”“深海夜”：菜单关闭，背景/主按钮/复选框/状态色一起切换，日志行数与列表状态保留；
  - 自定义主题从 `$SVNWB_CONFIG_DIR/themes/` 加载，菜单显示“樱雾（自定义）”“深海夜（自定义）”。

### 3.3 Wayland（嵌套 KWin 5.27.2 虚拟合成器）

本机无真实 Wayland 会话，使用 `kwin_wayland --virtual --socket wayland-svnwb --no-lockscreen --no-global-shortcuts` 提供无显示 Wayland 合成器；清空 `DISPLAY`，仅设 `WAYLAND_DISPLAY=wayland-svnwb` 与 `XDG_RUNTIME_DIR`：

- release 首帧：128.28 ms / 67.08 ms / 82.06 ms；
- `WAYLAND_DEBUG=1` 确认：
  - `xdg_toplevel.set_app_id("SVNWorkBench")`、`xdg_toplevel.set_title("SVNWorkBench")`；
  - `wl_surface.attach(wl_buffer, 0, 0)` 2 次、`wl_surface.commit()` 3 次（首帧与后续重绘均提交了软件缓冲）；
  - 运行期间进程持有 Wayland 套接字连接，无 X11 显示依赖。

限制：虚拟合成器只能验证协议连通、窗口角色与缓冲提交/首帧耗时，无法替代真实 DDE/KWin Wayland 会话的人工视觉与交互检查；CI 中的 Weston headless 冒烟同属协议级验证。

### 3.4 CI

已添加 `.github/workflows/ci.yml`：

- `test (x64)`：ubuntu-24.04；
- `test (arm64)`：ubuntu-24.04-arm；
- `linux-smoke`：构建 release，Xvfb 下 X11 冒烟 + Weston headless backend Wayland 冒烟，断言输出 `SVNWB_FIRST_FRAME_MS=`。

说明：本地环境无 GitHub 远端，尚未实际触发该 workflow；首次推送后需观察一次运行结果。

## 4. 已知问题与限制

1. **示例数据**：尚未调用 `svn`；阶段 2 完成后移除 `sample.rs`。
2. **配置未落盘**：阶段 1 切换主题只影响当前运行；阶段 2 写入 `_settings.json`（含 `theme` 字段），启动恢复，并保留 `SVNWB_THEME` 仅作调试覆盖。
3. **全局动效关闭**：映射主题 `motion = 0.0`；按钮/列表/菜单位置与颜色变化即时生效。后续若 CPUI 修复主题淡入与菜单重入问题，可在不破坏测试的前提下重新评估。
4. **大尺寸模态框待验证**：阶段 4 的“检出/更新”勾选树超出 CPUI 内置对话框 512px 基准宽，将按阶段 0 计划做窗口内自定义面板或受控子窗口原型。
5. **路径默认值**：阶段 1 的“浏览”走 CPUI 文件对话框（本机为 zenity），只验证到能选择目录并写回输入框；阶段 2 接入 `svn info` 反查。
6. **Wayland 真机/多窗口**：尚未实现子窗口，`Options::parent` / transient / 居中行为在阶段 4–6 实现并验证。
7. **构建资源**：本机 3.8 GB 内存，首次 release 构建约 5 分 33 秒；`lto = "thin"`、`opt-level = 2`、`codegen-units = 1`，产物 8.8 MB。

## 5. 阶段 2 计划（下一步）

1. 新建 `svnwb-config`：`_settings.json` 原子读写、旧配置迁移、环境变量路径覆盖、主题注册表接入配置并持久化。
2. 新建 `svnwb-svn`：类型化 `SvnCommand`、统一装饰（`--non-interactive`/证书/凭据/密码打码）、四种输出 sink、取消、认证/证书重试、单任务 Hub、`mpsc` + `cpui::Waker` 事件接入、日志落盘。
3. 在 `svnwb-core` 实现并单测：`status --xml --no-ignore`、`info --xml`、`log --xml -v`、`list --xml`、仓库集合根索引、`svn.simple` 凭据解析与同源匹配、`decode_text`/`decode_diff_output`、排除/顶层化/还原分类。
4. 用 `svnadmin create` 建本地 `file://` 仓库，落地端到端集成测试骨架，并开始维护 `docs/test-mapping.md`（343 项源断言逐条映射）。
