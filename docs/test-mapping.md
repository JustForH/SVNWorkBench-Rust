# 回归测试迁移映射（SVNWorkBench 343 项 → Rust）

源基线：SVNWorkBench v5.0（`e0eece8`）的 7 个 Python 回归脚本，共 343 项 `check` 断言（见其 README / AGENTS.md）。

| 源脚本 | 源项数 | 主要落点 | 阶段 2 状态 |
|---|---:|---|---|
| `tests/test_e2e.py` | 60 | `svnwb-svn/tests/hub_real_svn.rs`、`svnwb-core` 单测、`svnwb-app` 真实工作流 UI 测试 | 核心 SVN 语义与主要 UI 联动已覆盖约 25 项 |
| `tests/test_repo_browser.py` | 133 | `svnwb-core`（list/index/status_have/编码）、`svnwb-svn`、`svnwb-app`、手动清单 | 纯函数部分已开始；UI/HTTP 阶段 4–6 |
| `tests/test_log_view.py` | 31 | `svnwb-core`（log 解析）、`svnwb-svn`（Log）、`svnwb-app`、手动 | log 解析/读取已覆盖；logdiff/meld 阶段 5 |
| `tests/test_dialogs.py` | 50 | `svnwb-svn`（认证/证书/取消/Busy）、`svnwb-app` 无窗口测试、手动/WM | 认证/证书重试已覆盖；界面弹窗阶段 3/6 |
| `tests/test_browse.py` | 4 | 目录选择封装单测 + 手动 | 阶段 4 |
| `tests/test_shortcuts.py` | 9 | `cpui-test` 无窗口测试 + 自绘只读视图单测 | 阶段 3/5 |
| `tests/test_theme.py` | 56 | `svnwb-core` 主题单测、`svnwb-config`、`svnwb-app` 无窗口测试 | 约 30 项核心色板/切换/持久化已覆盖；菜单/控件细节阶段 6 汇总 |
| **合计** | **343** | | 阶段 6 完成逐条 ID 与最终统计 |

## 状态图例

- `auto`：已有 Rust 自动测试覆盖等价行为
- `partial`：核心逻辑已覆盖，界面/交互等价测试在后续阶段
- `manual`：依赖窗口管理器/桌面环境，阶段 6 真窗口验证
- `todo`：尚未迁移

> 说明：最终 343 条会按 Python 源脚本逐条枚举并分配稳定 ID（如 `E2E-012`、`RB-045`、`LOG-008`）；下表先记录阶段 2 已建立的关键映射，避免与后续逐条清点时的临时编号冲突。

## 阶段 2 已建立的关键映射

