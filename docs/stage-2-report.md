# 阶段 2 报告：核心 SVN 层与配置存储

- 日期：2026-12-16
- 状态：**完成**。`svnwb-core` 解析/编码/凭据算法、`svnwb-config` 配置存储、`svnwb-svn` 命令封装与单任务调度层均已落地并通过单元/集成测试；主题、对比方式、信任证书选项已接入 `_settings.json` 持久化。
- 说明：主界面仍使用示例改动列表；阶段 3 才把 Hub 与真实 `svn status`/提交/还原等接到界面。

## 1. 新增与变更

### 1.1 `svnwb-core`（84 项单测）

| 模块 | 内容 |
|---|---|
| `xml.rs` | `parse_status_xml`（排序、`revision="-1"` 归一为空）、`parse_info` / `parse_info_url` / `parse_info_repo`、`parse_log_xml`（`-v` 路径按仓库路径排序）、`parse_list_xml`（目录在前、提交信息与大小）、`parse_repo_index`（`<svn><index>`，带 `base` 属性返回 None）、`parse_status_have`、`fmt_date` / `fmt_size` / `file_suffix`、`find_commit_revision`（中英文 svn 输出） |
| `encoding.rs` | `decode_text`（BOM→UTF-8/UTF-16/UTF-32，无 BOM UTF-16 嗅探，二进制判定，严格 UTF-8 → GB18030 → Big5 → Shift-JIS → EUC-KR → Latin-1）；`decode_diff_output`（按 `Index:` 分段、仅探测 hunk 正文编码、文件头 UTF-8、逐行兜底）；`diff_stats`、`truncate_lines`、`cat_display`（手动编码、二进制提示、2 万行截断） |
| `urlutil.rs` | 排除规则规范化/去重、`topmost_paths`（浅者优先、同深度字典序）、`checked_to_excludes`、百分号解码 URL、最近地址归一化/推入/上限 10、`join_url`、`repo_path_to_url`、集合根报错判定、安全文件名 |
| `auth.rs` | `~/.subversion/auth/svn.simple` K/V 解析、凭据列表、`realm_url`、同源（scheme+host+port）明文凭据匹配、删除凭据 |
| `revert.rs` | `REVERT_TREE_ITEMS` 判定与 `plan_revert`（`--depth=empty` 单节点与顶层化 `--depth=infinity` 深恢复两批） |
| `paths.rs` | 日志目录（`SVNWB_LOG_DIR` 或 `<tmp>/SVNWorkBench-<user>/logs`）、凭据目录环境覆盖 |
| 既有 | 主题/JSON 主题/状态模型/改动列表状态机保持，app 版本升至 `0.2.0` |

### 1.2 `svnwb-config`（9 项单测）

- 单文件 `_settings.json`（与 Python 版字段兼容）：`svn_url`、`dst`、`excludes`、`trust_server_cert`、`diff_tool`、`theme`、`recent_repo_urls`、`migrated`。
- `ConfigStore::load_from` / `try_load` / `load`：缺失或坏 JSON 回退默认；宽松逐字段读取（单个字段类型错不拖垮整份配置）。
- `_normalize` 等价规则：URL 百分号解码、目录去空白、排除清单规范化、`diff_tool` 非法回退 `ask`、最近地址去重/上限 10、主题名非法（空/超长/控制字符）回退“晴空”（自定义主题名保留，由界面结合注册表判定）。
- 旧版 `configs/_settings.json` 一次性迁移：只补空字段（url/dst/excludes/信任证书），写 `migrated=true`，旧文件原样保留；迁移源可用 `SVNWB_LEGACY_SETTINGS` 覆盖。
- 原子写入：同目录 `_settings.json.tmp` → `write_all` → `sync_all` → `rename`，失败清理临时文件。
- 便捷写入接口：`update_fields`、`set_theme`、`set_diff_tool`、`set_trust_server_cert`、`set_recent_urls`、`push_recent_url`、`clear_recent_urls`。

### 1.3 `svnwb-svn`（12 单测 + 11 集成测试）

