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

fn hub_for(_tmp: &Path) -> Hub {
    Hub::new(HubOptions {
        trust_server_cert: false,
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

fn open_workspace_settings(harness: &mut Harness<WorkbenchApp>, selector: &str) {
    harness.click(Role::Button, selector);
    harness.advance(Duration::from_millis(140));
    assert!(
        harness.find(Role::MenuItem, "选择其他本地目录…").is_some(),
        "合并后的工作副本下拉菜单应提供目录选择入口"
    );
    harness.click(Role::MenuItem, "工作副本与仓库设置…");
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
    let branch = h.find(Role::Dialog, "创建分支 / 标签").unwrap();
    assert!(
        branch.rect().w >= 660.0,
        "分支/标签弹窗应加宽，实际 {}",
        branch.rect().w
    );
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
    let switch = h.find(Role::Dialog, "切换 / 重定位工作副本").unwrap();
    assert!(
        switch.rect().w >= 620.0,
        "切换/重定位弹窗应加宽，实际 {}",
        switch.rect().w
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
    let resolve = h.find(Role::Dialog, "解决冲突").unwrap();
    assert!(
        resolve.rect().w >= 620.0,
        "解决冲突弹窗应加宽，实际 {}",
        resolve.rect().w
    );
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

#[test]
fn changing_working_copy_refreshes_sidebar_topbar_and_open_repository_browser() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping working-copy switch UI test: svn/svnadmin missing");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc1, url1) = setup_repo(tmp.path(), &[("one\n", "first repo")]);
    // 第二个仓库与工作副本（内容不同，便于验证浏览器已刷新）
    let repo2 = tmp.path().join("repo2");
    assert!(
        Command::new("svnadmin")
            .args(["create", repo2.to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );
    let url2 = format!("file://{}", repo2.display());
    let wc2 = tmp.path().join("wc2");
    let out = Command::new("svn")
        .args(["checkout", &url2, wc2.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    fs::write(wc2.join("b.txt"), "two\n").unwrap();
    run_svn(&wc2, &["add", "b.txt"]);
    run_svn(&wc2, &["commit", "-m", "second repo"]);
    run_svn(&wc2, &["update"]);

    let app = build_app(tmp.path(), &wc1, hub_for(tmp.path()));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup", |app| {
        app.svn_url() == url1 && app.status_text().contains("工作副本干净")
    });

    // 打开仓库浏览并等待第一个仓库根列表
    h.click(Role::Button, "仓库浏览");
    pump_until(&mut h, "repo1 browser", |app| {
        app.browser_open()
            && !app.browser_busy()
            && app.browser_item_names() == vec![("a.txt".to_owned(), false)]
    });

    // 在仓库浏览页通过合并后的左上角下拉入口打开工作副本设置，只改工作副本路径（不改预填的 SVN 地址）
    open_workspace_settings(&mut h, "wc");
    wait_find(&mut h, Role::Dialog, "工作副本与仓库", "workspace dialog");
    replace_input(&mut h, "工作副本", &wc2.display().to_string());
    h.click(Role::Button, "保存并刷新");

    pump_until(&mut h, "switch working copy", |app| {
        app.svn_url() == url2
            && app.wc_path() == wc2.display().to_string()
            && !app.browser_busy()
            && app.browser_item_names() == vec![("b.txt".to_owned(), false)]
    });

    // 左上角仓库名、合并后的工作副本下拉框、右上角摘要 pill 与仓库浏览输入框都应显示新工作副本信息
    let labels: Vec<String> = h
        .all(Role::Label)
        .into_iter()
        .filter_map(|e| e.name().map(str::to_owned))
        .collect();
    assert!(labels.iter().any(|l| l == "repo2"), "{labels:?}");
    assert!(
        h.find(Role::Button, "wc2").is_some(),
        "左上角工作副本下拉框应显示新工作副本名"
    );
    assert!(
        !labels.iter().any(|l| l == "repo"),
        "不应残留旧仓库名: {labels:?}"
    );
    let url_input = h.get(Role::TextInput, "仓库地址");
    assert_eq!(url_input.node.value(), Some(url2.as_str()));

    let saved =
        ConfigStore::load_from(&tmp.path().join("cfg"), &tmp.path().join("legacy.json")).unwrap();
    assert_eq!(saved.settings().dst, wc2.display().to_string());
    assert_eq!(saved.settings().svn_url, url2);
    let wc1_str = wc1.display().to_string();
    let wc2_str = wc2.display().to_string();
    assert_eq!(
        saved.settings().recent_wc_paths,
        vec![wc2_str.clone(), wc1_str.clone()]
    );

    // 工作副本页页头“最近”按钮：快速切换回 wc1。
    h.click(Role::Button, "工作副本");
    h.advance(Duration::from_millis(140));
    h.click(Role::Button, "最近");
    h.advance(Duration::from_millis(160));
    assert!(h.find(Role::MenuItem, wc1_str.as_str()).is_some());
    assert!(h.find(Role::MenuItem, wc2_str.as_str()).is_some());
    h.click(Role::MenuItem, wc1_str.as_str());
    pump_until(&mut h, "recent quick switch to wc1", |app| {
        app.wc_path() == wc1_str && app.svn_url() == url1 && !app.hub_busy()
    });
    assert_eq!(h.app.recent_wc_paths()[0], wc1_str);

    // 设置弹窗内“最近使用”按钮：选中后填充路径并清空旧地址，保存后切换。
    open_workspace_settings(&mut h, "wc");
    wait_find(
        &mut h,
        Role::Dialog,
        "工作副本与仓库",
        "workspace dialog for recent",
    );
    h.click(Role::Button, "最近使用");
    h.advance(Duration::from_millis(160));
    assert!(h.find(Role::MenuItem, wc2_str.as_str()).is_some());
    h.click(Role::MenuItem, wc2_str.as_str());
    h.advance(Duration::from_millis(140));
    assert_eq!(
        h.get(Role::TextInput, "工作副本").node.value(),
        Some(wc2_str.as_str())
    );
    assert_eq!(h.get(Role::TextInput, "SVN 地址").node.value(), Some(""));
    h.click(Role::Button, "保存并刷新");
    pump_until(&mut h, "dialog recent switch to wc2", |app| {
        app.wc_path() == wc2_str && app.svn_url() == url2 && !app.hub_busy()
    });
    let saved =
        ConfigStore::load_from(&tmp.path().join("cfg"), &tmp.path().join("legacy.json")).unwrap();
    assert_eq!(
        saved.settings().recent_wc_paths,
        vec![wc2_str.clone(), wc1_str.clone()]
    );

    // 清除最近工作副本记录
    h.click(Role::Button, "最近");
    h.advance(Duration::from_millis(160));
    h.click(Role::MenuItem, "清除最近记录");
    h.advance(Duration::from_millis(140));
    assert!(h.app.recent_wc_paths().is_empty());
    let saved =
        ConfigStore::load_from(&tmp.path().join("cfg"), &tmp.path().join("legacy.json")).unwrap();
    assert!(saved.settings().recent_wc_paths.is_empty());
}

#[test]
fn switching_to_non_svn_directory_clears_stale_change_list() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping non-SVN directory switch UI test: svn/svnadmin missing");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (wc, url) = setup_repo(tmp.path(), &[("one\n", "first")]);
    // 先制造一项本地改动，确保列表非空。
    fs::write(wc.join("a.txt"), "changed\n").unwrap();
    let plain = tmp.path().join("plain-dir");
    fs::create_dir_all(&plain).unwrap();

    let app = build_app(tmp.path(), &wc, hub_for(tmp.path()));
    let mut h = make_harness(app);
    pump_until(&mut h, "startup with local change", |app| {
        app.svn_url() == url
            && app.change_list().len() == 1
            && app.status_text().contains("1 项本地改动")
    });

    open_workspace_settings(&mut h, "wc");
    wait_find(&mut h, Role::Dialog, "工作副本与仓库", "workspace dialog");
    replace_input(&mut h, "工作副本", &plain.display().to_string());
    h.click(Role::Button, "保存并刷新");

    pump_until(&mut h, "non-SVN probe error", |app| {
        !app.hub_busy()
            && app
                .toast_text()
                .is_some_and(|text| text.contains("不是 SVN 工作副本"))
    });
    assert_eq!(h.app.wc_path(), plain.display().to_string());
    assert_eq!(h.app.svn_url(), "");
    assert!(
        h.app.change_list().is_empty(),
        "切换到非 SVN 目录后不应残留旧工作副本的改动列表"
    );
    assert!(
        h.all(Role::ListItem)
            .iter()
            .all(|item| !item.name().is_some_and(|name| name.contains("a.txt"))),
        "旧改动条目仍显示在列表中"
    );
    assert!(
        h.find(Role::Label, "当前路径不是 SVN 工作副本").is_some(),
        "应显示非 SVN 工作副本提示，而不是旧的改动列表"
    );

    // 切回有效工作副本后列表恢复正常。
    open_workspace_settings(&mut h, "plain-dir");
    wait_find(
        &mut h,
        Role::Dialog,
        "工作副本与仓库",
        "workspace dialog again",
    );
    replace_input(&mut h, "工作副本", &wc.display().to_string());
    h.click(Role::Button, "保存并刷新");
    pump_until(&mut h, "restore valid working copy", |app| {
        app.svn_url() == url
            && app.wc_path() == wc.display().to_string()
            && app.change_list().len() == 1
            && !app.hub_busy()
    });
    assert!(h.find(Role::Label, "当前路径不是 SVN 工作副本").is_none());
}

#[test]
fn working_copy_aliases_pinning_dropdown_and_restart() {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping working-copy alias UI test: svn/svnadmin missing");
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
    let wc1 = tmp.path().join("main-trunk");
    let wc2 = tmp.path().join("test-env");
    for target in [&wc1, &wc2] {
        let out = Command::new("svn")
            .args(["checkout", &url, target.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success());
    }
    fs::write(wc1.join("a.txt"), "base\n").unwrap();
    run_svn(&wc1, &["add", "a.txt"]);
    run_svn(&wc1, &["commit", "-m", "base"]);
    run_svn(&wc2, &["update"]);
    // 让 wc2 有一个本地改动，用于验证切换后状态列表自动刷新。
    fs::write(wc2.join("a.txt"), "local change\n").unwrap();
    let wc1_str = wc1.display().to_string();
    let wc2_str = wc2.display().to_string();

    let app = build_app(tmp.path(), &wc1, hub_for(tmp.path()));
    let mut h = make_harness(app);
    // 启动阶段立即给出友好提示，避免界面看起来像卡住。
    assert!(h.app.wc_loading_notice().is_some());
    assert!(
        h.app
            .toast_text()
            .is_some_and(|text| text.contains("正在打开工作副本")),
        "启动时应立即显示友好加载提示: {:?}",
        h.app.toast_text()
    );
    pump_until(&mut h, "startup wc1", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });
    assert!(h.app.wc_loading_notice().is_none());
    assert_eq!(h.app.toast_text(), Some("工作副本已就绪"));
    // 未设置别名时下拉选择器显示文件夹名。
    assert!(h.find(Role::Button, "main-trunk").is_some());

    // 右键改别名并持久化。
    h.secondary_click(Role::Button, "main-trunk");
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::MenuItem, "修改别名").is_some());
    h.click(Role::MenuItem, "修改别名");
    wait_find(&mut h, Role::Dialog, "修改别名", "alias dialog");
    replace_input(&mut h, "工作副本别名", "主项目-trunk");
    h.click(Role::Button, "保存");
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::Button, "主项目-trunk").is_some());
    let saved =
        ConfigStore::load_from(&tmp.path().join("cfg"), &tmp.path().join("legacy.json")).unwrap();
    let entry = saved
        .settings()
        .wc_entries
        .iter()
        .find(|entry| entry.path == wc1_str)
        .expect("wc1 entry");
    assert_eq!(entry.alias, "主项目-trunk");

    // 通过工作副本设置切换到 wc2，状态列表刷新；再给 wc2 设置别名。
    open_workspace_settings(&mut h, "主项目-trunk");
    wait_find(&mut h, Role::Dialog, "工作副本与仓库", "workspace dialog");
    replace_input(&mut h, "工作副本", &wc2_str);
    h.click(Role::Button, "保存并刷新");
    pump_until(&mut h, "switch to wc2", |app| {
        app.wc_path() == wc2_str
            && app.svn_url() == url
            && app.change_list().len() == 1
            && app.status_text().contains("1 项本地改动")
    });
    assert!(h.find(Role::Button, "test-env").is_some());
    h.secondary_click(Role::Button, "test-env");
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "修改别名");
    wait_find(&mut h, Role::Dialog, "修改别名", "alias dialog wc2");
    replace_input(&mut h, "工作副本别名", "测试环境");
    h.click(Role::Button, "保存");
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::Button, "测试环境").is_some());

    // 通过下拉菜单的「管理工作副本」置顶非当前项 wc1：置顶项始终排在最前。
    h.click(Role::Button, "测试环境");
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "管理工作副本");
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "管理「主项目-trunk」");
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "置顶");
    h.advance(Duration::from_millis(140));
    assert_eq!(h.app.wc_entries()[0].path, wc1_str);
    assert!(h.app.wc_entries()[0].pinned);
    assert_eq!(h.app.wc_entries()[0].alias, "主项目-trunk");

    // 下拉菜单中的条目按置顶顺序排列。
    h.click(Role::Button, "测试环境");
    h.advance(Duration::from_millis(140));
    let pinned_rect = h.get(Role::MenuItem, "主项目-trunk").rect();
    let second_rect = h.get(Role::MenuItem, "测试环境").rect();
    assert!(
        pinned_rect.y < second_rect.y,
        "置顶项应排在下拉列表前面: {pinned_rect:?} vs {second_rect:?}"
    );

    // 通过下拉菜单点击「主项目-trunk」切换并刷新状态；切换时给出加载提示。
    h.click(Role::MenuItem, "主项目-trunk");
    assert!(
        h.app
            .toast_text()
            .is_some_and(|text| text.contains("正在切换到"))
            || h.app.wc_loading_notice().is_some(),
        "切换工作副本时应立即给出加载提示"
    );
    pump_until(&mut h, "click switch to wc1", |app| {
        app.wc_path() == wc1_str
            && app.svn_url() == url
            && app.change_list().is_empty()
            && app.status_text().contains("工作副本干净")
            && !app.hub_busy()
    });
    assert_eq!(h.app.toast_text(), Some("已切换到「主项目-trunk」"));

    // 再从下拉菜单切回「测试环境」，置顶项仍排最前。
    h.click(Role::Button, "主项目-trunk");
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "测试环境");
    pump_until(&mut h, "click switch to wc2", |app| {
        app.wc_path() == wc2_str
            && app.svn_url() == url
            && app.change_list().len() == 1
            && app.status_text().contains("1 项本地改动")
            && !app.hub_busy()
    });
    assert_eq!(h.app.wc_entries()[0].path, wc1_str);
    assert_eq!(h.app.recent_wc_paths()[0], wc1_str);

    // Ctrl+1~9 快捷键已移除：按 Ctrl+1 不再切换工作副本。
    h.shortcut(Shortcut::new('1').ctrl());
    h.advance(Duration::from_millis(200));
    assert_eq!(h.app.wc_path(), wc2_str);
    assert!(!h.app.hub_busy());

    // 重启后别名与置顶顺序保留。
    let app = build_app(tmp.path(), &wc1, hub_for(tmp.path()));
    let mut h = make_harness(app);
    pump_until(&mut h, "restart wc1", |app| {
        app.svn_url() == url && app.status_text().contains("工作副本干净")
    });
    assert!(h.find(Role::Button, "主项目-trunk").is_some());
    assert_eq!(h.app.wc_entries()[0].path, wc1_str);
    assert!(h.app.wc_entries()[0].pinned);
    assert_eq!(h.app.wc_entries()[0].alias, "主项目-trunk");
    h.click(Role::Button, "主项目-trunk");
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::MenuItem, "主项目-trunk").is_some());
    assert!(h.find(Role::MenuItem, "测试环境").is_some());

    // 通过下拉菜单移除记录（仅移除记录，不改变当前工作副本）。
    h.click(Role::MenuItem, "管理工作副本");
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "管理「测试环境」");
    h.advance(Duration::from_millis(140));
    h.click(Role::MenuItem, "移除");
    h.advance(Duration::from_millis(140));
    h.click(Role::Button, "主项目-trunk");
    h.advance(Duration::from_millis(140));
    assert!(h.find(Role::MenuItem, "测试环境").is_none());
    assert_eq!(h.app.wc_path(), wc1_str);
    let saved =
        ConfigStore::load_from(&tmp.path().join("cfg"), &tmp.path().join("legacy.json")).unwrap();
    assert!(
        saved
            .settings()
            .wc_entries
            .iter()
            .all(|entry| entry.path != wc2_str)
    );
    assert_eq!(saved.settings().recent_wc_paths, vec![wc1_str]);
}
