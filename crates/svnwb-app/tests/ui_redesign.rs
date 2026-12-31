//! 重构后的界面：侧栏导航、图标、命令面板与工作流弹窗（无窗口 UI）。

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cpui::Color;
use cpui_test::{Harness, Role, Setup};
use svnwb_app::WorkbenchApp;
use svnwb_app::theme_registry::ThemeRegistry;
use svnwb_config::ConfigStore;

fn preview_app(wc: Option<String>) -> WorkbenchApp {
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    WorkbenchApp::with_registry(Instant::now(), wc, registry, String::new())
}

fn harness(app: WorkbenchApp) -> Harness<WorkbenchApp> {
    let setup = Setup::new().size(1120, 780).theme(app.initial_theme());
    Harness::with(setup, app)
}

fn settle_ms(harness: &mut Harness<WorkbenchApp>, ms: u64) {
    harness.advance(Duration::from_millis(ms));
}

#[test]
fn shell_exposes_sidebar_icons_and_theme_tokens() {
    let mut h = harness(preview_app(None));
    h.frame();
    // 晴昼 CPUI 主题令牌
    let theme = h.ctx.theme();
    assert_eq!(theme.background, Color::hex(0xe9ebef));
    assert_eq!(theme.surface, Color::hex(0xffffff));
    assert_eq!(theme.accent, Color::hex(0x2b66d2));
    assert_eq!(theme.radius_lg, 12.0);
    assert!(h.app.initial_theme().motion > 0.0);
    // 字体整体放大：正文 15px、小号 13px，避免小字号发虚。
    assert!(theme.font_size >= 15.0, "body font {}", theme.font_size);
    assert!(
        theme.font_size_sm >= 13.0,
        "small font {}",
        theme.font_size_sm
    );
    assert!(
        theme.control_height >= 32.0,
        "control height {}",
        theme.control_height
    );

    for name in [
        "工作副本",
        "仓库浏览",
        "显示日志",
        "更新",
        "添加",
        "还原",
        "删除",
        "命令面板",
        "更多操作",
        "尚未设置工作副本",
    ] {
        assert!(
            h.find(Role::Button, name).is_some(),
            "缺少侧栏/顶栏入口: {name}"
        );
    }
    for name in ["刷新", "账号管理", "主题 · 晴昼"] {
        assert!(
            h.find(Role::Button, name).is_none(),
            "顶栏不应常驻低频率入口: {name}"
        );
    }
    assert!(
        h.find(Role::Button, "工作副本设置").is_none(),
        "左上角不再保留独立的工作副本设置小图标"
    );
    // 主窗口无系统边框：顶栏自带拖拽区域以及最小化、最大化/还原、关闭按钮。
    assert!(
        !svnwb_app::app::options(h.app.initial_theme()).decorations,
        "主窗口应关闭系统标题栏和边框"
    );
    for name in ["最小化", "最大化", "关闭"] {
        assert!(
            h.find(Role::Button, name).is_some(),
            "缺少自绘窗口按钮: {name}"
        );
    }
    assert!(h.find(Role::CheckBox, "信任自签名证书").is_some());
    assert!(h.find(Role::Button, "提交").is_some());
    assert!(h.find(Role::MultilineTextInput, "提交说明").is_some());
    assert!(h.find(Role::Button, "日志文件").is_none());
    assert!(h.find(Role::Button, "快速勾选").is_some());
}

#[test]
fn commit_composer_aligns_input_and_button_on_same_line() {
    let mut h = harness(preview_app(None));
    h.frame();
    let input = h.get(Role::MultilineTextInput, "提交说明").rect();
    let button = h.get(Role::Button, "提交").rect();
    let input_center_y = input.y + input.h / 2.0;
    let button_center_y = button.y + button.h / 2.0;
    assert!(
        (input_center_y - button_center_y).abs() <= 1.0,
        "提交说明输入框和提交按钮应在同一水平线: input={input:?} button={button:?}"
    );
}

