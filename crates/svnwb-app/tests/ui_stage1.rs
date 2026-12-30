//! 阶段 1 无窗口 UI 测试：用 `cpui-test` 驱动真实的 `WorkbenchApp`。

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cpui::{Color, Key};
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

fn click_theme(harness: &mut Harness<WorkbenchApp>, item: &str) {
    harness.click(Role::Button, "更多操作");
    harness.advance(Duration::from_millis(140));
    harness.click(Role::MenuItem, "主题");
    harness.advance(Duration::from_millis(140));
    harness.click(Role::MenuItem, item);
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
    let input = harness.get(Role::MultilineTextInput, "提交说明").center();
    harness.click_at(input);
    harness.type_text("修复主题切换");
    assert_eq!(harness.app.commit_message(), "修复主题切换");

    // 打开主题菜单并选择“夜航”。菜单项是单选命令，选完应关闭菜单。
    harness.click(Role::Button, "更多操作");
    harness.advance(Duration::from_millis(140));
    harness.click(Role::MenuItem, "主题");
    harness.advance(Duration::from_millis(140));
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
            .get(Role::MultilineTextInput, "提交说明")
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
    click_theme(&mut harness, "宣纸");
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
    click_theme(&mut harness, "樱雾（自定义）");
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
fn terminal_panel_starts_collapsed_and_toggles_without_blocking() {
    let mut harness = harness(builtin_app("晴昼"));
    assert!(harness.find(Role::Button, "▸ 终端 · 4 行").is_some());
    assert!(
        harness
            .find(Role::Label, "SVNWorkBench 终端 · 工作副本页")
            .is_none(),
        "折叠时终端正文不应出现在界面树里"
    );

    harness.click(Role::Button, "▸ 终端 · 4 行");
    assert!(harness.find(Role::Button, "▾ 终端 · 4 行").is_some());
    assert!(
        harness
            .find(Role::Label, "SVNWorkBench 终端 · 工作副本页")
            .is_some()
    );
    assert!(harness.find(Role::TextInput, "SVN 命令输入").is_some());
    assert!(
        harness
            .find(Role::Button, "在系统终端打开当前工作副本")
            .is_some()
    );

    harness.click(Role::Button, "清空终端");
    assert!(harness.find(Role::Button, "▾ 终端 · 0 行").is_some());
    assert!(harness.find(Role::Label, "（暂无终端输出）").is_some());
}

#[test]
fn terminal_maximizes_restores_and_reports_empty_preview_commands() {
    let mut harness = harness(builtin_app("晴昼"));
    harness.click(Role::Button, "▸ 终端 · 4 行");
    assert!(harness.find(Role::Button, "放大终端").is_some());
    assert!(!harness.app.terminal_maximized());
    assert!(harness.find(Role::Label, "本地改动").is_some());

    harness.click(Role::Button, "放大终端");
    assert!(harness.app.terminal_maximized());
    assert!(harness.find(Role::Button, "还原终端").is_some());
    assert!(
        harness.find(Role::Label, "本地改动").is_none(),
        "放大终端时应占满右侧工作区"
    );
    harness.click(Role::Button, "还原终端");
    assert!(!harness.app.terminal_maximized());
    assert!(harness.find(Role::Label, "本地改动").is_some());

    // 空命令不能静默失败：错误写入终端并给出状态栏提示。
    harness.click(Role::TextInput, "SVN 命令输入");
    harness.key(Key::Enter);
    harness.frame();
    assert!(harness.app.log_text().contains("无法执行"));
    assert!(harness.app.log_text().contains("请输入要执行的 SVN 子命令"));
    assert!(
        harness
            .app
            .status_text()
            .contains("请输入要执行的 SVN 子命令")
    );

    // 预览模式输入有效命令也不调用 svn，明确提示。
    harness.click(Role::TextInput, "SVN 命令输入");
    harness.type_text("svn status");
    harness.key(Key::Enter);
    harness.frame();
    assert!(harness.app.log_text().contains("预览模式下不执行 SVN 命令"));
    assert_eq!(harness.app.terminal_input(), "");
    assert!(harness.app.terminal_history().is_empty());

    // 预览模式点击系统终端入口只提示，不启动外部终端。
    harness.click(Role::Button, "在系统终端打开当前工作副本");
    harness.frame();
    assert!(
        harness
            .app
            .log_text()
            .contains("预览模式：在系统终端打开当前工作副本")
    );
}

#[test]
fn terminal_completion_suggests_cycles_and_accepts_with_mouse() {
    use cpui::Shortcut;

    let mut harness = harness(builtin_app("晴昼"));
    harness.shortcut(Shortcut::command('`'));
    harness.frame();

    // 输入前缀即显示候选，Tab 接受并补空格。
    harness.type_text("sta");
    harness.frame();
    assert_eq!(harness.app.terminal_input(), "sta");
    assert!(harness.find(Role::MenuItem, "status").is_some());
    harness.key(Key::Tab);
    harness.frame();
    assert_eq!(harness.app.terminal_input(), "status ");

    // 单候选接受后继续展示该子命令的常用选项。
    assert!(
        harness.find(Role::MenuItem, "--show-updates").is_some(),
        "status 后应提示 --show-updates 等常用选项"
    );
    harness.key(Key::Enter);
    harness.frame();
    assert_eq!(harness.app.terminal_input(), "");
    assert!(harness.app.log_text().contains("预览模式下不执行 SVN 命令"));

    // 多候选时点击某候选，之后 Tab 从该候选继续轮换。
    harness.type_text("co");
    harness.frame();
    assert!(harness.find(Role::MenuItem, "checkout").is_some());
    assert!(harness.find(Role::MenuItem, "commit").is_some());
    assert!(harness.find(Role::MenuItem, "copy").is_some());
    harness.click(Role::MenuItem, "commit");
    harness.frame();
    assert_eq!(harness.app.terminal_input(), "commit ");
    harness.key(Key::Tab);
    harness.frame();
    assert_eq!(harness.app.terminal_input(), "copy ");
    harness.key(Key::Tab);
    harness.frame();
    assert_eq!(harness.app.terminal_input(), "checkout ");

    // 选项取值补全：--depth in → infinity。
    harness.key(Key::Enter);
    harness.frame();
    harness.type_text("commit --depth in");
    harness.frame();
    assert!(harness.find(Role::MenuItem, "infinity").is_some());
    harness.key(Key::Tab);
    harness.frame();
    assert_eq!(harness.app.terminal_input(), "commit --depth infinity ");

    // Esc 关闭候选，继续输入后重新显示。
    harness.key(Key::Enter);
    harness.frame();
    harness.type_text("st");
    harness.frame();
    assert!(harness.find(Role::MenuItem, "status").is_some());
    harness.key(Key::Escape);
    harness.frame();
    assert!(harness.find(Role::MenuItem, "status").is_none());
    assert_eq!(harness.app.terminal_input(), "st");
    harness.type_text("a");
    harness.frame();
    assert!(harness.find(Role::MenuItem, "status").is_some());
}

#[test]
fn terminal_output_supports_drag_selection_and_copy() {
    use cpui::Shortcut;

    let mut harness = harness(builtin_app("晴昼"));
    harness.click(Role::Button, "▸ 终端 · 4 行");
    harness.frame();
    // 输入框此时可持有键盘焦点，拖选终端文本仍应能复制终端选区而不是输入框内容。
    let input = harness.get(Role::TextInput, "SVN 命令输入").center();
    harness.click_at(input);
    harness.type_text("draft");
    harness.frame();

    let first = "SVNWorkBench 终端 · 工作副本页";
    let second = "$ svn --version --quiet   # 命令层已就绪，按需调用系统 svn";
    let first_rect = harness.get(Role::Label, first).rect();
    let second_rect = harness.get(Role::Label, second).rect();
    let from = (first_rect.x + 1.0, first_rect.y + first_rect.h / 2.0);
    let to = (
        second_rect.x + second_rect.w - 1.0,
        second_rect.y + second_rect.h / 2.0,
    );
    harness.press_at(from);
    harness.move_to(to);
    harness.release_at(to);
    let expected = format!("{first}\n{second}");
    let copied = harness.shortcut(Shortcut::command('c'));
    assert_eq!(
        copied.clipboard.as_deref(),
        Some(expected.as_str()),
        "终端输出应支持跨行拖选并复制"
    );

    // 右键菜单同样提供 Copy / Select All，且不依赖输入框焦点。
    harness.advance(Duration::from_millis(30));
    harness.secondary_click_at((first_rect.x + 4.0, first_rect.y + first_rect.h / 2.0));
    harness.advance(Duration::from_millis(30));
    let menu_items: Vec<String> = harness
        .all(Role::MenuItem)
        .iter()
        .filter_map(|element| element.name().map(str::to_owned))
        .collect();
    assert!(
        menu_items.iter().any(|name| name == "Copy")
            && menu_items.iter().any(|name| name == "Select All"),
        "终端选区右键应显示复制/全选菜单，实际：{menu_items:?}"
    );
    let copied_menu = harness.click(Role::MenuItem, "Copy");
    harness.advance(Duration::from_millis(30));
    assert_eq!(
        copied_menu.clipboard.as_deref(),
        Some(expected.as_str()),
        "右键菜单 Copy 应复制终端跨行选区"
    );

    // 双击选词同样基于终端行文本生效。
    harness.advance(Duration::from_millis(700));
    let word_point = (first_rect.x + 6.0, first_rect.y + first_rect.h / 2.0);
    harness.click_at(word_point);
    harness.click_at(word_point);
    let copied_word = harness.shortcut(Shortcut::command('c'));
    assert_eq!(
        copied_word.clipboard.as_deref(),
        Some("SVNWorkBench"),
        "双击终端文本应选中一个词并可复制"
    );

    // 右键菜单全选后可继续用快捷键复制全部终端输出。
    harness.advance(Duration::from_millis(700));
    harness.secondary_click_at((first_rect.x + 4.0, first_rect.y + first_rect.h / 2.0));
    harness.advance(Duration::from_millis(30));
    harness.click(Role::MenuItem, "Select All");
    harness.frame();
    let copied_all = harness.shortcut(Shortcut::command('c'));
    let all_text = copied_all.clipboard.expect("全选复制应写入剪贴板");
    assert!(all_text.contains("SVNWorkBench 终端 · 工作副本页"));
    assert!(all_text.contains("$ svn --version --quiet"));
    assert_eq!(
        all_text.lines().count(),
        4,
        "全选应覆盖全部终端输出，实际：{all_text:?}"
    );
}

#[test]
fn terminal_scrolls_to_bottom_quickly() {
    use cpui::Key;

    let mut harness = harness(builtin_app("晴昼"));
    harness.click(Role::Button, "▸ 终端 · 4 行");
    harness.frame();

    // 滚动到底部图标位于标题栏放大终端图标之后，而不是悬浮在窗口角落。
    let maximize = harness.get(Role::Button, "放大终端").rect();
    let scroll_button = harness.get(Role::Button, "滚动到底部").rect();
    assert!(
        scroll_button.x > maximize.x + maximize.w - 1.0,
        "滚动到底部应紧跟在放大终端图标之后: maximize={maximize:?}, scroll={scroll_button:?}"
    );
    assert!(
        (scroll_button.y + scroll_button.h / 2.0 - (maximize.y + maximize.h / 2.0)).abs() < 2.0,
        "滚动到底部应与放大终端图标处于同一行"
    );

    // 预览模式下每个命令都会追加一行提示，制造可滚动输出。
    for index in 0..18 {
        let input = harness.get(Role::TextInput, "SVN 命令输入").center();
        harness.click_at(input);
        harness.type_text(&format!("status {index}"));
        harness.key(Key::Enter);
        harness.frame();
    }
    let bottom_label = |harness: &Harness<WorkbenchApp>| {
        harness
            .all(Role::Label)
            .into_iter()
            .filter(|element| {
                element.name() == Some("预览模式下不执行 SVN 命令") && element.rect().x < 500.0
            })
            .max_by(|a, b| a.rect().y.total_cmp(&b.rect().y))
            .expect("终端输出行")
            .rect()
    };
    let before = bottom_label(&harness);
    harness.scroll_at(
        (before.x + before.w / 2.0, before.y + before.h / 2.0),
        0.0,
        -220.0,
    );
    harness.frame();
    let scrolled = bottom_label(&harness);
    assert!(
        scrolled.y > before.y,
        "向上滚动后输出应离开底部: before={before:?}, scrolled={scrolled:?}"
    );

    harness.click(Role::Button, "滚动到底部");
    harness.frame();
    harness.frame();
    let restored = bottom_label(&harness);
    assert!(
        (restored.y - before.y).abs() < 1.0,
        "点击滚动到底部后应回到最新输出: before={before:?}, restored={restored:?}"
    );

    // 回到底部后恢复跟随新输出。
    let input = harness.get(Role::TextInput, "SVN 命令输入").center();
    harness.click_at(input);
    harness.type_text("status final");
    harness.key(Key::Enter);
    harness.frame();
    assert!(harness.app.log_text().contains("预览模式下不执行 SVN 命令"));
    let followed = bottom_label(&harness);
    assert!(
        followed.y >= restored.y,
        "回到底部后新输出应继续跟随: restored={restored:?}, followed={followed:?}"
    );
    assert!(harness.find(Role::Button, "滚动到底部").is_some());
}

#[test]
fn terminal_shortcut_focuses_input_and_keeps_layout_in_bounds() {
    use cpui::Shortcut;

    let mut harness = harness(builtin_app("晴昼"));
    harness.shortcut(Shortcut::command('`'));
    harness.frame();
    assert!(harness.app.log_panel_expanded());
    assert!(
        harness
            .find(Role::Button, "在系统终端打开当前工作副本")
            .is_some()
    );
    let input = harness.get(Role::TextInput, "SVN 命令输入").rect();
    assert!(input.h > 0.0 && input.y + input.h <= 780.0, "{input:?}");

    // Ctrl+` 呼出后输入框自动聚焦：无需点击即可直接输入命令。
    harness.type_text("status");
    assert_eq!(harness.app.terminal_input(), "status");
    harness.key(Key::Enter);
    harness.frame();
    assert!(harness.app.log_text().contains("预览模式下不执行 SVN 命令"));
    assert_eq!(harness.app.terminal_input(), "");

    // 放大后标题栏、输出区与输入行都应位于窗口内且输入行不被挤出。
    harness.click(Role::Button, "放大终端");
    harness.frame();
    assert!(harness.app.terminal_maximized());
    let input = harness.get(Role::TextInput, "SVN 命令输入").rect();
    let toggle = harness
        .all(Role::Button)
        .into_iter()
        .find(|e| e.name() == Some("还原终端"))
        .expect("restore button")
        .rect();
    assert!(input.y > toggle.y, "输入行应位于标题栏下方");
    assert!(input.y + input.h <= 780.0, "输入行不应超出窗口: {input:?}");
    assert!(
        input.y + input.h <= 780.0 - 20.0,
        "输入行应位于状态栏上方: {input:?}"
    );

    // 输入框聚焦时按 Ctrl+` 收起，再按一次恢复展开并重新聚焦。
    harness.shortcut(Shortcut::command('`'));
    harness.frame();
    assert!(!harness.app.log_panel_expanded());
    assert!(!harness.app.terminal_maximized());
    harness.shortcut(Shortcut::command('`'));
    harness.frame();
    assert!(harness.app.log_panel_expanded());
    harness.type_text("info");
    assert_eq!(harness.app.terminal_input(), "info");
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
    click_theme(&mut harness, "宣纸");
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
fn commit_message_expands_on_focus_with_motion_and_collapses_on_blur() {
    let app = builtin_app("晴昼");
    let setup = Setup::new()
        .size(1120, 780)
        .motion(true)
        .theme(app.initial_theme());
    let mut h = Harness::with(setup, app);
    let collapsed_rect = h.get(Role::MultilineTextInput, "提交说明").rect();
    let button_before = h.get(Role::Button, "提交").rect();
    let baseline = collapsed_rect.y + collapsed_rect.h;

    // 聚焦后经过一部分过渡时间：高度处于单行与展开之间，不是瞬间跳变。
    h.click_at(h.get(Role::MultilineTextInput, "提交说明").center());
    h.advance(Duration::from_millis(60));
    let mid = h.get(Role::MultilineTextInput, "提交说明").rect();
    assert!(
        mid.h > collapsed_rect.h + 2.0,
        "聚焦后应开始向上展开: collapsed={collapsed_rect:?} mid={mid:?}"
    );
    h.settle();
    let expanded = h.get(Role::MultilineTextInput, "提交说明").rect();
    assert!(
        expanded.h >= collapsed_rect.h + 40.0,
        "聚焦后应展开到约 3 行: collapsed={collapsed_rect:?} expanded={expanded:?}"
    );
    assert!(
        (expanded.y + expanded.h - baseline).abs() <= 1.0,
        "展开时底边保持稳定，挤压上方改动列表: {expanded:?}"
    );
    let button_after = h.get(Role::Button, "提交").rect();
    assert!(
        (button_after.x - button_before.x).abs() <= 1.0
            && (button_after.y - button_before.y).abs() <= 1.0,
        "展开时提交按钮不应移动，避免点击落空: before={button_before:?} after={button_after:?}"
    );

    // 多行输入：回车换行，而不是提交。
    h.type_text("标题");
    h.key(Key::Enter);
    h.type_text("正文");
    h.settle();
    assert_eq!(h.app.commit_message(), "标题\n正文");

    // 失焦后平滑收回到单行，但保留完整多行内容。
    h.click_at((4.0, 4.0));
    h.advance(Duration::from_millis(60));
    let collapsing = h.get(Role::MultilineTextInput, "提交说明").rect();
    assert!(
        collapsing.h < expanded.h - 2.0,
        "失焦后应开始收起: expanded={expanded:?} collapsing={collapsing:?}"
    );
    h.settle();
    let recollapsed = h.get(Role::MultilineTextInput, "提交说明").rect();
    assert!(
        (recollapsed.h - collapsed_rect.h).abs() <= 1.0,
        "失焦后应恢复到单行高度: collapsed={collapsed_rect:?} recollapsed={recollapsed:?}"
    );
    assert_eq!(
        h.app.commit_message(),
        "标题\n正文",
        "失焦收起后不应丢失多行内容"
    );
    assert_eq!(
        h.get(Role::MultilineTextInput, "提交说明")
            .node
            .value()
            .unwrap_or_default(),
        "标题\n正文"
    );
}

#[test]
fn blurred_multiline_commit_message_shows_first_line_only() {
    let collapsed_input_pixels = |lines: &[&str]| {
        let mut h = harness(builtin_app("晴昼"));
        h.click_at(h.get(Role::MultilineTextInput, "提交说明").center());
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                h.key(Key::Enter);
            }
            h.type_text(line);
        }
        h.click_at((4.0, 4.0));
        h.settle();
        let rect = h.get(Role::MultilineTextInput, "提交说明").rect();
        let snapshot = h.snapshot();
        let (x0, y0) = (rect.x.floor() as usize, rect.y.floor() as usize);
        let (x1, y1) = (
            (rect.x + rect.w).ceil() as usize,
            (rect.y + rect.h).ceil() as usize,
        );
        let mut pixels = Vec::new();
        for y in y0..y1.min(snapshot.height as usize) {
            for x in x0..x1.min(snapshot.width as usize) {
                pixels.push(snapshot.pixels[y * snapshot.width as usize + x]);
            }
        }
        (rect, pixels)
    };

    let (first_rect, first_pixels) = collapsed_input_pixels(&["标题"]);
    let (full_rect, full_pixels) =
        collapsed_input_pixels(&["标题", "正文第一行", "正文第二行", "正文第三行"]);
    assert!(
        (full_rect.h - first_rect.h).abs() <= 1.0,
        "失焦后多行内容仍应只占单行高度: first={first_rect:?} full={full_rect:?}"
    );
    assert_eq!(
        full_pixels.len(),
        first_pixels.len(),
        "两个输入框裁剪区域尺寸应一致"
    );
    assert!(
        full_pixels == first_pixels,
        "失焦单行应显示第一行，而不是停留在滚动后的后续行"
    );
}

