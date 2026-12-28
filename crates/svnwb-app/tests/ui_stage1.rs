//! 阶段 1 无窗口 UI 测试：用 `cpui-test` 驱动真实的 `WorkbenchApp`。

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cpui::Color;
use cpui_test::{Harness, Role, Setup};
use svnwb_app::WorkbenchApp;
use svnwb_app::theme_registry::ThemeRegistry;
use svnwb_config::ConfigStore;

const MERGE: &str = "C 冲突 · 128 · src/merge.rs";
const LOGO: &str = "! 缺失 · 128 · assets/logo.png";
const APP_RS: &str = "M 修改 · 128 · crates/svnwb-app/src/app.rs";
const GUIDE: &str = "M 修改 · 128 · docs/迁移说明.md";
const LIBA: &str = "R 替换 · 127 · vendor/libfoo.a";
const LOCKED: &str = "无改动 · 128 · docs/release-plan.md";
const NOTES: &str = "? 未版本控制 · - · notes.txt";

const SAKURA: &str = r##"{
    "name": "樱雾",
    "bg": "#FBF4F6",
    "panel": "#FFFFFF",
    "primary": "#D6557A",
    "primary_active": "#B94466",
    "accent": "#7C6FD6",
    "text": "#2B1B22",
    "text_dim": "#8A7079",
    "border": "#EAD5DC"
}"##;

fn builtin_app(theme: &str) -> WorkbenchApp {
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    WorkbenchApp::with_registry(Instant::now(), None, registry, theme.to_owned())
}

fn harness(app: WorkbenchApp) -> Harness<WorkbenchApp> {
    let setup = Setup::new().size(1120, 780).theme(app.initial_theme());
    Harness::with(setup, app)
}

fn names(harness: &Harness<WorkbenchApp>) -> Vec<String> {
    harness
        .all(Role::ListItem)
        .into_iter()
        .filter_map(|e| e.name().map(str::to_owned))
        .collect()
}

fn click_row_body(harness: &mut Harness<WorkbenchApp>, name: &str) {
    let center = harness.get(Role::ListItem, name).center();
    harness.click_at(center);
}

fn click_row_checkbox(harness: &mut Harness<WorkbenchApp>, name: &str) {
    let rect = harness.get(Role::ListItem, name).rect();
    harness.click_at((rect.x + 24.0, rect.y + rect.h / 2.0));
}

#[test]
fn list_items_are_exposed_with_status_and_sorted_order() {
    let harness = harness(builtin_app("晴昼"));
    let listed = names(&harness);
    assert_eq!(listed.len(), 10);
    assert_eq!(listed[0], MERGE);
    assert_eq!(listed[1], LOGO);
    assert_eq!(listed[2], APP_RS);
    assert_eq!(listed[7], LOCKED);
    assert_eq!(listed[9], NOTES);
    let locked = harness.get(Role::ListItem, LOCKED);
    assert!(
        locked
            .node
            .description()
            .is_some_and(|text| text.contains("已锁定 · alice：发布前冻结")),
        "锁定行应暴露锁信息: {:?}",
        locked.node.description()
    );
    assert!(!harness.app.change_list().is_empty());
}

#[test]
fn selection_and_checking_stay_independent_through_real_pointer_events() {
    let mut harness = harness(builtin_app("晴昼"));

    click_row_body(&mut harness, APP_RS);
    {
        let state = harness.app.change_list();
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![2]
        );
        assert_eq!(state.checked_count(), 0);
        assert_eq!(state.current(), Some(2));
    }

    harness.hold_shift(true);
    click_row_body(&mut harness, GUIDE);
    harness.hold_shift(false);
    {
        let state = harness.app.change_list();
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![2, 3]
        );
        assert_eq!(state.checked_count(), 0);
        assert_eq!(state.anchor(), Some(2));
    }

    // 点选区内任一勾选框：整个选区同步勾选，选区不变。
    click_row_checkbox(&mut harness, APP_RS);
    {
        let state = harness.app.change_list();
        assert_eq!(
            state.checked_paths(),
            vec!["crates/svnwb-app/src/app.rs", "docs/迁移说明.md"]
        );
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![2, 3]
        );
    }

    // 点选区外的勾选框：只切换它自己，不把该行并入高亮选区。
    click_row_checkbox(&mut harness, MERGE);
    {
        let state = harness.app.change_list();
        assert!(state.is_checked(0));
        assert_eq!(state.checked_count(), 3);
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![2, 3]
        );
    }

    // 空格：选区里全部已勾选 -> 全部取消；选区外已勾选的 MERGE 保留。
    harness.key(cpui::Key::Space);
    {
        let state = harness.app.change_list();
        assert_eq!(state.checked_paths(), vec!["src/merge.rs"]);
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![2, 3]
        );
    }
}

