//! 阶段 3 真实工作副本页集成测试：真实 `svn`/`svnadmin` + Hub + 无窗口 CPUI 交互。

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

mod support;

use cpui_test::Role;
use support::Harness;
use svnwb_app::WorkbenchApp;
use svnwb_app::theme_registry::ThemeRegistry;
use svnwb_config::{BROWSER_TREE_MAX_WIDTH, BROWSER_TREE_MIN_WIDTH, ConfigStore};
use svnwb_svn::{Hub, HubOptions};

fn have_tool(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

fn run_svn(cwd: &Path, args: &[&str]) {
    let out = Command::new("svn")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run svn");
    assert!(
        out.status.success(),
        "svn {:?} failed: {}\n{}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn setup_repo(tmp: &Path) -> (PathBuf, String) {
    let repo = tmp.join("repo");
    let status = Command::new("svnadmin")
        .args(["create", repo.to_str().unwrap()])
        .status()
        .expect("svnadmin create");
    assert!(status.success());
    let url = format!("file://{}", repo.display());
    let wc = tmp.join("wc");
    let out = Command::new("svn")
        .args(["checkout", &url, wc.to_str().unwrap()])
        .output()
        .expect("svn checkout");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::write(wc.join("a.txt"), "line1\n").unwrap();
    fs::create_dir(wc.join("sub")).unwrap();
    fs::write(wc.join("sub/b.txt"), "b\n").unwrap();
    run_svn(&wc, &["add", "a.txt", "sub"]);
    run_svn(&wc, &["commit", "-m", "init"]);
    (wc, url)
}

fn build_app(tmp: &Path, wc: Option<&Path>, hub: Hub) -> WorkbenchApp {
    let config_dir = tmp.join("cfg");
    let legacy = tmp.join("legacy.json");
    let store = ConfigStore::load_from(&config_dir, &legacy).expect("config store");
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    WorkbenchApp::with_config(
        Instant::now(),
        wc.map(|p| p.display().to_string()),
        registry,
        String::new(),
        Some(store),
    )
    .with_hub(hub)
}

fn hub_for(_tmp: &Path, svn_bin: &str) -> Hub {
    Hub::new(HubOptions {
        trust_server_cert: false,
        svn_bin: svn_bin.to_owned(),
    })
}

fn make_harness(app: WorkbenchApp) -> Harness<WorkbenchApp> {
    Harness::with_size_theme(1120.0, 780.0, app.initial_theme(), app)
}

fn click_more_menu_item(harness: &mut Harness<WorkbenchApp>, item: &str) {
    harness.click(Role::Button, "更多操作");
    harness.advance(Duration::from_millis(160));
    harness.click(Role::MenuItem, item);
}

/// 统计查看内容弹窗只读文本框内接近某个 token 语义色的像素数。
fn syntax_pixels_in_textarea(
    harness: &Harness<WorkbenchApp>,
    kind: svnwb_app::syntax::TokenKind,
) -> usize {
    let target = svnwb_app::theme::syntax_colors(&harness.app.current_palette()).for_token(kind);
    let target = [
        (target.r * 255.0).round() as i32,
        (target.g * 255.0).round() as i32,
        (target.b * 255.0).round() as i32,
    ];
    let textareas = harness.all(Role::MultilineTextInput);
    assert_eq!(textareas.len(), 1, "查看内容弹窗应只有一个多行文本框");
    let rect = textareas[0].rect();
    let snapshot = harness.snapshot();
    let width = snapshot.width as usize;
    let height = snapshot.height as usize;
    let x0 = (rect.x.floor().max(0.0) as usize).min(width);
    let y0 = (rect.y.floor().max(0.0) as usize).min(height);
    let x1 = ((rect.x + rect.w).ceil().max(0.0) as usize).min(width);
    let y1 = ((rect.y + rect.h).ceil().max(0.0) as usize).min(height);
    let mut count = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let pixel = snapshot.pixels[y * width + x];
            let rgb = [
                ((pixel >> 16) & 0xff) as i32,
                ((pixel >> 8) & 0xff) as i32,
                (pixel & 0xff) as i32,
            ];
            let distance = (rgb[0] - target[0]).abs()
                + (rgb[1] - target[1]).abs()
                + (rgb[2] - target[2]).abs();
            if distance <= 24 {
                count += 1;
            }
        }
    }
    count
}

fn pump_until(
    harness: &mut Harness<WorkbenchApp>,
    what: &str,
    pred: impl Fn(&WorkbenchApp) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        harness.advance(Duration::from_millis(60));
        if !harness.app.hub_busy() && pred(&harness.app) {
            break;
        }
        if Instant::now() > deadline {
            panic!(
                "timeout waiting for {what}: busy={} status={:?} toast={:?} list={:?}",
                harness.app.hub_busy(),
                harness.app.status_text(),
                harness.app.toast_text(),
                harness
                    .all(Role::ListItem)
                    .iter()
                    .filter_map(|e| e.name().map(str::to_owned))
                    .collect::<Vec<_>>()
            );
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    for _ in 0..3 {
        harness.advance(Duration::from_millis(20));
    }
}

fn wait_until(
    harness: &mut Harness<WorkbenchApp>,
    what: &str,
    pred: impl Fn(&WorkbenchApp) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.advance(Duration::from_millis(60));
        if pred(&harness.app) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for {what}: status={:?} toast={:?} log={}",
            harness.app.status_text(),
            harness.app.toast_text(),
            harness.app.log_text()
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn row_names(harness: &Harness<WorkbenchApp>) -> Vec<String> {
    harness
        .all(Role::ListItem)
        .into_iter()
        .filter_map(|e| e.name().map(str::to_owned))
        .collect()
}

fn click_row_checkbox(harness: &mut Harness<WorkbenchApp>, name: &str) {
    let rect = harness.get(Role::ListItem, name).rect();
    harness.click_at((rect.x + 24.0, rect.y + rect.h / 2.0));
}

#[test]
fn real_workflow_startup_refresh_add_commit_revert_delete_update() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping real workflow UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    let hub = hub_for(tmp.path(), "svn");
    let app = build_app(tmp.path(), Some(&wc), hub);
    let mut harness = make_harness(app);
    // 首帧后自动启动 info → status
    assert!(harness.app.hub_busy(), "启动后应自动反查并刷新");
    pump_until(&mut harness, "startup probe+status", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });
    assert!(harness.app.change_list().is_empty());
    let saved =
        ConfigStore::load_from(&tmp.path().join("cfg"), &tmp.path().join("legacy.json")).unwrap();
    assert_eq!(saved.settings().dst, wc.display().to_string());
    assert_eq!(saved.settings().svn_url, url);

    // 空列表时提交按钮不可点击（未勾选条目、未填写提交说明）。
    assert!(
        harness.get(Role::Button, "提交").node.is_disabled(),
        "不满足提交条件时提交按钮应禁用"
    );
    assert!(harness.find(Role::Dialog, "确认提交").is_none());

    // 本地改动：修改 + 未版本控制 + 忽略（*.so）
    fs::write(wc.join("a.txt"), "line1\nline2\n").unwrap();
    fs::write(wc.join("notes.txt"), "notes\n").unwrap();
    fs::write(wc.join("libfoo.so"), [0u8, 1, 2, 3]).unwrap();
    click_more_menu_item(&mut harness, "刷新");
    pump_until(&mut harness, "manual refresh", |app| {
        app.change_list().len() == 3 && app.svn_url() == url
    });
    let names = row_names(&harness);
    assert_eq!(names.len(), 3);
    assert!(
        names[0].contains("M 修改") && names[0].ends_with("a.txt"),
        "{names:?}"
    );
    assert!(
        names[1].contains("I 忽略") && names[1].ends_with("libfoo.so"),
        "{names:?}"
    );
    assert!(
        names[2].contains("? 未版本控制") && names[2].ends_with("notes.txt"),
        "{names:?}"
    );
    assert_eq!(harness.app.change_list().checked_count(), 0);

    // 添加未版本控制文件 notes.txt
    let notes_row = names[2].clone();
    click_row_checkbox(&mut harness, &notes_row);
    harness.click(Role::Button, "添加");
    pump_until(&mut harness, "add", |app| {
        app.toast_text() == Some("已加入版本控制（1 项）")
            && app.status_text().contains("3 项本地改动")
    });
    let names = row_names(&harness);
    assert!(
        names[1].contains("A 新增") && names[1].ends_with("notes.txt"),
        "{names:?}"
    );
    assert!(names[2].contains("I 忽略") && names[2].ends_with("libfoo.so"));
    assert_eq!(harness.app.change_list().checked_count(), 0);

    // 勾选 a.txt 与 notes.txt，填写提交说明 → 确认框 → 提交
    let a_row = names[0].clone();
    let notes_row = names[1].clone();
    click_row_checkbox(&mut harness, &a_row);
    click_row_checkbox(&mut harness, &notes_row);
    assert_eq!(harness.app.change_list().checked_count(), 2);
    assert!(
        harness.get(Role::Button, "提交").node.is_disabled(),
        "仅勾选条目但未填写提交说明时提交按钮应禁用"
    );
    let commit_input = harness.get(Role::MultilineTextInput, "提交说明").center();
    harness.click_at(commit_input);
    harness.type_text("stage3 commit");
    harness.frame();
    assert!(
        !harness.get(Role::Button, "提交").node.is_disabled(),
        "勾选条目并填写提交说明后提交按钮应可点击"
    );
    harness.click(Role::Button, "提交");
    harness.frame();
    let confirm = harness.find(Role::Dialog, "确认提交").unwrap();
    assert!(
        confirm.rect().w >= 600.0,
        "真实提交确认弹窗应加宽，实际 {}",
        confirm.rect().w
    );
    assert!(harness.find(Role::Button, "确认提交").is_some());
    harness.click(Role::Button, "确认提交");
    pump_until(&mut harness, "commit", |app| {
        app.change_list().len() == 1 && app.commit_message().is_empty()
    });
    assert_eq!(
        harness.app.toast_text(),
        Some("提交完成，新版本 r2"),
        "提交结果应常驻，不被自动状态刷新覆盖"
    );
    let names = row_names(&harness);
    assert!(names[0].contains("I 忽略") && names[0].ends_with("libfoo.so"));
    assert!(
        harness.app.log_text().contains("提交完成，新版本 r2"),
        "{}",
        harness.app.log_text()
    );
    assert_eq!(harness.app.commit_message_history(), ["stage3 commit"]);
    let saved = ConfigStore::load_from(&tmp.path().join("cfg"), &tmp.path().join("legacy.json"))
        .expect("reload config");
    assert_eq!(
        saved.settings().commit_message_history,
        vec!["stage3 commit"]
    );
    let restarted = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    assert_eq!(
        restarted.commit_message_history(),
        ["stage3 commit"],
        "重启应用后提交说明历史应保留"
    );

    // 修改 a.txt → 刷新 → 勾选 → 还原（确认框）→ 恢复原内容
    fs::write(wc.join("a.txt"), "line1\nline2\nchanged\n").unwrap();
    click_more_menu_item(&mut harness, "刷新");
    pump_until(&mut harness, "refresh after edit", |app| {
        app.change_list().len() == 2
    });
    let names = row_names(&harness);
    let a_row = names[0].clone();
    assert!(a_row.contains("M 修改") && a_row.ends_with("a.txt"));
    click_row_checkbox(&mut harness, &a_row);
    harness.click(Role::Button, "还原");
    harness.frame();
    let revert = harness.find(Role::Dialog, "恢复所选").unwrap();
    assert!(
        revert.rect().w >= 600.0,
        "恢复确认弹窗应加宽，实际 {}",
        revert.rect().w
    );
    harness.click(Role::Button, "确认恢复");
    pump_until(&mut harness, "revert", |app| {
        app.toast_text() == Some("已恢复所选条目") && app.change_list().len() == 1
    });
    assert_eq!(
        fs::read_to_string(wc.join("a.txt")).unwrap(),
        "line1\nline2\n"
    );

    // 删除忽略文件 libfoo.so（确认框，danger 按钮）→ 从磁盘删除
    let ignored_row = row_names(&harness)[0].clone();
    click_row_checkbox(&mut harness, &ignored_row);
    harness.click(Role::Button, "删除");
    harness.frame();
    assert!(harness.find(Role::Dialog, "删除所选").is_some());
    harness.click(Role::Button, "确认删除");
    pump_until(&mut harness, "delete", |app| {
        app.toast_text() == Some("已删除所选条目") && app.change_list().is_empty()
    });
    assert!(!wc.join("libfoo.so").exists());
    assert!(harness.app.status_text().contains("工作副本干净"));

    // 更新整个工作副本
    harness.click(Role::Button, "更新");
    pump_until(&mut harness, "update", |app| {
        app.toast_text() == Some("更新完成") && app.status_text().contains("工作副本干净")
    });

    // 任务链结束后自动折叠的终端仍保留输出；点击折叠标题展开后能看到命令输出
    let log_button = harness
        .all(Role::Button)
        .into_iter()
        .find(|e| e.name().is_some_and(|name| name.contains("终端 ·")))
        .expect("terminal toggle button");
    assert!(log_button.name().is_some_and(|name| name.starts_with("▸")));
    harness.click_at(log_button.center());
    harness.frame();
    assert!(harness.all(Role::Label).iter().any(|e| {
        e.name()
            .is_some_and(|n| n.contains("svn --non-interactive"))
    }));
}

#[test]
fn startup_clears_invalid_saved_workcopy_and_stale_url() {
    let tmp = tempfile::tempdir().unwrap();
    let config_dir = tmp.path().join("cfg");
    let legacy = tmp.path().join("legacy.json");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("_settings.json"),
        r#"{"svn_url":"file:///old/repo","dst":"/definitely/not/a/wc","migrated":true}"#,
    )
    .unwrap();
    let store = ConfigStore::load_from(&config_dir, &legacy).unwrap();
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    let app = WorkbenchApp::with_config(Instant::now(), None, registry, String::new(), Some(store))
        .with_hub(hub_for(tmp.path(), "svn"));
    assert_eq!(app.wc_path(), "");
    assert_eq!(app.svn_url(), "");
    let reloaded = ConfigStore::load_from(&config_dir, &legacy).unwrap();
    assert_eq!(reloaded.settings().dst, "");
    assert_eq!(reloaded.settings().svn_url, "");
}

fn open_auth_dialog() -> (tempfile::TempDir, Harness<WorkbenchApp>) {
    let tmp = tempfile::tempdir().unwrap();
    let wc = tmp.path().join("wc");
    fs::create_dir_all(&wc).unwrap();
    let script = tmp.path().join("svn-auth");
    fs::write(
        &script,
        r#"#!/bin/sh
if [ "$1" = "help" ]; then exit 0; fi
case " $* " in
  *" status "*) printf '%s\n' '<status></status>'; exit 0 ;;
esac
case " $* " in
  *" --username alice "*"--password secret "*) ;;
  *) printf 'svn: E170001: Authentication error\n' >&2; exit 1 ;;
esac
printf '%s\n' '<?xml version="1.0"?><info><entry kind="dir" path="." revision="1"><url>https://example.com/svn/repo</url><repository><root>https://example.com/svn/repo</root></repository></entry></info>'
"#,
    )
    .unwrap();
    let mut perms = fs::metadata(&script).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&script, perms).unwrap();

    let hub = hub_for(tmp.path(), &script.display().to_string());
    let app = build_app(tmp.path(), Some(&wc), hub);
    let mut harness = make_harness(app);

    // 启动反查触发认证错误 → 弹窗（轮询事件）
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        harness.advance(Duration::from_millis(60));
        if harness.find(Role::Dialog, "需要 SVN 身份验证").is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "auth dialog did not appear");
        std::thread::sleep(Duration::from_millis(15));
    }
    (tmp, harness)
}

#[test]
fn auth_dialog_prompts_and_password_is_not_logged() {
    let (tmp, mut harness) = open_auth_dialog();
    let auth = harness.find(Role::Dialog, "需要 SVN 身份验证").unwrap();
    assert!(
        auth.rect().w >= 560.0,
        "身份验证弹窗应加宽，实际 {}",
        auth.rect().w
    );
    assert!(harness.find(Role::TextInput, "用户名").is_some());
    assert!(harness.find(Role::PasswordInput, "密码").is_some());
    assert!(
        harness
            .find(
                Role::CheckBox,
                "让 svn 记住密码（明文缓存在 ~/.subversion）"
            )
            .is_some()
    );

    let user = harness.get(Role::TextInput, "用户名").center();
    harness.click_at(user);
    harness.type_text("alice");
    let pass = harness.get(Role::PasswordInput, "密码").center();
    harness.click_at(pass);
    harness.type_text("secret");
    harness.click(Role::Button, "确定");

    pump_until(&mut harness, "auth retry + status", |app| {
        !app.hub_busy()
            && app.svn_url() == "https://example.com/svn/repo"
            && app.status_text().contains("工作副本干净")
    });
    assert!(harness.find(Role::Dialog, "需要 SVN 身份验证").is_none());
    let saved =
        ConfigStore::load_from(&tmp.path().join("cfg"), &tmp.path().join("legacy.json")).unwrap();
    assert_eq!(saved.settings().svn_url, "https://example.com/svn/repo");

    let logs = harness.app.log_text();
    assert!(logs.contains("--username alice"), "{logs}");
    assert!(logs.contains("--password ******"), "{logs}");
    assert!(
        !logs.contains("secret"),
        "password leaked into logs:\n{logs}"
    );
}

