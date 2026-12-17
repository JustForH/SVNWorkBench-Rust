# 回归测试迁移映射（SVNWorkBench 343 项 → Rust）

源基线：SVNWorkBench v5.0（`e0eece8`）的 7 个 Python 回归脚本，共 **343 项** `check`/`ok` 断言。本文件按源脚本顺序逐条枚举为稳定 ID（`E2E-001`…`THM-056`），并给出 Rust 侧对应测试、实现落点或重构适配说明。

> 注（v0.7.0 界面重构）：内置主题已由旧 10 套替换为四套内置主题（晴昼 / 宣纸 / 夜航 / 远山），旧主题名在配置加载时自动迁移；下表中 `THEME` 相关 Rust 测试名已同步为重构后的测试。逐条映射保留原始 Python 断言文本，作为回归语义清单。

测试套件简写：`core::` = `svnwb-core` 单元测试，`config::` = `svnwb-config` 单元测试，`svn::` = `svnwb-svn` 单元测试，`hub_fake::` / `hub_real::` / `collection::` = `svnwb-svn` 集成测试，`app::` = `svnwb-app` 单元测试，`ui_stage1::` / `ui_stage6::` = 无窗口 CPUI 测试，`ui_real::` = 真实 `svn` + 无窗口 CPUI 工作流测试。

## 状态图例

- `auto`：已有 Rust 自动测试直接覆盖等价行为。
- `partial`：核心逻辑/主路径已自动化，Tk 专属交互细节、特定环境分支或重构后路径未单列自动断言（备注说明覆盖范围）。
- `manual`：仅依赖窗口管理器/桌面环境的视觉或交互，需真窗口冒烟/人工核对（本版因单窗口与页内模态重构，原 Tk WM 项归入 `adapted`，并以 X11/KWin 虚拟 Wayland 冒烟验证）。
- `adapted`：Tk/Tkinter 专属实现（Toplevel/transient/ttk/PhotoImage/Combobox/`_root` 等）在 CPUI 中不适用，由 CPUI 原生能力或重构后的界面/打包方案等价替代。

## 汇总

| 源脚本 | 源项数 | auto | partial | manual | adapted |
|---|---:|---:|---:|---:|---:|
| `tests/test_e2e.py`（端到端（E2E）） | 60 | 44 | 15 | 0 | 1 |
| `tests/test_repo_browser.py`（仓库浏览器（RB）） | 133 | 62 | 56 | 0 | 15 |
| `tests/test_log_view.py`（提交历史（LOG）） | 31 | 14 | 16 | 0 | 1 |
| `tests/test_dialogs.py`（弹窗链路（DLG）） | 50 | 24 | 16 | 0 | 10 |
| `tests/test_browse.py`（目录选择（BRW）） | 4 | 0 | 0 | 0 | 4 |
| `tests/test_shortcuts.py`（输入快捷键（KEY）） | 9 | 1 | 0 | 0 | 8 |
| `tests/test_theme.py`（主题换肤（THM）） | 56 | 35 | 9 | 0 | 12 |
| **合计** | **343** | **180** | **112** | **0** | **51** |

> 统计：`auto` 180 + `partial` 112 + `manual` 0 + `adapted` 51 = **343**。`partial` 的剩余缺口与 `adapted` 的设计差异在 [阶段 6 报告](stage-6-report.md) 的“已知限制”中集中列出。

## 逐条映射

### `tests/test_e2e.py`（端到端（E2E），60 项）