#[test]
fn commit_message_history_selection_keeps_entire_multiline_message() {
    let mut h = harness(builtin_app("晴昼"));
    click_row_checkbox(&mut h, LOGO);
    h.frame();
    h.click_at(h.get(Role::MultilineTextInput, "提交说明").center());
    h.type_text("标题");
    h.key(Key::Enter);
    h.type_text("正文");
    h.click(Role::Button, "提交");
    h.frame();
    h.click(Role::Button, "确认提交（演示）");
    h.frame();
    assert_eq!(h.app.commit_message_history(), ["标题\n正文"]);

    // 清空输入后从历史中选择多行条目，应完整填入并保持展开/聚焦。
    h.click_at(h.get(Role::MultilineTextInput, "提交说明").center());
    h.shortcut(cpui::Shortcut::command('a'));
    h.key(Key::Backspace);
    h.frame();
    h.click(Role::MenuItem, "标题\n正文");
    h.settle();
    assert_eq!(h.app.commit_message(), "标题\n正文");
    assert_eq!(
        h.get(Role::MultilineTextInput, "提交说明")
            .node
            .value()
            .unwrap_or_default(),
        "标题\n正文",
        "从历史选择多行内容后不应丢内容"
    );
    assert_eq!(
        h.focused().and_then(|f| f.name().map(str::to_owned)),
        Some("提交说明".to_owned()),
        "选择历史项后输入框应保持聚焦"
    );
    let expanded = h.get(Role::MultilineTextInput, "提交说明").rect();
    assert!(
        expanded.h >= 70.0,
        "多行历史填入后输入框应保持展开: {expanded:?}"
    );
}