#[test]
fn auth_dialog_disables_submit_until_username_and_password_filled() {
    let (_tmp, mut harness) = open_auth_dialog();
    let invalid = Some(cpui::accesskit::Invalid::True);

    assert!(
        harness.get(Role::Button, "确定").node.is_disabled(),
        "用户名和密码均为空时确定按钮应禁用"
    );
    assert!(
        !harness.get(Role::Button, "取消").node.is_disabled(),
        "取消按钮不受校验影响"
    );
    assert_eq!(
        harness.get(Role::TextInput, "用户名").node.invalid(),
        invalid
    );
    assert_eq!(
        harness.get(Role::PasswordInput, "密码").node.invalid(),
        invalid
    );
    assert!(harness.find(Role::Label, "请输入用户名").is_some());
    assert!(harness.find(Role::Label, "请输入密码").is_some());

    // 回车不能绕过校验（用户名带有 autofocus）。
    harness.key(cpui::Key::Enter);
    assert!(harness.find(Role::Dialog, "需要 SVN 身份验证").is_some());
    assert!(
        !harness.app.log_text().contains("已提交 SVN 身份验证信息"),
        "空凭据回车不应提交"
    );

    // 点击禁用状态的确定按钮也不应提交。
    let submit = harness.get(Role::Button, "确定").center();
    harness.click_at(submit);
    assert!(harness.find(Role::Dialog, "需要 SVN 身份验证").is_some());
    assert!(!harness.app.log_text().contains("已提交 SVN 身份验证信息"));

    // 只有空格的用户名仍视为未填写。
    let user = harness.get(Role::TextInput, "用户名").center();
    harness.click_at(user);
    harness.type_text("   ");
    assert!(harness.find(Role::Label, "请输入用户名").is_some());
    assert!(harness.get(Role::Button, "确定").node.is_disabled());
    harness.key(cpui::Key::Enter);
    assert!(harness.find(Role::Dialog, "需要 SVN 身份验证").is_some());

    // 只填密码仍不能提交，且密码的错误提示消失。
    let pass = harness.get(Role::PasswordInput, "密码").center();
    harness.click_at(pass);
    harness.type_text("secret");
    assert!(harness.find(Role::Label, "请输入密码").is_none());
    assert!(harness.find(Role::Label, "请输入用户名").is_some());
    assert!(harness.get(Role::Button, "确定").node.is_disabled());
    harness.key(cpui::Key::Enter);
    assert!(harness.find(Role::Dialog, "需要 SVN 身份验证").is_some());

    // 两项填齐后错误提示消失，确定按钮立即恢复可用，回车可提交。
    let user = harness.get(Role::TextInput, "用户名").center();
    harness.click_at(user);
    harness.shortcut(cpui::Shortcut::command('a'));
    harness.type_text("alice");
    assert!(harness.find(Role::Label, "请输入用户名").is_none());
    assert!(harness.find(Role::Label, "请输入密码").is_none());
    assert_eq!(harness.get(Role::TextInput, "用户名").node.invalid(), None);
    assert_eq!(
        harness.get(Role::PasswordInput, "密码").node.invalid(),
        None
    );
    assert!(!harness.get(Role::Button, "确定").node.is_disabled());

    harness.key(cpui::Key::Enter);
    pump_until(&mut harness, "auth retry + status", |app| {
        !app.hub_busy()
            && app.svn_url() == "https://example.com/svn/repo"
            && app.status_text().contains("工作副本干净")
    });
    assert!(harness.find(Role::Dialog, "需要 SVN 身份验证").is_none());
    let logs = harness.app.log_text();
    assert!(logs.contains("已提交 SVN 身份验证信息"), "{logs}");
    assert!(
        !logs.contains("secret"),
        "password leaked into logs:\n{logs}"
    );
}

#[test]
fn auth_dialog_cancel_stays_available_when_fields_empty() {
    let (_tmp, mut harness) = open_auth_dialog();
    assert!(!harness.get(Role::Button, "取消").node.is_disabled());
    harness.click(Role::Button, "取消");
    assert!(harness.find(Role::Dialog, "需要 SVN 身份验证").is_none());
    assert!(harness.app.log_text().contains("已取消身份验证/证书确认"));
}

fn pump_browser(
    harness: &mut Harness<WorkbenchApp>,
    what: &str,
    pred: impl Fn(&WorkbenchApp) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        harness.advance(Duration::from_millis(60));
        if !harness.app.browser_busy() && pred(&harness.app) {
            break;
        }
        if Instant::now() > deadline {
            panic!(
                "timeout waiting for browser {what}: busy={} items={:?}",
                harness.app.browser_busy(),
                harness.app.browser_item_names()
            );
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    for _ in 0..3 {
        harness.advance(Duration::from_millis(20));
    }
}

#[test]
fn repo_browser_lazy_tree_cat_and_checkout_with_exclusion() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping browser UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    assert!(
        Command::new("svnadmin")
            .args(["create", repo.to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );
    let url = format!("file://{}", repo.display());
    let seed = tmp.path().join("seed");
    let out = Command::new("svn")
        .args(["checkout", &url, seed.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    fs::write(seed.join("readme.txt"), "hello\n").unwrap();
    fs::create_dir_all(seed.join("docs/sub")).unwrap();
    fs::write(seed.join("docs/guide.md"), "# guide\nline2\n").unwrap();
    fs::write(seed.join("docs/sub/note.txt"), "note\n").unwrap();
    run_svn(&seed, &["add", "readme.txt", "docs"]);
    run_svn(&seed, &["commit", "-m", "seed tree"]);

    let app = build_app(tmp.path(), Some(&seed), hub_for(tmp.path(), "svn"));
    let mut harness = make_harness(app);
    pump_until(&mut harness, "startup", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });

    // 打开仓库浏览：读取根目录，右侧列表显示 docs（目录）与 readme.txt
    harness.click(Role::Button, "仓库浏览");
    pump_browser(&mut harness, "root listing", |app| {
        app.browser_open() && app.browser_item_names().len() == 2
    });
    assert_eq!(
        harness.app.browser_item_names(),
        vec![("docs".to_owned(), true), ("readme.txt".to_owned(), false)]
    );

    // 双击目录 docs → 懒加载其子项
    harness.double_click(Role::Label, "▸ docs");
    pump_browser(&mut harness, "docs listing", |app| {
        app.browser_item_names() == vec![("sub".to_owned(), true), ("guide.md".to_owned(), false)]
    });
    assert!(harness.find(Role::Label, "▸ sub").is_some());
    assert!(harness.find(Role::Label, "  guide.md").is_some());

    // 双击文件 guide.md → 独立预览窗口（svn cat + 只读等宽文本，非模态）
    let main_key = cpui::Window::MAIN;
    let cat_key = cpui::Window::named("cat_view");
    harness.double_click(Role::Label, "  guide.md");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.advance(Duration::from_millis(60));
        if harness.active_window() == cat_key
            && harness.window_title_of(cat_key) == Some("查看内容 · guide.md")
            && !harness.app.browser_busy()
            && harness.find(Role::Label, "共 2 行").is_some()
        {
            break;
        }
        assert!(Instant::now() < deadline, "cat window did not appear");
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(harness.active_window(), cat_key);
    assert_eq!(harness.window_keys(), vec![main_key, cat_key]);
    assert_eq!(
        harness.window_title_of(cat_key),
        Some("查看内容 · guide.md")
    );
    assert_eq!(harness.window_size_of(cat_key), Some((960.0, 640.0)));
    assert_eq!(harness.window_position_of(cat_key), Some((360.0, 190.0)));
    assert_eq!(harness.window_size_of(main_key), Some((1120.0, 780.0)));
    assert_eq!(harness.window_position_of(main_key), Some((80.0, 60.0)));
    assert!(harness.find(Role::Label, "共 2 行").is_some());
    assert!(harness.find(Role::Button, "编码").is_some());
    for removed in ["放大", "还原", "关闭"] {
        assert!(
            harness.find(Role::Button, removed).is_none(),
            "独立预览窗口不应保留内嵌按钮“{removed}”"
        );
    }

    // 非模态：预览窗口打开时主窗口仍可操作且仓库浏览状态不变。
    harness.activate(main_key);
    harness.frame();
    assert!(harness.app.browser_open());
    assert!(harness.find(Role::Label, "  guide.md").is_some());
    assert!(harness.is_window_open(cat_key));
    assert_eq!(harness.window_size_of(cat_key), Some((960.0, 640.0)));

    // 移动并缩放独立预览窗口，几何写入配置；最大化不覆盖普通几何记忆。
    harness.activate(cat_key);
    harness.move_window_to(cat_key, 140.0, 90.0);
    harness.resize(1024, 700);
    assert_eq!(harness.window_size_of(cat_key), Some((1024.0, 700.0)));
    assert_eq!(harness.window_position_of(cat_key), Some((140.0, 90.0)));
    let cfg_dir = tmp.path().join("cfg");
    let legacy = tmp.path().join("legacy.json");
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert_eq!(saved.settings().cat_window_width, 1024);
    assert_eq!(saved.settings().cat_window_height, 700);
    assert_eq!(saved.settings().cat_window_position, Some((140, 90)));

    harness.simulate_window_maximized(cat_key, true);
    harness.advance(Duration::from_millis(30));
    assert!(harness.active_maximized());
    assert_eq!(harness.window_size_of(cat_key), Some((1680.0, 1020.0)));
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert_eq!(saved.settings().cat_window_width, 1024);
    assert_eq!(saved.settings().cat_window_height, 700);
    assert_eq!(saved.settings().cat_window_position, Some((140, 90)));
    assert!(saved.settings().cat_window_maximized);
    assert!(!saved.settings().cat_window_fullscreen);
    harness.simulate_window_maximized(cat_key, false);
    harness.advance(Duration::from_millis(30));
    assert!(!harness.active_maximized());
    assert_eq!(harness.window_size_of(cat_key), Some((1024.0, 700.0)));
    assert_eq!(harness.window_position_of(cat_key), Some((140.0, 90.0)));
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(!saved.settings().cat_window_maximized);

    // 全屏与最大化状态同样单独记录；取消全屏后仍回到普通尺寸和位置。
    harness.simulate_window_fullscreen(cat_key, true);
    harness.advance(Duration::from_millis(30));
    assert!(harness.active_fullscreen());
    assert!(!harness.active_maximized());
    assert_eq!(harness.window_size_of(cat_key), Some((1680.0, 1020.0)));
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(saved.settings().cat_window_fullscreen);
    assert!(!saved.settings().cat_window_maximized);
    assert_eq!(saved.settings().cat_window_width, 1024);
    assert_eq!(saved.settings().cat_window_height, 700);
    assert_eq!(saved.settings().cat_window_position, Some((140, 90)));
    harness.simulate_window_fullscreen(cat_key, false);
    harness.advance(Duration::from_millis(30));
    assert!(!harness.active_fullscreen());
    assert_eq!(harness.window_size_of(cat_key), Some((1024.0, 700.0)));
    assert_eq!(harness.window_position_of(cat_key), Some((140.0, 90.0)));
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(!saved.settings().cat_window_fullscreen);

    // 多行选中时选区底色应覆盖完整行距，行与行之间不出现空白条纹。
    let textarea = harness.only(Role::MultilineTextInput).rect();
    let text_left = textarea.x + 12.0;
    let first_line_y = textarea.y + 18.0;
    let second_line_y = textarea.y + 40.0;
    harness.press_at((text_left, first_line_y));
    harness.move_to((textarea.x + textarea.w - 20.0, second_line_y));
    harness.release_at((textarea.x + textarea.w - 20.0, second_line_y));
    let (first, last) = assert_selection_band_continuous(&harness, textarea, "查看内容多行选区");
    assert!(
        last - first + 1 >= 32,
        "两行查看内容选区应连续覆盖至少 32px，实际 {}px",
        last - first + 1
    );

    // 预览搜索：Ctrl+F 聚焦搜索框，大小写不敏感匹配与计数/上下跳转
    harness.shortcut(cpui::Shortcut::command('f'));
    harness.advance(Duration::from_millis(30));
    let focused = harness.focused().expect("搜索框应获得焦点");
    assert_eq!(focused.name(), Some("搜索内容"));
    harness.type_text("i");
    harness.advance(Duration::from_millis(30));
    assert!(
        harness.find(Role::Label, "第 1/2 处").is_some(),
        "应找到 guide 与 line2 中的两个 i"
    );
    harness.key(cpui::Key::Enter);
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "第 2/2 处").is_some());
    harness.shortcut(cpui::Shortcut::new(cpui::Key::Enter).shift());
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "第 1/2 处").is_some());
    harness.click(Role::Button, "下一个");
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "第 2/2 处").is_some());
    harness.click(Role::Button, "上一个");
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "第 1/2 处").is_some());
    // 替换查询：ASCII 大小写不敏感匹配，无匹配时给出提示
    let search_center = harness.get(Role::TextInput, "搜索内容").center();
    harness.click_at(search_center);
    harness.advance(Duration::from_millis(30));
    harness.shortcut(cpui::Shortcut::command('a'));
    harness.advance(Duration::from_millis(20));
    harness.type_text("LINE");
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "第 1/1 处").is_some());
    harness.type_text("zz");
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "无匹配").is_some());

    // 关闭预览窗口只影响预览状态，主窗口保留仓库浏览位置；再次打开恢复记忆的几何与状态。
    // 先最大化后关闭：下次打开应直接最大化，同时保留普通尺寸和位置。
    harness.simulate_window_maximized(cat_key, true);
    harness.advance(Duration::from_millis(30));
    assert!(harness.active_maximized());
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(saved.settings().cat_window_maximized);
    assert_eq!(saved.settings().cat_window_width, 1024);
    assert_eq!(saved.settings().cat_window_height, 700);
    assert_eq!(saved.settings().cat_window_position, Some((140, 90)));
    assert!(harness.simulate_system_close(cat_key));
    harness.frame();
    assert!(!harness.app.cat_view_open());
    assert!(!harness.is_window_open(cat_key));
    assert!(harness.is_window_open(main_key));
    assert_eq!(harness.active_window(), main_key);
    assert!(harness.app.browser_open());
    assert!(harness.find(Role::Label, "  guide.md").is_some());
    harness.double_click(Role::Label, "  guide.md");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.advance(Duration::from_millis(60));
        if harness.active_window() == cat_key
            && !harness.app.browser_busy()
            && harness.find(Role::Label, "共 2 行").is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "reopened cat window did not appear"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(harness.active_maximized(), "重新打开应恢复最大化状态");
    assert_eq!(harness.window_size_of(cat_key), Some((1680.0, 1020.0)));

    // 再切换为全屏并关闭：重新打开应直接全屏，仍不覆盖普通几何。
    harness.simulate_window_fullscreen(cat_key, true);
    harness.advance(Duration::from_millis(30));
    assert!(harness.active_fullscreen());
    assert!(!harness.active_maximized());
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(saved.settings().cat_window_fullscreen);
    assert!(!saved.settings().cat_window_maximized);
    assert_eq!(saved.settings().cat_window_width, 1024);
    assert_eq!(saved.settings().cat_window_height, 700);
    assert_eq!(saved.settings().cat_window_position, Some((140, 90)));
    assert!(harness.simulate_system_close(cat_key));
    harness.frame();
    harness.double_click(Role::Label, "  guide.md");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.advance(Duration::from_millis(60));
        if harness.active_window() == cat_key
            && !harness.app.browser_busy()
            && harness.find(Role::Label, "共 2 行").is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "fullscreen cat window did not reopen"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(harness.active_fullscreen(), "重新打开应恢复全屏状态");
    assert!(!harness.active_maximized());
    assert_eq!(harness.window_size_of(cat_key), Some((1680.0, 1020.0)));
    harness.simulate_window_fullscreen(cat_key, false);
    harness.advance(Duration::from_millis(30));
    assert!(!harness.active_fullscreen());
    assert_eq!(harness.window_size_of(cat_key), Some((1024.0, 700.0)));
    assert_eq!(harness.window_position_of(cat_key), Some((140.0, 90.0)));
    assert!(harness.simulate_system_close(cat_key));
    harness.frame();
    assert_eq!(harness.active_window(), main_key);

    // 已保存状态恢复为普通：再次打开恢复普通尺寸与位置。
    harness.double_click(Role::Label, "  guide.md");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.advance(Duration::from_millis(60));
        if harness.active_window() == cat_key
            && !harness.app.browser_busy()
            && harness.find(Role::Label, "共 2 行").is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "normal cat window did not reopen"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(!harness.active_fullscreen());
    assert!(!harness.active_maximized());
    assert_eq!(harness.window_size_of(cat_key), Some((1024.0, 700.0)));
    assert_eq!(harness.window_position_of(cat_key), Some((140.0, 90.0)));
    assert!(harness.simulate_system_close(cat_key));
    harness.frame();
    assert_eq!(harness.active_window(), main_key);

    // 点树根按钮回到仓库根
    harness.click(Role::Button, "repo");
    pump_browser(&mut harness, "root again", |app| {
        app.browser_item_names().len() == 2
    });

    // 选中 docs → 检出到… → 取消勾选 sub → 填本地目录 → 开始下载
    let docs_label = harness.get(Role::Label, "▸ docs").center();
    harness.click_at(docs_label);
    harness.click(Role::Button, "检出到…");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.advance(Duration::from_millis(60));
        if harness.find(Role::Dialog, "检出 / 更新 · docs").is_some()
            && !harness.app.browser_busy()
            && harness
                .all(Role::Button)
                .iter()
                .filter(|b| b.name() == Some("☑"))
                .count()
                == 2
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "checkout dialog did not load rows"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    let checkout_dialog = harness
        .find(Role::Dialog, "检出 / 更新 · docs")
        .expect("checkout dialog");
    assert!(
        checkout_dialog.rect().w >= 760.0,
        "检出弹窗应加宽，实际 {}",
        checkout_dialog.rect().w
    );
    let browse = harness.get(Role::Button, "浏览").rect();
    assert!(
        browse.w > 0.0
            && browse.x >= checkout_dialog.rect().x
            && browse.x + browse.w <= checkout_dialog.rect().x + checkout_dialog.rect().w,
        "本地目录行应提供可用的“浏览”目录选择按钮：{browse:?} dialog={:?}",
        checkout_dialog.rect()
    );
    let default_dst = format!("{}", tmp.path().join("docs").display());
    let dst_value = harness
        .get(Role::TextInput, "本地目录")
        .node
        .value()
        .map(str::to_owned);
    assert_eq!(
        dst_value.as_deref(),
        Some(default_dst.as_str()),
        "检出窗口应预填建议的本地目录"
    );
    assert!(
        harness
            .find(Role::Label, "目标目录不存在，将开始首次检出")
            .is_some(),
        "默认目录下方应显示目录状态提示"
    );
    let select_all = harness.get(Role::Button, "全部勾选").rect();
    let folder_gap = select_all.y - (browse.y + browse.h);
    assert!(
        folder_gap <= 40.0,
        "本地目录行与批量勾选按钮之间不应留下过大的空白：{folder_gap}px"
    );
    // 展开子目录 sub 应懒加载并显示其下的 note.txt。
    harness.click(Role::Button, "▸");
    let expand_deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.advance(Duration::from_millis(60));
        if !harness.app.browser_busy() && harness.find(Role::Button, "note.txt").is_some() {
            break;
        }
        assert!(
            Instant::now() < expand_deadline,
            "checkout dialog did not load children after expanding sub"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        harness.find(Role::Button, "note.txt").is_some(),
        "展开子目录后应显示 note.txt"
    );

    // 批量勾选：全部取消 → 全部勾选 → 取消勾选第一行（目录 sub 排在前）
    let checked_count = |h: &Harness<WorkbenchApp>| {
        h.all(Role::Button)
            .iter()
            .filter(|b| b.name() == Some("☑"))
            .count()
    };
    harness.click(Role::Button, "全部取消");
    harness.advance(Duration::from_millis(30));
    assert_eq!(checked_count(&harness), 0);
    harness.click(Role::Button, "全部勾选");
    harness.advance(Duration::from_millis(30));
    assert_eq!(checked_count(&harness), 3);
    let checked = harness
        .all(Role::Button)
        .into_iter()
        .filter(|b| b.name() == Some("☑"))
        .collect::<Vec<_>>();
    assert_eq!(checked.len(), 3);
    assert!(
        checked[0].rect().w >= 26.0,
        "检出复选框命中区应放大，实际宽 {}",
        checked[0].rect().w
    );
    harness.click_at(checked[0].center());
    harness.advance(Duration::from_millis(30));
    assert_eq!(checked_count(&harness), 1);

    let dst = tmp.path().join("docs-wc");
    let dst_input = harness.get(Role::TextInput, "本地目录").center();
    harness.click_at(dst_input);
    harness.shortcut(cpui::Shortcut::command('a'));
    harness.advance(Duration::from_millis(20));
    harness.type_text(&dst.display().to_string());
    for _ in 0..4 {
        harness.advance(Duration::from_millis(60));
    }
    let go = harness.get(Role::Button, "开始下载");
    assert!(!go.node.is_disabled(), "填写合法目录后应可点击开始下载");
    harness.click(Role::Button, "开始下载");

    // 下载完成后收起仓库浏览、回到工作台并自动刷新状态
    pump_until(&mut harness, "checkout download", |app| {
        !app.browser_open()
            && app.wc_path() == dst.display().to_string()
            && app.svn_url() == format!("{url}/docs")
            && app.status_text().contains("工作副本干净")
    });
    assert!(dst.join(".svn").exists());
    assert_eq!(
        fs::read_to_string(dst.join("guide.md")).unwrap(),
        "# guide\nline2\n"
    );
    assert!(
        !dst.join("sub").exists(),
        "取消勾选的目录应被 set-depth 排除"
    );

    let saved =
        ConfigStore::load_from(&tmp.path().join("cfg"), &tmp.path().join("legacy.json")).unwrap();
    assert_eq!(saved.settings().dst, dst.display().to_string());
    assert_eq!(saved.settings().svn_url, format!("{url}/docs"));
    assert_eq!(saved.settings().excludes, vec!["sub"]);
}