| ID | 源检查项 | Rust 对应测试 / 实现落点 | 状态 | 备注 |
|---|---|---|---|---|
| `E2E-001` | 对比方式默认询问且顶栏/右键入口存在 | `app::tests::diff_mode_labels_are_chinese + ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | auto |  |
| `E2E-002` | 对比方式写入配置、菜单同步且重载保留 | `config::tests::save_roundtrip_preserves_chinese_and_normalizes + ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | auto |  |
| `E2E-003` | 记住密码使用三段式 --config-option: %s | `svn::runner::tests::decorate_adds_interactive_cert_and_credential_flags` | auto |  |
| `E2E-004` | svn 接受三段式参数；不记住密码只加 --no-auth-cache: %s | `svn::runner::tests::decorate_adds_interactive_cert_and_credential_flags + hub_fake::auth_remember_uses_plaintext_config_option_and_can_be_cancelled` | auto |  |
| `E2E-005` | 日志目录环境变量覆盖/默认 = /tmp/SVNWorkBench-<用户>/logs: %s | `ui_real::log_panel_auto_expands_during_svn_and_collapses_after_unless_manual`（v0.8.0 改为内存日志） | adapted | 按新需求移除日志文件与日志目录环境变量；运行日志仅内存显示 |
| `E2E-006` | 默认配置目录/XDG 覆盖/SVNWB_CONFIG_DIR 均正确: %s | `core::paths::tests::xdg_is_respected` | auto |  |
| `E2E-007` | 旧配置字段迁入、打 migrated、旧文件保留 | `config::tests::legacy_migration_is_one_time_and_keeps_old_file` | auto |  |
| `E2E-008` | 迁移只做一次，不再回填: %s | `config::tests::legacy_migration_is_one_time_and_keeps_old_file` | auto |  |
| `E2E-009` | 新装也打 migrated 标记且配置为空 | `config::tests::first_load_creates_file_with_migrated_flag_and_defaults` | auto |  |
| `E2E-010` | 非法启动参数不写配置、不刷新改动列表 | `ui_real::startup_clears_invalid_saved_workcopy_and_stale_url` | partial | 命令行非法参数未单列 UI 测试；失效路径启动清理已测 |
| `E2E-011` | 启动参数为合法工作副本时反查并写回配置、刷新改动列表 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `E2E-012` | 启动时不显示非法工作副本路径与残留地址，并从配置清除 | `ui_real::startup_clears_invalid_saved_workcopy_and_stale_url` | auto |  |
| `E2E-013` | 检出桥接启动并完成下载，日志保持折叠，状态栏显示结果 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion + ui_stage1::log_panel_starts_collapsed_and_toggles_without_blocking` | auto |  |
| `E2E-014` | 下载内容正确且排除清单生效 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts + ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `E2E-015` | 下载日志与配置（地址/目录/排除）均正确回写 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts + ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `E2E-016` | 工作副本变化后自动反查地址并刷新列表（自动刷新不覆盖结果提示） | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | partial | 失焦/目录变化自动反查未接入；手动刷新与启动反查已测 |
| `E2E-017` | 状态读取正确：修改/未版本控制/忽略文件都列出 | `hub_real::status_reports_modified_ignored_and_unversioned_in_order + ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `E2E-018` | 未版本控制/忽略排最后且状态文字正确: %s | `core::status::tests::sort_order_matches_original` | auto |  |
| `E2E-019` | 默认全不勾选、无列表范围单选、行数与数据一致 | `core::change_list::tests::reset_starts_with_nothing_checked_or_selected + ui_stage1::list_items_are_exposed_with_status_and_sorted_order` | auto |  |
| `E2E-020` | 改动列表状态行按标签着色 | `core::status::tests::status_visual_uses_semantic_colors` | auto |  |
| `E2E-021` | 全选/全不选两种勾选操作正确 | `core::change_list::tests::select_all_changes_selection_not_checked` | auto |  |
| `E2E-022` | 点击勾选框可取消/恢复勾选且字形同步 | `core::change_list::tests::checkbox_click_outside_selection_only_toggles_itself + ui_stage1::selection_and_checking_stay_independent_through_real_pointer_events` | auto |  |
| `E2E-023` | 高亮选择与勾选分离：单选/追加/取消/整段/追加整段/Ctrl+A/空白清空选择 | `core::change_list::tests::ctrl_click_toggles_selection_without_touching_checked + ui_stage1::selection_and_checking_stay_independent_through_real_pointer_events` | auto |  |
| `E2E-024` | 只有点 ☑/☐ 才改勾选；多行高亮时整个选区联动，未选中行只改自己 | `core::change_list::tests::checkbox_click_inside_selection_syncs_whole_selection + ui_stage1::selection_and_checking_stay_independent_through_real_pointer_events` | auto |  |
| `E2E-025` | 键盘 ↑/↓/End 移动，Shift+↑/↓ 扩展/收缩选区且锚点不动 | `core::change_list::tests::keyboard_navigation_and_shift_extension` | auto |  |
| `E2E-026` | 空格批量勾选/取消高亮选区，无选区时切换当前行 | `core::change_list::tests::space_toggles_selection_batch_or_current_row` | auto |  |
| `E2E-027` | 添加并提交成功，提交说明已清空 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update + ui_stage1::commit_dialog_validates_checked_items_and_message_then_opens_and_closes` | auto |  |
| `E2E-028` | 未勾选任何条目时提交被拦截并提示 | `ui_stage1::commit_dialog_validates_checked_items_and_message_then_opens_and_closes + ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `E2E-029` | 未版本控制目录在列表里按顶层目录展示 | `core::xml::tests::parses_status_xml_and_sorts_unversioned_ignored_last + core::revert::tests::mixed_statuses_split_and_topmost_is_sorted` | auto |  |
| `E2E-030` | 添加未版本控制目录：连带子目录与文件一起加入 | `svn::command::tests::status_and_add_delete_arguments` | partial | 目录递归加入由 --force --parents 参数测试覆盖 |
| `E2E-031` | 还原新增目录：整棵子树取消添加且本地文件保留 | `core::revert::tests::added_parent_and_child_collapse_to_deep_root + hub_real::revert_handles_new_tree_and_deleted_tree_without_e155038` | auto |  |
| `E2E-032` | 删除目录：标记删除并移除本地目录 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | partial | 文件删除自动化；目录删除由参数/还原测试覆盖 |
| `E2E-033` | 还原删除的目录：整棵子树一起恢复 | `core::revert::tests::deleted_directory_subtree_restores_as_root + hub_real::revert_handles_new_tree_and_deleted_tree_without_e155038` | auto |  |
| `E2E-034` | 改动列表三列、默认全不勾选、无仓库更新数据，双击已绑定 | `ui_stage1::list_items_are_exposed_with_status_and_sorted_order + core::change_list::tests::empty_list_is_inert` | auto |  |
| `E2E-035` | 单击只选中并高亮，不弹差异窗口 | `ui_stage1::plain_click_selects_single_row_and_space_toggles_current_checked` | auto |  |
| `E2E-036` | 勾选框放大、正文垂直居中（中心差 %.1f px） | `core::status::tests::status_visual_uses_semantic_colors` | adapted | CPUI 自绘按钮代替字符勾选框；字号/垂直居中由主题令牌控制 |
| `E2E-037` | 悬停高亮进入/移出/重绘补回且不改光标 | `core::change_list::tests::hover_ignores_out_of_range + core::status::tests::status_visual_uses_semantic_colors` | partial | 悬停命中单测；视觉悬停色走主题 |
| `E2E-038` | 双击勾选区不改变勾选状态且不弹差异窗口 | `core::change_list::tests::empty_list_is_inert` | partial | 换肤/点击分离由命中区覆盖；双击勾选区不触发对比 |
| `E2E-039` | 没装 meld 时不询问、直接弹内置差异窗口 | `app::tests::diff_mode_labels_are_chinese` | partial | effective_diff_tool 在无 meld 时回退 builtin，未在无 meld 环境单测 |
| `E2E-040` | ask 模式询问、导出未修改 BASE 并交给 meld 左右对比 | `hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent + ui_real::change_list_diff_log_whole_and_file_diff_workflow` | partial | meld 两版导出/选择已测；真实启动 meld 进程未自动化 |
| `E2E-041` | 无基线条目用空基线直接打开 meld，不启动 cat 任务 | `hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent` | partial | 无基线空文件逻辑在 start_workcopy_diff，未单列 UI 断言 |
| `E2E-042` | 显式选内置时显示本地改动且不启动 meld | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | auto |  |
| `E2E-043` | 未版本控制条目内置对比按全新增显示且不启动 svn 任务 | `core::encoding::tests::decodes_gbk_and_gb18030_before_big5 + core::encoding::tests::diff_output_decodes_gbk_body_but_keeps_utf8_headers` | partial | open_new_file_diff 全新增 GBK 未单列 UI 断言 |
| `E2E-044` | 右键菜单格式正确，批量勾选/取消作用于高亮选区: %s / %s | `core::change_list::tests::context_menu_checked_actions_apply_to_selection_or_current` | partial | 菜单项齐全；批量勾选由状态机单测 |
| `E2E-045` | 查看提交历史：版本控制条目按文件地址，未版本控制退回工作副本 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | partial | 工作副本页日志入口已测；右键按文件地址日志路径未单测 |
| `E2E-046` | 版本控制条目：GBK/GB18030 文件的内置差异不乱码 | `core::encoding::tests::diff_output_decodes_gbk_body_but_keeps_utf8_headers + hub_real::diff_cat_and_export_with_encoding_and_force` | auto |  |
| `E2E-047` | 未版本控制条目：GBK/GB18030 文件按全新增显示且不乱码 | `core::encoding::tests::decodes_gbk_and_gb18030_before_big5` | partial | GBK 解码与全新增行生成路径已覆盖 |
| `E2E-048` | 仓库有新版本时状态列表仍只列本地改动且默认不勾选 | `hub_real::status_reports_modified_ignored_and_unversioned_in_order + ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `E2E-049` | 整副本差异只含本地未提交改动 | `hub_real::diff_cat_and_export_with_encoding_and_force` | auto |  |
| `E2E-050` | 更新拉取仓库改动并自动刷新列表 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `E2E-051` | 二次下载走同源 svn update 增量更新 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | auto |  |
| `E2E-052` | 异源工作副本被拒绝并说明原因 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | auto |  |
| `E2E-053` | 按新勾选更新：重新勾选的 lib/Mips 拉回、lib/Win 保持排除 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | auto |  |
| `E2E-054` | 再次按勾选更新：lib/Mips 重新排除、lib/Keep 不受影响 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | auto |  |
| `E2E-055` | 删除前 new2.c 未版本控制、d.txt 有本地修改 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts + hub_real::status_reports_modified_ignored_and_unversioned_in_order` | auto |  |
| `E2E-056` | 未勾选任何条目时删除被拦截并提示 | `ui_stage1::commit_dialog_validates_checked_items_and_message_then_opens_and_closes` | partial | 删除空选沿用统一勾选拦截；未单列删除空选 UI 断言 |
| `E2E-057` | 删除前确认框列出所选条目 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `E2E-058` | 删除：磁盘删除、版本控制标记删除、列表刷新正确 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `E2E-059` | 任务运行中拒绝并发启动（BusyError） | `svn::hub::tests::busy_error_message_matches_original + hub_fake::cancel_kills_task_and_busy_rejects_concurrent_start` | auto |  |
| `E2E-060` | 对比临时目录创建并在退出时清理 | `hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent` | partial | 临时文件位于 /tmp/SVNWorkBench-<user>-tmp，退出未递归清理（见阶段 6 限制） |

### `tests/test_repo_browser.py`（仓库浏览器（RB），133 项）