#[test]
fn ctrl_enter_submits_multiline_commit_message_without_extra_newline() {
    let mut h = harness(builtin_app("晴昼"));
    click_row_checkbox(&mut h, LOGO);
    h.frame();
    h.click_at(h.get(Role::MultilineTextInput, "提交说明").center());
    h.type_text("标题");
    h.key(Key::Enter);
    h.type_text("正文");
    assert_eq!(h.app.commit_message(), "标题\n正文");

    h.shortcut(cpui::Shortcut::command(Key::Enter));
    assert!(
        h.find(Role::Dialog, "确认提交").is_some(),
        "Ctrl+Enter 应触发提交确认"
    );
    assert_eq!(
        h.app.commit_message(),
        "标题\n正文",
        "Ctrl+Enter 不应向多行提交说明追加换行"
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
    let input = harness.get(Role::MultilineTextInput, "提交说明").center();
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
    h.click_at(h.get(Role::MultilineTextInput, "提交说明").center());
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
    h.click_at(h.get(Role::MultilineTextInput, "提交说明").center());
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
        h.click_at(h.get(Role::MultilineTextInput, "提交说明").center());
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
    h.click_at(h.get(Role::MultilineTextInput, "提交说明").center());
    h.shortcut(cpui::Shortcut::command('a'));
    h.type_text("临时内容");
    h.frame();
    assert_eq!(
        h.get(Role::MultilineTextInput, "提交说明")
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
        h.get(Role::MultilineTextInput, "提交说明")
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