#[test]
fn repo_browser_parent_row_blank_and_tree_context_actions() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping browser interaction UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    fs::create_dir(wc.join("empty")).unwrap();
    run_svn(&wc, &["add", "empty"]);
    run_svn(&wc, &["commit", "-m", "add empty dir"]);

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });
    h.click(Role::Button, "仓库浏览");
    pump_browser(&mut h, "root", |app| {
        app.browser_open() && app.browser_item_names().len() == 3
    });
    assert!(h.find(Role::Label, "返回上一层").is_some());

    // “最近”下拉框左缘对齐地址输入框外框，右缘对齐“最近”按钮。
    let title_rect = h.get(Role::Label, "仓库浏览").rect();
    let recent_rect = h.get(Role::Button, "最近").rect();
    h.click(Role::Button, "最近");
    h.advance(Duration::from_millis(160));
    let recent_item = h.get(Role::MenuItem, "（没有最近记录）").rect();
    assert!(
        (recent_item.x - (title_rect.x + 4.0)).abs() <= 4.0,
        "最近下拉左缘应和地址输入框外框对齐: item={recent_item:?} title={title_rect:?}"
    );
    assert!(
        (recent_item.right() - (recent_rect.right() - 4.0)).abs() <= 1.5,
        "最近下拉右缘应和最近按钮对齐: item={recent_item:?} recent={recent_rect:?}"
    );
    h.key(cpui::Key::Escape);
    h.advance(Duration::from_millis(120));

    // 浏览根处双击“返回上一层”不应越出当前浏览根。
    h.double_click(Role::Label, "返回上一层");
    h.advance(Duration::from_millis(80));
    assert_eq!(h.app.browser_item_names().len(), 3);
    assert_eq!(
        h.get(Role::TextInput, "仓库地址").node.value(),
        Some(url.as_str())
    );

    // 非空列表的空白区域同样可以右键刷新当前目录（而不是只在文件/文件夹行上）。
    let parent_rect = h.get(Role::Label, "返回上一层").rect();
    let blank_below_rows = (parent_rect.x + parent_rect.w - 24.0, parent_rect.y + 220.0);
    h.secondary_click_at(blank_below_rows);
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::MenuItem, "刷新当前目录").is_some());
    assert!(
        h.get(Role::MenuItem, "返回上一层").node.is_disabled(),
        "浏览根处“返回上一层”应禁用"
    );
    h.click(Role::MenuItem, "刷新当前目录");
    pump_browser(&mut h, "blank refresh root", |app| {
        app.browser_open() && app.browser_item_names().len() == 3
    });

    // 点击列标签切换排序方式：升序 → 降序，再按大小排序。
    h.click(Role::Button, "名称");
    h.advance(Duration::from_millis(80));
    assert_eq!(
        h.app.browser_item_names(),
        vec![
            ("a.txt".to_owned(), false),
            ("empty".to_owned(), true),
            ("sub".to_owned(), true),
        ]
    );
    h.click(Role::Button, "名称");
    h.advance(Duration::from_millis(80));
    assert_eq!(
        h.app.browser_item_names(),
        vec![
            ("sub".to_owned(), true),
            ("empty".to_owned(), true),
            ("a.txt".to_owned(), false),
        ]
    );
    h.click(Role::Button, "大小");
    h.advance(Duration::from_millis(80));
    assert_eq!(
        h.app.browser_item_names(),
        vec![
            ("empty".to_owned(), true),
            ("sub".to_owned(), true),
            ("a.txt".to_owned(), false),
        ]
    );
    h.click(Role::Button, "大小");
    h.advance(Duration::from_millis(80));
    assert_eq!(
        h.app.browser_item_names(),
        vec![
            ("a.txt".to_owned(), false),
            ("empty".to_owned(), true),
            ("sub".to_owned(), true),
        ]
    );

    // 空白区域右键 → 查看提交记录，打开当前目录的提交历史。
    h.secondary_click_at(blank_below_rows);
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::MenuItem, "查看提交记录").is_some());
    h.click(Role::MenuItem, "查看提交记录");
    pump_until(&mut h, "browser blank view log", |app| {
        app.log_open() && !app.hub_busy()
    });
    assert!(h.find(Role::Dialog, "提交历史 · repo").is_some());
    assert!(!h.app.log_revisions().is_empty());
    h.click(Role::Button, "关闭");
    h.frame();
    assert!(!h.app.log_open());

    // 右侧列表双击目录进入 → 双击首行返回上一层。
    h.double_click(Role::Label, "▸ sub");
    pump_browser(&mut h, "sub listing", |app| {
        app.browser_item_names() == vec![("b.txt".to_owned(), false)]
    });
    assert_eq!(
        h.get(Role::TextInput, "仓库地址").node.value(),
        Some(format!("{url}/sub").as_str())
    );
    h.double_click(Role::Label, "返回上一层");
    pump_browser(&mut h, "parent row back to root", |app| {
        app.browser_item_names().len() == 3
    });
    assert_eq!(
        h.get(Role::TextInput, "仓库地址").node.value(),
        Some(url.as_str())
    );

    // 空目录中右键空白区域：弹出当前目录菜单，复制地址后菜单关闭。
    h.double_click(Role::Label, "▸ empty");
    pump_browser(&mut h, "empty listing", |app| {
        app.browser_item_names().is_empty()
    });
    let parent_rect = h.get(Role::Label, "返回上一层").rect();
    let blank = (parent_rect.x + parent_rect.w - 24.0, parent_rect.y + 150.0);
    h.secondary_click_at(blank);
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::MenuItem, "返回上一层").is_some());
    assert!(h.find(Role::MenuItem, "查看提交记录").is_some());
    assert!(h.find(Role::MenuItem, "刷新当前目录").is_some());
    assert!(h.find(Role::MenuItem, "复制当前地址").is_some());
    h.click(Role::MenuItem, "复制当前地址");
    h.advance(Duration::from_millis(120));
    assert!(h.app.status_text().contains("已复制地址"));
    assert!(h.find(Role::MenuItem, "复制当前地址").is_none());

    // 空白右键菜单同样可以返回上一层。
    h.secondary_click_at(blank);
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "返回上一层");
    pump_browser(&mut h, "blank menu back to root", |app| {
        app.browser_item_names().len() == 3
    });

    // 左侧目录树：右侧导航后根节点已自动展开；仍可手动折叠/展开，并可右键、双击进入。
    h.click(Role::Button, "折叠");
    h.advance(Duration::from_millis(80));
    assert!(
        h.find(Role::Button, "sub").is_none(),
        "折叠根节点后应隐藏子目录"
    );
    h.click(Role::Button, "展开");
    h.advance(Duration::from_millis(80));
    assert!(h.find(Role::Button, "sub").is_some(), "展开后应显示子目录");
    h.secondary_click(Role::Button, "sub");
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::MenuItem, "检出到…").is_some());
    assert!(h.find(Role::MenuItem, "查看提交记录").is_some());
    assert!(h.find(Role::MenuItem, "刷新此节点").is_some());
    assert!(h.find(Role::MenuItem, "复制地址").is_some());
    h.click(Role::MenuItem, "刷新此节点");
    pump_browser(&mut h, "tree node refresh", |app| {
        app.browser_open() && app.browser_item_names().len() == 3
    });
    h.double_click(Role::Button, "sub");
    pump_browser(&mut h, "tree double click sub", |app| {
        app.browser_item_names() == vec![("b.txt".to_owned(), false)]
    });
    assert_eq!(
        h.get(Role::TextInput, "仓库地址").node.value(),
        Some(format!("{url}/sub").as_str())
    );
    let folded_arrows = h
        .all(Role::Button)
        .into_iter()
        .filter(|button| button.name() == Some("折叠"))
        .count();
    assert!(
        folded_arrows >= 2,
        "双击左侧目录应展开该目录树节点（折叠按钮数 {folded_arrows}）"
    );
}

#[test]
fn repo_browser_search_and_resizable_columns() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping browser search/resize UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    fs::write(wc.join("alpha.txt"), "alpha\n").unwrap();
    fs::write(wc.join("notes.TXT"), "notes\n").unwrap();
    fs::write(wc.join("readme.md"), "readme\n").unwrap();
    run_svn(&wc, &["add", "alpha.txt", "notes.TXT", "readme.md"]);
    run_svn(&wc, &["commit", "-m", "search files"]);

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });
    h.click(Role::Button, "仓库浏览");
    pump_browser(&mut h, "root", |app| {
        app.browser_open() && app.browser_item_names().len() == 5
    });
    h.click(Role::Button, "名称");
    h.advance(Duration::from_millis(60));
    let root_names = |h: &Harness<WorkbenchApp>| -> Vec<String> {
        h.app
            .browser_item_names()
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    };
    assert_eq!(
        root_names(&h),
        vec!["a.txt", "alpha.txt", "notes.TXT", "readme.md", "sub"]
    );

    // 搜索当前目录：Ctrl+F 聚焦搜索框，名称大小写不敏感过滤，显示计数，上下键切换并回车打开当前匹配。
    h.shortcut(cpui::Shortcut::command('f'));
    h.advance(Duration::from_millis(30));
    let focused = h.focused().expect("Ctrl+F 后搜索框应获得焦点");
    assert_eq!(focused.name(), Some("搜索当前目录"));
    h.type_text("TXT");
    h.advance(Duration::from_millis(60));
    assert_eq!(root_names(&h), vec!["a.txt", "alpha.txt", "notes.TXT"]);
    assert!(
        h.find(Role::Label, "第 1/3 项").is_some(),
        "搜索应显示当前匹配计数"
    );
    h.key(cpui::Key::Down);
    h.advance(Duration::from_millis(40));
    assert!(h.find(Role::Label, "第 2/3 项").is_some());
    h.key(cpui::Key::Down);
    h.advance(Duration::from_millis(40));
    assert!(h.find(Role::Label, "第 3/3 项").is_some());
    h.key(cpui::Key::Up);
    h.advance(Duration::from_millis(40));
    assert!(h.find(Role::Label, "第 2/3 项").is_some());
    h.key(cpui::Key::Enter);
    let cat_key = cpui::Window::named("cat_view");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        h.advance(Duration::from_millis(60));
        if h.active_window() == cat_key
            && h.window_title_of(cat_key) == Some("查看内容 · alpha.txt")
            && !h.app.browser_busy()
            && h.all(Role::MultilineTextInput).len() == 1
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "search Enter did not open alpha.txt"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(h.simulate_system_close(cat_key));
    h.frame();
    assert!(!h.app.cat_view_open());
    assert_eq!(h.active_window(), cpui::Window::MAIN);

    // Esc 清空搜索恢复完整列表；无匹配时显示提示与计数。
    let search = h.get(Role::TextInput, "搜索当前目录").center();
    h.click_at(search);
    h.key(cpui::Key::Escape);
    h.advance(Duration::from_millis(60));
    assert_eq!(root_names(&h).len(), 5);
    assert!(
        h.get(Role::TextInput, "搜索当前目录")
            .node
            .value()
            .unwrap_or_default()
            .is_empty()
    );
    h.click_at(h.get(Role::TextInput, "搜索当前目录").center());
    h.type_text("missing");
    h.advance(Duration::from_millis(60));
    assert!(root_names(&h).is_empty());
    assert!(h.find(Role::Label, "无匹配").is_some());
    assert!(h.find(Role::Label, "没有匹配的条目").is_some());
    h.key(cpui::Key::Escape);
    h.advance(Duration::from_millis(60));
    assert_eq!(root_names(&h).len(), 5);

    // 搜索后回车进入目录：导航到新目录时清空搜索。
    h.click_at(h.get(Role::TextInput, "搜索当前目录").center());
    h.type_text("SUB");
    h.advance(Duration::from_millis(60));
    assert_eq!(root_names(&h), vec!["sub"]);
    h.key(cpui::Key::Enter);
    pump_browser(&mut h, "search enter dir", |app| {
        app.browser_item_names() == vec![("b.txt".to_owned(), false)]
    });
    assert!(
        h.get(Role::TextInput, "搜索当前目录")
            .node
            .value()
            .unwrap_or_default()
            .is_empty(),
        "进入目录后应清空搜索"
    );
    h.double_click(Role::Label, "返回上一层");
    pump_browser(&mut h, "back to root", |app| {
        app.browser_item_names().len() == 5
    });

    // 拖动“名称/后缀”分隔线调整相邻两列，总宽与排序不变；双击分隔线恢复默认列宽。
    let suffix_before = h.get(Role::Button, "后缀").rect();
    let date_before = h.get(Role::Button, "日期").rect();
    let y = suffix_before.y + suffix_before.h / 2.0;
    let boundary_x = suffix_before.x - 2.0;
    h.drag_at((boundary_x, y), (boundary_x - 40.0, y));
    for _ in 0..3 {
        h.advance(Duration::from_millis(20));
    }
    let suffix_after = h.get(Role::Button, "后缀").rect();
    assert!(
        suffix_after.x < suffix_before.x - 20.0,
        "向左拖动名称/后缀分隔线应缩窄名称列：before={suffix_before:?} after={suffix_after:?}"
    );
    let date_after = h.get(Role::Button, "日期").rect();
    assert!(
        (date_after.right() - date_before.right()).abs() < 2.0,
        "拖动列宽后总宽应保持不变：before={date_before:?} after={date_after:?}"
    );
    assert_eq!(
        root_names(&h),
        vec!["a.txt", "alpha.txt", "notes.TXT", "readme.md", "sub"],
        "拖动分隔线不应触发排序"
    );

    let reset_x = suffix_after.x - 2.0;
    let reset_y = suffix_after.y + suffix_after.h / 2.0;
    h.click_at((reset_x, reset_y));
    h.click_at((reset_x, reset_y));
    for _ in 0..3 {
        h.advance(Duration::from_millis(20));
    }
    let suffix_reset = h.get(Role::Button, "后缀").rect();
    assert!(
        (suffix_reset.x - suffix_before.x).abs() < 3.0,
        "双击分隔线应恢复默认列宽：before={suffix_before:?} reset={suffix_reset:?}"
    );
}

#[test]
fn repo_browser_keyboard_navigation() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping browser keyboard UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });

    h.click(Role::Button, "仓库浏览");
    pump_browser(&mut h, "root", |app| {
        app.browser_open() && app.browser_item_names().len() == 2
    });
    h.click(Role::Button, "名称");
    h.advance(Duration::from_millis(60));
    assert_eq!(
        h.app.browser_item_names(),
        vec![("a.txt".to_owned(), false), ("sub".to_owned(), true)]
    );
    assert!(h.get(Role::Button, "检出到…").node.is_disabled());

    // 搜索框空闲时仍由输入框拥有按键，不应驱动右侧列表。
    h.click_at(h.get(Role::TextInput, "搜索当前目录").center());
    h.advance(Duration::from_millis(30));
    h.key(cpui::Key::Down);
    h.advance(Duration::from_millis(30));
    assert!(
        h.get(Role::Button, "检出到…").node.is_disabled(),
        "搜索框聚焦时 Down 不应改变列表选中项"
    );
    h.key(cpui::Key::Escape);
    h.advance(Duration::from_millis(30));

    // 地址栏聚焦时也不应劫持方向键。
    h.click_at(h.get(Role::TextInput, "仓库地址").center());
    h.advance(Duration::from_millis(30));
    h.key(cpui::Key::Down);
    h.advance(Duration::from_millis(30));
    assert!(
        h.get(Role::Button, "检出到…").node.is_disabled(),
        "地址栏聚焦时 Down 不应改变列表选中项"
    );
    h.click_at(h.get(Role::TextInput, "搜索当前目录").center());
    h.advance(Duration::from_millis(20));
    h.key(cpui::Key::Escape);
    h.advance(Duration::from_millis(30));

    // ↑↓ 选中行并联动工具栏；Enter 打开文件预览。
    h.key(cpui::Key::Down);
    h.advance(Duration::from_millis(30));
    assert!(
        !h.get(Role::Button, "查看内容").node.is_disabled(),
        "Down 应选中第一项文件 a.txt"
    );
    h.key(cpui::Key::Down);
    h.advance(Duration::from_millis(30));
    assert!(
        !h.get(Role::Button, "检出到…").node.is_disabled(),
        "Down 应选中目录 sub"
    );
    h.key(cpui::Key::Up);
    h.advance(Duration::from_millis(30));
    assert!(
        !h.get(Role::Button, "查看内容").node.is_disabled(),
        "Up 应回到文件 a.txt"
    );
    h.key(cpui::Key::Enter);
    let cat_key = cpui::Window::named("cat_view");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        h.advance(Duration::from_millis(60));
        if h.active_window() == cat_key
            && h.window_title_of(cat_key) == Some("查看内容 · a.txt")
            && !h.app.browser_busy()
            && h.all(Role::MultilineTextInput).len() == 1
        {
            break;
        }
        assert!(Instant::now() < deadline, "Enter 未打开 a.txt 预览");
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(h.simulate_system_close(cat_key));
    h.frame();
    assert_eq!(h.active_window(), cpui::Window::MAIN);

    // Enter 进入目录，Backspace 返回上级。
    h.key(cpui::Key::Down);
    h.advance(Duration::from_millis(30));
    h.key(cpui::Key::Enter);
    pump_browser(&mut h, "keyboard enter sub", |app| {
        app.browser_item_names() == vec![("b.txt".to_owned(), false)]
    });
    assert_eq!(
        h.get(Role::TextInput, "仓库地址").node.value(),
        Some(format!("{url}/sub").as_str())
    );
    assert!(
        h.find(Role::Button, "sub").is_some(),
        "进入子目录后左侧树应展开并显示当前目录"
    );
    h.key(cpui::Key::Backspace);
    pump_browser(&mut h, "backspace to root", |app| {
        app.browser_item_names().len() == 2
    });
    assert_eq!(
        h.get(Role::TextInput, "仓库地址").node.value(),
        Some(url.as_str())
    );
    assert!(h.get(Role::Button, "检出到…").node.is_disabled());

    // Alt+← 同样返回上级；无选中项时 Up 应选中最后一项。
    h.key(cpui::Key::Down);
    h.advance(Duration::from_millis(20));
    h.key(cpui::Key::Down);
    h.advance(Duration::from_millis(30));
    h.key(cpui::Key::Enter);
    pump_browser(&mut h, "enter sub again", |app| {
        app.browser_item_names() == vec![("b.txt".to_owned(), false)]
    });
    h.shortcut(cpui::Shortcut::new(cpui::Key::Left).alt());
    pump_browser(&mut h, "alt-left to root", |app| {
        app.browser_item_names().len() == 2
    });
    h.key(cpui::Key::Up);
    h.advance(Duration::from_millis(30));
    assert!(
        !h.get(Role::Button, "检出到…").node.is_disabled(),
        "无选中项时 Up 应选中最后一项目录 sub"
    );
}