| 临时 ID | 源行为（Python 测试/模块） | Rust 测试 | 状态 | 备注 |
|---|---|---|---|---|
| CORE-ENC-01 | `decode_text` GBK/GB18030 先于 Big5 | `svnwb-core::encoding::tests::decodes_gbk_and_gb18030_before_big5` | auto | |
| CORE-ENC-02 | `decode_text` BOM/无 BOM UTF-16/UTF-32/Latin-1/二进制 | `svnwb-core::encoding::tests::decodes_utf16_with_and_without_bom` 等 5 项 | auto | |
| CORE-ENC-03 | `decode_diff_output` 文件头 UTF-8、hunk 正文按文件编码 | `svnwb-core::encoding::tests::diff_output_decodes_gbk_body_but_keeps_utf8_headers`；`hub_real_svn::diff_cat_and_export_with_encoding_and_force` | auto | 真实 `svn diff` 验证 |
| CORE-ENC-04 | `cat_display` 二进制提示/2 万行截断/手动编码 | `svnwb-core::encoding::tests::binary_detection_and_no_render` / `cat_display_truncates_long_files` 等 | auto | UI 编码菜单阶段 4/5 |
| CORE-URL-01 | URL 百分号解码、最近地址去重/上限 10 | `svnwb-core::urlutil::tests::decode_percent_encoded_urls` / `recent_urls_dedupe_decode_and_cap` | auto | |
| CORE-EXC-01 | `normalize_exclude`/`clean_excludes`/`topmost_paths`/`checked_to_excludes` | `svnwb-core::urlutil::tests::*`（5 项） | auto | |
| CORE-XML-01 | `parse_status_xml` 状态排序（未版本控制/忽略最后） | `svnwb-core::xml::tests::parses_status_xml_and_sorts_unversioned_ignored_last`；`hub_real_svn::status_reports_modified_ignored_and_unversioned_in_order` | auto | |
| CORE-XML-02 | `parse_info_url` / `parse_info_repo` | `svnwb-core::xml::tests::info_parsing_handles_urls_and_broken_xml`；`hub_real_svn::info_status_add_commit_update_and_log_flow` | auto | |
| CORE-XML-03 | `parse_log_xml -v` 路径/作者/时间/说明 | `svnwb-core::xml::tests::log_parsing_includes_paths_sorted_and_trimmed_fields`；`hub_real_svn` Log 断言 | auto | |
| CORE-XML-04 | `parse_list_xml` 目录在前/文件大小/提交信息 | `svnwb-core::xml::tests::list_parsing_sorts_dirs_then_files_and_formats_meta`；`hub_real_svn` List 断言 | auto | |
| CORE-XML-05 | `parse_repo_index` 无 base 的 `<svn><index>` | `svnwb-core::xml::tests::repo_index_parsing_rules` | partial | HTTP 回退在阶段 4 |
| CORE-XML-06 | `fmt_date`/`fmt_size`/`file_suffix` | `svnwb-core::xml::tests::date_formatting_matches_original` / `fmt_size_and_suffix` | auto | |
| CORE-AUTH-01 | `parse_auth_fields` / `list_credentials` / `cached_credentials` 同源 | `svnwb-core::auth::tests::*`（7 项） | auto | 凭据窗口阶段 6 |
| CORE-REV-01 | 还原按状态区分单节点与整棵子树（E155038 回归） | `svnwb-core::revert::tests::*`；`hub_real_svn::revert_handles_new_tree_and_deleted_tree_without_e155038` | auto | |
| CORE-URL-02 | 提交版本号中英文解析 | `svnwb-core::xml::tests::commit_revision_parses_english_and_chinese`；`hub_real_svn` r1 断言 | auto | |
| E2E-ADD/DEL/COMMIT | `svn add --force --parents`、`svn delete --force`、`svn commit -m` | `hub_real_svn::info_status_add_commit_update_and_log_flow` / `revert_...` | auto | |
| E2E-UPDATE-EXPORT | `svn update`、`svn export [--force]` | `hub_real_svn::info_status_add_commit_update_and_log_flow` / `diff_cat_and_export_with_encoding_and_force` | auto | |
| E2E-CANCEL-BUSY | 单任务拒绝并发 / 取消 | `hub_fake_svn::cancel_kills_task_and_busy_rejects_concurrent_start` | auto | |
| DIALOG-AUTH | 认证失败弹窗重试、记住/不记住、密码打码 | `hub_fake_svn::auth_retry_prompts_and_masks_password_in_log` / `auth_remember_uses_plaintext_config_option_and_can_be_cancelled` | auto | 弹窗 UI 阶段 3 |
| DIALOG-CERT | 证书错误信任重试（新旧参数） | `hub_fake_svn::cert_retry_detects_new_flag_and_trusts_or_cancels` / `cert_retry_falls_back_to_old_trust_server_cert_flag` | auto | 弹窗 UI 阶段 3 |
| DIALOG-BUSY-MISSING | 已有任务/缺少 svn 的提示语义 | `hub_fake_svn::missing_svn_binary_reports_spawn_error`；`hub_validates_invalid_inputs_without_starting_task` | auto | 界面通知阶段 3 |
| CFG-01 | 配置默认值/原子写/旧配置迁移/宽松解析/最近地址 | `svnwb-config` 9 项单测 | auto | |
| THEME-01 | 10 套皮肤、默认晴空、非法回退、对比度、切换保持状态、JSON 主题 | `svnwb-core::theme`/`theme_file`；`svnwb-app::tests::ui_stage1` 主题相关 4 项 | partial | 细节 UI 项阶段 6 逐条核对 |
| THEME-02 | 主题/信任证书/对比方式持久化与重启恢复 | `svnwb-app::tests::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart`；`svnwb-config` 往返测试 | auto | 阶段 2 新增 |

## 阶段 3 新增映射

| 临时 ID | 源行为（Python 测试/模块） | Rust 测试 | 状态 | 备注 |
|---|---|---|---|---|
| E2E-STARTUP-PROBE | 启动反查地址、成功才保存配置并刷新状态 | `ui_real_workflow::real_workflow_startup_refresh_add_commit_revert_delete_update` 前半 | auto | 真实 file:// 仓库 |
| E2E-BAD-CFG-CLEAN | 启动清理失效 dst 与残留 URL | `ui_real_workflow::startup_clears_invalid_saved_workcopy_and_stale_url` | auto | |
| E2E-STATUS-UI | 真实 status 列表排序、默认不勾选 | 同上真实工作流测试 | auto | M / I / ? 排序 |
| E2E-ADD-COMMIT-UI | 添加、提交确认框、清空说明、结果常驻 | 同上真实工作流测试 | auto | |
| E2E-REVERT-UI | 还原确认框、单节点/整棵恢复 | 同上真实工作流测试（整棵语义另见 hub_real_svn） | auto | |
| E2E-DELETE-UI | 删除确认框、--force 删除忽略文件 | 同上真实工作流测试 | auto | |
| E2E-UPDATE-UI | 更新按钮 → svn update → 刷新 | 同上真实工作流测试 | auto | |
| E2E-EMPTY-COMMIT | 空勾选提交被拦截、不弹阻塞框 | 同上真实工作流测试 | auto | |
| DIALOG-AUTH-UI | 认证弹窗重试、密码框、密码不落日志 | `ui_real_workflow::auth_dialog_prompts_and_password_is_not_logged` | auto | 假 svn 注入 401 |
| E2E-LOG-FOLD-LIVE | 运行日志默认折叠、真实命令日志进入面板 | 真实工作流测试末尾展开日志 | auto | 自动扩展断言保持原版 |
| DIALOG-CERT-UI | 证书弹窗（UI 绑定） | 无窗口测试暂未单列 | partial | Runner 重试流程已由 hub_fake_svn 覆盖；弹窗交互阶段 6 补齐 |
| E2E-CANCEL-UI | 取消任务按钮 | — | partial | Hub 取消已测；按钮联动阶段 6 手动/自动补齐 |