#[test]
fn plain_click_selects_single_row_and_space_toggles_current_checked() {
    let mut harness = harness(builtin_app("晴昼"));
    click_row_body(&mut harness, LIBA);
    {
        let state = harness.app.change_list();
        assert_eq!(state.current(), Some(4));
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![4]
        );
        assert_eq!(state.checked_count(), 0);
    }
    harness.key(cpui::Key::Space);
    assert_eq!(
        harness.app.change_list().checked_paths(),
        vec!["vendor/libfoo.a"]
    );
    assert_eq!(
        harness
            .app
            .change_list()
            .selection()
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![4]
    );
    // 再按一次取消，选区不受影响。
    harness.key(cpui::Key::Space);
    assert_eq!(harness.app.change_list().checked_count(), 0);
}

#[test]
fn theme_switch_is_live_closes_menu_and_preserves_inputs_selection_and_checks() {
    let mut harness = harness(builtin_app("晴昼"));

    // 建立一份可以观察的状态：输入文本、勾选、选区。
    click_row_body(&mut harness, APP_RS);
    click_row_checkbox(&mut harness, GUIDE);
    let input = harness.get(Role::TextInput, "提交说明").center();
    harness.click_at(input);
    harness.type_text("修复主题切换");
    assert_eq!(harness.app.commit_message(), "修复主题切换");

    // 打开主题菜单并选择“夜航”。菜单项是单选命令，选完应关闭菜单。
    harness.click(Role::Button, "主题 · 晴昼");
    assert!(harness.find(Role::MenuItem, "夜航").is_some());
    harness.click(Role::MenuItem, "夜航");
    harness.frame();
    // 主题颜色会淡入到新皮肤，等过渡走完。
    harness.settle();

    assert_eq!(harness.app.theme_name(), "夜航");
    assert!(harness.ctx.theme().is_dark());
    assert_eq!(harness.ctx.theme().background, Color::hex(0x15171c));
    assert!(
        harness.find(Role::MenuItem, "夜航").is_none(),
        "选中主题后菜单应关闭"
    );

    // 状态保持不变：输入文本、勾选、选区。
    assert_eq!(harness.app.commit_message(), "修复主题切换");
    assert_eq!(
        harness
            .get(Role::TextInput, "提交说明")
            .node
            .value()
            .unwrap_or_default(),
        "修复主题切换"
    );
    let state = harness.app.change_list();
    assert_eq!(state.checked_paths(), vec!["docs/迁移说明.md"]);
    assert_eq!(
        state.selection().iter().copied().collect::<Vec<_>>(),
        vec![2]
    );
    assert!(harness.app.status_text().contains("夜航"));

    // 再切回浅色皮肤“宣纸”，验证可以连续多次切换。
    harness.click(Role::Button, "主题 · 夜航");
    harness.advance(Duration::from_millis(120));
    harness.click(Role::MenuItem, "宣纸");
    harness.frame();
    harness.advance(Duration::from_millis(160));
    assert_eq!(harness.app.theme_name(), "宣纸");
    assert!(!harness.ctx.theme().is_dark());
    assert_eq!(harness.app.commit_message(), "修复主题切换");
    assert_eq!(
        harness.app.change_list().checked_paths(),
        vec!["docs/迁移说明.md"]
    );
}