#[test]
fn repo_browser_tree_resizable_collapsible_and_persisted() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping browser tree layout UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });
    h.click(Role::Button, "仓库浏览");
    pump_browser(&mut h, "root", |app| {
        app.browser_open() && app.browser_item_names().len() == 2
    });
    let cfg_dir = tmp.path().join("cfg");
    let legacy = tmp.path().join("legacy.json");
    let saved_settings = || {
        ConfigStore::load_from(&cfg_dir, &legacy)
            .expect("config store")
            .settings()
            .clone()
    };
    let search_width = |h: &Harness<WorkbenchApp>| h.get(Role::TextInput, "搜索当前目录").rect().w;

    assert!(h.find(Role::Button, "折叠目录树").is_some());
    let handle = h.get(Role::Splitter, "调整目录树宽度").rect();
    let start_x = handle.x + handle.w / 2.0;
    let y = handle.y + handle.h / 2.0;
    let search_before = search_width(&h);

    // 向右拖动分隔条：目录树变宽、右侧列表同步变窄，松手后宽度落盘。
    h.drag_at((start_x, y), (start_x + 80.0, y));
    h.advance(Duration::from_millis(60));
    let width_after_drag = saved_settings().browser_tree_width;
    assert!(
        (width_after_drag as f32 - 316.0).abs() <= 2.0,
        "拖动 80px 后目录树宽度应约为 316，实际 {width_after_drag}"
    );
    assert!(
        search_width(&h) < search_before - 60.0,
        "目录树变宽后右侧列表应收窄"
    );

    // 拖到最小/最大边界外时被限制在允许范围内。
    let handle = h.get(Role::Splitter, "调整目录树宽度").rect();
    let x = handle.x + handle.w / 2.0;
    let y = handle.y + handle.h / 2.0;
    h.drag_at((x, y), (x - 600.0, y));
    h.advance(Duration::from_millis(40));
    assert_eq!(saved_settings().browser_tree_width, BROWSER_TREE_MIN_WIDTH);
    let handle = h.get(Role::Splitter, "调整目录树宽度").rect();
    let x = handle.x + handle.w / 2.0;
    let y = handle.y + handle.h / 2.0;
    h.drag_at((x, y), (x + 800.0, y));
    h.advance(Duration::from_millis(40));
    assert_eq!(saved_settings().browser_tree_width, BROWSER_TREE_MAX_WIDTH);

    // 拖回中等宽度，记录分隔条位置供重启后核对持久化宽度。
    let handle = h.get(Role::Splitter, "调整目录树宽度").rect();
    let x = handle.x + handle.w / 2.0;
    let y = handle.y + handle.h / 2.0;
    h.drag_at((x, y), (x - 160.0, y));
    h.advance(Duration::from_millis(60));
    let persisted_width = saved_settings().browser_tree_width;
    let expected_handle_x = h.get(Role::Splitter, "调整目录树宽度").rect().x;

    // 一键折叠目录树：分隔条与树头部隐藏，右侧列表占满全宽，状态落盘。
    let search_expanded = search_width(&h);
    h.click(Role::Button, "折叠目录树");
    h.advance(Duration::from_millis(60));
    assert!(h.find(Role::Splitter, "调整目录树宽度").is_none());
    assert!(h.find(Role::Button, "折叠目录树").is_none());
    assert!(h.find(Role::Button, "展开目录树").is_some());
    assert!(saved_settings().browser_tree_collapsed);
    assert!(
        search_width(&h) > search_expanded + persisted_width as f32 - 60.0,
        "折叠目录树后右侧列表应占满原本树与分隔条的空间"
    );

    // 重启应用：目录树折叠状态与宽度都从配置恢复。
    drop(h);
    let app2 = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut h2 = make_harness(app2);
    pump_until(&mut h2, "restart", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });
    h2.click(Role::Button, "仓库浏览");
    pump_browser(&mut h2, "restart root", |app| {
        app.browser_open() && app.browser_item_names().len() == 2
    });
    assert!(h2.find(Role::Button, "展开目录树").is_some());
    assert!(h2.find(Role::Splitter, "调整目录树宽度").is_none());
    h2.click(Role::Button, "展开目录树");
    h2.advance(Duration::from_millis(60));
    assert!(!saved_settings().browser_tree_collapsed);
    assert!(h2.find(Role::Splitter, "调整目录树宽度").is_some());
    let restored_handle = h2.get(Role::Splitter, "调整目录树宽度").rect();
    assert!(
        (restored_handle.x - expected_handle_x).abs() <= 2.0,
        "重启后应恢复持久化目录树宽度 {persisted_width}：before={expected_handle_x} after={}",
        restored_handle.x
    );
}

#[test]
fn repo_browser_tree_follows_right_navigation() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping browser tree follow UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    let dirs: Vec<String> = (0..28).map(|i| format!("d{i:02}")).collect();
    for dir in &dirs {
        fs::create_dir(wc.join(dir)).unwrap();
    }
    fs::create_dir_all(wc.join("docs/inner")).unwrap();
    fs::write(wc.join("docs/inner/note.txt"), "note\n").unwrap();
    let mut add_args = vec!["add"];
    add_args.extend(dirs.iter().map(String::as_str));
    add_args.push("docs");
    run_svn(&wc, &add_args);
    run_svn(&wc, &["commit", "-m", "tree scroll fixture"]);

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });
    h.click(Role::Button, "仓库浏览");
    pump_browser(&mut h, "root with many dirs", |app| {
        app.browser_open() && app.browser_item_names().len() == 31
    });
    assert!(
        h.find(Role::Button, "docs").is_none(),
        "根目录树未展开时不应显示深层目录 docs"
    );
    // 按名称升序后连续按 ↓ 移动选中行，列表应跟随滚动让靠后的 docs 行可见。
    h.click(Role::Button, "名称");
    h.advance(Duration::from_millis(40));
    for _ in 0..30 {
        h.key(cpui::Key::Down);
        h.advance(Duration::from_millis(10));
    }
    assert!(
        h.find(Role::Label, "▸ docs").is_some(),
        "↓ 选中靠后的目录行时右侧列表应滚动到可见区"
    );
    assert!(!h.get(Role::Button, "检出到…").node.is_disabled());

    // 右侧双击进入 docs：左侧自动展开根节点并把 docs 滚动到可见区。
    h.double_click(Role::Label, "▸ docs");
    pump_browser(&mut h, "docs listing", |app| {
        app.browser_item_names() == vec![("inner".to_owned(), true)]
    });
    assert!(
        h.find(Role::Button, "docs").is_some(),
        "右侧进入 docs 后左侧树应自动展开根目录并滚动到 docs"
    );

    // 继续进入 inner：左侧自动展开 docs，并把当前目录 inner 滚动到可见区。
    h.double_click(Role::Label, "▸ inner");
    pump_browser(&mut h, "inner listing", |app| {
        app.browser_item_names() == vec![("note.txt".to_owned(), false)]
    });
    assert!(
        h.find(Role::Button, "inner").is_some(),
        "右侧进入 inner 后左侧树应展开祖先链并滚动到 inner"
    );
    assert_eq!(
        h.get(Role::TextInput, "仓库地址").node.value(),
        Some(format!("{url}/docs/inner").as_str())
    );

    // 左侧点击目录仍切换右侧内容，且不折叠目录树。
    h.click(Role::Button, "docs");
    pump_browser(&mut h, "left click docs", |app| {
        app.browser_item_names() == vec![("inner".to_owned(), true)]
    });
    assert_eq!(
        h.get(Role::TextInput, "仓库地址").node.value(),
        Some(format!("{url}/docs").as_str())
    );
    assert!(
        h.find(Role::Button, "inner").is_some(),
        "左侧点击 docs 后其已展开的子目录仍应保留"
    );
}

fn labels_inside_dialog(harness: &Harness<WorkbenchApp>, dialog: &str, text: &str) -> usize {
    assert_eq!(harness.active_title(), dialog, "活动窗口应是差异窗口");
    let rect = harness.active_rect();
    harness
        .all(Role::Label)
        .into_iter()
        .filter(|element| {
            if element.name() != Some(text) {
                return false;
            }
            let r = element.rect();
            r.x >= rect.x
                && r.y >= rect.y
                && r.x + r.w <= rect.x + rect.w
                && r.y + r.h <= rect.y + rect.h
        })
        .count()
}

/// 找到弹窗内指定文本的可见单元格；`leftmost` 用于在左右双栏中选取对应一侧。
fn dialog_cell_rect(
    harness: &Harness<WorkbenchApp>,
    dialog: &str,
    text: &str,
    leftmost: bool,
) -> cpui::Rect {
    assert_eq!(harness.active_title(), dialog, "活动窗口应是差异窗口");
    let rect = harness.active_rect();
    let mut rects: Vec<cpui::Rect> = harness
        .all(Role::Label)
        .into_iter()
        .filter(|element| {
            if element.name() != Some(text) {
                return false;
            }
            let r = element.rect();
            r.x >= rect.x
                && r.y >= rect.y
                && r.x + r.w <= rect.x + rect.w
                && r.y + r.h <= rect.y + rect.h
        })
        .map(|element| element.rect())
        .collect();
    rects.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    if rects.is_empty() {
        let labels: Vec<String> = harness
            .all(Role::Label)
            .into_iter()
            .filter_map(|element| element.name().map(str::to_owned))
            .collect();
        panic!("弹窗 {dialog} 内找不到文本 {text:?}，现有标签：{labels:?}");
    }
    if leftmost {
        rects[0]
    } else {
        *rects.last().expect("cell rect")
    }
}

/// 在给定区域内检查主题选区底色在竖直方向连续覆盖（避免多行选区出现行距空白条纹）。
fn assert_selection_band_continuous(
    harness: &Harness<WorkbenchApp>,
    region: cpui::Rect,
    what: &str,
) -> (usize, usize) {
    let target = harness.app.current_palette().selection.hex_u32() & 0x00FF_FFFF;
    let snapshot = harness.snapshot();
    let width = snapshot.width as usize;
    let height = snapshot.height as usize;
    let x0 = (region.x.floor().max(0.0) as usize).min(width);
    let x1 = ((region.x + region.w).ceil().max(0.0) as usize).min(width);
    let y0 = (region.y.floor().max(0.0) as usize).min(height);
    let y1 = ((region.y + region.h).ceil().max(0.0) as usize).min(height);
    let mut rows = Vec::new();
    for y in y0..y1 {
        let row = &snapshot.pixels[y * width + x0..y * width + x1];
        if row.iter().any(|pixel| pixel & 0x00FF_FFFF == target) {
            rows.push(y);
        }
    }
    assert!(!rows.is_empty(), "{what} 内应出现主题选区底色");
    let (first, last) = (rows[0], *rows.last().unwrap());
    assert_eq!(
        rows.len(),
        last - first + 1,
        "{what} 的选区底色在 y={first}..={last} 之间出现空白条纹：缺少 {:?}",
        (first..=last)
            .filter(|y| !rows.contains(y))
            .collect::<Vec<_>>()
    );
    (first, last)
}

/// 扫描指定差异行在左右两半是否出现强调色像素。
fn diff_row_accent_sides(
    harness: &Harness<WorkbenchApp>,
    dialog: &str,
    cell_text: &str,
) -> (bool, bool) {
    assert_eq!(harness.active_title(), dialog, "活动窗口应是差异窗口");
    let dialog_rect = harness.active_rect();
    let cell = dialog_cell_rect(harness, dialog, cell_text, false);
    let y = ((cell.y + cell.h / 2.0).floor().max(0.0) as usize)
        .min(harness.snapshot().height as usize - 1);
    let accent = harness.app.current_palette().accent.hex_u32() & 0x00FF_FFFF;
    let snapshot = harness.snapshot();
    let width = snapshot.width as usize;
    let x0 = (dialog_rect.x.floor().max(0.0) as usize).min(width);
    let x1 = ((dialog_rect.x + dialog_rect.w).ceil().max(0.0) as usize).min(width);
    let mid = ((dialog_rect.x + dialog_rect.w / 2.0).floor().max(0.0) as usize).min(width);
    let row = &snapshot.pixels[y * width..];
    (
        row[x0..mid]
            .iter()
            .any(|pixel| pixel & 0x00FF_FFFF == accent),
        row[mid..x1]
            .iter()
            .any(|pixel| pixel & 0x00FF_FFFF == accent),
    )
}

fn assert_diff_bilateral_change_markers(
    harness: &Harness<WorkbenchApp>,
    dialog: &str,
    cell_text: &str,
) {
    let (left, right) = diff_row_accent_sides(harness, dialog, cell_text);
    assert!(left, "闪烁时修改点左侧应显示强调色标记");
    assert!(right, "闪烁时修改点右侧应显示强调色标记");
}

fn assert_diff_row_no_accent(harness: &Harness<WorkbenchApp>, dialog: &str, cell_text: &str) {
    let (left, right) = diff_row_accent_sides(harness, dialog, cell_text);
    assert!(!left, "闪烁结束后修改点左侧不应继续高亮");
    assert!(!right, "闪烁结束后修改点右侧不应继续高亮");
}

/// 返回矩形区域内出现指定背景色的所有像素列（逻辑 x 坐标）。
fn color_columns_in_rect(
    harness: &Harness<WorkbenchApp>,
    rect: cpui::Rect,
    rgb: svnwb_core::theme::Rgb,
) -> Vec<usize> {
    let target = rgb.hex_u32() & 0x00FF_FFFF;
    let snapshot = harness.snapshot();
    let width = snapshot.width as usize;
    let height = snapshot.height as usize;
    let x0 = (rect.x.floor().max(0.0) as usize).min(width);
    let x1 = ((rect.x + rect.w).ceil().max(0.0) as usize).min(width);
    let y0 = (rect.y.floor().max(0.0) as usize).min(height);
    let y1 = ((rect.y + rect.h).ceil().max(0.0) as usize).min(height);
    let mut hit = vec![false; x1.saturating_sub(x0)];
    for y in y0..y1 {
        for x in x0..x1 {
            if snapshot.pixels[y * width + x] & 0x00FF_FFFF == target {
                hit[x - x0] = true;
            }
        }
    }
    hit.iter()
        .enumerate()
        .filter_map(|(index, &on)| on.then_some(x0 + index))
        .collect()
}

/// 检查指定差异行所在整行区域是否出现目标背景色。
fn diff_row_has_color(
    harness: &Harness<WorkbenchApp>,
    dialog: &str,
    cell_text: &str,
    rgb: svnwb_core::theme::Rgb,
) -> bool {
    assert_eq!(harness.active_title(), dialog, "活动窗口应是差异窗口");
    let dialog_rect = harness.active_rect();
    let cell = dialog_cell_rect(harness, dialog, cell_text, false);
    let target = rgb.hex_u32() & 0x00FF_FFFF;
    let snapshot = harness.snapshot();
    let width = snapshot.width as usize;
    let height = snapshot.height as usize;
    let x0 = (dialog_rect.x.floor().max(0.0) as usize).min(width);
    let x1 = ((dialog_rect.x + dialog_rect.w).ceil().max(0.0) as usize).min(width);
    let y0 = (cell.y.floor().max(0.0) as usize).min(height);
    let y1 = ((cell.y + cell.h).ceil().max(0.0) as usize).min(height);
    (y0..y1).any(|y| {
        snapshot.pixels[y * width + x0..y * width + x1]
            .iter()
            .any(|pixel| pixel & 0x00FF_FFFF == target)
    })
}