#[test]
fn command_palette_filters_and_opens_workspace_settings() {
    let mut h = harness(preview_app(None));
    h.frame();
    h.click(Role::Button, "命令面板");
    settle_ms(&mut h, 160);
    assert!(h.app.command_palette_open());
    let palette = h.find(Role::Dialog, "命令面板").unwrap();
    assert!(
        palette.rect().w >= 620.0,
        "命令面板应加宽，实际 {}",
        palette.rect().w
    );
    let input = h.get(Role::TextInput, "搜索命令").center();
    h.click_at(input);
    h.type_text("工作副本");
    settle_ms(&mut h, 80);
    assert!(h.find(Role::Label, "工作副本与仓库设置…").is_some());
    let row = h.get(Role::Label, "工作副本与仓库设置…").center();
    h.click_at(row);
    settle_ms(&mut h, 160);
    assert!(!h.app.command_palette_open());
    assert_eq!(h.app.workflow_dialog_open(), Some("workspace"));
    let workspace = h.find(Role::Dialog, "工作副本与仓库").unwrap();
    assert!(
        workspace.rect().w >= 600.0,
        "工作副本弹窗应加宽，实际 {}",
        workspace.rect().w
    );
    assert!(h.find(Role::TextInput, "工作副本").is_some());
    assert!(h.find(Role::TextInput, "SVN 地址").is_some());

    // 不存在的目录：保持弹窗并给出警告
    let f = h.get(Role::TextInput, "工作副本").center();
    h.click_at(f);
    h.type_text("/definitely/not/here/svnwb");
    h.click(Role::Button, "保存并刷新");
    h.frame();
    assert_eq!(h.app.workflow_dialog_open(), Some("workspace"));
    assert_eq!(
        h.app.toast_text(),
        Some("工作副本目录不存在: /definitely/not/here/svnwb")
    );
    h.click(Role::Button, "取消");
    settle_ms(&mut h, 120);
    assert_eq!(h.app.workflow_dialog_open(), None);
}

#[test]
fn overflow_menu_and_command_palette_open_workflow_dialogs_in_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let mut h = harness(preview_app(Some(tmp.path().display().to_string())));
    h.frame();

    // 顶栏“更多操作”菜单
    h.click(Role::Button, "更多操作");
    settle_ms(&mut h, 160);
    for item in [
        "刷新",
        "主题",
        "账号管理…",
        "更新到版本…",
        "切换 / 重定位…",
        "创建分支 / 标签…",
        "清理工作副本…",
        "解决冲突…",
        "工作副本与仓库设置…",
    ] {
        assert!(h.find(Role::MenuItem, item).is_some(), "缺少菜单项: {item}");
    }
    assert!(h.find(Role::MenuItem, "日志文件位置").is_none());
    h.click(Role::MenuItem, "更新到版本…");
    settle_ms(&mut h, 160);
    assert_eq!(h.app.workflow_dialog_open(), Some("update_to_rev"));
    let update = h.find(Role::Dialog, "更新到版本").unwrap();
    assert!(
        update.rect().w >= 540.0,
        "更新到版本弹窗应加宽，实际 {}",
        update.rect().w
    );
    h.click(Role::Button, "取消");
    settle_ms(&mut h, 120);
    assert_eq!(h.app.workflow_dialog_open(), None);

    // 命令面板打开“清理工作副本”
    h.click(Role::Button, "命令面板");
    settle_ms(&mut h, 160);
    let input = h.get(Role::TextInput, "搜索命令").center();
    h.click_at(input);
    h.type_text("清理");
    settle_ms(&mut h, 60);
    let row = h.get(Role::Label, "清理工作副本…").center();
    h.click_at(row);
    settle_ms(&mut h, 160);
    assert_eq!(h.app.workflow_dialog_open(), Some("cleanup"));
    let cleanup = h.find(Role::Dialog, "清理工作副本").unwrap();
    assert!(
        cleanup.rect().w >= 540.0,
        "清理弹窗应加宽，实际 {}",
        cleanup.rect().w
    );
    assert!(
        h.find(Role::CheckBox, "同时压缩原始副本（--vacuum-pristines）")
            .is_some()
    );
    h.click(Role::Button, "取消");
    settle_ms(&mut h, 120);

    // 切换 / 重定位弹窗：切换模式与重定位模式字段
    h.click(Role::Button, "更多操作");
    settle_ms(&mut h, 160);
    h.click(Role::MenuItem, "切换 / 重定位…");
    settle_ms(&mut h, 160);
    assert_eq!(h.app.workflow_dialog_open(), Some("wc_change"));
    let wc_change = h.find(Role::Dialog, "切换 / 重定位工作副本").unwrap();
    assert!(
        wc_change.rect().w >= 620.0,
        "切换/重定位弹窗应加宽，实际 {}",
        wc_change.rect().w
    );
    assert!(h.find(Role::TextInput, "目标地址").is_some());
    assert!(h.find(Role::Button, "执行切换").is_some());
    h.click(Role::Button, "取消");
    settle_ms(&mut h, 120);

    assert_eq!(h.app.workflow_dialog_open(), None);
}