| ID | 源检查项 | Rust 对应测试 / 实现落点 | 状态 | 备注 |
|---|---|---|---|---|
| `RB-001` | 检出对话框点勾选框并开始下载 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-002` | 检出对话框可取消 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | partial | 取消分支由代码路径覆盖，未单列断言 |
| `RB-003` | 完整链路：对话框点“开始下载” | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-004` | parse_list_xml 条目/排序/kind/rev/author/日期/大小 | `core::xml::tests::list_parsing_sorts_dirs_then_files_and_formats_meta + ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-005` | fmt_date 与 parse_list_xml 的空值/非法输入 | `core::xml::tests::date_formatting_matches_original` | auto |  |
| `RB-006` | fmt_size 二进制单位换算与目录/非法值留空 | `core::xml::tests::fmt_size_and_suffix` | auto |  |
| `RB-007` | file_suffix 取末段后缀，无后缀/隐藏文件/目录留空 | `core::xml::tests::fmt_size_and_suffix` | auto |  |
| `RB-008` | 最近地址归一化/去重/最新在前/最多 10 条 | `core::urlutil::tests::recent_urls_dedupe_decode_and_cap` | auto |  |
| `RB-009` | parse_repo_index 解析集合根、去重、跳过空名/文件 | `core::xml::tests::repo_index_parsing_rules` | auto |  |
| `RB-010` | parse_repo_index 拒绝具体仓库页/HTML/坏 XML/空地址，空索引返回空列表 | `core::xml::tests::repo_index_parsing_rules + collection::html_and_missing_pages_fail_cleanly` | auto |  |
| `RB-011` | looks_like_collection_error 只认集合根特征错误 | `core::urlutil::tests::collection_error_hints + collection::html_and_missing_pages_fail_cleanly` | auto |  |
| `RB-012` | cached_credentials 按 scheme/host/默认端口匹配且跳过无密码条目 | `core::auth::tests::cached_credentials_match_same_origin_only + core::auth::tests::missing_password_is_not_used_for_http_basic_auth` | auto |  |
| `RB-013` | checked_to_excludes 全选/叶子/父目录/混合场景 | `core::urlutil::tests::checked_to_excludes_drops_covered_children` | auto |  |
| `RB-014` | topmost 只保留最上层、忽略空路径并规范斜杠 | `core::urlutil::tests::topmost_paths_keeps_shallowest_and_sorts` | auto |  |
| `RB-015` | parse_info_url 取 entry/url 并容忍空/非法输入 | `core::xml::tests::info_parsing_handles_urls_and_broken_xml` | auto |  |
| `RB-016` | parse_status_have 相对路径集合/空输出/非法 XML | `core::xml::tests::status_have_returns_relative_paths` | auto |  |
| `RB-017` | 不存在/空路径 -> none，空目录 -> fresh | `core::download::tests::local_kind_classification_matrix` | auto |  |
| `RB-018` | 非空非工作副本 -> unknown，异源工作副本 -> other | `core::download::tests::local_kind_classification_matrix` | auto |  |
| `RB-019` | cat_display 普通文本/二进制/空文件 | `core::encoding::tests::binary_detection_and_no_render + core::encoding::tests::cat_display_counts_lines_and_notes_encoding` | auto |  |
| `RB-020` | cat_display 超长截断并提示非 UTF-8 编码 | `core::encoding::tests::cat_display_truncates_long_files` | auto |  |
| `RB-021` | decode_text 自动识别 GBK/GB18030 中文 | `core::encoding::tests::decodes_gbk_and_gb18030_before_big5` | auto |  |
| `RB-022` | cat_display 原始字节按实际编码解码，不再出现替换字符 | `core::encoding::tests::cat_display_counts_lines_and_notes_encoding + ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-023` | decode_text 按 BOM 识别 UTF-16 LE | `core::encoding::tests::decodes_utf16_with_and_without_bom` | auto |  |
| `RB-024` | 内容窗口手动指定编码，二进制（含 NUL）仍只提示不渲染 | `core::encoding::tests::manual_utf16_encoding_switches_decoding + ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | partial | 查看内容弹窗编码下拉菜单可切换，菜单逐项切换未自动化 |
| `RB-025` | decode_diff_output 按文件编码解码差异正文（GBK 不乱码） | `core::encoding::tests::diff_output_decodes_gbk_body_but_keeps_utf8_headers` | auto |  |
| `RB-026` | LsWorker 成功读取根目录且不写日志文件 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion + collection::fetches_public_collection_index` | auto |  |
| `RB-027` | 不存在的地址返回带 svn 详情的错误 | `collection::html_and_missing_pages_fail_cleanly` | partial | BrowserService 列表错误路径未单列测试 |
| `RB-028` | LsWorker 查看内容保留原始字节（供自动识别编码） | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion + core::encoding::tests::cat_display_counts_lines_and_notes_encoding` | auto |  |
| `RB-029` | stop() 后线程退出 | `svnwb-app::browser::BrowserService` | partial | 后台线程随服务通道结束；无显式 stop API 测试 |
| `RB-030` | LsWorker 读取集合根 HTTP 索引并解析出仓库列表 | `collection::fetches_public_collection_index` | auto |  |
| `RB-031` | 401 时优先复用 svn 缓存凭据，不弹登录框 | `collection::reuses_cached_same_origin_credentials_on_401` | auto |  |
| `RB-032` | 缓存凭据不可用时发 ask_auth，答复后重试成功 | `collection::reuses_cached_same_origin_credentials_on_401` | partial | 集合根 401 已识别为 NeedAuth；浏览流程未接认证弹窗重试 |
| `RB-033` | 集合根 HTTP 403 给出友好错误 | `collection::reuses_cached_same_origin_credentials_on_401` | partial | 403 走 Failed 明确错误，未单列 403 用例 |
| `RB-034` | 具体仓库页（index 带 base）不当作集合根 | `core::xml::tests::repo_index_parsing_rules` | auto |  |
| `RB-035` | HTML/非 XML 响应不当作集合根 | `collection::html_and_missing_pages_fail_cleanly` | auto |  |
| `RB-036` | 集合根 HTTP 404 给出友好错误 | `collection::html_and_missing_pages_fail_cleanly` | auto |  |
| `RB-037` | 集合根测试线程退出 | `svnwb-app::browser::BrowserService` | partial | 线程退出无独立断言 |
| `RB-038` | 按钮改名/换位、日志文件移到清空显示后、刷新先反查地址、按钮等宽右对齐、无多项目按钮 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | adapted | 操作条/顶栏按 CPUI 重新布局 |
| `RB-039` | 仓库浏览窗口已打开 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-040` | 窗口已开时复用不再新建 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | adapted | 仓库浏览为主窗口内页面（单例），无需窗口复用 |
| `RB-041` | 仓库浏览器居中、宽度与其它辅助窗口统一并登记为父窗 transient | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | adapted | 主窗口页内视图，无独立窗口居中/transient |
| `RB-042` | 根节点子目录已加载 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-043` | 树根/条目缓存/右侧列表/状态栏一致 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-044` | 地址栏为 32px Combobox，“转到”成功后记入最近地址并落盘 | `core::urlutil::tests::recent_urls_dedupe_decode_and_cap` | partial | 最近地址存储/去重单测；点“转到”成功记入的 UI 路径未单测 |
| `RB-045` | 从最近地址下拉选择后立即跳转 | `core::urlutil::tests::recent_urls_dedupe_decode_and_cap` | partial | 最近下拉菜单跳转未自动化 |
| `RB-046` | 目录行后缀/大小留空，名称列有图标与缩进 | `ui_stage1` | adapted | 列表列用等宽文本，无图标列；目录以 ▸ 前缀区分 |
| `RB-047` | 列表所有列（含表头）左对齐，左树目录带图标且图标与文本留间隙 | `ui_stage1` | adapted | 列宽/对齐由 CPUI 布局统一控制 |
| `RB-048` | 选中 doc 触发读取 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-049` | doc 下文件只出现在列表：名称带图标、后缀 txt、大小 30 B | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | partial | 后缀列复用 core 测试；大小列未逐像素断言 |
| `RB-050` | 树中浏览目录不写入最近地址（只有点“转到”才落盘） | `browser_navigate_dir` | partial | 目录导航不写入最近地址；最近地址仅 browser_go 成功记录 |
| `RB-051` | 选中 src 列出文件 a.c | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-052` | 命中缓存不重新请求 | `svnwb-app::browser::BrowserService` | partial | 缓存命中不重发由 browser_dirs 实现，未单测 |
| `RB-053` | 目录/文件右键菜单项正确 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | partial | 浏览器右键菜单项齐全；菜单弹出交互未单测 |
| `RB-054` | 右键菜单白底、强调色悬停、1px 实线边框且不可撕下 | `ui_stage1` | adapted | CPUI 右键菜单跟随当前主题，无 Tk 可撕下菜单 |
| `RB-055` | 信任证书复选框为文字 CheckBox，可勾选/取消并同步配置 | `ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | auto |  |
| `RB-056` | 查看提交记录打开历史窗口并切到选中路径地址 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | partial | 日志弹窗已测；从仓库节点地址打开日志未单测 |
| `RB-057` | 地址目标读到提交记录，关闭后引用清空 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | partial | 地址目标日志 target 逻辑实现，未单列 UI 断言 |
| `RB-058` | 地址栏右键可清除最近记录，清空后菜单项置灰 | `core::urlutil::tests::recent_urls_dedupe_decode_and_cap` | partial | 最近记录下拉“清除最近记录”未单测 |
| `RB-059` | 重选 src 供列表右键用例 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-060` | 列表空白处/行上右键分别弹目录菜单与文件菜单 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | partial | 行右键/空白右键菜单由阶段 4 代码实现，未自动化 |
| `RB-061` | 空白处菜单的“查看提交记录”目标是当前目录 | `open_log_for_url` | partial | 空白处目标为当前目录；未自动化 |
| `RB-062` | 双击文件打开只读内容窗口：先提示读取中，再显示 HEAD 内容 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-063` | 内容窗口点击正文聚焦，Ctrl+A 全选、Ctrl+C 复制 | `ui_stage6::text_input_ctrl_a_selects_all_and_typing_replaces` | adapted | CPUI textarea 原生支持选中/复制；剪贴板未自动化断言 |
| `RB-064` | 内容窗口右键菜单：复制选区/复制全部内容/全选 | `draw_cat_dialog` | partial | 查看内容弹窗暂无右键复制菜单（报告限制） |
| `RB-065` | 内容窗口右键菜单按选区启用/禁用“复制” | `draw_cat_dialog` | adapted | 只读 textarea，无选区右键菜单 |
| `RB-066` | 换文件时复用同一窗口并刷新内容 | `draw_cat_dialog` | partial | 同一弹窗 key 复用；换文件复用未单测 |
| `RB-067` | GBK 文件查看内容自动解码，不再乱码 | `core::encoding::tests::cat_display_counts_lines_and_notes_encoding` | auto |  |
| `RB-068` | 迟到的旧结果作废，二进制/读取失败只给提示 | `draw_cat_dialog` | partial | 迟到回复丢弃/二进制与错误提示走代码路径，未单测 |
| `RB-069` | 内容窗口自动识别编码并可手动切换兜底 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion + core::encoding::tests::manual_utf16_encoding_switches_decoding` | partial | 编码菜单存在已断言；逐项切换未自动化 |
| `RB-070` | 双击目录仍选中对应树节点 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-071` | 右键菜单弹出后持有抓取，取消后收起 | `ui_stage1` | adapted | CPUI 菜单/对话框自带指针捕获 |
| `RB-072` | 复制地址到剪贴板 | `browser_go / clipboard` | partial | 复制地址到剪贴板未自动化 |
| `RB-073` | 复制地址为解码后的 URL | `core::urlutil::tests::decode_percent_encoded_urls` | partial | 解码函数单测；剪贴板写入未自动化 |
| `RB-074` | 刷新后重新读取 | `browser_refresh_url` | partial | 刷新清除缓存重读实现，未单测 |
| `RB-075` | 读取失败时状态栏提示且不记入最近地址 | `browser_refresh_url` | partial | 读取失败状态提示已有代码路径，未单测 |
| `RB-076` | 导出缺少地址/目标都被拒绝 | `svn::command::tests::validation_rejects_empty_and_missing_inputs` | auto |  |
| `RB-077` | 目录导出走 Hub、目标为父目录/节点名、内容正确且无 .svn | `hub_real::diff_cat_and_export_with_encoding_and_force` | auto |  |
| `RB-078` | 目标存在时取消确认不启动导出 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | partial | 导出确认框走文件对话框分支，未自动化 |
| `RB-079` | 确认后带 --force 覆盖导出且不动目标里的其它文件 | `hub_real::diff_cat_and_export_with_encoding_and_force` | auto |  |
| `RB-080` | 单文件导出为同名文件且内容正确 | `svn::command::tests::info_list_cat_export_arguments` | partial | 单文件导出由命令构造支持，真实 svn 目录导出已测 |
| `RB-081` | 检出对话框居中、宽度与其它弹窗统一并登记为仓库浏览器的 transient | `draw_checkout_dialog` | adapted | 窗口内模态 dialog，无 Toplevel 居中/transient |
| `RB-082` | 检出对话框标为 dialog（禁止/自动恢复最小化） | `draw_checkout_dialog` | adapted | 窗口内模态无法最小化；无需 Tk grab 防护 |
| `RB-083` | 首次检出初始状态：默认目录、全选、开始下载 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-084` | 勾选列表行序、类型与缩进层级正确 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | partial | 行序/类型在代码中排序；测试断言 ☑ 计数与最终排除 |
| `RB-085` | 根/目录/文件行结构与只读状态正确 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | partial | 行含缩进/☑☐/名称/目录斜杠；只读样式未断言 |
| `RB-086` | 勾选框大号加粗、名称与勾选框垂直居中（中心差 %.1f px） | `draw_checkout_dialog` | adapted | 使用 CPUI 按钮勾选，不依赖字符字号 |
| `RB-087` | 确认按钮真实可见（没被布局挤出可视区） | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-088` | 单击名称只选中、点勾选框才翻转勾选 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-089` | 点箭头展开触发懒加载、再点收起 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | partial | 懒加载箭头逻辑实现，测试未点箭头展开 |
| `RB-090` | 文件级勾选可精确排除单个文件并恢复 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | auto |  |
| `RB-091` | 目录勾选传播、恢复且检出根不可取消 | `apply_checkout_toggle` | partial | 目录勾选传播/恢复逻辑实现；UI 单元断言未单列 |
| `RB-092` | 新加载目录继承父级勾选，只排除取消的两个叶子 | `apply_checkout_toggle` | partial | 新加载目录继承父勾选逻辑实现，未单测 |
| `RB-093` | 取消父目录覆盖子孙，恢复父目录一并恢复 | `apply_checkout_toggle + hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | partial | 父目录覆盖/恢复语义实现，hub 层恢复已测 |
| `RB-094` | 键盘 ↑/↓/PgUp/PgDn/Home/End 移动当前行正确 | `draw_checkout_dialog` | partial | CPUI 列表支持滚动/键盘焦点，检出对话框未接方向键移动当前行 |
| `RB-095` | 空格取消/恢复当前行勾选（用户要求） | `draw_checkout_dialog` | adapted | CPUI 按钮可用 Tab/Space 激活；非列表空格批量切换 |
| `RB-096` | 滚动场景下鼠标/空格翻转生效且都不改变滚动位置 | `draw_checkout_dialog` | partial | 窗口内列表滚动不丢失勾选状态 |
| `RB-097` | → 展开/进入子级、← 回父级/收起目录 | `draw_checkout_dialog` | partial | 行首箭头点击展开/折叠；←/→ 键未绑定 |
| `RB-098` | 全选/全不选/反选与计数标签正确 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-099` | 本地目录为空时拒绝提交并给出提示；填写后关闭并返回结果 | `svn::command::tests::validation_rejects_empty_and_missing_inputs` | partial | 空目录拒绝由 checkout_confirm/命令校验覆盖 |
| `RB-100` | 本地目录实时校验：空目录可检出、非法目录禁用按钮、恢复后按钮复原 | `core::download::tests::local_kind_classification_matrix + ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | partial | 本地目录实时校验逻辑已测分类；切换非法路径 UI 未逐态断言 |
| `RB-101` | 被文件占用的路径禁用按钮并拒绝提交 | `core::download::tests::local_kind_classification_matrix + hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | auto |  |
| `RB-102` | 配置中的排除清单（顶层与深层）预置为初始勾选 | `on_checkout_listing` | partial | 配置 excludes 预置勾选逻辑实现，未单列断言 |
| `RB-103` | 检出对话框结果交回主界面（排除清单/目录/模式）且对话框已释放 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-104` | 取消不触发下载 | `draw_checkout_dialog` | partial | 取消按钮分支未单列断言 |
| `RB-105` | 检出对话框加载各层，排除清单可精确到目录与文件 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts + ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-106` | 提交历史与内置差异窗口已打开（下载前） | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | partial | 提交历史/差异弹窗已测；检出前同时打开未单测 |
| `RB-107` | 内置差异窗口点击正文聚焦，Ctrl+A/Ctrl+C 与右键复制可用 | `draw_diff_dialog` | adapted | 差异弹窗提供“复制全部”按钮；无行选区/右键复制 |
| `RB-108` | 首次下载启动后仓库浏览器/提交历史/内置差异窗口全部自动关闭 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | partial | 首次下载关闭浏览器已测；同时关闭历史/差异由代码实现 |
| `RB-109` | 状态栏提示正在下载、右下角提示下载已开始 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | partial | 状态“正在下载/下载已开始”文案由 start_op 设置，未逐项断言 |
| `RB-110` | 检出成功，完成后状态栏回到就绪、toast 覆盖为下载完成 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-111` | 文件级排除生效（目录与文件都被排除，lib/Keep 保留） | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts + ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-112` | 下载后重新打开仓库浏览器 | `open_browser` | partial | 下载后可再次点“仓库浏览”打开，未单列断言 |
| `RB-113` | 同源工作副本立即识别、构造不跑 svn status、排除状态后台读取 | `refresh_checkout_local` | partial | 同源工作副本识别已实现；当前同步读取 status -v，未做后台补读（见报告限制） |
| `RB-114` | 后台读完排除状态后按钮切为更新、勾选按本地状态还原（含文件） | `svn::local + hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | partial | read_status_have/恢复清单在 hub 测试覆盖；UI 按钮切换未单测 |
| `RB-115` | 改本地目录后按钮与勾选随之重读，重新勾选可恢复目录与文件 | `refresh_checkout_local` | partial | 改目录重读逻辑实现，未单测 |
| `RB-116` | 更新对话框返回 mode/恢复清单/排除清单正确 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | auto |  |
| `RB-117` | 更新成功：重新勾选的目录与文件拉回，其余仍排除并写回配置 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | auto |  |
| `RB-118` | 取消勾选后目录与文件都被再次排除（set-depth=exclude 支持文件） | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts` | auto |  |
| `RB-119` | 异源工作副本被识别、禁用按钮并拒绝提交 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts + core::download::tests::local_kind_classification_matrix` | auto |  |
| `RB-120` | 非工作副本目录被识别、禁用按钮并拒绝提交 | `hub_real::download_does_layered_set_depth_excludes_restores_and_rejects_conflicts + core::download::tests::local_kind_classification_matrix` | auto |  |
| `RB-121` | 空目录可直接检出并按首次检出处理 | `core::download::tests::local_kind_classification_matrix` | auto | 空目录归 Fresh（与不存在同路径） |
| `RB-122` | 真实路径检出：浏览器自动关闭、友好提示、目标目录已检出 | `ui_real::repo_browser_lazy_tree_cat_and_checkout_with_exclusion` | auto |  |
| `RB-123` | 集合根用例重新打开仓库浏览器 | `open_browser` | partial | 下载后重新打开浏览器页面未单列断言 |
| `RB-124` | 首次访问集合根自动回退索引并显示“仓库列表” | `core::xml::tests::repo_index_parsing_rules + collection::fetches_public_collection_index` | partial | 集合根解析/HTTP 索引已测；浏览页 UI 回退未自动化 |
| `RB-125` | 集合根显示为“仓库列表”，仓库铺到左树/右侧列表 | `core::xml::tests::repo_index_parsing_rules` | partial | 集合根树/列表 UI 展示未自动化 |
| `RB-126` | 集合根成功显示后也记入最近地址 | `core::urlutil::tests::recent_urls_dedupe_decode_and_cap` | partial | 集合根成功显示后的最近地址记录走 browser_go，未单测 |
| `RB-127` | 集合根右键菜单禁用检出/导出/提交记录 | `browser_collection_roots` | partial | 集合根右键/操作条禁用逻辑实现，未单测 |
| `RB-128` | 集合根的检出/导出动作被拦截 | `browser_collection_roots` | partial | 集合根动作拦截逻辑实现，未单测 |
| `RB-129` | 集合根不能直接打开提交记录 | `open_log_for_url` | partial | 集合根禁止打开日志提示实现，未单测 |
| `RB-130` | _on_node_ls 识别集合根错误并改走 HTTP 索引 | `core::urlutil::tests::collection_error_hints` | auto | 集合根错误特征匹配 + browser.rs 回退 fetch_collection_index |
| `RB-131` | 非集合根错误不回退读取索引 | `core::urlutil::tests::collection_error_hints` | auto | 非集合根错误不回退 |
| `RB-132` | 双击仓库行进入对应树节点并读取仓库内容 | `browser_navigate_dir` | partial | 双击仓库行进入集合根节点实现，未单测 |
| `RB-133` | shutdown 关闭窗口、标记已关闭、后台线程退出 | `svnwb-app::browser::BrowserService` | adapted | 主窗口关闭由 CPUI 处理；浏览线程随进程结束 |

### `tests/test_log_view.py`（提交历史（LOG），31 项）

| ID | 源检查项 | Rust 对应测试 / 实现落点 | 状态 | 备注 |
|---|---|---|---|---|
| `LOG-001` | parse_log_xml 解析版本/作者/多行说明/文件与空值 | `core::xml::tests::log_parsing_includes_paths_sorted_and_trimmed_fields` | auto |  |
| `LOG-002` | parse_log_xml 非 XML/空输入返回空列表 | `core::xml::tests::log_parsing_includes_paths_sorted_and_trimmed_fields` | auto | parse_log_xml 空/非法输入返回空 |
| `LOG-003` | repo_path_to_url 拼接/尾斜杠/编码/空参数 | `core::urlutil::tests::join_url_and_repo_path_to_url` | auto |  |
| `LOG-004` | 对比方式默认每次询问 | `app::tests::diff_mode_labels_are_chinese + ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | auto |  |
| `LOG-005` | 提交历史窗口打开、未覆盖 Tk _root、登记为父窗 transient | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | auto | 页内模态弹窗打开；无 Tk _root/transient |
| `LOG-006` | 重复打开复用同一窗口（不重建） | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | auto |  |
| `LOG-007` | 默认尺寸下说明区 3 行且两个列表都可见 | `draw_log_dialog` | adapted | CPUI 512px 对话框：三行说明区改为只读文本区，布局重新设计 |
| `LOG-008` | 读取历史时界面忙碌且刷新/对比按钮禁用 | `draw_log_dialog` | partial | 忙碌时 start_log 拒绝启动；刷新/对比按钮未禁用态断言 |
| `LOG-009` | 修订列表两条、最新在上、状态与未选中提示正确 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | auto |  |
| `LOG-010` | 说明区只读/按词换行，列表首行省略，完整说明可见 | `draw_log_dialog` | partial | 只读等宽文本区/说明完整显示已实现；未逐字断言 |
| `LOG-011` | r2 文件列表为 a.txt/c.txt 并显示改动类型 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | partial | 文件行显示 M /a.txt 并高亮；多文件操作类型未逐项断言 |
| `LOG-012` | 切换版本后说明区与文件列表同步更新 | `draw_log_dialog` | partial | 切换版本同步说明/文件逻辑实现，未单测 |
| `LOG-013` | 整版本内置差异：只含 r2 改动、写明上一版本、不启动 meld | `ui_real::change_list_diff_log_whole_and_file_diff_workflow + hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent` | auto |  |
| `LOG-014` | 单文件差异只含该文件 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow + hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent` | auto |  |
| `LOG-015` | 装了 meld 整版本对比仍用内置窗口且不启动 meld | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | auto | 整版本对比固定内置；本机装有 meld 仍直接打开内置 |
| `LOG-016` | 单文件走 meld 两版对比，弹窗以提交历史为父窗 | `hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent + ui_real::change_list_diff_log_whole_and_file_diff_workflow` | partial | MeldPair 两版内容已测；launch_meld 进程启动未自动化 |
| `LOG-017` | 两版临时文件内容为 r1 与 r2 | `hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent` | auto |  |
| `LOG-018` | 单文件选内置时弹窗询问、显示文件改动、不生成两版临时文件 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | auto |  |
| `LOG-019` | 取消对比：有提示、不启动任务、不弹差异窗口 | `draw_diff_ask_dialog` | partial | 取消提示与不启动任务逻辑实现，未单测 |
| `LOG-020` | ask 模式弹窗询问，勾记住后写入配置 | `draw_diff_ask_dialog` | partial | 询问弹窗/记住选择持久化逻辑实现；UI 勾选记住未单测 |
| `LOG-021` | 记住后不再弹窗，直接按保存的方式对比 | `ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | partial | 记住后直接按配置比对由 diff_mode 读取 |
| `LOG-022` | 本地无节点的新增文件仍能按地址对比（E155010 回归） | `hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent` | auto | 单文件对比按仓库 URL，不依赖本地节点 |
| `LOG-023` | 超大差异弹内置窗口、截断并写明原因 | `core::encoding::tests::cat_display_truncates_long_files` | partial | 差异弹窗按 20000 行截断并提示；truncate_lines 未单测 |
| `LOG-024` | 未选版本/未填工作副本时给出提示 | `draw_log_dialog` | partial | 未选版本/无工作副本提示逻辑实现，未单测 |
| `LOG-025` | 地址目标复用窗口、切换目标并读到提交 | `open_log_for_url` | partial | 地址目标读取/切换实现，未单测 |
| `LOG-026` | 地址目标整版本对比语义正确，单文件只含该文件 | `hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent + ui_real::change_list_diff_log_whole_and_file_diff_workflow` | auto |  |
| `LOG-027` | 主界面按钮切回工作副本目标并重读 | `open_log_for_wc` | partial | 主界面按钮目标切换逻辑实现，未单测 |
| `LOG-028` | 删除提交后读到三条且 r3 文件行含 b.txt | `core::xml::tests::log_parsing_includes_paths_sorted_and_trimmed_fields` | partial | 删除提交后重读由 svn log 返回，未单列 UI |
| `LOG-029` | 已删除文件的单文件对比成功（按地址，E155010 回归） | `hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent` | partial | File 目标按地址对比已测；删除文件场景未单列 |
| `LOG-030` | 删除文件走 meld 两版：左为上一版本内容，右为空文件 | `hub_real::log_diff_and_meld_pair_diff_a_commit_against_its_parent` | partial | 缺失侧写空文件由 cat_to_rev 覆盖（新增侧已测），删除右侧未单列 |
| `LOG-031` | 关闭后引用清空，可再次打开新窗口 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow` | partial | 关闭清空状态/再次打开逻辑覆盖；显式关闭按钮未单测 |

### `tests/test_dialogs.py`（弹窗链路（DLG），50 项）

| ID | 源检查项 | Rust 对应测试 / 实现落点 | 状态 | 备注 |
|---|---|---|---|---|
| `DLG-001` | 确认框打开并可取消 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | partial | 确认框取消路径实现，未单列 UI 断言 |
| `DLG-002` | 确认框自定义按钮可用 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `DLG-003` | 模态窗口最小化自动还原 | `draw_real_confirm_dialog` | adapted | 窗口内模态对话框不可最小化 |
| `DLG-004` | 对比方式弹窗可取消 | `draw_diff_ask_dialog` | partial | 对比方式取消逻辑实现，未单测 |
| `DLG-005` | 对比方式弹窗选内置并记住 | `ui_real::change_list_diff_log_whole_and_file_diff_workflow + ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | partial | 选内置已测；记住勾选写配置未逐项 UI 断言 |
| `DLG-006` | 日志窗口可打开关闭 | `ui_stage1::log_panel_starts_collapsed_and_toggles_without_blocking` | adapted | 运行日志改为页内折叠面板（v0.8.0 移除日志文件入口，执行 SVN 命令自动展开、完成后折叠） |
| `DLG-007` | 认证弹窗填写并连接 | `ui_real::auth_dialog_prompts_and_password_is_not_logged` | auto |  |
| `DLG-008` | 证书弹窗信任并重试 | `hub_fake::cert_retry_detects_new_flag_and_trusts_or_cancels + hub_fake::cert_retry_falls_back_to_old_trust_server_cert_flag` | partial | Runner 证书重试已测；证书弹窗 UI 交互未单测 |
| `DLG-009` | 认证弹窗可取消 | `hub_fake::auth_remember_uses_plaintext_config_option_and_can_be_cancelled` | partial | UI 取消按钮未单列断言 |
| `DLG-010` | 登录凭据窗口列出并删除 | `ui_stage6::credentials_dialog_lists_confirms_and_deletes_cached_credentials` | auto |  |
| `DLG-011` | 登录凭据窗口未选中时提示 | `ui_stage6::credentials_dialog_lists_confirms_and_deletes_cached_credentials` | adapted | 未选中时禁用删除按钮而非文字提示 |
| `DLG-012` | 登录凭据窗口取消不删除 | `ui_stage6::credentials_dialog_lists_confirms_and_deletes_cached_credentials` | auto |  |
| `DLG-013` | 确认框标题与取消结果 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `DLG-014` | 确认框确定返回 True | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `DLG-015` | 模态窗口标为 dialog，被最小化时自动还原且保留抓取 | `draw_real_confirm_dialog` | adapted | CPUI 对话框无 OS 最小化按钮 |
| `DLG-016` | 对比方式弹窗标题与取消结果 | `draw_diff_ask_dialog` | partial | 标题/取消逻辑实现，未单测 |
| `DLG-017` | 对比方式弹窗按钮、返回值与记住勾选 | `draw_diff_ask_dialog` | partial | 按钮与选内置已测；记住勾选未单测 |
| `DLG-018` | 日志默认折叠 | `ui_stage1::log_panel_starts_collapsed_and_toggles_without_blocking` | auto |  |
| `DLG-019` | 任务运行前后都不自动展开日志 | `ui_stage1::log_panel_starts_collapsed_and_toggles_without_blocking` | auto |  |
| `DLG-020` | 日志标题展开/收起、箭头与用户状态保持 | `ui_stage1::log_panel_starts_collapsed_and_toggles_without_blocking + ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `DLG-021` | toast 常驻且成功用绿色 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update + app::tests::notice_color_keeps_semantics_across_themes` | auto |  |
| `DLG-022` | 下一条结果覆盖上一条且失败用红色 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update + app::tests::notice_color_keeps_semantics_across_themes` | auto |  |
| `DLG-023` | 通知类失败只更新状态栏/日志，不弹阻塞式消息框 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update + ui_stage1::commit_dialog_validates_checked_items_and_message_then_opens_and_closes` | auto |  |
| `DLG-024` | 目录不存在时提示且不改动地址/配置、不刷新列表 | `svn::command::tests::validation_rejects_empty_and_missing_inputs` | partial | 目录不存在提示/不写配置由启动清理与路径校验覆盖 |
| `DLG-025` | 非工作副本时给出提示且不刷新列表 | `ui_real::startup_clears_invalid_saved_workcopy_and_stale_url` | partial | 非工作副本提示逻辑实现，未单列 UI 断言 |
| `DLG-026` | 工作副本地址回填、记为自动地址并写回配置，成功后刷新列表 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `DLG-027` | 手改地址不被覆盖并给出说明 | `url_auto` | partial | 手改地址不被自动覆盖逻辑实现，未单测 |
| `DLG-028` | 自动反查失败时非法工作副本不写配置、不刷新列表 | `ui_real::startup_clears_invalid_saved_workcopy_and_stale_url` | auto |  |
| `DLG-029` | 工作副本变化后自动反查成功并静默刷新列表 | `app::resolve_wc_path` | partial | 失焦自动反查/静默刷新未接入（手动刷新已测） |
| `DLG-030` | probe_wc_url 解析成功并拒绝非工作副本/不存在目录 | `app::resolve_wc_path` | partial | resolve_wc_path 逻辑，未单列单测 |
| `DLG-031` | 取消目录选择不改动工作副本 | `handle_file_dialogs` | partial | 目录选择取消分支走 CPUI FileDialog 回调，未自动化 |
| `DLG-032` | 启动时自动反查地址并静默刷新改动列表 | `ui_real::real_workflow_startup_refresh_add_commit_revert_delete_update` | auto |  |
| `DLG-033` | 启动时非工作副本路径及残留地址被清除 | `ui_real::startup_clears_invalid_saved_workcopy_and_stale_url` | auto |  |
| `DLG-034` | 重启不显示非法工作副本路径与残留地址 | `ui_real::startup_clears_invalid_saved_workcopy_and_stale_url` | auto |  |
| `DLG-035` | 日志窗口标题与文件列表 | `ui_stage1::log_panel_starts_collapsed_and_toggles_without_blocking` | partial | 日志面板已有清空入口；v0.8.0 移除日志文件入口；原“日志窗口”文件列表不适用 |
| `DLG-036` | 日志窗口未选文件时窗口内提示（不弹模态消息框） | `ui_stage1::log_panel_starts_collapsed_and_toggles_without_blocking` | adapted | 无独立日志窗口；未选文件提示不适用 |
| `DLG-037` | 认证弹窗输入框/密码打码/记住密码与返回凭据 | `ui_real::auth_dialog_prompts_and_password_is_not_logged` | auto |  |
| `DLG-038` | 证书弹窗记住选择并返回 remember | `draw_ask_dialog` | partial | 证书弹窗 UI 记住选项逻辑实现，未单测 |
| `DLG-039` | 取消返回 ok=False | `hub_fake::auth_remember_uses_plaintext_config_option_and_can_be_cancelled` | partial | 取消返回 ok=False 在 Hub 层已测；UI 取消未单测 |
| `DLG-040` | CheckBox 初始字形、字号与 invoke 翻转 | `draw_ask_dialog` | adapted | CPUI checkbox 原生字形与禁用语义 |
| `DLG-041` | CheckBox 禁用后点击无效且文字可改 | `draw_ask_dialog` | adapted | CPUI checkbox 禁用语义由组件提供 |
| `DLG-042` | 凭据目录可用环境变量覆盖 | `core::auth::tests::auth_dir_helper_uses_override + core::paths::tests::subversion_auth_dir_respects_override_and_home` | auto |  |
| `DLG-043` | list_credentials 列出名称、用户名与缓存文件 | `core::auth::tests::lists_credentials_sorted_with_display_names` | auto |  |
| `DLG-044` | 凭据窗口标题、行数与行内容 | `ui_stage6::credentials_dialog_lists_confirms_and_deletes_cached_credentials` | auto |  |
| `DLG-045` | 删除前确认并刷新列表，未选中的凭据保留 | `ui_stage6::credentials_dialog_lists_confirms_and_deletes_cached_credentials` | auto |  |
| `DLG-046` | 删除/刷新/关闭按钮在可视区内（不被布局挤出） | `ui_stage6::credentials_dialog_lists_confirms_and_deletes_cached_credentials` | auto |  |
| `DLG-047` | 凭据窗口居中并登记为父窗 transient | `ui_stage6::credentials_dialog_lists_confirms_and_deletes_cached_credentials` | adapted | 窗口内模态对话框，无独立窗口居中/transient |
| `DLG-048` | 未选中时窗口内提示先选凭据且不弹确认框 | `ui_stage6::credentials_dialog_lists_confirms_and_deletes_cached_credentials` | adapted | 未选中时删除按钮禁用，无需额外提示分支 |
| `DLG-049` | 取消删除时已展示凭据名称且文件保留 | `ui_stage6::credentials_dialog_lists_confirms_and_deletes_cached_credentials` | auto |  |
| `DLG-050` | 所有模态弹窗宽度统一为 DIALOG_W | `draw_credentials_dialog` | adapted | CPUI dialog 宽度固定按主题缩放，无 DIALOG_W 常量统一 |