- **类型化操作 `SvnOp`**：`Info`、`Status`、`Update`、`Add`、`Revert { shallow, deep_roots }`、`Delete`、`Commit`、`Diff`、`Cat`、`Log { WorkCopy | Url, limit }`、`List`、`Export`；每个操作有参数构造、工作目录、目标名、模式标签与 `validate()`（空勾选/空路径/空提交说明/不存在的工作副本在启动前被拒）。
- **统一装饰 `decorate`**：`--non-interactive` + 证书参数 + 凭据（`--username`、`--password`、未记住时 `--no-auth-cache`、记住时 `--config-option servers:global:store-plaintext-passwords=yes`）；`render_command` 把 `--password` 值替换为 `******` 并按 shell 规则引用；真实参数不进日志。
- **执行引擎 `Runner`**：
  - 四种 sink：日志流（同时收集输出行用于提示/提交版本号）、缓冲（XML）、原始字节（`diff` 用 `decode_diff_output`，`cat` 写文件且失败清理半截文件）；
  - stdout/stderr 各由读取线程送入通道，主循环轮询 `try_wait` 与取消标志，避免管道死锁；取消时 kill 子进程并返回 `TaskErrorKind::Cancelled`；
  - 认证/证书自动重试：错误文本命中 `AUTH_HINTS` / `CERT_HINTS` 时发 `Event::AskAuth` / `AskCert` 并等待 `Reply`；最多 3 次询问；证书探测 `svn help checkout` 是否支持 `--trust-server-cert-failures`，否则退回 `--trust-server-cert`；等待答复期间可取消；
  - `svn log` 固定 `--xml -v -l N -r HEAD:1`（工作副本不带目标路径），结束后单独 `svn info --xml` 取 `wc_url` 与 `root`（失败只降级为空并写 warn，不拖垮日志）；`cat` 失败删除输出文件；`export` 支持 `--force`；提交同时解析英文 `Committed revision N.` 与中文 `提交后的版本为 N`；
  - 日志落盘：`<log_dir>/<UTC 时间戳>_<目标名>_<mode>.log`，文件头 `# 目标: … 模式: … 时间: …`，逐行 flush；日志目录不可写不阻断任务事件。
- **Hub**：单任务调度（`StartError::Busy("已有任务在运行，请先等待完成或取消")`）、任务 id 递增、`cancel()`、`respond(Reply)`、`try_recv` / `drain` / `recv_timeout`；worker 先清 busy 再发 `Done`，收到 Done 后可立即启动下一个任务；`HubOptions { trust_server_cert, log_dir, svn_bin }` 可注入假 `svn` 脚本测试。
- **事件**：`Log { run_id, text, kind }`、`AskAuth`、`AskCert`、`Done { run_id, result, log_path }`；`LogKind` 对应界面日志语义色。

### 1.4 主界面配置接线

- `WorkbenchApp::new` 读取 `_settings.json`：恢复工作副本路径、SVN 地址、主题、对比方式、信任证书；`SVNWB_THEME` 合法时仅作调试覆盖；命令行工作副本目录优先并清空地址（与原版启动参数规则一致）。
- 切换主题、勾选/取消“信任自签名证书”、右键菜单修改“对比方式”立即原子写入配置；写失败只写日志 + 状态栏警告，不阻塞。
- 修复右键菜单只在点击当帧声明、下一帧消失的问题：现在记录 `context_row`，每帧用该行最新响应重新声明菜单，直到选中/关闭。
- UI 仍为预览数据，顶部版本 `v0.2.0 · 阶段 2 核心层`；真窗口验证截图见 `docs/images/stage2-context.png`（深空主题、信任证书勾选、右键菜单、`_settings.json` 已落盘，重启后恢复）。

## 2. 验证记录

```text
cargo fmt --all -- --check                            通过
cargo clippy --workspace --all-targets -- -D warnings 通过
cargo test --workspace --locked                       134 项通过
  svnwb-core 单元测试                 84
  svnwb-config 单元测试                9
  svnwb-svn 单元测试                  12
  svnwb-svn 假 svn 集成测试（6）       6
  svnwb-svn 真实 svn 集成测试（5）     5
  svnwb-app 单元测试                  10
  svnwb-app 无窗口 UI 测试             8
```

真实 `svn` 1.10.4 / `svnadmin`（本地 `file://` 仓库，`tests/hub_real_svn.rs`）覆盖：

1. `svnadmin create` + `svn checkout` 空仓库 → Hub `Info` 反查 URL/仓库根 → `Status` 空 → `Add` 文件与目录 → `Status` 断言 A 新增排序 → `Commit` 得到 `r1` 并写日志 → `Status` 干净 → `Update` → `Log`（工作副本与 URL 两种目标，校验仓库根、作者非空、改动路径包含 `/a.txt` 与 `/dir/b.txt`）→ `List`（目录 `dir` 在前、`a.txt` 在后、大小/修订正确）。
2. `Status` 真实混合：修改 + 未版本控制 `notes.txt` + 被默认忽略规则命中的 `libfoo.so`（`--no-ignore` 列出 `I`），顺序 `modified, ignored, unversioned`，未版本/忽略条目修订规范化为空。
3. `Diff`：UTF-8 修改（`+line3`、stats）与 GBK 文件（BASE “中文” → 工作区 “新文”）原始字节正确解码为 `-中文` / `+新文` 且无替换字符；`Cat BASE` 输出文件字节与基线完全一致，失败路径不留半截文件；`Export` HEAD 导出（不含 `.svn`），已存在目标不带 `--force` 失败、带 `--force` 覆盖同名文件并保留额外文件。
4. `Revert`：`svn add` 新增目录按 `Added` 走 `deep_roots` 整棵撤销（不触发 E155038）；`svn delete --force` 删除版本控制目录后按 `Deleted` 整棵还原，文件恢复且 `Status` 为空；普通单节点 `--depth=empty` 不影响其他修改；未版本控制文件 `Delete --force` 直接从磁盘删除。
5. 输入校验在启动前拒绝空提交说明/不存在的工作副本；日志文件头与命令记录（含 `--non-interactive`）正确。