#[test]
fn about_dialog_shows_software_info_and_license_pages() {
    let mut h = harness(preview_app(None));
    h.frame();

    let menu_label = format!("关于 SVNWorkBench v{}…", env!("CARGO_PKG_VERSION"));
    h.click(Role::Button, "更多操作");
    settle_ms(&mut h, 160);
    assert!(h.find(Role::MenuItem, menu_label.as_str()).is_some());
    h.click(Role::MenuItem, menu_label.as_str());
    settle_ms(&mut h, 160);

    assert_eq!(h.app.workflow_dialog_open(), Some("about"));
    assert!(h.find(Role::Dialog, "关于 SVNWorkBench").is_some());
    assert!(
        h.find(
            Role::Label,
            format!("版本 v{} · MIT License 开源", env!("CARGO_PKG_VERSION")).as_str()
        )
        .is_some()
    );
    assert!(
        h.find(Role::Label, "https://github.com/JustForH/SVNWorkBench-Rust")
            .is_some()
    );
    assert!(
        h.find(Role::Label, "https://gitee.com/JustFor_H/SVNWorkBench-Rust")
            .is_some()
    );
    assert!(
        h.find(
            Role::Label,
            "https://github.com/JustForH/SVNWorkBench-Rust/issues"
        )
        .is_some()
    );
    assert!(h.find(Role::CheckBox, "自动检查更新").is_some());
    assert!(h.find(Role::Label, "尚未检查更新").is_some());
    for button in [
        "检查更新",
        "查看 GitHub Releases",
        "打开 GitHub",
        "复制 GitHub",
        "打开 Gitee",
        "复制 Gitee",
        "提交反馈",
        "复制反馈链接",
        "查看 MIT 许可证",
        "查看第三方声明",
        "完成",
    ] {
        let element = h.find(Role::Button, button);
        assert!(element.is_some(), "关于弹窗缺少按钮: {button}");
        let rect = element.unwrap().rect();
        assert!(
            rect.y >= 0.0 && rect.y + rect.h <= 780.0,
            "关于弹窗按钮超出窗口: {button} {rect:?}"
        );
    }

    // 复制链接后给出提示，链接内容写入剪贴板。
    h.click(Role::Button, "复制 GitHub");
    settle_ms(&mut h, 80);
    assert_eq!(h.app.toast_text(), Some("已复制 GitHub 仓库链接"));

    // MIT 许可证全文页
    h.click(Role::Button, "查看 MIT 许可证");
    settle_ms(&mut h, 120);
    assert!(h.find(Role::Button, "返回软件信息").is_some());
    assert!(
        h.all(Role::Label)
            .iter()
            .filter_map(|label| label.name())
            .any(|text| text.contains("Permission is hereby granted")),
        "许可证页未显示 MIT License 正文"
    );
    h.click(Role::Button, "返回软件信息");
    settle_ms(&mut h, 120);
    assert!(h.find(Role::Button, "查看 MIT 许可证").is_some());

    // 第三方声明页
    h.click(Role::Button, "查看第三方声明");
    settle_ms(&mut h, 120);
    assert!(
        h.all(Role::Label)
            .iter()
            .filter_map(|label| label.name())
            .any(|text| text.contains("Apache Subversion")),
        "声明页未显示 Apache Subversion 相关说明"
    );
    h.click(Role::Button, "完成");
    settle_ms(&mut h, 160);
    assert_ne!(h.app.workflow_dialog_open(), Some("about"));
    assert_eq!(h.app.workflow_dialog_open(), None);

    // 命令面板同样可以打开软件信息。
    h.click(Role::Button, "命令面板");
    settle_ms(&mut h, 160);
    h.click_at(h.get(Role::TextInput, "搜索命令").center());
    h.type_text("关于");
    settle_ms(&mut h, 80);
    let row = h.get(Role::Label, "关于 SVNWorkBench…").center();
    h.click_at(row);
    settle_ms(&mut h, 160);
    assert_eq!(h.app.workflow_dialog_open(), Some("about"));
    assert!(h.find(Role::Dialog, "关于 SVNWorkBench").is_some());
}