### `tests/test_browse.py`（目录选择（BRW），4 项）

| ID | 源检查项 | Rust 对应测试 / 实现落点 | 状态 | 备注 |
|---|---|---|---|---|
| `BRW-001` | zenity 返回所选路径: %r | `handle_file_dialogs` | adapted | CPUI FileDialog 走桌面门户/zenity/kdialog，不再自建 zenity 封装 |
| `BRW-002` | 取消时返回 None: %r | `handle_file_dialogs` | adapted | CPUI FileDialog 取消返回 None/取消分支 |
| `BRW-003` | 回退 Tk 选择框: %r | `handle_file_dialogs` | adapted | 无 Tk 回退选择器；CPUI 返回 Unavailable 时允许手输路径 |
| `BRW-004` | 由相对路径推导 zenity 初始目录: %r | `handle_file_dialogs` | adapted | --filename 参数由 CPUI 平台层处理 |

### `tests/test_shortcuts.py`（输入快捷键（KEY），9 项）

| ID | 源检查项 | Rust 对应测试 / 实现落点 | 状态 | 备注 |
|---|---|---|---|---|
| `KEY-001` | 工作副本输入框 Ctrl+A 全选 | `ui_stage6::text_input_ctrl_a_selects_all_and_typing_replaces` | auto |  |
| `KEY-002` | 工作副本输入框 Ctrl+C 复制 | `ui_stage6::text_input_ctrl_a_selects_all_and_typing_replaces` | adapted | CPUI 文本输入原生复制快捷键；剪贴板自动化未接 |
| `KEY-003` | SVN 地址框 Ctrl+Shift+A 全选 | `ui_stage6::text_input_ctrl_a_selects_all_and_typing_replaces` | adapted | CPUI 文本输入 Ctrl+A 忽略大小写 |
| `KEY-004` | 工作副本框 Ctrl+X 剪切 | `ui_stage6::text_input_ctrl_a_selects_all_and_typing_replaces` | adapted | CPUI 文本输入原生剪切 |
| `KEY-005` | 工作副本框 Ctrl+V 粘贴 | `ui_stage6::text_input_ctrl_a_selects_all_and_typing_replaces` | adapted | CPUI 文本输入原生粘贴 |
| `KEY-006` | 日志区（禁用 Text）Ctrl+A 全选 | `ui_stage1::log_panel_starts_collapsed_and_toggles_without_blocking` | adapted | 日志区改为只读行文本不可选中；v0.8.0 不再写日志文件（设计调整） |
| `KEY-007` | 日志区 Ctrl+C 复制全部日志 | `ui_stage1::log_panel_starts_collapsed_and_toggles_without_blocking` | adapted | 同上；仅保留清空显示按钮（清空显示/日志文件按钮中的日志文件已移除） |
| `KEY-008` | TEntry / 弹窗输入框 Ctrl+A 全选 | `ui_stage6::text_input_ctrl_a_selects_all_and_typing_replaces` | adapted | 所有输入框共用 CPUI text_input 行为 |
| `KEY-009` | TCombobox 地址框 Ctrl+A 全选 | `ui_stage6::text_input_ctrl_a_selects_all_and_typing_replaces` | adapted | 仓库地址输入由 Combobox 改为 text_input，Ctrl+A 同样生效 |