#[test]
fn diff_change_navigation_centers_and_pulses_target() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping diff navigation UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    let original: String = (1..=120).map(|line| format!("line{line}\n")).collect();
    fs::write(wc.join("a.txt"), original).unwrap();
    run_svn(&wc, &["commit", "-m", "long file"]);
    let modified: String = (1..=120)
        .map(|line| {
            if line % 8 == 0 {
                format!("line{line} local\n")
            } else {
                format!("line{line}\n")
            }
        })
        .collect();
    fs::write(wc.join("a.txt"), modified).unwrap();

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut harness = make_harness(app);
    pump_until(&mut harness, "startup with long local edit", |app| {
        app.svn_url() == url
            && app.change_list().len() == 1
            && app.status_text().contains("1 项本地改动")
    });
    let row = row_names(&harness)[0].clone();
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "long diff view", |app| app.diff_view_open());
    assert_eq!(harness.app.diff_selected_change(), Some(0));
    assert_eq!(
        harness.app.diff_document().map(|doc| doc.change_count()),
        Some(15)
    );

    // 跳转到第 11 个修改点（第 88 行），目标修改块应滚到视口中间附近。
    for _ in 0..10 {
        harness.shortcut(cpui::Shortcut::new(cpui::Key::Down).alt());
    }
    assert_eq!(harness.app.diff_selected_change(), Some(10));
    let wake_during_pulse = harness.advance(Duration::from_millis(30)).wake;
    assert!(
        wake_during_pulse.is_some(),
        "跳转修改点后应安排脉冲高亮重绘"
    );
    let dialog = "差异对比 · a.txt";
    assert_eq!(harness.active_title(), dialog, "活动窗口应是差异窗口");
    let dialog_rect = harness.active_rect();
    let target = dialog_cell_rect(&harness, dialog, "line88 local", false);
    let target_y = target.y + target.h / 2.0;
    let dialog_center = dialog_rect.y + dialog_rect.h / 2.0;
    assert!(
        (target_y - dialog_center).abs() <= 120.0,
        "跳转目标应滚动到视口中间附近：target_y={target_y:.1} dialog_center={dialog_center:.1} dialog={dialog_rect:?} target={target:?}"
    );

    // 两次平缓的整行闪烁：每次 700ms，350ms、1050ms 为峰值，700ms 回落，1400ms 后完全淡出。
    let palette = harness.app.current_palette();
    let expected_left = palette.diff.deleted_bg.mix(palette.accent, 0.20);
    let expected_right = palette.diff.added_bg.mix(palette.accent, 0.20);
    let base_left = palette.diff.deleted_bg;
    let base_right = palette.diff.added_bg;
    harness.advance(Duration::from_millis(320));
    assert_diff_bilateral_change_markers(&harness, dialog, "line88 local");
    assert!(
        diff_row_has_color(&harness, dialog, "line88 local", expected_left)
            && diff_row_has_color(&harness, dialog, "line88 local", expected_right),
        "闪烁峰值时左右两栏内容整行背景都应柔和高亮"
    );
    harness.advance(Duration::from_millis(350));
    assert_diff_row_no_accent(&harness, dialog, "line88 local");
    assert!(
        diff_row_has_color(&harness, dialog, "line88 local", base_left)
            && diff_row_has_color(&harness, dialog, "line88 local", base_right),
        "两次闪烁之间整行背景应回落"
    );
    harness.advance(Duration::from_millis(350));
    assert_diff_bilateral_change_markers(&harness, dialog, "line88 local");
    assert!(
        diff_row_has_color(&harness, dialog, "line88 local", expected_left)
            && diff_row_has_color(&harness, dialog, "line88 local", expected_right),
        "第二次闪烁峰值时整行背景应再次柔和高亮"
    );
    harness.advance(Duration::from_millis(350));
    assert_diff_row_no_accent(&harness, dialog, "line88 local");
    assert!(
        diff_row_has_color(&harness, dialog, "line88 local", base_left)
            && diff_row_has_color(&harness, dialog, "line88 local", base_right)
            && !diff_row_has_color(&harness, dialog, "line88 local", expected_left)
            && !diff_row_has_color(&harness, dialog, "line88 local", expected_right),
        "闪烁结束后整行背景应恢复为普通差异行背景"
    );
    assert!(
        harness.output().wake.is_none(),
        "两次闪烁结束后不应继续安排重绘：{:?}",
        harness.output().wake
    );
}

#[test]
fn diff_inline_highlight_splits_cjk_and_falls_back_for_long_lines() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping inline diff UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, _url) = setup_repo(tmp.path());
    let old_long = format!("{}old\n", "long ".repeat(220));
    let new_long = format!("{}new\n", "long ".repeat(220));
    fs::write(wc.join("a.txt"), format!("中文行：今天晴天\n{old_long}")).unwrap();
    run_svn(&wc, &["commit", "-m", "chinese line"]);
    fs::write(wc.join("a.txt"), format!("中文行：今天雨天\n{new_long}")).unwrap();

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut harness = make_harness(app);
    pump_until(&mut harness, "startup with chinese edit", |app| {
        app.change_list().len() == 1
    });
    let row = row_names(&harness)[0].clone();
    assert!(row.contains("M 修改") && row.ends_with("a.txt"), "{row}");
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "chinese inline diff", |app| {
        app.diff_view_open()
    });

    let dialog = "差异对比 · a.txt";
    let document = harness.app.diff_document().expect("diff document");
    let modified: Vec<_> = document
        .rows
        .iter()
        .filter(|row| row.kind == svnwb_core::diff_view::DiffRowKind::Modified)
        .collect();
    assert_eq!(modified.len(), 2);

    let chinese_left = modified[0].left.as_ref().unwrap();
    let chinese_right = modified[0].right.as_ref().unwrap();
    assert_eq!(
        chinese_left
            .inline
            .iter()
            .map(|range| &chinese_left.text[range.clone()])
            .collect::<Vec<_>>(),
        vec!["晴"],
        "中文修改应只标出变化的单字"
    );
    assert_eq!(
        chinese_right
            .inline
            .iter()
            .map(|range| &chinese_right.text[range.clone()])
            .collect::<Vec<_>>(),
        vec!["雨"],
        "中文修改应只标出变化的单字"
    );
    let palette = harness.app.current_palette();
    let right_rect = dialog_cell_rect(&harness, dialog, "中文行：今天雨天", false);
    let inline_cols = color_columns_in_rect(&harness, right_rect, palette.diff.added_inline_bg);
    let row_cols = color_columns_in_rect(&harness, right_rect, palette.diff.added_bg);
    let first_inline = *inline_cols.first().expect("中文变化字应绘制行内高亮底色");
    assert!(
        row_cols.iter().any(|&x| x < first_inline),
        "中文修改行未变化部分应保留整行浅底色：row_cols={row_cols:?} inline_cols={inline_cols:?}"
    );

    let long_left = modified[1].left.as_ref().unwrap();
    let long_right = modified[1].right.as_ref().unwrap();
    assert!(long_left.inline.is_empty() && long_right.inline.is_empty());
    assert!(
        long_left.text.chars().count() > svnwb_core::diff_view::INLINE_MAX_LINE_CHARS,
        "测试行应超过行内比较阈值"
    );
}

#[test]
fn change_list_diff_log_whole_and_file_diff_workflow() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping log/diff UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    fs::write(
        wc.join("a.txt"),
        "line1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\n",
    )
    .unwrap();
    run_svn(&wc, &["commit", "-m", "second commit"]);
    // 本地两处未提交修改（相隔足够远，形成两个修改点），供改动列表双击对比。
    fs::write(
        wc.join("a.txt"),
        "line1\nline2 local\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10 local\n",
    )
    .unwrap();

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut harness = make_harness(app);
    pump_until(&mut harness, "startup with local edit", |app| {
        app.svn_url() == url
            && app.change_list().len() == 1
            && app.status_text().contains("1 项本地改动")
    });

    // 双击改动列表行 → 直接打开只读双栏差异。
    let row = row_names(&harness)[0].clone();
    assert!(row.contains("M 修改") && row.ends_with("a.txt"), "{row}");
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "change list diff", |app| app.diff_view_open());
    assert_eq!(harness.app.diff_view_title(), Some("a.txt"));
    let lines = harness.app.diff_lines();
    assert!(lines.iter().any(|line| line == "+line2 local"), "{lines:?}");
    assert!(
        lines.iter().any(|line| line == "+line10 local"),
        "{lines:?}"
    );
    assert_eq!(harness.active_title(), "差异对比 · a.txt");
    let diff_rect = harness.active_rect();
    assert!(
        diff_rect.w >= 900.0,
        "差异窗口默认应足够宽，实际 {}",
        diff_rect.w
    );

    // 双栏内容与左右行号：上下文行 line1 在左右两栏各出现一次，行号 1 也显示两次。
    assert_eq!(
        labels_inside_dialog(&harness, "差异对比 · a.txt", "line1"),
        2
    );
    assert!(labels_inside_dialog(&harness, "差异对比 · a.txt", "1") >= 2);
    let document = harness.app.diff_document().expect("diff document");
    assert_eq!(document.change_count(), 2);
    assert_eq!(harness.app.diff_selected_change(), Some(0));
    // 全量内容：两处修改之间未修改的 line6 也必须保留（不再省略未修改行）。
    assert_eq!(
        labels_inside_dialog(&harness, "差异对比 · a.txt", "line6"),
        2,
        "未修改的中间行也应在双栏中显示"
    );
    let modified = document
        .rows
        .iter()
        .find(|row| row.kind == svnwb_core::diff_view::DiffRowKind::Modified)
        .expect("modified row");
    let left = modified.left.as_ref().unwrap();
    let right = modified.right.as_ref().unwrap();
    assert_eq!(left.line_no, Some(2));
    assert_eq!(right.line_no, Some(2));
    assert!(
        left.inline.is_empty(),
        "未变化的旧行片段不应有行内高亮：{:?}",
        left.inline
    );
    assert_eq!(
        right
            .inline
            .iter()
            .map(|range| &right.text[range.clone()])
            .collect::<Vec<_>>(),
        vec!["local"],
        "英文修改应只高亮变化的单词"
    );
    let palette = harness.app.current_palette();
    let right_rect = dialog_cell_rect(&harness, "差异对比 · a.txt", "line2 local", false);
    let inline_cols = color_columns_in_rect(&harness, right_rect, palette.diff.added_inline_bg);
    let row_cols = color_columns_in_rect(&harness, right_rect, palette.diff.added_bg);
    let first_inline = *inline_cols.first().expect("修改单词应绘制行内高亮底色");
    assert!(
        row_cols.iter().any(|&x| x < first_inline),
        "未修改的 line2 应保留整行浅底色，而不是整行都使用行内高亮：row_cols={row_cols:?} inline_cols={inline_cols:?}"
    );
    let left_rect = dialog_cell_rect(&harness, "差异对比 · a.txt", "line2", true);
    assert!(
        color_columns_in_rect(&harness, left_rect, palette.diff.deleted_inline_bg).is_empty(),
        "旧行没有变化片段时不应出现行内高亮"
    );

    // 修改点导航：首尾禁用且不循环。
    assert!(harness.get(Role::Button, "上一个修改点").node.is_disabled());
    assert!(!harness.get(Role::Button, "下一个修改点").node.is_disabled());
    harness.click(Role::Button, "下一个修改点");
    harness.advance(Duration::from_millis(30));
    assert_eq!(harness.app.diff_selected_change(), Some(1));
    assert!(!harness.get(Role::Button, "上一个修改点").node.is_disabled());
    assert!(harness.get(Role::Button, "下一个修改点").node.is_disabled());
    harness.click(Role::Button, "下一个修改点");
    harness.advance(Duration::from_millis(30));
    assert_eq!(
        harness.app.diff_selected_change(),
        Some(1),
        "末尾点击下一个不应循环到开头"
    );
    harness.click(Role::Button, "上一个修改点");
    harness.advance(Duration::from_millis(30));
    assert_eq!(harness.app.diff_selected_change(), Some(0));
    harness.click(Role::Button, "上一个修改点");
    harness.advance(Duration::from_millis(30));
    assert_eq!(
        harness.app.diff_selected_change(),
        Some(0),
        "开头点击上一个不应循环到末尾"
    );
    harness.shortcut(cpui::Shortcut::new(cpui::Key::Down).alt());
    harness.advance(Duration::from_millis(30));
    assert_eq!(harness.app.diff_selected_change(), Some(1));
    harness.shortcut(cpui::Shortcut::new(cpui::Key::Down).alt());
    harness.advance(Duration::from_millis(30));
    assert_eq!(
        harness.app.diff_selected_change(),
        Some(1),
        "末尾快捷键也不应循环到开头"
    );
    harness.shortcut(cpui::Shortcut::new(cpui::Key::Up).alt());
    harness.advance(Duration::from_millis(30));
    assert_eq!(harness.app.diff_selected_change(), Some(0));

    // 差异搜索：匹配计数、上一个/下一个与匹配行定位（左右修改行各计一处）。
    let diff_search = harness.get(Role::TextInput, "搜索差异").center();
    harness.click_at(diff_search);
    harness.advance(Duration::from_millis(30));
    harness.type_text("LOCAL");
    harness.advance(Duration::from_millis(30));
    assert!(
        harness.find(Role::Label, "第 1/2 处").is_some(),
        "差异中应大小写不敏感匹配两处 local"
    );
    harness.key(cpui::Key::Enter);
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "第 2/2 处").is_some());
    harness.click(Role::Button, "下一个");
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "第 1/2 处").is_some());
    harness.click(Role::Button, "上一个");
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "第 2/2 处").is_some());
    let diff_search = harness.get(Role::TextInput, "搜索差异").center();
    harness.click_at(diff_search);
    harness.advance(Duration::from_millis(30));
    harness.type_text("zz");
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "无匹配").is_some());

    // 差异内容可像文件预览窗口那样拖选并复制。
    assert_eq!(harness.active_title(), "差异对比 · a.txt");
    let diff_dialog_rect = harness.active_rect();
    let cell = harness
        .all(Role::Label)
        .into_iter()
        .find(|element| {
            if element.name() != Some("line3") {
                return false;
            }
            let r = element.rect();
            r.x >= diff_dialog_rect.x
                && r.y >= diff_dialog_rect.y
                && r.x + r.w <= diff_dialog_rect.x + diff_dialog_rect.w
                && r.y + r.h <= diff_dialog_rect.y + diff_dialog_rect.h
        })
        .expect("差异单元格文本");
    let cell_rect = cell.rect();
    let mid_y = cell_rect.y + cell_rect.h / 2.0;
    harness.press_at((cell_rect.x + 1.0, mid_y));
    harness.move_to((cell_rect.x + cell_rect.w - 1.0, mid_y));
    harness.release_at((cell_rect.x + cell_rect.w - 1.0, mid_y));
    let copied = harness.shortcut(cpui::Shortcut::command('c'));
    assert_eq!(
        copied.clipboard.as_deref(),
        Some("line3"),
        "差异单元格文本应可拖选并复制"
    );

    // 带行内差异高亮的修改行（富文本）同样可选择复制。
    let inline_cell = harness
        .all(Role::Label)
        .into_iter()
        .find(|element| {
            if element.name() != Some("line2 local") {
                return false;
            }
            let r = element.rect();
            r.x >= diff_dialog_rect.x
                && r.y >= diff_dialog_rect.y
                && r.x + r.w <= diff_dialog_rect.x + diff_dialog_rect.w
                && r.y + r.h <= diff_dialog_rect.y + diff_dialog_rect.h
        })
        .expect("带行内差异的单元格文本");
    let inline_rect = inline_cell.rect();
    let inline_y = inline_rect.y + inline_rect.h / 2.0;
    harness.press_at((inline_rect.x + 1.0, inline_y));
    harness.move_to((inline_rect.x + inline_rect.w - 1.0, inline_y));
    harness.release_at((inline_rect.x + inline_rect.w - 1.0, inline_y));
    let copied_inline = harness.shortcut(cpui::Shortcut::command('c'));
    assert_eq!(
        copied_inline.clipboard.as_deref(),
        Some("line2 local"),
        "带行内差异的单元格文本应可拖选并复制"
    );

    // 跨行拖选：同一侧栏内从第 3 行拖到第 5 行，应复制三行文本并按行拼接。
    let left_line3 = dialog_cell_rect(&harness, "差异对比 · a.txt", "line3", true);
    let left_line5 = dialog_cell_rect(&harness, "差异对比 · a.txt", "line5", true);
    harness.press_at((left_line3.x + 1.0, left_line3.y + left_line3.h / 2.0));
    harness.move_to((
        left_line5.x + left_line5.w - 1.0,
        left_line5.y + left_line5.h / 2.0,
    ));
    harness.release_at((
        left_line5.x + left_line5.w - 1.0,
        left_line5.y + left_line5.h / 2.0,
    ));
    let copied_cross = harness.shortcut(cpui::Shortcut::command('c'));
    assert_eq!(
        copied_cross.clipboard.as_deref(),
        Some("line3\nline4\nline5"),
        "差异视图应支持同栏跨行拖选并复制"
    );
    // 跨行选区的背景应整行连续覆盖，行距处不应出现空白条纹。
    let band_top = left_line3.y;
    let band_bottom = left_line5.y + left_line5.h;
    let band_rect = cpui::Rect::new(left_line3.x, band_top, left_line3.w, band_bottom - band_top);
    let (first, last) = assert_selection_band_continuous(&harness, band_rect, "差异跨行选区");
    assert!(
        last - first + 1 >= 60,
        "三行差异选区应覆盖约 72px 的整行高度，实际 {}px",
        last - first + 1
    );

    // 反向跨行拖选（右下到左上），并跨越带行内差异的富文本单元格。
    let right_line1 = dialog_cell_rect(&harness, "差异对比 · a.txt", "line1", false);
    let right_line2 = dialog_cell_rect(&harness, "差异对比 · a.txt", "line2 local", false);
    harness.press_at((
        right_line2.x + right_line2.w - 1.0,
        right_line2.y + right_line2.h / 2.0,
    ));
    harness.move_to((right_line1.x + 1.0, right_line1.y + right_line1.h / 2.0));
    harness.release_at((right_line1.x + 1.0, right_line1.y + right_line1.h / 2.0));
    let copied_reverse = harness.shortcut(cpui::Shortcut::command('c'));
    assert_eq!(
        copied_reverse.clipboard.as_deref(),
        Some("line1\nline2 local"),
        "反向跨行拖选应按文档顺序复制"
    );

    // Shift 点击可把选区从锚点扩展到目标行。
    harness.click_at((left_line3.x + 1.0, left_line3.y + left_line3.h / 2.0));
    let left_line7 = dialog_cell_rect(&harness, "差异对比 · a.txt", "line7", true);
    harness.hold_shift(true);
    harness.click_at((
        left_line7.x + left_line7.w - 1.0,
        left_line7.y + left_line7.h / 2.0,
    ));
    harness.hold_shift(false);
    let copied_shift = harness.shortcut(cpui::Shortcut::command('c'));
    assert_eq!(
        copied_shift.clipboard.as_deref(),
        Some("line3\nline4\nline5\nline6\nline7"),
        "Shift 点击应扩展跨行选区"
    );

    // Ctrl/Cmd+A 全选当前侧栏（有选区时沿用选区所在侧，默认左侧）。
    harness.shortcut(cpui::Shortcut::command('a'));
    let copied_all_key = harness.shortcut(cpui::Shortcut::command('c'));
    assert_eq!(
        copied_all_key.clipboard.as_deref(),
        Some("line1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10"),
        "全选快捷键应选中当前侧栏全部文本"
    );
    let right_line1_for_all = dialog_cell_rect(&harness, "差异对比 · a.txt", "line1", false);
    harness.click_at((
        right_line1_for_all.x + 1.0,
        right_line1_for_all.y + right_line1_for_all.h / 2.0,
    ));
    harness.shortcut(cpui::Shortcut::command('a'));
    let copied_all_right = harness.shortcut(cpui::Shortcut::command('c'));
    assert_eq!(
        copied_all_right.clipboard.as_deref(),
        Some("line1\nline2 local\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10 local"),
        "在右侧栏触发全选快捷键应选中右侧栏全部文本"
    );

    // 双击选词、右键菜单（复制/全选）同样可用，且不会关闭差异窗口。
    harness.double_click(Role::Label, "line2 local");
    let copied_word = harness.shortcut(cpui::Shortcut::command('c'));
    assert_eq!(
        copied_word.clipboard.as_deref(),
        Some("local"),
        "双击应选中单词并可复制"
    );
    let menu_cell = harness
        .all(Role::Label)
        .into_iter()
        .find(|element| {
            if element.name() != Some("line1") {
                return false;
            }
            let r = element.rect();
            r.x >= diff_dialog_rect.x
                && r.y >= diff_dialog_rect.y
                && r.x + r.w <= diff_dialog_rect.x + diff_dialog_rect.w
                && r.y + r.h <= diff_dialog_rect.y + diff_dialog_rect.h
        })
        .expect("差异单元格文本");
    let menu_rect = menu_cell.rect();
    harness.secondary_click_at((menu_rect.x + 4.0, menu_rect.y + menu_rect.h / 2.0));
    harness.advance(Duration::from_millis(30));
    let menu_items: Vec<String> = harness
        .all(Role::MenuItem)
        .iter()
        .filter_map(|element| element.name().map(str::to_owned))
        .collect();
    assert!(
        menu_items.iter().any(|name| name == "Copy")
            && menu_items.iter().any(|name| name == "Select All"),
        "右键应打开文本菜单（复制/全选），实际：{menu_items:?}"
    );
    assert!(harness.app.diff_view_open(), "右键菜单不应关闭差异窗口");
    harness.key(cpui::Key::Escape);
    harness.advance(Duration::from_millis(30));
    assert!(
        harness.app.diff_view_open(),
        "关闭右键菜单后差异窗口应仍然打开"
    );

    // 右键菜单“Copy”：保留当前跨行选区并复制到剪贴板。
    // 先把剪贴板改成其他内容，再通过菜单复制跨行选区，并清掉选区后读取剪贴板验证。
    harness.advance(Duration::from_millis(600));
    harness.double_click(Role::Label, "line2 local");
    let copied_local = harness.shortcut(cpui::Shortcut::command('c'));
    assert_eq!(copied_local.clipboard.as_deref(), Some("local"));
    harness.press_at((left_line3.x + 1.0, left_line3.y + left_line3.h / 2.0));
    harness.move_to((
        left_line5.x + left_line5.w - 1.0,
        left_line5.y + left_line5.h / 2.0,
    ));
    harness.release_at((
        left_line5.x + left_line5.w - 1.0,
        left_line5.y + left_line5.h / 2.0,
    ));
    let left_line4 = dialog_cell_rect(&harness, "差异对比 · a.txt", "line4", true);
    harness.secondary_click_at((left_line4.x + 4.0, left_line4.y + left_line4.h / 2.0));
    harness.advance(Duration::from_millis(30));
    let copied_menu = harness.click(Role::MenuItem, "Copy");
    harness.advance(Duration::from_millis(30));
    assert!(harness.app.diff_view_open(), "菜单复制后差异窗口应保持打开");
    assert_eq!(
        copied_menu.clipboard.as_deref(),
        Some("line3\nline4\nline5"),
        "右键菜单 Copy 应复制跨行选区"
    );

    // 右键菜单“Select All”：选中当前侧栏的全部文本。
    let left_line1 = dialog_cell_rect(&harness, "差异对比 · a.txt", "line1", true);
    harness.secondary_click_at((left_line1.x + 4.0, left_line1.y + left_line1.h / 2.0));
    harness.advance(Duration::from_millis(30));
    harness.click(Role::MenuItem, "Select All");
    harness.advance(Duration::from_millis(30));
    let copied_all = harness.shortcut(cpui::Shortcut::command('c'));
    assert_eq!(
        copied_all.clipboard.as_deref(),
        Some("line1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10"),
        "右键菜单 Select All 应选中当前侧栏全部行"
    );

    // 独立差异窗口：去掉右下角的放大/关闭按钮，仅保留系统标题栏控件；
    // 列标题显示版本号（本地修改右侧显示“工作区”），不显示 ---/+++ 文件头。
    assert!(harness.find(Role::Button, "复制全部").is_none());
    for removed in ["放大", "还原", "关闭"] {
        assert!(
            harness.find(Role::Button, removed).is_none(),
            "差异窗口不应再有“{removed}”按钮"
        );
    }
    let left_rev = harness.app.change_list().items()[0].revision.clone();
    let left_label = format!("r{left_rev}");
    assert!(
        harness.find(Role::Label, &left_label).is_some(),
        "左侧列头应显示工作副本基线版本号 {left_label}，实际标签: {}",
        harness
            .all(Role::Label)
            .into_iter()
            .filter_map(|element| element.name().map(str::to_owned))
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert!(
        harness.find(Role::Label, "工作区").is_some(),
        "本地修改右侧列头应显示工作区"
    );
    assert!(harness.find(Role::Label, "旧版（左侧）").is_none());
    assert!(harness.find(Role::Label, "新版（右侧）").is_none());
    let document = harness.app.diff_document().expect("diff document");
    assert!(
        document.rows.iter().all(|row| row
            .full_text()
            .is_none_or(|text| !text.starts_with("---") && !text.starts_with("+++"))),
        "差异正文不应显示 ---/+++ 文件头"
    );
    let diff_key = harness.active_window();
    let normal_rect = harness.active_rect();
    let normal_position = harness.window_position_of(diff_key);
    assert_eq!(
        (normal_rect.w.round() as i32, normal_rect.h.round() as i32),
        (1120, 640),
        "默认差异窗口尺寸应来自配置常量"
    );
    harness.activate(cpui::Window::MAIN);
    harness.resize(1440, 900);
    assert!(harness.app.diff_view_open(), "主窗口缩放不应关闭差异窗口");
    harness.activate(diff_key);
    assert_eq!(
        harness.active_rect(),
        normal_rect,
        "主窗口缩放不应改变差异窗口尺寸"
    );
    assert_eq!(
        harness.window_position_of(diff_key),
        normal_position,
        "主窗口缩放不应改变差异窗口位置"
    );
    harness.simulate_window_maximized(diff_key, true);
    harness.advance(Duration::from_millis(30));
    assert!(
        harness.active_maximized(),
        "系统最大化后差异窗口应处于最大化"
    );
    for removed in ["放大", "还原", "关闭"] {
        assert!(harness.find(Role::Button, removed).is_none());
    }
    let expanded_rect = harness.active_rect();
    assert!(
        expanded_rect.w > normal_rect.w + 200.0,
        "最大化的差异窗口应明显加宽：{normal_rect:?} -> {expanded_rect:?}"
    );
    assert!(
        expanded_rect.h > normal_rect.h + 100.0,
        "最大化的差异窗口应明显加高：{normal_rect:?} -> {expanded_rect:?}"
    );
    // 最大化状态下主窗口尺寸变化也不影响差异窗口。
    harness.activate(cpui::Window::MAIN);
    harness.resize(1680, 1020);
    harness.activate(diff_key);
    assert_eq!(
        harness.active_rect(),
        expanded_rect,
        "最大化差异窗口尺寸不应随主窗口缩放变化"
    );
    harness.simulate_window_maximized(diff_key, false);
    harness.advance(Duration::from_millis(30));
    assert!(!harness.active_maximized(), "系统还原后应退出最大化");
    let restored_rect = harness.active_rect();
    assert!(
        (restored_rect.w - normal_rect.w).abs() <= 1.0
            && (restored_rect.h - normal_rect.h).abs() <= 1.0,
        "还原后应回到最大化前的普通尺寸：{normal_rect:?} -> {restored_rect:?}"
    );
    // 恢复主窗口测试尺寸，供后续弹窗测试使用。
    harness.activate(cpui::Window::MAIN);
    harness.resize(1120, 780);
    harness.activate(diff_key);

    assert!(harness.simulate_system_close(diff_key));
    harness.frame();
    assert!(!harness.app.diff_view_open());

    // 工作副本页“显示日志” → 两条提交（r2、r1 最新在前）
    harness.click(Role::Button, "显示日志");
    pump_until(&mut harness, "log dialog", |app| {
        app.log_open() && app.log_revisions().len() == 2
    });
    assert_eq!(harness.app.log_revisions(), vec!["2", "1"]);
    let log_dialog = harness
        .find(Role::Dialog, "提交历史 · wc")
        .expect("log dialog");
    assert!(
        log_dialog.rect().w >= 860.0,
        "提交历史弹窗应加宽，实际 {}",
        log_dialog.rect().w
    );

    // 未选文件时“对比改动” → 整版本 r2 相比 r1（始终内置）
    harness.click(Role::Button, "对比改动");
    pump_until(&mut harness, "whole log diff", |app| {
        app.diff_view_open() && app.log_open() && !app.hub_busy()
    });
    let title = harness.app.diff_view_title().unwrap_or_default().to_owned();
    assert!(title.contains("r2 相比上一版本 r1"), "{title}");
    let lines = harness.app.diff_lines();
    assert!(lines.iter().any(|line| line == "+line2"), "{lines:?}");
    assert!(
        harness.find(Role::Label, "r1").is_some() && harness.find(Role::Label, "r2").is_some(),
        "整版本对比列头应显示前后版本号"
    );
    assert!(harness.simulate_system_close(diff_key));
    harness.frame();
    assert!(!harness.app.diff_view_open());
    assert!(harness.app.log_open(), "关闭对比窗口后提交历史状态应保留");
    harness.advance(Duration::from_millis(140));
    assert!(
        harness.find(Role::Dialog, "提交历史 · wc").is_some(),
        "关闭对比窗口后应恢复提交历史弹窗"
    );

    // 历史弹窗恢复后直接选中 r2 的文件行 → “对比改动”走单文件对比
    let path_label = harness
        .all(Role::Label)
        .into_iter()
        .find(|e| e.name().is_some_and(|n| n == "M /a.txt"))
        .expect("log path row label");
    harness.click_at(path_label.center());
    harness.advance(Duration::from_millis(40));
    assert_eq!(harness.app.log_selected_path().as_deref(), Some("/a.txt"));
    harness.click(Role::Button, "对比改动");
    pump_until(&mut harness, "file log diff", |app| app.diff_view_open());
    let title = harness.app.diff_view_title().unwrap_or_default().to_owned();
    assert!(
        title.contains("r2 相比上一版本 r1") && title.contains("a.txt"),
        "{title}"
    );
    let lines = harness.app.diff_lines();
    assert!(lines.iter().any(|line| line == "+line2"), "{lines:?}");
    assert!(
        !lines.iter().any(|line| line.contains("b.txt")),
        "单文件对比不应包含其他文件: {lines:?}"
    );
    assert!(harness.simulate_system_close(diff_key));
    harness.frame();
    assert!(!harness.app.diff_view_open());
    assert!(
        harness.app.log_open(),
        "关闭单文件对比窗口后提交历史状态也应保留"
    );
    harness.advance(Duration::from_millis(140));
    assert!(harness.find(Role::Dialog, "提交历史 · wc").is_some());
    assert_eq!(harness.app.log_selected_path().as_deref(), Some("/a.txt"));
}

