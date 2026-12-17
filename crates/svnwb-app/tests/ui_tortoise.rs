//! TortoiseSVN 核心工作流（更新到版本、清理、冲突解决、分支/标签、切换、日志撤销）真实 svn 无窗口 UI 测试。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use cpui::Shortcut;
use cpui_test::{Harness, Role, Setup};
use svnwb_app::WorkbenchApp;
use svnwb_app::theme_registry::ThemeRegistry;
use svnwb_config::ConfigStore;
use svnwb_core::status::ItemStatus;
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

fn setup_repo(tmp: &Path, commits: &[(&str, &str)]) -> (PathBuf, String) {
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
    for (content, message) in commits {
        fs::write(wc.join("a.txt"), content).unwrap();
        if !wc.join(".svn").join("wc.db").exists() {
            // 首次提交前需要 add
        }
        let status = Command::new("svn")
            .args(["add", "--force", "a.txt"])
            .current_dir(&wc)
            .output()
            .unwrap();
        let _ = status;
        run_svn(&wc, &["commit", "-m", message]);
    }
    run_svn(&wc, &["update"]);
    (wc, url)
}

fn build_app(tmp: &Path, wc: &Path, hub: Hub) -> WorkbenchApp {
    let store = ConfigStore::load_from(&tmp.join("cfg"), &tmp.join("legacy.json")).unwrap();
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    WorkbenchApp::with_config(
        Instant::now(),
        Some(wc.display().to_string()),
        registry,
        String::new(),
        Some(store),
    )
    .with_hub(hub)
}

fn hub_for(tmp: &Path) -> Hub {
    Hub::new(HubOptions {
        trust_server_cert: false,
        log_dir: tmp.join("logs"),
        svn_bin: "svn".to_owned(),
    })
}

fn make_harness(app: WorkbenchApp) -> Harness<WorkbenchApp> {
    let setup = Setup::new().size(1120, 780).theme(app.initial_theme());
    Harness::with(setup, app)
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
        assert!(
            Instant::now() < deadline,
            "timeout waiting for {what}: busy={} status={:?} toast={:?}",
            harness.app.hub_busy(),
            harness.app.status_text(),
            harness.app.toast_text()
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    for _ in 0..3 {
        harness.advance(Duration::from_millis(20));
    }
}

fn wait_find(harness: &mut Harness<WorkbenchApp>, role: Role, name: &str, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        harness.advance(Duration::from_millis(60));
        if harness.find(role, name).is_some() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for {what} ({role:?} {name:?})"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn open_overflow(harness: &mut Harness<WorkbenchApp>, item: &str) {
    harness.click(Role::Button, "更多操作");
    harness.advance(Duration::from_millis(160));
    harness.click(Role::MenuItem, item);
    harness.advance(Duration::from_millis(160));
}

fn replace_input(harness: &mut Harness<WorkbenchApp>, name: &str, text: &str) {
    let center = harness.get(Role::TextInput, name).center();
    harness.click_at(center);
    harness.advance(Duration::from_millis(30));
    harness.shortcut(Shortcut::command('a'));
    harness.advance(Duration::from_millis(30));
    harness.type_text(text);
    harness.advance(Duration::from_millis(60));
}

#[test]
fn update_to_revision_cleanup_branch_and_switch_workflow() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping Tortoise workflow UI test: svn/svnadmin missing");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path(), &[("v1\n", "first"), ("v2\n", "second")]);
    let app = build_app(tmp.path(), &wc, hub_for(tmp.path()));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });

    // 更新到版本 r1
    open_overflow(&mut h, "更新到版本…");
    wait_find(
        &mut h,
        Role::Dialog,
        "更新到版本",
        "update-to-revision dialog",
    );
    replace_input(&mut h, "版本", "1");
    h.click(Role::Button, "更新到版本");
    pump_until(&mut h, "update to r1", |app| {
        app.toast_text()
            .is_some_and(|t| t.contains("已更新到版本 r1"))
    });
    assert_eq!(fs::read_to_string(wc.join("a.txt")).unwrap(), "v1\n");

    // 更新回 HEAD
    h.click(Role::Button, "更新");
    pump_until(&mut h, "update head", |app| {
        app.toast_text() == Some("更新完成")
    });
    assert_eq!(fs::read_to_string(wc.join("a.txt")).unwrap(), "v2\n");

    // 清理工作副本
    open_overflow(&mut h, "清理工作副本…");
    wait_find(&mut h, Role::Dialog, "清理工作副本", "cleanup dialog");
    h.click(Role::Button, "开始清理");
    pump_until(&mut h, "cleanup", |app| {
        app.toast_text() == Some("清理工作副本完成")
    });

    // 创建分支（URL 内复制）
    let branch_url = format!("{url}/branches/feature");
    open_overflow(&mut h, "创建分支 / 标签…");
    wait_find(&mut h, Role::Dialog, "创建分支 / 标签", "branch dialog");
    replace_input(&mut h, "目标地址", &branch_url);
    replace_input(&mut h, "分支提交说明", "create feature branch");
    h.click(Role::Button, "创建");
    pump_until(&mut h, "create branch", |app| {
        app.toast_text()
            .is_some_and(|t| t.contains("已创建分支/标签"))
    });
    let listing = Command::new("svn")
        .args(["list", &format!("{url}/branches")])
        .output()
        .unwrap();
    assert!(listing.status.success());
    assert!(
        String::from_utf8_lossy(&listing.stdout).contains("feature"),
        "{}",
        String::from_utf8_lossy(&listing.stdout)
    );

    // 切换到新分支
    open_overflow(&mut h, "切换 / 重定位…");
    wait_find(
        &mut h,
        Role::Dialog,
        "切换 / 重定位工作副本",
        "switch dialog",
    );
    replace_input(&mut h, "目标地址", &branch_url);
    h.click(Role::Button, "执行切换");
    pump_until(&mut h, "switch", |app| {
        app.svn_url() == branch_url && !app.hub_busy()
    });
    let info = Command::new("svn")
        .args(["info", "--show-item", "url"])
        .current_dir(&wc)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&info.stdout).trim(), branch_url);
}