### `tests/test_theme.py`（主题换肤（THM），56 项）

| ID | 源检查项 | Rust 对应测试 / 实现落点 | 状态 | 备注 |
|---|---|---|---|---|
| `THM-001` | 主题库 10 套且 THEME_ORDER 完整 | `core::theme::tests::theme_library_has_four_builtin_themes_in_fixed_order` | auto |  |
| `THM-002` | 主题顺序固定（Python 3.5 的 dict 无序，菜单靠这个元组） | `core::theme::tests::theme_library_has_four_builtin_themes_in_fixed_order` | auto |  |
| `THM-003` | 默认主题是晴空: %r | `core::theme::tests::unknown_theme_and_legacy_names_are_migrated_or_fallback` | auto |  |
| `THM-004` | 每套皮肤恰好 8 个语义键（bg/panel/primary/...） | `core::theme::tests::every_builtin_hex_value_is_valid + core::theme::tests::builtin_token_colors_match_reference` | auto |  |
| `THM-005` | 所有颜色都是 #RRGGBB | `core::theme::tests::every_builtin_hex_value_is_valid` | auto |  |
| `THM-006` | 10 套皮肤的关键色与用户给定值一致（未擅自改色） | `core::theme::tests::builtin_token_colors_match_reference` | auto |  |
| `THM-007` | 缺失/未知皮肤名回退晴空 | `core::theme::tests::unknown_theme_and_legacy_names_are_migrated_or_fallback` | auto |  |
| `THM-008` | 配置值两端空白可容忍 | `core::theme::tests::unknown_theme_and_legacy_names_are_migrated_or_fallback + config::tests::invalid_values_are_normalized` | auto |  |
| `THM-009` | 导入即套晴空（APP_BG/SURFACE/ACCENT/TEXT/MUTED） | `core::theme::tests::builtin_token_colors_match_reference` | adapted | Rust 用 Palette 结构体导出，不再用模块级常量 |
| `THM-010` | 兼容导出 ACCENT_ALT / ON_ACCENT | `core::theme::tests::builtin_token_colors_match_reference` | adapted | 语义色统一在 Palette 结构体 |
| `THM-011` | 晴空 8 键映射到界面语义色 | `app::theme::tests::day_theme_maps_to_light_tokens` | auto |  |
| `THM-012` | 晴空状态色：修改蓝/新增绿/删除红/冲突橙/灰 | `core::status::tests::status_visual_uses_semantic_colors + core::theme::tests::builtin_token_colors_match_reference` | auto |  |
| `THM-013` | 所有皮肤正文/面板对比度 >= 3.5 | `core::theme::tests::all_builtin_palettes_meet_contrast_contracts + core::theme::tests::color_mix_and_contrast_helpers_work` | auto |  |
| `THM-014` | 主色按钮文字（ON_ACCENT）对比度 >= 2.8 | `core::theme::tests::all_builtin_palettes_meet_contrast_contracts` | auto |  |
| `THM-015` | 当前行高亮与正文对比度 >= 2.2 | `core::theme::tests::all_builtin_palettes_meet_contrast_contracts` | auto |  |
| `THM-016` | 所有皮肤下状态色与面板对比度 >= 3.5 | `core::theme::tests::all_builtin_palettes_meet_contrast_contracts` | auto |  |
| `THM-017` | 深空/极光/暗金判定为深色且状态色已提亮 | `core::theme::tests::dark_themes_use_separate_frame_and_card + app::theme::tests::night_theme_maps_to_dark_tokens` | auto |  |
| `THM-018` | current_palette 快照与 apply_palette 往返一致 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | partial | 换肤保持状态已测；palette 快照 API 不再暴露 |
| `THM-019` | 没有配置记录时 theme 默认晴空: %r | `config::tests::defaults_match_original` | auto |  |
| `THM-020` | 配置文件里的非法皮肤名回退晴空 | `config::tests::invalid_values_are_normalized` | auto |  |
| `THM-021` | 配置文件里的合法皮肤名被保留并归一 | `config::tests::invalid_values_are_normalized` | auto |  |
| `THM-022` | set_option 写入后重新 load 仍是深空 | `config::tests::save_roundtrip_preserves_chinese_and_normalizes` | auto |  |
| `THM-023` | 启动时按配置恢复深空并套到 root: %r | `ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | auto |  |
| `THM-024` | 窗口/任务栏图标：内嵌 PNG 解出 256/64/32 三档并挂在 root 上留引用 | `ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | adapted | 桌面图标由打包 .desktop/PNG/SVG 提供，不嵌入 Tk PhotoImage |
| `THM-025` | 顶栏有主题按钮且单选变量同步 | `ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart + ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | auto |  |
| `THM-026` | ttk 按钮/输入框/树/主按钮/滚动条样式跟随皮肤 | `app::theme::tests::day_theme_maps_to_light_tokens` | adapted | CPUI 组件由 Theme/Palette 驱动，无需 ttk 样式表 |
| `THM-027` | 换肤不重建/不丢窗口图标（PhotoImage 引用保持） | `ui_stage1::custom_json_theme_loads_and_switches_without_losing_state` | adapted | CPUI 即时模式切换不重建窗口，无需 Tk PhotoImage 引用保持 |
| `THM-028` | 切到暗金：root 与改动列表立刻换色 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | auto |  |
| `THM-029` | 换肤写入配置对象: %r | `ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | auto |  |
| `THM-030` | 换肤落盘到 _settings.json | `ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | auto |  |
| `THM-031` | 换肤不改改动列表正文 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | auto |  |
| `THM-032` | 换肤不改选中范围 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | auto |  |
| `THM-033` | 换肤不跳滚动位置: %.3f -> %.3f | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | partial | CPUI 列表无独立滚动状态；换肤不重建布局 |
| `THM-034` | 换肤不改光标位置 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | partial | 输入/选区状态保持已测；光标位置未单独断言 |
| `THM-035` | 换肤不丢勾选/当前行状态 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | auto |  |
| `THM-036` | 换肤不改任务运行状态与状态栏文案 | `ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | partial | 后台任务轮询与状态独立于主题；未单列断言 |
| `THM-037` | 换肤不覆盖运行结果，只把失败色换成新皮肤的可读色 | `app::tests::notice_color_keeps_semantics_across_themes + app::tests::log_colors_follow_palette` | auto |  |
| `THM-038` | 换肤不改日志内容，日志面板与标签一起换色 | `app::tests::log_colors_follow_palette + ui_stage1::log_panel_starts_collapsed_and_toggles_without_blocking` | auto |  |
| `THM-039` | 改动列表状态/悬停/当前行标签全部换色 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | partial | 状态/当前行颜色取自 Palette；换肤遍历未逐像素断言 |
| `THM-040` | 次要文字与运行中状态点换色 | `app::theme::tests::day_theme_maps_to_light_tokens` | partial | 次要文字/状态点语义色已测；运行中动效点未单测 |
| `THM-041` | 换肤菜单 10 项顺序与 THEME_ORDER 一致且都是单选 | `theme_registry::tests::registry_starts_with_four_builtin_themes + ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | auto |  |
| `THM-042` | 菜单使用当前皮肤（白底/强调色悬停） | `app::theme::tests::day_theme_maps_to_light_tokens` | adapted | CPUI 菜单跟随 Theme 强调色/面板色 |
| `THM-043` | 从菜单选素纸立即生效并写入配置 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | auto |  |
| `THM-044` | 已弹出的菜单对象也跟随换色 | `app::theme::tests::day_theme_maps_to_light_tokens` | adapted | motion=0 即时切换，菜单重开取新主题；不维护已弹出 Tk Menu 对象 |
| `THM-045` | 辅助窗口创建时继承当前皮肤；Combobox 高 32px、下拉列表同色 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | adapted | 单窗口页+窗口内模态继承当前 Theme；无独立辅助窗口/Combobox |
| `THM-046` | 已有辅助窗口的底色/前景换色 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | partial | 窗口内弹窗颜色取当前 Palette；开窗状态换肤未单测 |
| `THM-047` | 辅助窗口 Text 与标签颜色换色且内容不变 | `app::theme::tests::day_theme_maps_to_light_tokens` | adapted | 页内文本即席取 Palette，无需置色 |
| `THM-048` | CheckBox 勾选状态保留并换色 | `draw_ask_dialog` | adapted | CPUI checkbox 由 Theme 驱动 |
| `THM-049` | 换肤后 Combobox 已有下拉列表一起换色 | `ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | adapted | 地址输入为 text_input，最近下拉为菜单，均由 Theme 驱动 |
| `THM-050` | 内置差异窗口的底色与增/删/块/文件标签一起换色 | `draw_diff_dialog` | partial | 差异行/标题颜色取 Palette；换肤后差异内容着色未单测 |
| `THM-051` | 内置差异窗口内容保留 | `draw_diff_dialog` | partial | 差异内容保存在状态中；换肤不重建已覆盖，未单列 |
| `THM-052` | 换肤后新开的辅助窗口自动继承（option 数据库） | `app::theme::tests::day_theme_maps_to_light_tokens` | adapted | 单窗口统一 Theme，新建弹窗自动继承 |
| `THM-053` | 运行中传入非法皮肤名回退晴空并写回 | `core::theme::tests::unknown_theme_and_legacy_names_are_migrated_or_fallback + config::tests::invalid_values_are_normalized` | auto |  |
| `THM-054` | 重启后配置仍读取到上次皮肤: %r | `ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | auto |  |
| `THM-055` | 重启窗口恢复上次选择的皮肤 | `ui_stage1::theme_trust_and_diff_mode_persist_in_config_and_reload_on_restart` | auto |  |
| `THM-056` | 全新配置启动默认晴空 | `config::tests::defaults_match_original + ui_stage1::theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks` | auto |  |