假 `svn` 脚本（`tests/hub_fake_svn.rs`）覆盖：

- 认证失败 → `AskAuth` → 用 `alice/secret` 重试成功；日志含 `--password ******`、不含 `secret`，含 `--no-auth-cache` 与 `# 第 2 次重试`；真实参数文件确认传入了凭据；
- 勾选“记住” → 带 `--config-option servers:global:store-plaintext-passwords=yes`、无 `--no-auth-cache`；拒绝认证 → 只询问一次并返回取消；
- 证书错误 → 探测到 `--trust-server-cert-failures` 并重试成功；拒绝 → 取消；旧版 svn 回退 `--trust-server-cert`；
- 长任务（`exec sleep 30`）：运行中第二次 `start` 返回 Busy；`cancel()` 在 4 秒内结束并返回 `Cancelled`，随后 `is_busy()` 为假；
- `svn_bin` 不存在 → `Spawn` 错误，提示“未找到 svn 命令”。

配置测试（`svnwb-config`）覆盖：

- 默认值与首次加载创建带 `migrated=true` 的配置文件、不残留 `.tmp`；
- 保存/重读往返：URL 解码、目录与排除规范化、中文主题、对比方式、证书、最近地址；
- 非法值归一化；自定义主题名保留；
- 旧配置一次性迁移（只补空字段、旧文件字节不变、二次加载忽略旧文件变化）；
- 损坏 JSON / 非对象回退默认；缺字段/未知字段宽松解析；最近地址推入/置顶/清空/截断。

主界面测试：新增 `theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart`，验证主题菜单切“暖阳”、勾选信任证书、右键“对比方式 → 总是用内置窗口”写盘并在重建应用后恢复；X11 真窗口验证见第 1.4 节。

## 3. 已知限制与后续

1. **界面仍是示例列表**：Hub/配置已可用，但“刷新/提交/还原/添加/删除/更新”尚未调用 `Hub::start`，阶段 3 完成真实工作副本页与确认框联动（含认证/证书弹窗与运行日志实时展示）。
2. **尚无事件循环接入**：`cpui::Waker` + `App::update` 排空 `Hub` 事件在阶段 3 接入。
3. **集合根 HTTP 索引未实现**：`parse_repo_index` 已就绪；HTTP(S) GET、401/403/404 与缓存凭据复用、`looks_like_collection_error` 回退在阶段 4。
4. **检出/更新逐层 set-depth、版本两版内容 (`cat -r N`)、`logdiff`/meld 配对** 分别在阶段 4/5 实现；`SvnOp` 将随阶段增量扩展。
5. **`svn.status --xml` 的 `repos-status`（`-u`）未解析**：本工具固定本地改动，不带 `-u`。
6. **GB18030/Big5 编码识别** 采用 `encoding_rs` 严格解码；与 Python 标准库在极少数边界字节上的取舍可能不同，已用 GBK 中文与混合差异向量覆盖常见路径。
7. **真实 svn 测试依赖系统 `svn`/`svnadmin`**：本机 1.10.4 通过；CI 已把 `subversion` 加入测试任务依赖；缺少工具时集成测试会打印跳过并返回（本地开发友好，CI 中工具存在即完整执行）。
8. **日志时间戳为 UTC**：文件名与文件头统一 UTC；界面显示日志路径不受影响。

## 4. 阶段 3 计划

1. `WorkbenchApp` 持有 `Hub`（`HubOptions` 来自配置：信任证书、日志目录）与 `cpui::Waker`；`App::update` 排空事件更新日志/状态/结果并请求重绘。
2. 接入真实 `svn info` 反查与 `svn status --xml --no-ignore` 刷新（后台、quiet 启动刷新、忙碌互斥、失效路径清理与配置回写）。
3. 添加/还原/删除/提交/更新全部改为真实 `SvnOp`（勾选校验、确认框、还原 `plan_revert`、提交成功清空说明、失败状态栏常驻 + 日志）。
4. 认证/证书弹窗（窗口内模态）、密码打码与记住选项；主题/信任/对比方式配置接线保持。
5. 把 `test_e2e.py` 的 60 项逐条映射到 Rust 集成/UI 测试（更新 `docs/test-mapping.md`）。