## 阶段 4 新增映射

| 临时 ID | 源行为（Python 测试/模块） | Rust 测试 | 状态 | 备注 |
|---|---|---|---|---|
| RB-LIST-XML | `svn list --xml` 解析、目录在前/排序、大小与日期 | `svnwb-core::xml` list 测试；`ui_real_workflow` 浏览器根列表断言 | auto | |
| RB-COLLECTION | 集合根 HTTP 索引解析、401 缓存凭据复用、非索引失败 | `svnwb-svn/tests/collection.rs`（3 项）；`core::xml::repo_index` | auto | 集合根 401 弹窗重试 partial |
| RB-LAZY-TREE | 目录树懒加载/右列表双击目录导航 | `ui_real_workflow::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto | |
| RB-CAT-VIEW | 查看内容（svn cat 原始字节、编码、截断/二进制提示） | `ui_real_workflow` 查看 guide.md 弹窗（共 2 行/编码/关闭）；`core::encoding` 编码测试 | auto | 右键复制菜单阶段 6 |
| RB-RECENT-URLS | 最近地址去重/上限 10/成功转到才记录 | `core::urlutil` 单测；`config` 最近地址测试 | partial | 浏览器“转到”成功记录路径阶段 6 逐条 UI 断言 |
| RB-EXPORT | 导出到…、目标存在 --force | `hub_real_svn::diff_cat_and_export_with_encoding_and_force` | auto | 文件选择分支手动/阶段 6 |
| DL-SET-DEPTH | 逐层 set-depth 首次检出（目录与单文件排除） | `hub_real_svn::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts`；`core::download` 单测 | auto | |
| DL-UPDATE-RESTORE | 同源工作副本增量更新、先恢复后排除 | 同上 Download 测试；阶段 4 UI 检出测试（excludes 落盘） | auto | |
| DL-OTHER-WORKCOPY | 异源工作副本/文件占用/非工作副本校验 | 同上下载测试（异源、文件占位、非空目录）；`core::download` 分类单测 | auto | |
| DL-CHECKOUT-UI | 检出选择框勾选/懒加载/开始下载/回写配置 | `ui_real_workflow` 仓库浏览+检出测试 | auto | |
| DL-EXISTING-WC-HAVE | 同源工作副本读取 `status -v` 初始化勾选与恢复清单 | `local::read_status_have` + Hub 同源恢复测试 | partial | 对话框同源交互 UI 断言阶段 6 补齐 |

## 阶段 5 新增映射

| 临时 ID | 源行为（Python 测试/模块） | Rust 测试 | 状态 | 备注 |
|---|---|---|---|---|
| LOG-LIST-UI | 提交历史列表/条数/说明全文/改动文件/刷新 | `ui_real_workflow::change_list_diff_log_whole_and_file_diff_workflow`；`svnwb-svn/src/command.rs` log 测试；`core::xml::parse_log_xml` | auto | 鼠标滚轮/键盘上下导航阶段 6 核对 |
| LOG-WHOLE-DIFF | 整版本对比（`svn diff -c N` 始终内置） | `hub_real_svn::log_diff_and_meld_pair_diff_a_commit_against_its_parent`；`ui_real_workflow` 整版本断言 | auto | |
| LOG-FILE-DIFF | 单文件对比（仓库地址，不因本地不存在失败） | 同上 svn 测试（File target）；`ui_real_workflow` 单文件断言 | auto | |
| LOG-MELD-PAIR | meld 两版原始内容、本版本新增侧空文件 | 同上 svn 测试（MeldPair 新增/修改）；`ui_real_workflow` 对比方式选择 | auto | 真实启动 meld 依赖桌面环境，阶段 6 手动/冒烟 |
| DIFF-VIEW | 内置差异视图统计/着色/截断/复制/关闭 | `ui_real_workflow` 差异弹窗断言；`core::encoding::tests::*diff*`；`core::encoding` truncate_lines | partial | 逐行复制/右键菜单阶段 6 |
| DIFF-SETTING | 对比方式 ask/meld/builtin 持久化与记住选择 | `config` 单测；`ui_stage1` 主题/信任/对比方式持久化；`ui_real_workflow` 选择内置 | auto | |
