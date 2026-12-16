# 回归测试迁移映射（SVNWorkBench 343 项 → Rust）

源基线：SVNWorkBench v5.0（`e0eece8`）的 7 个 Python 回归脚本，共 343 项 `check` 断言（见其 README / AGENTS.md）。

| 源脚本 | 源项数 | 主要落点 | 阶段 2 状态 |
|---|---:|---|---|
| `tests/test_e2e.py` | 60 | `svnwb-svn/tests/hub_real_svn.rs`、`svnwb-core` 单测、`svnwb-app` 无窗口 UI 测试 | 核心 SVN 语义已覆盖约 15 项；UI 联动阶段 3 |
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