#[test]
fn diff_window_shows_full_content_at_first_change_without_file_headers() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping full-content diff UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    let before: String = (1..=120)
        .map(|line| format!("context line {line:03}\n"))
        .collect();
    fs::write(wc.join("a.txt"), &before).unwrap();
    run_svn(&wc, &["commit", "-m", "long file"]);
    let after: String = (1..=120)
        .map(|line| match line {
            100 => "changed new line 100\n".to_owned(),
            120 => "changed new line 120\n".to_owned(),
            _ => format!("context line {line:03}\n"),
        })
        .collect();
    fs::write(wc.join("a.txt"), after).unwrap();

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut harness = make_harness(app);
    pump_until(&mut harness, "startup with long local edit", |app| {
        app.svn_url() == url
            && app.change_list().len() == 1
            && app.status_text().contains("1 项本地改动")
    });
    let left_rev = harness.app.change_list().items()[0].revision.clone();
    let row = row_names(&harness)[0].clone();
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "long file diff", |app| app.diff_view_open());

    // 打开后自动定位到第一个修改点（第 100 行），而不是停在文件开头。
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.advance(Duration::from_millis(60));
        if harness.find(Role::Label, "changed new line 100").is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "差异窗口未自动定位到第一个修改点，现有标签：{:?}",
            harness
                .all(Role::Label)
                .into_iter()
                .filter_map(|element| element.name().map(str::to_owned))
                .collect::<Vec<_>>()
        );
    }
    assert_eq!(
        labels_inside_dialog(&harness, "差异对比 · a.txt", "changed new line 100"),
        1
    );
    assert_eq!(
        labels_inside_dialog(&harness, "差异对比 · a.txt", "context line 001"),
        0,
        "打开时应滚动到首个修改点附近，而不是显示文件第一行"
    );
    let hint = harness
        .get(Role::Label, "只读双栏对比 · Alt+↑ / Alt+↓ 切换修改点")
        .rect();
    let dialog = harness.active_rect();
    assert!(
        dialog.h - (hint.y + hint.h) <= 40.0,
        "底部提示应贴近窗口底部，列表占满剩余高度，不应留下大块空白：hint={hint:?} window={dialog:?}"
    );
    assert_eq!(
        labels_inside_dialog(&harness, "差异对比 · a.txt", "changed new line 120"),
        0,
        "第二个修改点不应处于初始视口内"
    );

    // 列头显示版本号与工作区；不显示旧版/新版或 ---/+++ 文件头。
    let left_label = format!("r{left_rev}");
    assert!(harness.find(Role::Label, &left_label).is_some());
    assert!(harness.find(Role::Label, "工作区").is_some());
    assert!(harness.find(Role::Label, "旧版（左侧）").is_none());
    assert!(harness.find(Role::Label, "新版（右侧）").is_none());
    let document = harness.app.diff_document().expect("diff document");
    assert_eq!(document.change_count(), 2);
    assert_eq!(document.change_rows.first().copied(), Some(99));
    assert_eq!(
        document.rows.len(),
        120,
        "完整内容应包含全部 120 行（未修改行不省略）"
    );
    assert!(
        document.rows.iter().all(
            |row| row.full_text().is_none_or(|text| !text.starts_with("---")
                && !text.starts_with("+++")
                && !text.starts_with("Index:")
                && !text.starts_with("==")
                && !text.starts_with("@@"))
        ),
        "文件头与 hunk 头不应进入双栏正文"
    );
    let middle = document
        .rows
        .iter()
        .find_map(|row| {
            let left = row.left.as_ref()?;
            (left.text == "context line 060").then_some(left)
        })
        .expect("未修改的中间行应保留在文档中");
    assert_eq!(middle.line_no, Some(60));
    let context_before = document
        .rows
        .iter()
        .filter(|row| row.kind == svnwb_core::diff_view::DiffRowKind::Context)
        .count();
    assert_eq!(
        context_before, 118,
        "除两处修改外其余 118 行都应以上下文行完整保留"
    );
}

#[test]
fn unversioned_file_opens_synthetic_two_column_diff() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping unversioned diff UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, _url) = setup_repo(tmp.path());
    fs::write(wc.join("notes.txt"), "alpha\nbeta\n").unwrap();
    fs::write(
        wc.join("blob.bin"),
        b"\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00",
    )
    .unwrap();

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut harness = make_harness(app);
    pump_until(&mut harness, "startup with unversioned file", |app| {
        app.change_list().len() == 2
    });
    let row = row_names(&harness)
        .into_iter()
        .find(|name| name.ends_with("notes.txt"))
        .expect("notes row");
    assert!(
        row.contains("? 未版本控制") && row.ends_with("notes.txt"),
        "{row}"
    );
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "unversioned diff", |app| app.diff_view_open());
    assert_eq!(harness.app.diff_view_title(), Some("notes.txt（新增文件）"));
    let lines = harness.app.diff_lines();
    assert!(lines.iter().any(|line| line == "+alpha"), "{lines:?}");
    assert!(lines.iter().any(|line| line == "+beta"), "{lines:?}");
    let document = harness.app.diff_document().expect("diff document");
    assert_eq!(document.change_count(), 1);
    let added = document
        .rows
        .iter()
        .find(|row| row.kind == svnwb_core::diff_view::DiffRowKind::Added)
        .expect("added row");
    assert!(added.left.is_none(), "新增行左侧应为空");
    let right = added.right.as_ref().unwrap();
    assert_eq!((right.line_no, right.text.as_str()), (Some(1), "alpha"));
    assert_eq!(
        labels_inside_dialog(&harness, "差异对比 · notes.txt（新增文件）", "alpha"),
        1
    );
    assert!(harness.find(Role::Label, "工作区").is_some());
    assert!(harness.simulate_system_close(cpui::Window::named("diff_view")));
    harness.frame();
    assert!(!harness.app.diff_view_open());

    // 二进制新增/未版本控制文件：仅显示提示行，不渲染内容。
    let row = row_names(&harness)
        .into_iter()
        .find(|name| name.ends_with("blob.bin"))
        .expect("blob row");
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "binary unversioned diff", |app| {
        app.diff_view_open()
    });
    assert_eq!(harness.app.diff_view_title(), Some("blob.bin（新增文件）"));
    assert_eq!(
        harness.app.diff_lines(),
        vec!["（二进制文件，不显示差异）".to_owned()]
    );
    let document = harness.app.diff_document().expect("diff document");
    assert_eq!(document.change_count(), 0);
    assert_eq!(
        document.rows[0].full_text(),
        Some("（二进制文件，不显示差异）")
    );
    assert!(harness.find(Role::Label, "（没有差异）").is_none());
    assert!(
        harness
            .find(Role::Label, "（二进制文件，不显示差异）")
            .is_some()
    );
    assert!(harness.simulate_system_close(cpui::Window::named("diff_view")));
    harness.frame();
    assert!(!harness.app.diff_view_open());
}