#[test]
fn dark_theme_switches_tokens() {
    let mut h = harness(preview_app(None));
    h.frame();
    h.click(Role::Button, "更多操作");
    settle_ms(&mut h, 160);
    h.click(Role::MenuItem, "主题");
    settle_ms(&mut h, 140);
    h.click(Role::MenuItem, "夜航");
    h.settle();
    assert_eq!(h.app.theme_name(), "夜航");
    let theme = h.ctx.theme();
    assert!(theme.is_dark());
    assert_eq!(theme.background, Color::hex(0x15171c));
    assert_eq!(theme.surface, Color::hex(0x23272e));
    assert_eq!(theme.accent, Color::hex(0x3d6fc4));
}

#[test]
fn file_icons_are_used_and_testable() {
    // 确保示例中的多类型文件不会让界面缺少图标映射
    let names = ["a.rs", "b.png", "c.tar.gz", "d.md", "e.json", "f.txt"];
    for name in names {
        let _ = svnwb_app::icons::file_icon(name, false);
    }
    assert_eq!(
        svnwb_app::icons::file_icon("folder", true),
        cpui::IconName::Folder
    );
}

#[test]
fn quick_check_menu_bulk_and_by_status_actions() {
    let mut h = harness(preview_app(None));
    h.frame();
    // 全部勾选
    h.click(Role::Button, "快速勾选");
    settle_ms(&mut h, 160);
    assert!(h.find(Role::MenuItem, "全部勾选").is_some());
    assert!(h.find(Role::MenuItem, "反选").is_some());
    assert!(h.find(Role::MenuItem, "按状态勾选").is_some());
    h.click(Role::MenuItem, "全部勾选");
    settle_ms(&mut h, 60);
    assert_eq!(
        h.app.change_list().checked_count(),
        h.app.change_list().len()
    );

    // 全部取消
    h.click(Role::Button, "快速勾选");
    settle_ms(&mut h, 160);
    h.click(Role::MenuItem, "全部取消");
    settle_ms(&mut h, 60);
    assert_eq!(h.app.change_list().checked_count(), 0);

    // 按状态勾选：未版本控制
    let unversioned_label = format!(
        "勾选未版本控制（{} 项）",
        h.app
            .change_list()
            .items()
            .iter()
            .filter(|item| item.status == svnwb_core::status::ItemStatus::Unversioned)
            .count()
    );
    h.click(Role::Button, "快速勾选");
    settle_ms(&mut h, 160);
    h.click(Role::MenuItem, unversioned_label.as_str());
    settle_ms(&mut h, 60);
    let checked = h.app.change_list().checked_paths();
    assert!(!checked.is_empty());
    assert!(
        checked.iter().all(|path| *path == "notes.txt"),
        "{checked:?}"
    );

    // 按状态勾选：修改（替换上一次勾选）
    let modified_label = format!(
        "勾选修改（{} 项）",
        h.app
            .change_list()
            .items()
            .iter()
            .filter(|item| item.status == svnwb_core::status::ItemStatus::Modified)
            .count()
    );
    h.click(Role::Button, "快速勾选");
    settle_ms(&mut h, 160);
    h.click(Role::MenuItem, modified_label.as_str());
    settle_ms(&mut h, 60);
    let checked = h.app.change_list().checked_paths();
    assert!(
        checked.iter().all(|path| *path != "notes.txt"),
        "{checked:?}"
    );
    assert_eq!(
        checked.len(),
        h.app
            .change_list()
            .items()
            .iter()
            .filter(|item| item.status == svnwb_core::status::ItemStatus::Modified)
            .count()
    );

    // 反选
    let total = h.app.change_list().len();
    let before = h.app.change_list().checked_count();
    h.click(Role::Button, "快速勾选");
    settle_ms(&mut h, 160);
    h.click(Role::MenuItem, "反选");
    settle_ms(&mut h, 60);
    assert_eq!(h.app.change_list().checked_count(), total - before);
}