#[test]
fn log_reverse_merge_and_update_to_selected_revision_dialogs() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping log Tortoise workflow UI test: svn/svnadmin missing");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, _url) = setup_repo(tmp.path(), &[("v1\n", "first"), ("v2\n", "second")]);
    let app = build_app(tmp.path(), &wc, hub_for(tmp.path()));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.status_text().contains("工作副本干净") && app.svn_url().starts_with("file://")
    });

    // 日志里撤销 r2 的改动
    h.click(Role::Button, "显示日志");
    pump_until(&mut h, "log", |app| {
        app.log_open() && app.log_revisions() == vec!["2", "1"]
    });
    wait_find(&mut h, Role::Dialog, "提交历史 · wc", "log dialog");
    h.click(Role::Button, "撤销此版本改动");
    wait_find(
        &mut h,
        Role::Dialog,
        "撤销版本改动",
        "reverse merge confirm",
    );
    h.click(Role::Button, "确认撤销");
    pump_until(&mut h, "reverse merge", |app| {
        app.toast_text()
            .is_some_and(|t| t.contains("已撤销 r2 的改动"))
    });
    assert_eq!(fs::read_to_string(wc.join("a.txt")).unwrap(), "v1\n");
    run_svn(&wc, &["revert", "a.txt"]);

    // 再次打开日志并点击“更新到该版本”打开预填版本号的弹窗
    h.click(Role::Button, "显示日志");
    pump_until(&mut h, "log again", |app| {
        app.log_open() && app.log_revisions().len() == 2
    });
    wait_find(&mut h, Role::Dialog, "提交历史 · wc", "log dialog again");
    h.click(Role::Button, "更新到该版本");
    wait_find(&mut h, Role::Dialog, "更新到版本", "update dialog from log");
    let rev_el = h.get(Role::TextInput, "版本");
    let rev_input = rev_el.node.value().unwrap_or_default();
    assert_eq!(rev_input, "2");
    h.click(Role::Button, "取消");
    h.advance(Duration::from_millis(140));
    assert_eq!(h.app.workflow_dialog_open(), None);
}

#[test]
fn resolve_conflict_dialog_marks_real_conflict_resolved() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping conflict workflow UI test: svn/svnadmin missing");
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
    let wc = tmp.path().join("wc");
    let wc2 = tmp.path().join("wc2");
    for target in [&wc, &wc2] {
        let out = Command::new("svn")
            .args(["checkout", &url, target.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success());
    }
    fs::write(wc.join("a.txt"), "base\n").unwrap();
    run_svn(&wc, &["add", "a.txt"]);
    run_svn(&wc, &["commit", "-m", "base"]);
    run_svn(&wc2, &["update"]);
    fs::write(wc2.join("a.txt"), "theirs\n").unwrap();
    run_svn(&wc2, &["commit", "-m", "theirs"]);
    fs::write(wc.join("a.txt"), "mine\n").unwrap();
    let _ = Command::new("svn")
        .args(["update", "--accept", "postpone"])
        .current_dir(&wc)
        .output()
        .unwrap();

    let app = build_app(tmp.path(), &wc, hub_for(tmp.path()));
    let mut h = make_harness(app);
    pump_until(&mut h, "conflict status", |app| {
        app.change_list()
            .items()
            .iter()
            .any(|item| item.status == ItemStatus::Conflicted)
    });

    open_overflow(&mut h, "解决冲突…");
    wait_find(&mut h, Role::Dialog, "解决冲突", "resolve dialog");
    assert!(h.find(Role::Label, "a.txt").is_some());
    h.click(Role::Button, "标记为已解决");
    pump_until(&mut h, "resolve", |app| {
        app.toast_text()
            .is_some_and(|t| t.contains("已解决 1 项冲突"))
    });
    assert!(
        !h.app
            .change_list()
            .items()
            .iter()
            .any(|item| item.status == ItemStatus::Conflicted),
        "冲突应已消除"
    );
}