#[test]
fn log_file_context_menu_compares_selected_file() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping log context menu UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    fs::write(wc.join("a.txt"), "line1\nline2\n").unwrap();
    run_svn(&wc, &["commit", "-m", "second commit"]);

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });
    h.click(Role::Button, "显示日志");
    pump_until(&mut h, "log dialog", |app| {
        app.log_open() && app.log_revisions().len() == 2
    });
    let path_center = |harness: &Harness<WorkbenchApp>| {
        let label = harness
            .all(Role::Label)
            .into_iter()
            .find(|e| e.name().is_some_and(|n| n == "M /a.txt"))
            .expect("log path row label");
        label.center()
    };
    let center = path_center(&h);
    h.click_at(center);
    h.advance(Duration::from_millis(40));
    assert_eq!(h.app.log_selected_path().as_deref(), Some("/a.txt"));

    // 改动文件行右键菜单：单一“对比改动”入口，不再有对比方式子菜单。
    h.secondary_click_at(center);
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::MenuItem, "对比改动").is_some());
    assert!(h.find(Role::MenuItem, "对比方式").is_none());
    assert!(h.find(Role::MenuItem, "用 meld 对比").is_none());
    assert!(h.find(Role::MenuItem, "用内置窗口对比").is_none());
    h.click(Role::MenuItem, "对比改动");
    pump_until(&mut h, "log context diff", |app| {
        app.diff_view_open() && app.log_open() && !app.hub_busy()
    });
    let title = h.app.diff_view_title().unwrap_or_default().to_owned();
    assert!(title.contains("a.txt"), "{title}");
    assert!(
        h.app.diff_lines().iter().any(|line| line == "+line2"),
        "{:?}",
        h.app.diff_lines()
    );
    assert!(h.simulate_system_close(cpui::Window::named("diff_view")));
    h.frame();
    assert!(!h.app.diff_view_open());
    assert!(h.app.log_open());
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::Dialog, "提交历史 · wc").is_some());
    assert_eq!(h.app.log_selected_path().as_deref(), Some("/a.txt"));
}

#[test]
fn log_panel_auto_expands_during_svn_and_collapses_after_unless_manual() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping log panel auto test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, _url) = setup_repo(tmp.path());
    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut harness = make_harness(app);
    pump_until(&mut harness, "startup", |app| {
        app.status_text().contains("工作副本干净") && app.svn_url().starts_with("file://")
    });
    assert!(
        !harness.app.log_panel_expanded(),
        "启动完成后应自动折叠终端面板"
    );

    // 手动展开后执行 SVN 命令：执行期间保持展开，完成后不再自动折叠。
    let log_button = harness
        .all(Role::Button)
        .into_iter()
        .find(|e| e.name().is_some_and(|name| name.contains("终端 ·")))
        .expect("terminal toggle button");
    harness.click_at(log_button.center());
    harness.frame();
    assert!(harness.app.log_panel_expanded());
    click_more_menu_item(&mut harness, "刷新");
    assert!(harness.app.log_panel_expanded());
    pump_until(&mut harness, "manual-open refresh", |app| {
        app.svn_url().starts_with("file://") && !app.hub_busy()
    });
    assert!(
        harness.app.log_panel_expanded(),
        "执行前已手动展开的终端，完成后应保持展开"
    );

    // 手动收起，再执行 SVN 命令：执行期间自动展开，完成后自动折叠。
    let log_button = harness
        .all(Role::Button)
        .into_iter()
        .find(|e| e.name().is_some_and(|name| name.contains("终端 ·")))
        .expect("terminal toggle button");
    harness.click_at(log_button.center());
    harness.frame();
    assert!(!harness.app.log_panel_expanded());
    harness.click(Role::Button, "更新");
    assert!(
        harness.app.log_panel_expanded(),
        "开始执行 SVN 命令后应自动展开终端"
    );
    pump_until(&mut harness, "auto collapse update", |app| {
        app.toast_text() == Some("更新完成")
    });
    assert!(
        !harness.app.log_panel_expanded(),
        "任务全部完成后应自动折叠终端"
    );
    assert!(harness.app.log_text().contains("svn --non-interactive"));
    // 不再提供日志文件入口/文件相关按钮
    assert!(harness.find(Role::Button, "日志文件").is_none());
}

#[test]
fn repo_browser_address_bar_decodes_percent_encoded_paths() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping decoded address UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    fs::create_dir_all(wc.join("中文目录")).unwrap();
    fs::write(wc.join("中文目录/说明.txt"), "内容\n").unwrap();
    run_svn(&wc, &["add", "中文目录"]);
    run_svn(&wc, &["commit", "-m", "add chinese dir"]);
    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });

    h.click(Role::Button, "仓库浏览");
    pump_until(&mut h, "root list", |app| {
        !app.browser_busy()
            && app
                .browser_item_names()
                .iter()
                .any(|(name, is_dir)| name == "中文目录" && *is_dir)
    });
    // 双击中文目录：内部 URL 仍带 %E4...，地址栏必须显示解码后的中文路径
    h.double_click(Role::Label, "▸ 中文目录");
    pump_until(&mut h, "chinese dir list", |app| {
        !app.browser_busy()
            && app
                .browser_item_names()
                .iter()
                .any(|(name, _)| name == "说明.txt")
    });
    let input = h.get(Role::TextInput, "仓库地址");
    let shown = input.node.value().unwrap_or_default().to_owned();
    assert_eq!(
        shown,
        format!("{url}/中文目录"),
        "地址栏应显示解码后的路径: {shown}"
    );
    assert!(!shown.contains('%'), "地址栏不应包含百分号编码: {shown}");

    // 手动粘贴百分号编码的 URL 点“转到”，地址栏显示解码结果且列表正常读取
    let encoded = format!("{url}/%E4%B8%AD%E6%96%87%E7%9B%AE%E5%BD%95");
    let input_center = h.get(Role::TextInput, "仓库地址").center();
    h.click_at(input_center);
    h.shortcut(cpui::Shortcut::command('a'));
    h.advance(Duration::from_millis(30));
    h.type_text(&encoded);
    h.advance(Duration::from_millis(60));
    h.click(Role::Button, "转到");
    pump_until(&mut h, "encoded go", |app| {
        !app.browser_busy()
            && app
                .browser_item_names()
                .iter()
                .any(|(name, _)| name == "说明.txt")
    });
    let input = h.get(Role::TextInput, "仓库地址");
    let shown = input.node.value().unwrap_or_default().to_owned();
    assert_eq!(
        shown,
        format!("{url}/中文目录"),
        "转到后地址栏应解码: {shown}"
    );
    assert!(
        !shown.contains('%'),
        "转到后地址栏不应包含百分号编码: {shown}"
    );
}

#[test]
fn cat_dialog_syntax_highlighting_survives_search_and_encoding_switch() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping cat syntax UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    assert!(
        Command::new("svnadmin")
            .args(["create", repo.to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );
    let url = format!("file://{}", repo.display());
    let seed = tmp.path().join("seed");
    let out = Command::new("svn")
        .args(["checkout", &url, seed.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    fs::write(
        seed.join("main.cpp"),
        "// 示例\n#include <vector>\nint add(int a, int b) {\n    return a + b + 42;\n}\n",
    )
    .unwrap();
    fs::write(
        seed.join("script.py"),
        "@cache\ndef greet(name: str) -> str:\n    \"\"\"你好\"\"\"\n    return f\"hi {name}\" # 注释\n",
    )
    .unwrap();
    run_svn(&seed, &["add", "main.cpp", "script.py"]);
    run_svn(&seed, &["commit", "-m", "add code samples"]);

    let app = build_app(tmp.path(), Some(&seed), hub_for(tmp.path(), "svn"));
    let mut harness = make_harness(app);
    pump_until(&mut harness, "startup", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });

    harness.click(Role::Button, "仓库浏览");
    pump_browser(&mut harness, "code listing", |app| {
        app.browser_open() && app.browser_item_names().len() == 2
    });
    let names = harness.app.browser_item_names();
    assert!(
        names
            .iter()
            .any(|(name, is_dir)| name == "main.cpp" && !is_dir),
        "{names:?}"
    );
    assert!(
        names
            .iter()
            .any(|(name, is_dir)| name == "script.py" && !is_dir),
        "{names:?}"
    );

    // 打开 C++ 文件：独立预览窗口内语法高亮前景色与搜索高亮并存，搜索计数/跳转不受影响
    let main_key = cpui::Window::MAIN;
    let cat_key = cpui::Window::named("cat_view");
    harness.double_click(Role::Label, "  main.cpp");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.advance(Duration::from_millis(60));
        if harness.active_window() == cat_key
            && harness.window_title_of(cat_key) == Some("查看内容 · main.cpp")
            && !harness.app.browser_busy()
            && harness.find(Role::Label, "共 5 行").is_some()
        {
            break;
        }
        assert!(Instant::now() < deadline, "cpp cat window did not appear");
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(harness.find(Role::Label, "共 5 行").is_some());
    assert!(harness.find(Role::Button, "编码").is_some());
    for kind in [
        svnwb_app::syntax::TokenKind::Macro,
        svnwb_app::syntax::TokenKind::Comment,
        svnwb_app::syntax::TokenKind::Keyword,
        svnwb_app::syntax::TokenKind::Type,
        svnwb_app::syntax::TokenKind::Function,
        svnwb_app::syntax::TokenKind::Number,
        svnwb_app::syntax::TokenKind::String,
    ] {
        assert!(
            syntax_pixels_in_textarea(&harness, kind) >= 5,
            "C++ 弹窗未以语法色绘制 {kind:?}"
        );
    }

    harness.shortcut(cpui::Shortcut::command('f'));
    harness.advance(Duration::from_millis(30));
    assert_eq!(
        harness
            .focused()
            .and_then(|focused| focused.name().map(str::to_owned)),
        Some("搜索内容".to_owned())
    );
    harness.type_text("return");
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "第 1/1 处").is_some());
    // 切换编码后语法缓存失效并重建，弹窗仍保持稳定；再切回自动识别
    harness.click(Role::Button, "编码");
    harness.advance(Duration::from_millis(30));
    harness.click(Role::MenuItem, "GB18030");
    harness.advance(Duration::from_millis(30));
    assert!(
        harness.all(Role::Label).iter().any(|label| {
            label
                .name()
                .is_some_and(|name| name.contains("编码 GB18030"))
        }),
        "切换编码后状态说明应显示所选编码"
    );
    assert_eq!(
        harness.window_title_of(cat_key),
        Some("查看内容 · main.cpp")
    );
    assert!(harness.find(Role::Label, "第 1/1 处").is_some());
    harness.click(Role::Button, "编码");
    harness.advance(Duration::from_millis(30));
    harness.click(Role::MenuItem, "自动识别");
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "共 5 行").is_some());
    harness.frame();
    assert!(
        syntax_pixels_in_textarea(&harness, svnwb_app::syntax::TokenKind::Type) >= 5,
        "切换编码后语法高亮应重新绘制"
    );

    harness.key(cpui::Key::Escape);
    assert!(!harness.app.cat_view_open());
    assert!(!harness.is_window_open(cat_key));
    assert_eq!(harness.active_window(), main_key);
    harness.frame();

    // 打开 Python 文件同样在独立窗口正常显示并支持搜索
    harness.double_click(Role::Label, "  script.py");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.advance(Duration::from_millis(60));
        if harness.active_window() == cat_key
            && harness.window_title_of(cat_key) == Some("查看内容 · script.py")
            && !harness.app.browser_busy()
            && harness.find(Role::Label, "共 4 行").is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "python cat window did not appear"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(harness.find(Role::Label, "共 4 行").is_some());
    for kind in [
        svnwb_app::syntax::TokenKind::Macro,
        svnwb_app::syntax::TokenKind::Comment,
        svnwb_app::syntax::TokenKind::Keyword,
        svnwb_app::syntax::TokenKind::Type,
        svnwb_app::syntax::TokenKind::Function,
        svnwb_app::syntax::TokenKind::String,
    ] {
        assert!(
            syntax_pixels_in_textarea(&harness, kind) >= 5,
            "Python 弹窗未以语法色绘制 {kind:?}"
        );
    }
    harness.shortcut(cpui::Shortcut::command('f'));
    harness.advance(Duration::from_millis(30));
    harness.type_text("greet");
    harness.advance(Duration::from_millis(30));
    assert!(harness.find(Role::Label, "第 1/1 处").is_some());
    assert!(harness.simulate_system_close(cat_key));
    harness.frame();
    assert!(!harness.app.cat_view_open());
    assert_eq!(harness.active_window(), main_key);
}

#[test]
fn change_list_context_menu_opens_external_program_and_reports_failure() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping external open UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    fs::write(wc.join("a.txt"), "line1\nline2\n").unwrap();
    fs::remove_file(wc.join("sub/b.txt")).unwrap();

    let opened_log = tmp.path().join("opened.log");
    let opener = tmp.path().join("fake-opener.sh");
    let write_opener = |body: &str| {
        fs::write(&opener, body).unwrap();
        fs::set_permissions(&opener, fs::Permissions::from_mode(0o755)).unwrap();
    };
    write_opener(&format!(
        "#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\n",
        opened_log.display()
    ));

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"))
        .with_external_opener(opener.clone());
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.svn_url() == url && app.change_list().len() == 2
    });
    let names = row_names(&h);
    let modified = names
        .iter()
        .find(|name| name.contains("M 修改") && name.ends_with("a.txt"))
        .expect("modified a.txt row")
        .clone();
    let missing = names
        .iter()
        .find(|name| name.contains("! 缺失") && name.ends_with("sub/b.txt"))
        .expect("missing sub/b.txt row")
        .clone();

    // 已修改文件：菜单项可用，点击后调用外部程序并传入工作副本内的绝对路径。
    let row = h.get(Role::ListItem, modified.as_str()).center();
    h.move_to(row);
    h.frame();
    h.secondary_click_at(row);
    h.advance(Duration::from_millis(140));
    let open = h
        .find(Role::MenuItem, "用默认程序打开")
        .expect("右键菜单缺少“用默认程序打开”");
    assert!(!open.node.is_disabled());
    h.click(Role::MenuItem, "用默认程序打开");
    let expected = wc.join("a.txt").to_string_lossy().into_owned();
    wait_until(&mut h, "external open success", |app| {
        fs::read_to_string(&opened_log).is_ok_and(|content| content.trim() == expected)
            && app.status_text().contains("已用默认程序打开")
    });
    assert!(
        h.app.log_text().contains("调用系统默认程序")
            && h.app.log_text().contains("系统默认程序已打开"),
        "{}",
        h.app.log_text()
    );

    // 打开程序失败时，错误原因必须写入提示与终端，不能静默失败。
    write_opener("#!/bin/sh\necho 'no default application' >&2\nexit 7\n");
    let row = h.get(Role::ListItem, modified.as_str()).center();
    h.move_to(row);
    h.frame();
    h.secondary_click_at(row);
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "用默认程序打开");
    wait_until(&mut h, "external open failure", |app| {
        app.toast_text()
            .is_some_and(|toast| toast.contains("打开失败") && toast.contains("a.txt"))
            && app.log_text().contains("no default application")
    });
    assert!(
        h.app.log_text().contains("退出码 7"),
        "{}",
        h.app.log_text()
    );

    // 缺失文件：菜单项禁用，不会调用外部程序。
    let opened_before = fs::read_to_string(&opened_log).unwrap_or_default();
    let row = h.get(Role::ListItem, missing.as_str()).center();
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
    assert_eq!(
        fs::read_to_string(&opened_log).unwrap_or_default(),
        opened_before,
        "缺失文件不应调用外部程序"
    );
}

#[test]
fn real_workflow_lock_and_unlock_clean_and_modified_files() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping real workflow UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    let hub = hub_for(tmp.path(), "svn");
    let app = build_app(tmp.path(), Some(&wc), hub);
    let mut h = make_harness(app);
    pump_until(&mut h, "startup probe+status", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });
    assert!(h.app.change_list().is_empty());

    // 干净文件未出现在改动列表：通过侧栏“锁定”手动输入路径锁定，说明一并写入。
    h.click(Role::Button, "锁定");
    wait_until(&mut h, "lock dialog", |app| {
        app.workflow_dialog_open() == Some("lock")
    });
    h.click_at(h.get(Role::TextInput, "文件路径").center());
    h.type_text("a.txt");
    h.click_at(h.get(Role::TextInput, "锁定说明").center());
    h.type_text("发布冻结");
    h.frame();
    h.click(Role::Button, "确认锁定");
    pump_until(&mut h, "lock clean file", |app| {
        app.toast_text() == Some("已锁定 1 个文件")
            && app.status_text().contains("1 项已锁定")
            && app.workflow_dialog_open().is_none()
    });
    let locked_row = "无改动 · 1 · a.txt";
    let names = row_names(&h);
    assert_eq!(names, vec![locked_row.to_owned()]);
    let row = h.get(Role::ListItem, locked_row);
    let desc = row.node.description().unwrap_or_default();
    assert!(desc.contains("未勾选 · 已锁定"), "description={desc:?}");
    assert!(desc.contains("发布冻结"), "description={desc:?}");
    // 自有锁可正常通过 svn info 验证锁记录存在。
    let status_xml = Command::new("svn")
        .args(["status", "--xml"])
        .current_dir(&wc)
        .output()
        .expect("svn status xml");
    assert!(String::from_utf8_lossy(&status_xml.stdout).contains("<lock>"));
    assert!(
        h.app.log_text().contains("锁定完成"),
        "{}",
        h.app.log_text()
    );

    // 右键锁定行“解锁”：只解锁该文件，列表恢复干净。
    let point = row.center();
    h.move_to(point);
    h.frame();
    h.secondary_click_at(point);
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "解锁");
    wait_until(&mut h, "unlock dialog", |app| {
        app.workflow_dialog_open() == Some("unlock")
    });
    assert!(h.find(Role::Label, "a.txt").is_some());
    h.click(Role::Button, "确认解锁");
    pump_until(&mut h, "unlock clean file", |app| {
        app.toast_text() == Some("已解锁 1 个文件")
            && app.change_list().is_empty()
            && app.status_text().contains("工作副本干净")
    });
    assert!(
        h.app.log_text().contains("解锁完成"),
        "{}",
        h.app.log_text()
    );

    // 修改文件后勾选，通过侧栏“锁定”锁定已修改文件（带锁但仍保留改动状态）。
    fs::write(wc.join("a.txt"), "line1\nline2\n").unwrap();
    click_more_menu_item(&mut h, "刷新");
    pump_until(&mut h, "refresh modified", |app| {
        app.change_list().len() == 1
            && app.change_list().items()[0].status == svnwb_core::status::ItemStatus::Modified
    });
    let modified_row = row_names(&h)[0].clone();
    click_row_checkbox(&mut h, &modified_row);
    assert_eq!(h.app.change_list().checked_count(), 1);
    h.click(Role::Button, "锁定");
    wait_until(&mut h, "lock checked dialog", |app| {
        app.workflow_dialog_open() == Some("lock")
    });
    assert!(h.find(Role::Label, "a.txt").is_some());
    h.click_at(h.get(Role::TextInput, "锁定说明").center());
    h.type_text("修改中");
    h.frame();
    h.click(Role::Button, "确认锁定");
    pump_until(&mut h, "lock modified file", |app| {
        app.toast_text() == Some("已锁定 1 个文件")
            && app.status_text().contains("1 项本地改动")
            && app.status_text().contains("1 项已锁定")
            && !app.hub_busy()
    });
    let row = h.get(Role::ListItem, modified_row.as_str());
    let desc = row.node.description().unwrap_or_default();
    assert!(
        desc.contains("已锁定") && desc.contains("修改中"),
        "{desc:?}"
    );

    // 勾选已锁定的修改文件，通过侧栏“解锁”恢复未锁定状态。
    click_row_checkbox(&mut h, &modified_row);
    h.click(Role::Button, "解锁");
    wait_until(&mut h, "unlock checked dialog", |app| {
        app.workflow_dialog_open() == Some("unlock")
    });
    assert!(h.find(Role::Label, "a.txt").is_some());
    h.click(Role::Button, "确认解锁");
    pump_until(&mut h, "unlock modified file", |app| {
        app.toast_text() == Some("已解锁 1 个文件")
            && app.change_list().len() == 1
            && !app.change_list().items()[0].is_locked()
            && app.status_text().contains("1 项本地改动")
            && !app.status_text().contains("已锁定")
    });

    // 锁定不存在的路径：任务失败提示与终端都要记录原因。
    h.click(Role::Button, "锁定");
    wait_until(&mut h, "manual lock dialog", |app| {
        app.workflow_dialog_open() == Some("lock")
    });
    h.click_at(h.get(Role::TextInput, "文件路径").center());
    h.type_text("missing.txt");
    h.frame();
    h.click(Role::Button, "确认锁定");
    wait_until(&mut h, "lock failure", |app| {
        app.status_text().contains("任务失败") && !app.hub_busy()
    });
    assert!(
        h.app.toast_text().is_some_and(|t| t != "已解锁 1 个文件"),
        "toast={:?}",
        h.app.toast_text()
    );
    assert!(h.app.log_text().contains("错误:"), "{}", h.app.log_text());
}