#[test]
fn command_palette_opens_lock_and_unlock_dialogs() {
    let mut h = harness(preview_app(None));
    h.frame();

    for (query, label, key, title, confirm) in [
        ("锁定", "锁定所选文件…", "lock", "锁定文件", "确认锁定"),
        ("解锁", "解锁所选文件…", "unlock", "解锁文件", "确认解锁"),
    ] {
        h.click(Role::Button, "命令面板");
        settle_ms(&mut h, 160);
        assert!(h.find(Role::Dialog, "命令面板").is_some());
        h.click_at(h.get(Role::TextInput, "搜索命令").center());
        h.type_text(query);
        settle_ms(&mut h, 80);
        let row = h.get(Role::Label, label).center();
        h.click_at(row);
        settle_ms(&mut h, 160);
        assert_eq!(h.app.workflow_dialog_open(), Some(key));
        assert!(h.find(Role::Dialog, title).is_some(), "缺少弹窗: {title}");
        assert!(h.find(Role::Button, confirm).is_some());
        h.click(Role::Button, "取消");
        settle_ms(&mut h, 120);
        assert_eq!(h.app.workflow_dialog_open(), None);
    }
}

#[test]
fn old_recent_wc_paths_config_migrates_into_sidebar_with_alias_management() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().join("cfg");
    let legacy = tmp.path().join("legacy.json");
    fs::create_dir_all(&cfg).unwrap();
    fs::write(
        cfg.join("_settings.json"),
        r#"{"recent_wc_paths":["/tmp/wc-main","/tmp/wc-test"],"migrated":true}"#,
    )
    .unwrap();
    let store = ConfigStore::load_from(&cfg, &legacy).unwrap();
    assert_eq!(
        store
            .settings()
            .wc_entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        vec!["/tmp/wc-main", "/tmp/wc-test"]
    );
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    let app = WorkbenchApp::with_config(Instant::now(), None, registry, String::new(), Some(store))
        .with_preview_data();
    let mut h = harness(app);
    h.frame();
    // 旧配置仅含 recent_wc_paths：侧栏下拉选择器显示当前（未设置），展开后按默认文件夹名显示两条记录。
    assert_eq!(h.app.wc_entries().len(), 2);
    assert!(h.find(Role::Button, "尚未设置工作副本").is_some());
    h.click(Role::Button, "尚未设置工作副本");
    settle_ms(&mut h, 140);
    assert!(h.find(Role::MenuItem, "选择其他本地目录…").is_some());
    assert!(h.find(Role::MenuItem, "工作副本与仓库设置…").is_some());
    assert!(h.find(Role::MenuItem, "wc-main").is_some());
    assert!(h.find(Role::MenuItem, "wc-test").is_some());

    // 通过下拉菜单「管理工作副本」改别名并落盘，重启（重新加载配置）后保留路径、别名与顺序。
    h.click(Role::MenuItem, "管理工作副本");
    settle_ms(&mut h, 140);
    h.click(Role::MenuItem, "管理「wc-test」");
    settle_ms(&mut h, 140);
    h.click(Role::MenuItem, "修改别名");
    settle_ms(&mut h, 140);
    let input = h.get(Role::TextInput, "工作副本别名").center();
    h.click_at(input);
    h.type_text("测试环境");
    settle_ms(&mut h, 80);
    h.click(Role::Button, "保存");
    settle_ms(&mut h, 140);
    h.click(Role::Button, "尚未设置工作副本");
    settle_ms(&mut h, 140);
    assert!(h.find(Role::MenuItem, "测试环境").is_some());

    let saved = ConfigStore::load_from(&cfg, &legacy).unwrap();
    let entries = &saved.settings().wc_entries;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].path, "/tmp/wc-main");
    assert_eq!(entries[0].alias, "");
    assert_eq!(entries[1].path, "/tmp/wc-test");
    assert_eq!(entries[1].alias, "测试环境");
    assert_eq!(
        saved.settings().recent_wc_paths,
        vec!["/tmp/wc-main", "/tmp/wc-test"]
    );

    // 置顶后重启：置顶项始终排最前。
    h.click(Role::MenuItem, "管理工作副本");
    settle_ms(&mut h, 140);
    h.click(Role::MenuItem, "管理「测试环境」");
    settle_ms(&mut h, 140);
    h.click(Role::MenuItem, "置顶");
    settle_ms(&mut h, 140);
    let saved = ConfigStore::load_from(&cfg, &legacy).unwrap();
    assert!(saved.settings().wc_entries[0].pinned);
    assert_eq!(saved.settings().wc_entries[0].path, "/tmp/wc-test");
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    let app = WorkbenchApp::with_config(Instant::now(), None, registry, String::new(), Some(saved))
        .with_preview_data();
    let mut h = harness(app);
    h.frame();
    h.click(Role::Button, "尚未设置工作副本");
    settle_ms(&mut h, 140);
    let pinned_rect = h.get(Role::MenuItem, "测试环境").rect();
    let other_rect = h.get(Role::MenuItem, "wc-main").rect();
    assert!(pinned_rect.y < other_rect.y);
}