#[test]
fn custom_json_theme_loads_and_switches_without_losing_state() {
    let dir =
        std::env::temp_dir().join(format!("svnwb-app-ui-custom-theme-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("sakura.json"), SAKURA).unwrap();

    let registry = ThemeRegistry::load_from_dir(&dir);
    assert_eq!(registry.custom().len(), 1);
    let app = WorkbenchApp::with_registry(Instant::now(), None, registry, "晴昼".to_owned());
    let mut harness = harness(app);

    click_row_checkbox(&mut harness, LOGO);
    harness.click(Role::Button, "主题 · 晴昼");
    harness.click(Role::MenuItem, "樱雾（自定义）");
    harness.frame();
    harness.settle();

    assert_eq!(harness.app.theme_name(), "樱雾");
    assert_eq!(harness.ctx.theme().accent, Color::hex(0xd6557a));
    assert!(!harness.ctx.theme().is_dark());
    assert_eq!(
        harness.app.change_list().checked_paths(),
        vec!["assets/logo.png"]
    );
    assert!(harness.find(Role::MenuItem, "宣纸").is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn terminal_starts_collapsed_and_toggles_without_blocking() {
    let mut harness = harness(builtin_app("晴昼"));
    assert!(harness.find(Role::Button, "▸ 终端 · 4 行").is_some());
    assert!(
        harness
            .find(Role::Label, "SVNWorkBench 阶段 3 · 工作副本页")
            .is_none(),
        "折叠时终端正文不应出现在界面树里"
    );

    harness.click(Role::Button, "▸ 终端 · 4 行");
    assert!(harness.find(Role::Button, "▾ 终端 · 4 行").is_some());
    assert!(
        harness
            .find(Role::Label, "SVNWorkBench 阶段 3 · 工作副本页")
            .is_some()
    );

    harness.click(Role::Button, "清空显示");
    assert!(harness.find(Role::Button, "▾ 终端 · 0 行").is_some());
    // 清空后终端只剩提示符行，可直接打字。
    assert!(
        harness
            .find(Role::TextInput, "终端提示符行，输入 svn 子命令")
            .is_some()
    );
}

#[test]
fn theme_and_trust_persist_in_config_and_reload_on_restart() {
    let dir = std::env::temp_dir().join(format!(
        "svnwb-app-ui-config-persist-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let legacy = dir.join("legacy.json");
    let config_dir = dir.join("cfg");

    // 第一次启动：配置为空 → 默认晴昼、未信任证书。
    let store = ConfigStore::load_from(&config_dir, &legacy).unwrap();
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    let app = WorkbenchApp::with_config(Instant::now(), None, registry, String::new(), Some(store))
        .with_preview_data();
    let mut harness = harness(app);
    assert_eq!(harness.app.theme_name(), "晴昼");
    assert_eq!(harness.app.toast_text(), None);

    // 切换主题并信任证书。
    harness.click(Role::Button, "主题 · 晴昼");
    harness.click(Role::MenuItem, "宣纸");
    harness.frame();
    harness.settle();
    assert_eq!(harness.app.theme_name(), "宣纸");

    harness.click(Role::CheckBox, "信任自签名证书");
    harness.frame();

    // 右键改动列表行：单一“对比改动”入口，不再有对比方式子菜单。
    let row = harness.get(Role::ListItem, APP_RS).center();
    harness.move_to(row);
    harness.frame();
    harness.secondary_click_at(row);
    harness.advance(Duration::from_millis(140));
    assert!(
        harness.find(Role::MenuItem, "对比改动").is_some(),
        "右键应弹出改动列表菜单"
    );
    assert!(harness.find(Role::MenuItem, "对比方式").is_none());
    assert!(harness.find(Role::MenuItem, "用 meld 对比").is_none());
    assert!(harness.find(Role::MenuItem, "用内置窗口对比").is_none());
    harness.key(cpui::Key::Escape);
    harness.advance(Duration::from_millis(120));

    // 重新从磁盘读取配置。
    let saved = ConfigStore::load_from(&config_dir, &legacy).unwrap();
    assert_eq!(saved.settings().theme, "宣纸");
    assert!(saved.settings().trust_server_cert);

    // 模拟重启：用磁盘配置重建应用。
    let registry2 = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    let app2 =
        WorkbenchApp::with_config(Instant::now(), None, registry2, String::new(), Some(saved))
            .with_preview_data();
    let harness2 = self::harness(app2);
    assert_eq!(harness2.app.theme_name(), "宣纸");
    let trust = harness2.get(Role::CheckBox, "信任自签名证书");
    assert_eq!(trust.node.toggled(), Some(cpui::accesskit::Toggled::True));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn change_list_context_menu_exposes_quick_actions() {
    let mut h = harness(builtin_app("晴昼"));
    // 左侧快速操作区域保留
    for name in ["更新", "添加", "还原", "删除", "锁定", "解锁"] {
        assert!(
            h.find(Role::Button, name).is_some(),
            "缺少左侧快速操作: {name}"
        );
    }

    click_row_checkbox(&mut h, LOGO);
    assert_eq!(h.app.change_list().checked_count(), 1);
    let row = h.get(Role::ListItem, APP_RS).center();
    h.move_to(row);
    h.frame();
    h.secondary_click_at(row);
    h.advance(Duration::from_millis(140));
    for item in ["更新", "添加", "还原", "删除", "锁定", "解锁"] {
        assert!(
            h.find(Role::MenuItem, item).is_some(),
            "右键菜单缺少快速操作: {item}"
        );
    }

    // 右键菜单直接执行快速操作（沿用已勾选条目）
    h.click(Role::MenuItem, "还原");
    h.advance(Duration::from_millis(120));
    assert!(
        h.app
            .toast_text()
            .is_some_and(|t| t.contains("还原") && t.contains("1 项")),
        "toast={:?}",
        h.app.toast_text()
    );

    h.secondary_click_at(row);
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "更新");
    h.advance(Duration::from_millis(120));
    assert!(
        h.app
            .toast_text()
            .is_some_and(|t| t.contains("更新工作副本")),
        "toast={:?}",
        h.app.toast_text()
    );

    // 左侧快速操作仍可正常点击
    h.click(Role::Button, "添加");
    h.advance(Duration::from_millis(120));
    assert!(
        h.app
            .toast_text()
            .is_some_and(|t| t.contains("加入版本控制")),
        "toast={:?}",
        h.app.toast_text()
    );
}

#[test]
fn change_list_context_menu_gates_external_open_by_file_existence() {
    let mut h = harness(builtin_app("晴昼"));

    // 缺失条目：菜单项禁用，避免误打开不存在的路径。
    let row = h.get(Role::ListItem, LOGO).center();
    h.move_to(row);
    h.frame();
    h.secondary_click_at(row);
    h.advance(Duration::from_millis(140));
    let open = h
        .find(Role::MenuItem, "用默认程序打开")
        .expect("右键菜单缺少“用默认程序打开”");
    assert!(open.node.is_disabled(), "缺失文件的打开菜单项应禁用");
    h.key(cpui::Key::Escape);
    h.advance(Duration::from_millis(120));

    // 删除条目同样禁用。
    let deleted = "D 删除 · 128 · legacy/old.cpp";
    let row = h.get(Role::ListItem, deleted).center();
    h.move_to(row);
    h.frame();
    h.secondary_click_at(row);
    h.advance(Duration::from_millis(140));
    let open = h
        .find(Role::MenuItem, "用默认程序打开")
        .expect("右键菜单缺少“用默认程序打开”");
    assert!(open.node.is_disabled(), "已删除文件的打开菜单项应禁用");
    h.key(cpui::Key::Escape);
    h.advance(Duration::from_millis(120));

    // 已修改文件：菜单项可用；预览模式点击给出预览提示而不真正启动进程。
    let row = h.get(Role::ListItem, APP_RS).center();
    h.move_to(row);
    h.frame();
    h.secondary_click_at(row);
    h.advance(Duration::from_millis(140));
    let open = h
        .find(Role::MenuItem, "用默认程序打开")
        .expect("右键菜单缺少“用默认程序打开”");
    assert!(!open.node.is_disabled(), "已修改文件的打开菜单项应可用");
    h.click(Role::MenuItem, "用默认程序打开");
    h.advance(Duration::from_millis(120));
    assert!(
        h.app.toast_text().is_some_and(
            |t| t.contains("用默认程序打开") && t.contains("crates/svnwb-app/src/app.rs")
        ),
        "toast={:?}",
        h.app.toast_text()
    );
}

#[test]
fn commit_dialog_validates_checked_items_and_message_then_opens_and_closes() {
    let mut harness = harness(builtin_app("晴昼"));

    // 没有勾选：提交按钮禁用，不打开对话框。
    assert!(
        harness.get(Role::Button, "提交").node.is_disabled(),
        "未勾选条目时提交按钮应禁用"
    );
    harness.click(Role::Button, "提交");
    assert!(harness.find(Role::Dialog, "确认提交").is_none());

    // 勾选一项但不写说明：仍禁用。
    click_row_checkbox(&mut harness, LOGO);
    harness.frame();
    assert!(
        harness.get(Role::Button, "提交").node.is_disabled(),
        "未填写提交说明时提交按钮应禁用"
    );
    harness.click(Role::Button, "提交");
    assert!(harness.find(Role::Dialog, "确认提交").is_none());

    // 填写说明后按钮可点击并打开确认框。
    let input = harness.get(Role::TextInput, "提交说明").center();
    harness.click_at(input);
    harness.type_text("fix: logo missing");
    harness.frame();
    assert!(
        !harness.get(Role::Button, "提交").node.is_disabled(),
        "满足提交条件后提交按钮应可点击"
    );
    harness.click(Role::Button, "提交");
    harness.frame();
    let commit_dialog = harness.find(Role::Dialog, "确认提交").unwrap();
    assert!(
        commit_dialog.rect().w >= 600.0,
        "确认提交弹窗应加宽，实际 {}",
        commit_dialog.rect().w
    );
    assert!(harness.find(Role::Button, "确认提交（演示）").is_some());

    // 取消后对话框关闭，勾选与说明保留。
    harness.click(Role::Button, "取消");
    harness.frame();
    assert!(harness.find(Role::Dialog, "确认提交").is_none());
    assert_eq!(
        harness.app.change_list().checked_paths(),
        vec!["assets/logo.png"]
    );
    assert_eq!(harness.app.commit_message(), "fix: logo missing");
    assert_eq!(harness.app.status_text(), "已取消提交");
    assert!(
        harness.app.commit_message_history().is_empty(),
        "取消提交不应记录提交说明历史"
    );

    // 再次打开并确认。
    harness.click(Role::Button, "提交");
    harness.frame();
    harness.click(Role::Button, "确认提交（演示）");
    harness.frame();
    assert!(harness.find(Role::Dialog, "确认提交").is_none());
    assert!(
        harness
            .app
            .toast_text()
            .is_some_and(|t| t.contains("已确认提交 1 个条目"))
    );
    assert_eq!(
        harness.app.change_list().checked_paths(),
        vec!["assets/logo.png"]
    );
    assert_eq!(harness.app.commit_message_history(), ["fix: logo missing"]);
}

#[test]
fn commit_message_history_dropdown_dedupes_and_manages_entries() {
    let mut h = harness(builtin_app("晴昼"));
    h.frame();
    assert!(h.app.commit_message_history().is_empty());
    assert!(
        h.find(Role::Button, "历史").is_none(),
        "提交说明旁不应再有独立的历史按钮"
    );
    assert!(
        h.find(Role::MenuItem, "（暂无提交说明历史）").is_none(),
        "未聚焦提交说明输入框时不显示历史列表"
    );

    // 聚焦输入框时直接显示历史列表；空历史显示禁用占位项。
    h.click_at(h.get(Role::TextInput, "提交说明").center());
    h.frame();
    let empty = h
        .find(Role::MenuItem, "（暂无提交说明历史）")
        .expect("空历史时应显示占位项");
    assert!(empty.node.is_disabled());

    // Escape 退出输入框焦点并收起列表。
    h.key(cpui::Key::Escape);
    h.frame();
    assert!(
        h.find(Role::MenuItem, "（暂无提交说明历史）").is_none(),
        "Escape 应退出输入框焦点并收起历史列表"
    );

    // 再次聚焦时列表重新显示。
    h.click_at(h.get(Role::TextInput, "提交说明").center());
    h.frame();
    assert!(h.find(Role::MenuItem, "（暂无提交说明历史）").is_some());

    // 点击别处失去焦点后列表隐藏。
    h.click_at((4.0, 4.0));
    h.frame();
    assert!(
        h.find(Role::MenuItem, "（暂无提交说明历史）").is_none(),
        "输入框失焦后应隐藏历史列表"
    );

    let commit_with = |h: &mut Harness<WorkbenchApp>, message: &str| {
        h.click_at(h.get(Role::TextInput, "提交说明").center());
        h.shortcut(cpui::Shortcut::command('a'));
        h.type_text(message);
        h.click(Role::Button, "提交");
        h.frame();
        h.click(Role::Button, "确认提交（演示）");
        h.frame();
    };

    click_row_checkbox(&mut h, LOGO);
    h.frame();
    commit_with(&mut h, "修复问题");
    assert_eq!(h.app.commit_message_history(), ["修复问题"]);

    commit_with(&mut h, "更新文档");
    assert_eq!(h.app.commit_message_history(), ["更新文档", "修复问题"]);

    // 重复使用旧说明：去重并移到最前。
    commit_with(&mut h, "修复问题");
    assert_eq!(h.app.commit_message_history(), ["修复问题", "更新文档"]);

    // 聚焦输入框即可看到历史列表；输入内容按子串过滤（忽略大小写）。
    h.click_at(h.get(Role::TextInput, "提交说明").center());
    h.shortcut(cpui::Shortcut::command('a'));
    h.type_text("临时内容");
    h.frame();
    assert_eq!(
        h.get(Role::TextInput, "提交说明")
            .node
            .value()
            .unwrap_or_default(),
        "临时内容"
    );
    assert!(h.find(Role::MenuItem, "更新文档").is_none());
    assert!(h.find(Role::MenuItem, "修复问题").is_none());
    assert!(
        h.find(Role::MenuItem, "（没有匹配的提交说明历史）")
            .is_some_and(|item| item.node.is_disabled()),
        "没有匹配项时应显示禁用占位项"
    );

    h.shortcut(cpui::Shortcut::command('a'));
    h.type_text("更新");
    h.frame();
    assert!(h.find(Role::MenuItem, "更新文档").is_some());
    assert!(h.find(Role::MenuItem, "修复问题").is_none());

    // 点击历史项填入输入框，并保持输入框聚焦。
    h.click(Role::MenuItem, "更新文档");
    h.frame();
    assert_eq!(
        h.get(Role::TextInput, "提交说明")
            .node
            .value()
            .unwrap_or_default(),
        "更新文档",
        "选择历史项后应填入提交说明输入框"
    );
    assert_eq!(
        h.focused().and_then(|f| f.name().map(str::to_owned)),
        Some("提交说明".to_owned()),
        "选择历史项后输入框应保持聚焦"
    );

    // 删除单条历史。
    h.click(Role::Button, "删除历史：更新文档");
    h.frame();
    assert_eq!(h.app.commit_message_history(), ["修复问题"]);

    // 清空输入后显示剩余历史。
    h.shortcut(cpui::Shortcut::command('a'));
    h.key(cpui::Key::Backspace);
    h.frame();
    assert!(h.find(Role::MenuItem, "修复问题").is_some());

    // 一键清空历史；仍聚焦时显示空历史占位项。
    h.click(Role::MenuItem, "清空历史记录");
    h.frame();
    assert!(h.app.commit_message_history().is_empty());
    assert!(
        h.get(Role::MenuItem, "（暂无提交说明历史）")
            .node
            .is_disabled()
    );
}

#[test]
fn preview_lock_and_unlock_dialogs_validate_and_report_targets() {
    let mut h = harness(builtin_app("晴昼"));

    // 无勾选时从侧栏“锁定”打开手动路径输入弹窗。
    h.click(Role::Button, "锁定");
    h.advance(Duration::from_millis(120));
    assert_eq!(h.app.workflow_dialog_open(), Some("lock"));
    assert!(h.find(Role::Dialog, "锁定文件").is_some());
    h.click(Role::Button, "确认锁定");
    h.advance(Duration::from_millis(60));
    assert_eq!(h.app.toast_text(), Some("请填写要锁定的文件路径"));
    assert_eq!(h.app.workflow_dialog_open(), Some("lock"));

    h.click_at(h.get(Role::TextInput, "文件路径").center());
    h.type_text("a.txt");
    h.click_at(h.get(Role::TextInput, "锁定说明").center());
    h.type_text("重构中");
    assert!(
        h.find(Role::CheckBox, "强制锁定（--force）：抢占他人已有的锁")
            .is_some()
    );
    h.click(Role::Button, "确认锁定");
    h.advance(Duration::from_millis(120));
    assert_eq!(h.app.workflow_dialog_open(), None);
    assert_eq!(h.app.toast_text(), Some("预览：将锁定 1 个文件"));

    // 右键已锁定行选择“解锁”：只针对该行，并带入弹窗路径。
    let locked = h.get(Role::ListItem, LOCKED).center();
    h.move_to(locked);
    h.frame();
    h.secondary_click_at(locked);
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "解锁");
    h.advance(Duration::from_millis(140));
    assert_eq!(h.app.workflow_dialog_open(), Some("unlock"));
    assert!(h.find(Role::Dialog, "解锁文件").is_some());
    assert!(h.find(Role::Label, "docs/release-plan.md").is_some());
    h.click(Role::Button, "确认解锁");
    h.advance(Duration::from_millis(120));
    assert_eq!(h.app.workflow_dialog_open(), None);
    assert_eq!(h.app.toast_text(), Some("预览：将解锁 1 个文件"));

    // 右键未锁定行选择“锁定”并取消。
    let modified = h.get(Role::ListItem, APP_RS).center();
    h.move_to(modified);
    h.frame();
    h.secondary_click_at(modified);
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "锁定");
    h.advance(Duration::from_millis(140));
    assert_eq!(h.app.workflow_dialog_open(), Some("lock"));
    assert!(h.find(Role::Label, "crates/svnwb-app/src/app.rs").is_some());
    h.click(Role::Button, "取消");
    h.advance(Duration::from_millis(120));
    assert_eq!(h.app.workflow_dialog_open(), None);
    assert_eq!(h.app.status_text(), "已取消锁定");
}