#[test]
fn diff_window_is_independent_non_modal_and_restores_geometry() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping independent diff window UI test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    fs::write(wc.join("a.txt"), "line1\nline2 local\n").unwrap();

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut harness = make_harness(app);
    pump_until(&mut harness, "startup with local edit", |app| {
        app.svn_url() == url
            && app.change_list().len() == 1
            && app.status_text().contains("1 项本地改动")
    });

    let main_key = cpui::Window::MAIN;
    let diff_key = cpui::Window::named("diff_view");
    let row = row_names(&harness)[0].clone();
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "diff window", |app| app.diff_view_open());

    // 独立窗口：自动聚焦、独立标题与默认尺寸（居中于 1680×1020 测试屏幕）。
    assert_eq!(
        harness.active_window(),
        diff_key,
        "打开差异对比应自动聚焦独立窗口"
    );
    assert_eq!(harness.window_keys(), vec![main_key, diff_key]);
    assert_eq!(harness.window_title_of(diff_key), Some("差异对比 · a.txt"));
    assert_eq!(harness.window_size_of(diff_key), Some((1120.0, 640.0)));
    assert_eq!(harness.window_position_of(diff_key), Some((280.0, 190.0)));
    assert_eq!(harness.window_size_of(main_key), Some((1120.0, 780.0)));
    assert_eq!(harness.window_position_of(main_key), Some((80.0, 60.0)));

    // 非模态：差异窗口打开时，主窗口仍可操作（勾选改动列表条目），差异窗口状态不受影响。
    harness.activate(main_key);
    click_row_checkbox(&mut harness, &row);
    assert_eq!(harness.app.change_list().checked_count(), 1);
    assert!(harness.app.diff_view_open(), "操作主窗口不应关闭差异窗口");
    assert!(harness.is_window_open(diff_key));
    harness.activate(diff_key);
    assert_eq!(harness.window_title_of(diff_key), Some("差异对比 · a.txt"));
    assert_eq!(harness.window_size_of(diff_key), Some((1120.0, 640.0)));
    assert_eq!(harness.window_position_of(diff_key), Some((280.0, 190.0)));

    // 移动并缩放独立差异窗口，几何写入配置。
    harness.move_window_to(diff_key, 140.0, 90.0);
    harness.resize(1280, 720);
    assert_eq!(harness.window_size_of(diff_key), Some((1280.0, 720.0)));
    assert_eq!(harness.window_position_of(diff_key), Some((140.0, 90.0)));
    let cfg_dir = tmp.path().join("cfg");
    let legacy = tmp.path().join("legacy.json");
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert_eq!(saved.settings().diff_window_width, 1280);
    assert_eq!(saved.settings().diff_window_height, 720);
    assert_eq!(saved.settings().diff_window_position, Some((140, 90)));

    // 差异窗口不再提供内嵌的放大/关闭按钮，仅使用系统标题栏控件。
    for removed in ["放大", "还原", "关闭"] {
        assert!(harness.find(Role::Button, removed).is_none());
    }
    assert!(harness.find(Role::Label, "r1").is_some());
    assert!(harness.find(Role::Label, "工作区").is_some());

    // 最大化/还原只切换独立窗口状态，不覆盖已保存的普通几何，并记录状态供下次恢复。
    harness.simulate_window_maximized(diff_key, true);
    harness.advance(Duration::from_millis(30));
    assert!(harness.active_maximized());
    assert_eq!(harness.window_size_of(diff_key), Some((1680.0, 1020.0)));
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert_eq!(saved.settings().diff_window_width, 1280);
    assert_eq!(saved.settings().diff_window_height, 720);
    assert_eq!(saved.settings().diff_window_position, Some((140, 90)));
    assert!(saved.settings().diff_window_maximized);
    assert!(!saved.settings().diff_window_fullscreen);
    harness.simulate_window_maximized(diff_key, false);
    harness.advance(Duration::from_millis(30));
    assert!(!harness.active_maximized());
    assert_eq!(harness.window_size_of(diff_key), Some((1280.0, 720.0)));
    assert_eq!(harness.window_position_of(diff_key), Some((140.0, 90.0)));
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(!saved.settings().diff_window_maximized);

    // 全屏状态单独记录，取消全屏后恢复普通尺寸/位置。
    harness.simulate_window_fullscreen(diff_key, true);
    harness.advance(Duration::from_millis(30));
    assert!(harness.active_fullscreen());
    assert_eq!(harness.window_size_of(diff_key), Some((1680.0, 1020.0)));
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(saved.settings().diff_window_fullscreen);
    assert_eq!(saved.settings().diff_window_width, 1280);
    assert_eq!(saved.settings().diff_window_height, 720);
    assert_eq!(saved.settings().diff_window_position, Some((140, 90)));
    harness.simulate_window_fullscreen(diff_key, false);
    harness.advance(Duration::from_millis(30));
    assert!(!harness.active_fullscreen());
    assert_eq!(harness.window_size_of(diff_key), Some((1280.0, 720.0)));
    assert_eq!(harness.window_position_of(diff_key), Some((140.0, 90.0)));
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(!saved.settings().diff_window_fullscreen);

    // 关闭差异窗口只影响差异状态，主窗口保持打开且选中状态保留。
    assert!(harness.simulate_system_close(diff_key));
    harness.frame();
    assert!(!harness.app.diff_view_open());
    assert!(!harness.is_window_open(diff_key));
    assert!(harness.is_window_open(main_key));
    assert_eq!(harness.active_window(), main_key);
    assert_eq!(harness.app.change_list().checked_count(), 1);

    // 同一会话重新打开：恢复上次保存的普通尺寸和位置。
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "reopened diff window", |app| {
        app.diff_view_open()
    });
    assert_eq!(harness.active_window(), diff_key);
    assert_eq!(harness.window_size_of(diff_key), Some((1280.0, 720.0)));
    assert_eq!(harness.window_position_of(diff_key), Some((140.0, 90.0)));

    // 系统标题栏关闭差异窗口：先询问 close_requested，同意后清理状态。
    assert!(
        harness.simulate_system_close(diff_key),
        "系统关闭请求应同意关闭差异窗口"
    );
    assert!(!harness.is_window_open(diff_key));
    assert!(!harness.app.diff_view_open());
    assert!(harness.is_window_open(main_key));
    assert_eq!(harness.active_window(), main_key);

    // Escape 也可关闭独立差异窗口。
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "escape-closed diff window", |app| {
        app.diff_view_open()
    });
    assert_eq!(harness.active_window(), diff_key);
    harness.key(cpui::Key::Escape);
    assert!(!harness.app.diff_view_open());
    assert!(!harness.is_window_open(diff_key));
    assert_eq!(harness.active_window(), main_key);

    // 以最大化状态关闭：保留最大化标记供重启后恢复，普通几何不变。
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "maximized-close diff window", |app| {
        app.diff_view_open()
    });
    harness.simulate_window_maximized(diff_key, true);
    harness.advance(Duration::from_millis(30));
    assert!(harness.active_maximized());
    assert!(harness.simulate_system_close(diff_key));
    harness.frame();
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(saved.settings().diff_window_maximized);
    assert_eq!(saved.settings().diff_window_width, 1280);
    assert_eq!(saved.settings().diff_window_height, 720);
    assert_eq!(saved.settings().diff_window_position, Some((140, 90)));

    // 重启应用：上次最大化状态会保留，首次打开直接最大化，普通尺寸与位置仍被记忆。
    // 重新构建控制器以模拟冷启动（共享同一临时配置目录）。
    drop(harness);
    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"));
    let mut harness = make_harness(app);
    pump_until(&mut harness, "restart with local edit", |app| {
        app.svn_url() == url
            && app.change_list().len() == 1
            && app.status_text().contains("1 项本地改动")
    });
    let row = row_names(&harness)[0].clone();
    harness.double_click(Role::ListItem, &row);
    pump_until(&mut harness, "diff window after restart", |app| {
        app.diff_view_open()
    });
    let diff_key = cpui::Window::named("diff_view");
    assert_eq!(harness.active_window(), diff_key);
    assert_eq!(harness.window_title_of(diff_key), Some("差异对比 · a.txt"));
    assert!(harness.active_maximized(), "重启后重新打开应恢复最大化状态");
    assert_eq!(harness.window_size_of(diff_key), Some((1680.0, 1020.0)));
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(saved.settings().diff_window_maximized);
    assert_eq!(saved.settings().diff_window_width, 1280);
    assert_eq!(saved.settings().diff_window_height, 720);
    assert_eq!(saved.settings().diff_window_position, Some((140, 90)));
    harness.simulate_window_maximized(diff_key, false);
    harness.advance(Duration::from_millis(30));
    assert!(!harness.active_maximized());
    assert_eq!(harness.window_size_of(diff_key), Some((1280.0, 720.0)));
    assert_eq!(harness.window_position_of(diff_key), Some((140.0, 90.0)));
}

#[test]
fn terminal_executes_raw_svn_commands_history_maximize_and_system_terminal() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping terminal command panel test: svn/svnadmin not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path());
    fs::write(wc.join("new file.txt"), "hello\n").unwrap();

    let opened_log = tmp.path().join("terminal-opened.log");
    let fake_terminal = tmp.path().join("fake-terminal.sh");
    fs::write(
        &fake_terminal,
        format!(
            "#!/bin/sh\nprintf '%s\\n%s\\n' \"$1\" \"$(pwd)\" > '{}'\n",
            opened_log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fake_terminal, fs::Permissions::from_mode(0o755)).unwrap();

    let app = build_app(tmp.path(), Some(&wc), hub_for(tmp.path(), "svn"))
        .with_terminal_launcher(fake_terminal.clone());
    let mut h = make_harness(app);
    pump_until(&mut h, "terminal startup", |app| {
        app.svn_url() == url && app.change_list().len() == 1 && !app.hub_busy()
    });
    assert!(!h.app.log_panel_expanded());

    // Ctrl+` 呼出终端并聚焦输入框。
    h.shortcut(cpui::Shortcut::command('`'));
    h.frame();
    assert!(h.app.log_panel_expanded());
    assert!(h.find(Role::TextInput, "SVN 命令输入").is_some());

    // 输入带 svn 前缀和引号的参数：直接解析成参数数组执行，完成后自动刷新状态列表。
    h.click(Role::TextInput, "SVN 命令输入");
    h.type_text("svn add \"new file.txt\"");
    h.key(cpui::Key::Enter);
    pump_until(&mut h, "terminal add command", |app| {
        app.change_list().items().iter().any(|item| {
            item.path == "new file.txt" && item.status == svnwb_core::status::ItemStatus::Added
        })
    });
    assert!(h.app.log_panel_expanded(), "用户提交命令后终端应保持展开");
    let log = h.app.log_text();
    assert!(
        log.contains("$ svn add 'new file.txt'"),
        "终端原始模式应完全按输入参数执行，不附加全局参数：{log}"
    );
    assert!(
        !log.lines()
            .any(|line| line.contains("$ svn --non-interactive add")),
        "终端命令不应自动附加 --non-interactive：{log}"
    );
    assert!(
        !log.contains("status --xml"),
        "自动刷新状态列表的内部命令不应作为终端命令显示：{log}"
    );
    assert_eq!(
        h.app.terminal_history(),
        &["svn add \"new file.txt\"".to_owned()]
    );

    // 长输出行应自动换行显示（而不是被截断），并保持每个视觉行顺序完整。
    let long_line = format!("+LONGWRAPSTART{}LONGWRAPEND", "x".repeat(320));
    let mut content = fs::read_to_string(wc.join("a.txt")).unwrap();
    content.push('\n');
    content.push_str(long_line.trim_start_matches('+'));
    content.push('\n');
    fs::write(wc.join("a.txt"), content).unwrap();
    h.click(Role::TextInput, "SVN 命令输入");
    h.type_text("svn diff a.txt");
    h.key(cpui::Key::Enter);
    pump_until(&mut h, "terminal wrapped diff output", |app| {
        app.log_text().contains(&long_line)
    });
    let mut wrapped_parts: Vec<(f32, String)> = h
        .all(Role::Label)
        .into_iter()
        .filter_map(|element| {
            let name = element.name()?.to_owned();
            (name.len() >= 5 && long_line.contains(&name)).then_some((element.rect().y, name))
        })
        .collect();
    wrapped_parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(
        wrapped_parts.len() >= 2,
        "长输出行应折成多个可见视觉行，而不是截断：{:?}",
        wrapped_parts
            .iter()
            .map(|(y, text)| (*y, text.len()))
            .collect::<Vec<_>>()
    );
    let joined: String = wrapped_parts
        .iter()
        .map(|(_, text)| text.as_str())
        .collect();
    assert_eq!(joined, long_line, "折行后的视觉行内容应完整还原原始输出行");
    for pair in wrapped_parts.windows(2) {
        let advance = pair[1].0 - pair[0].0;
        assert!(
            (20.0..=24.0).contains(&advance),
            "折行后应占用相邻视觉行高度：{:?}",
            pair
        );
    }
    assert!(
        !h.app.log_text().contains("status --xml"),
        "终端命令完成后的自动状态刷新仍不应显示内部命令"
    );

    // 失败命令也必须显示错误与明确状态，不能静默失败。
    h.click(Role::TextInput, "SVN 命令输入");
    h.type_text("nonexistent-subcommand");
    h.key(cpui::Key::Enter);
    pump_until(&mut h, "terminal failing command", |app| {
        app.status_text().contains("任务失败（详情见终端）")
    });
    assert!(h.app.log_text().contains("错误:"));
    assert!(h.app.log_text().contains("nonexistent-subcommand"));
    assert!(h.app.log_panel_expanded());

    // 上下键翻阅命令历史，并能恢复为空输入。
    h.click(Role::TextInput, "SVN 命令输入");
    h.key(cpui::Key::Up);
    assert_eq!(h.app.terminal_input(), "nonexistent-subcommand");
    h.key(cpui::Key::Up);
    assert_eq!(h.app.terminal_input(), "svn diff a.txt");
    h.key(cpui::Key::Up);
    assert_eq!(h.app.terminal_input(), "svn add \"new file.txt\"");
    h.key(cpui::Key::Down);
    assert_eq!(h.app.terminal_input(), "svn diff a.txt");
    h.key(cpui::Key::Down);
    assert_eq!(h.app.terminal_input(), "nonexistent-subcommand");
    h.key(cpui::Key::Down);
    assert_eq!(h.app.terminal_input(), "");
    assert_eq!(h.app.terminal_history().len(), 3);
    let saved =
        ConfigStore::load_from(&tmp.path().join("cfg"), &tmp.path().join("legacy.json")).unwrap();
    assert_eq!(
        saved.settings().command_history,
        vec![
            "nonexistent-subcommand".to_owned(),
            "svn diff a.txt".to_owned(),
            "svn add \"new file.txt\"".to_owned(),
        ]
    );

    // 放大占满右侧工作区，再还原。
    h.click(Role::Button, "放大终端");
    h.frame();
    assert!(h.app.terminal_maximized());
    assert!(h.find(Role::Button, "还原终端").is_some());
    assert!(h.find(Role::Label, "本地改动").is_none());
    assert!(h.find(Role::TextInput, "SVN 命令输入").is_some());
    h.click(Role::Button, "还原终端");
    h.frame();
    assert!(!h.app.terminal_maximized());
    assert!(h.find(Role::Button, "放大终端").is_some());
    assert!(h.find(Role::Label, "本地改动").is_some());

    // 兜底入口：在系统终端打开当前工作副本（测试注入假终端）。
    h.click(Role::Button, "在系统终端打开当前工作副本");
    let expected = wc.to_string_lossy().into_owned();
    wait_until(&mut h, "system terminal open", |app| {
        app.status_text().contains("已在系统终端中打开")
            && fs::read_to_string(&opened_log)
                .is_ok_and(|text| text.lines().filter(|line| *line == expected).count() == 2)
    });
    assert!(h.app.log_text().contains("系统终端已打开"));

    // 输入框聚焦时再次按 Ctrl+` 也能收起终端。
    h.click(Role::TextInput, "SVN 命令输入");
    h.shortcut(cpui::Shortcut::command('`'));
    h.frame();
    assert!(!h.app.log_panel_expanded());
    assert!(
        h.all(Role::Button)
            .iter()
            .any(|e| e.name().is_some_and(|name| name.starts_with("▸ 终端")))
    );
    h.shortcut(cpui::Shortcut::command('`'));
    h.frame();
    assert!(h.app.log_panel_expanded());
}