#[test]
fn sidebar_collapses_to_icon_rail_with_tooltips_and_persists() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().join("cfg");
    let legacy = tmp.path().join("legacy.json");
    let store = ConfigStore::load_from(&cfg, &legacy).unwrap();
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    let app = WorkbenchApp::with_config(Instant::now(), None, registry, String::new(), Some(store))
        .with_preview_data();
    let mut h = harness(app);
    h.frame();

    assert!(h.find(Role::Button, "折叠侧栏").is_some());
    let expanded_item = h.get(Role::Button, "工作副本").rect();
    let expanded_selector = h.get(Role::Button, "尚未设置工作副本").rect();
    assert!(
        expanded_item.w > 150.0,
        "展开态导航项应铺满侧栏: {expanded_item:?}"
    );
    assert!(expanded_selector.w > 150.0);
    assert!(h.find(Role::Label, "导航").is_some());
    assert!(h.find(Role::Label, "快速操作").is_some());
    assert!(h.find(Role::Label, "极简主题 · 简洁工作台").is_some());
    assert!(h.find(Role::CheckBox, "信任自签名证书").is_some());

    h.click(Role::Button, "折叠侧栏");
    h.frame();
    assert!(h.find(Role::Button, "展开侧栏").is_some());
    assert!(h.find(Role::Button, "折叠侧栏").is_none());
    let collapsed_item = h.get(Role::Button, "工作副本").rect();
    let collapsed_selector = h.get(Role::Button, "尚未设置工作副本").rect();
    assert!(
        collapsed_item.w <= 60.0 && collapsed_selector.w <= 60.0,
        "折叠后应为窄图标栏：item={collapsed_item:?} selector={collapsed_selector:?}"
    );
    // 图标模式下隐藏文字/分区标题/页脚与常规复选框，保留可访问名称与图标按钮。
    assert!(h.find(Role::Label, "导航").is_none());
    assert!(h.find(Role::Label, "快速操作").is_none());
    assert!(h.find(Role::Label, "极简主题 · 简洁工作台").is_none());
    assert!(h.find(Role::CheckBox, "信任自签名证书").is_none());
    assert!(h.find(Role::Button, "信任自签名证书").is_some());
    for name in [
        "工作副本",
        "仓库浏览",
        "显示日志",
        "更新",
        "添加",
        "还原",
        "删除",
        "锁定",
        "解锁",
    ] {
        let item = h
            .find(Role::Button, name)
            .unwrap_or_else(|| panic!("折叠后缺少图标按钮: {name}"))
            .rect();
        assert!(item.w <= 60.0, "图标按钮 {name} 应占满窄栏宽度: {item:?}");
    }
    let saved = ConfigStore::load_from(&cfg, &legacy).unwrap();
    assert!(saved.settings().sidebar_collapsed);

    // 重启后保持折叠；悬停图标模式项显示名称提示。
    drop(h);
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    let app2 =
        WorkbenchApp::with_config(Instant::now(), None, registry, String::new(), Some(saved))
            .with_preview_data();
    let mut h2 = harness(app2);
    h2.frame();
    assert!(h2.find(Role::Button, "展开侧栏").is_some());
    let collapsed_restart = h2.get(Role::Button, "仓库浏览").rect();
    assert!(collapsed_restart.w <= 60.0);
    let point = h2.get(Role::Button, "仓库浏览").center();
    h2.move_to(point);
    h2.advance(Duration::from_millis(160));
    assert!(
        h2.find(Role::Label, "仓库浏览").is_some(),
        "折叠态图标悬停应显示名称 tooltip"
    );

    // 底部按钮一键盘展开并持久化。
    h2.click(Role::Button, "展开侧栏");
    h2.frame();
    assert!(h2.find(Role::Button, "折叠侧栏").is_some());
    assert!(h2.get(Role::Button, "工作副本").rect().w > 150.0);
    assert!(h2.find(Role::CheckBox, "信任自签名证书").is_some());
    let saved = ConfigStore::load_from(&cfg, &legacy).unwrap();
    assert!(!saved.settings().sidebar_collapsed);
}
