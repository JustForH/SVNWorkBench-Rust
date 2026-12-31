//! 更新检查、后台下载与安装确认的界面测试（仅在测试构建中编译）。

use std::fs;
use std::path::Path;

use cpui_test::{Harness, Role, Setup};

use super::*;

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

fn update_available_version(app: &WorkbenchApp) -> Option<&str> {
    match &app.update_check {
        UpdateCheckState::Newer(info) => Some(info.tag_name.as_str()),
        _ => None,
    }
}

fn update_download_path(app: &WorkbenchApp) -> Option<&Path> {
    match &app.update_download {
        UpdateDownloadState::Ready { path, .. } => Some(path.as_path()),
        _ => None,
    }
}

#[cfg(unix)]
#[test]
fn about_dialog_opens_links_and_checks_updates() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;

    if !std::process::Command::new("curl")
        .arg("--version")
        .output()
        .is_ok_and(|out| out.status.success())
    {
        eprintln!("skipping update check UI test: curl not installed");
        return;
    }

    let tmp = tempfile::tempdir().unwrap();
    let opened_log = tmp.path().join("about-opened.log");
    let opener = tmp.path().join("fake-browser.sh");
    fs::write(
        &opener,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\n",
            opened_log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&opener, fs::Permissions::from_mode(0o755)).unwrap();

    let install_kind = if cfg!(target_os = "linux") {
        about::LinuxInstallKind::Deb
    } else {
        about::LinuxInstallKind::Unknown
    };
    let asset_name = about::installer_asset_name_for(
        "v9.9.9",
        std::env::consts::OS,
        std::env::consts::ARCH,
        install_kind,
    )
    .expect("当前测试平台应有对应安装包");
    let asset_name_server = asset_name.clone();
    let asset_body = b"SVNWorkBench fake installer package";

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local update server");
    let addr = listener.local_addr().unwrap();
    let release_url = format!("http://{addr}/JustForH/SVNWorkBench-Rust/releases/tag/v9.9.9");
    let release_location = "/JustForH/SVNWorkBench-Rust/releases/tag/v9.9.9";
    let asset_path =
        format!("/JustForH/SVNWorkBench-Rust/releases/download/v9.9.9/{asset_name_server}");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]);
            let response = if request
                .starts_with("GET /JustForH/SVNWorkBench-Rust/releases/latest ")
            {
                format!(
                    "HTTP/1.1 302 Found\r\nLocation: {release_location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
            } else if request.starts_with("GET /JustForH/SVNWorkBench-Rust/releases/tag/v9.9.9 ") {
                let body = "<html><body>SVNWorkBench v9.9.9</body></html>";
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else if request.starts_with(&format!("GET {asset_path} ")) {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    asset_body.len(),
                    std::str::from_utf8(asset_body).unwrap()
                )
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_owned()
            };
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });

    let downloads = tmp.path().join("updates");
    let mut app = preview_app(None);
    app.external_opener = external::OpenLauncher::Program(opener.into());
    app.update_download_dir = downloads.clone();
    app.update_linux_install_kind = install_kind;
    app.update_check_url = format!("http://{addr}/JustForH/SVNWorkBench-Rust/releases/latest");
    let mut h = harness(app);
    h.frame();
    h.click(Role::Button, "更多操作");
    settle_ms(&mut h, 160);
    let menu_label = format!("关于 SVNWorkBench v{}…", env!("CARGO_PKG_VERSION"));
    h.click(Role::MenuItem, menu_label.as_str());
    settle_ms(&mut h, 160);

    let wait_app =
        |h: &mut Harness<WorkbenchApp>, label: &str, pred: &dyn Fn(&WorkbenchApp) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                h.advance(Duration::from_millis(60));
                if pred(&h.app) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "timeout waiting for {label}: status={:?} toast={:?} log={}",
                    h.app.status_text(),
                    h.app.toast_text(),
                    h.app.log_text()
                );
                std::thread::sleep(Duration::from_millis(15));
            }
        };

    // 打开 GitHub 仓库链接：系统浏览器程序收到完整 URL，状态栏与日志记录结果。
    h.click(Role::Button, "打开 GitHub");
    wait_app(&mut h, "open GitHub link", &|app| {
        fs::read_to_string(&opened_log).is_ok_and(|text| {
            text.lines()
                .any(|line| line == "https://github.com/JustForH/SVNWorkBench-Rust")
        }) && app.status_text().contains("已在浏览器打开")
    });
    assert!(h.app.status_text().contains("GitHub 仓库"));

    // 检查更新：后台 curl 读取本地模拟的 GitHub Release 响应；发现新版本后自动在后台
    // 下载当前平台安装包，全程不弹 toast，也不改写状态栏左侧提示。
    h.click(Role::Button, "检查更新");
    wait_app(&mut h, "update check and auto download", &|app| {
        update_available_version(app) == Some("v9.9.9") && update_download_path(app).is_some()
    });
    assert_eq!(h.app.toast_text(), None);
    let downloaded = update_download_path(&h.app).unwrap().to_path_buf();
    assert_eq!(
        downloaded.file_name().and_then(|name| name.to_str()),
        Some(asset_name.as_str())
    );
    assert!(downloaded.starts_with(&downloads));
    assert_eq!(fs::read(&downloaded).unwrap(), asset_body);
    assert!(
        h.all(Role::Label)
            .iter()
            .filter_map(|label| label.name())
            .any(|text| {
                text.contains("有可用的新版本：v9.9.9")
                    && text.contains(&format!("安装包已下载：{asset_name}"))
            }),
        "弹窗未显示新版本与后台下载完成提示"
    );
    // 弹窗打开时背景被模态遮罩设为 inert，因此无障碍树中只有弹窗内的「更新」按钮。
    assert!(h.find(Role::Button, "更新").is_some());
    assert!(h.find(Role::Button, "检查更新").is_some());
    assert_eq!(h.app.log_text().matches("发现新版本 v9.9.9").count(), 1);
    assert_eq!(h.app.log_text().matches("安装包已下载").count(), 1);

    // 安装包已就绪后点击「更新」先弹出确认框，明确提示安装程序启动后会退出程序。
    let opened_hits = |expected: &str| {
        fs::read_to_string(&opened_log)
            .map(|text| text.lines().filter(|line| *line == expected).count())
            .unwrap_or(0)
    };
    let downloaded_text = downloaded.display().to_string();
    h.click(Role::Button, "更新");
    h.settle();
    assert_eq!(opened_hits(&downloaded_text), 0, "确认前不应启动安装程序");
    assert!(
        h.all(Role::Label)
            .iter()
            .filter_map(|label| label.name())
            .any(|text| text.contains("SVNWorkBench 会自动退出")),
        "确认框应提示安装程序启动后程序会自动退出"
    );
    // 取消确认后保留“关于”弹窗，不启动安装程序也不退出。
    h.click(Role::Button, "取消");
    h.settle();
    assert_eq!(h.app.workflow_dialog_open(), Some("about"));
    assert_eq!(opened_hits(&downloaded_text), 0);
    assert!(!h.app.quit_after_update_installer);

    // 再次点击「更新」并确认，安装包交给系统默认程序打开，随后请求退出程序。
    h.click(Role::Button, "更新");
    h.settle();
    h.click(Role::Button, "启动安装并退出");
    wait_app(&mut h, "open downloaded installer", &|app| {
        opened_hits(&downloaded_text) == 1 && app.status_text().contains("即将退出")
    });
    assert!(
        h.app.quit_after_update_installer,
        "成功启动更新安装包后应请求退出程序"
    );

    // 关闭“关于”后，右上角带背景色的「更新」按钮同样先确认，再打开已下载的安装包并退出。
    h.click(Role::Button, "完成");
    h.settle();
    assert_ne!(h.app.workflow_dialog_open(), Some("about"));
    let top_update = h
        .all(Role::Button)
        .into_iter()
        .find(|button| {
            button.name() == Some("更新") && button.rect().y < 60.0 && button.rect().x > 800.0
        })
        .expect("右上角「更新」按钮");
    h.click_at(top_update.center());
    h.settle();
    assert_eq!(opened_hits(&downloaded_text), 1, "顶栏更新按钮也应先确认");
    h.click(Role::Button, "启动安装并退出");
    wait_app(&mut h, "top bar update button", &|app| {
        opened_hits(&downloaded_text) == 2 && app.status_text().contains("即将退出")
    });
    assert!(
        h.app.quit_after_update_installer,
        "顶栏更新按钮启动安装包后应请求退出程序"
    );
    let _ = release_url;

    // 连续第二次检查更新（未命中匿名 API 限流）仍应正常发现新版本。
    h.click(Role::Button, "更多操作");
    settle_ms(&mut h, 160);
    h.click(Role::MenuItem, menu_label.as_str());
    settle_ms(&mut h, 160);
    h.click(Role::Button, "检查更新");
    wait_app(&mut h, "second update check", &|app| {
        update_available_version(app) == Some("v9.9.9")
            && app.log_text().matches("发现新版本 v9.9.9").count() >= 2
    });
    assert_eq!(h.app.toast_text(), None);
}

#[cfg(unix)]
#[test]
fn daily_startup_update_check_runs_once_per_day() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    if !std::process::Command::new("curl")
        .arg("--version")
        .output()
        .is_ok_and(|out| out.status.success())
    {
        eprintln!("skipping daily update check UI test: curl not installed");
        return;
    }

    let tmp = tempfile::tempdir().unwrap();
    let cfg_dir = tmp.path().join("cfg");
    let legacy = tmp.path().join("legacy.json");

    let install_kind = if cfg!(target_os = "linux") {
        about::LinuxInstallKind::Deb
    } else {
        about::LinuxInstallKind::Unknown
    };
    let asset_name = about::installer_asset_name_for(
        "v9.9.9",
        std::env::consts::OS,
        std::env::consts::ARCH,
        install_kind,
    )
    .expect("当前测试平台应有对应安装包");
    let asset_path = format!("/JustForH/SVNWorkBench-Rust/releases/download/v9.9.9/{asset_name}");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local update server");
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let server_hits = hits.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]);
            let response = if request
                .starts_with("GET /JustForH/SVNWorkBench-Rust/releases/latest ")
            {
                server_hits.fetch_add(1, Ordering::SeqCst);
                "HTTP/1.1 302 Found\r\nLocation: /JustForH/SVNWorkBench-Rust/releases/tag/v9.9.9\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
            } else if request.starts_with("GET /JustForH/SVNWorkBench-Rust/releases/tag/v9.9.9 ") {
                let body = "<html><body>SVNWorkBench v9.9.9</body></html>";
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else if request.starts_with(&format!("GET {asset_path} ")) {
                let body = b"fake-installer";
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                ) + std::str::from_utf8(body).unwrap()
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_owned()
            };
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    let url = format!("http://{addr}/JustForH/SVNWorkBench-Rust/releases/latest");

    let downloads = tmp.path().join("updates");
    let make_app = |day: &str, delay: Duration| {
        let store = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
        let registry =
            ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
        let mut app =
            WorkbenchApp::with_config(Instant::now(), None, registry, String::new(), Some(store));
        app.startup_update_check = true;
        app.update_check_delay = delay;
        app.update_check_day = day.to_owned();
        app.update_check_url = url.clone();
        app.update_download_dir = downloads.clone();
        app.update_linux_install_kind = install_kind;
        app
    };
    let wait_new_version = |h: &mut Harness<WorkbenchApp>, label: &str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            h.advance(Duration::from_millis(60));
            if update_available_version(&h.app) == Some("v9.9.9") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for {label}: status={:?} toast={:?} log={}",
                h.app.status_text(),
                h.app.toast_text(),
                h.app.log_text()
            );
            std::thread::sleep(Duration::from_millis(15));
        }
    };

    // 参照 Winc：启动后不立即检查，先等待一段时间（默认 5 秒），且到点时才开始并记录当天日期。
    let mut h = harness(make_app("2026-12-31", Duration::from_secs(3600)));
    h.frame();
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert_eq!(update_available_version(&h.app), None);
    assert_eq!(h.app.status_text(), "就绪");
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(saved.settings().last_update_check_date.is_empty());
    drop(h);

    // 当天首次启动：延迟到点后自动检查一次，发现新版本后静默显示状态栏「更新」按钮，并持久化当天日期。
    let mut h = harness(make_app("2026-12-31", Duration::ZERO));
    h.frame();
    wait_new_version(&mut h, "first daily update check");
    assert_eq!(h.app.toast_text(), None);
    assert_eq!(h.app.status_text(), "就绪");
    assert!(!h.app.log_text().contains("发现新版本"));
    assert!(
        h.all(Role::Button).iter().any(|button| {
            button.name() == Some("更新") && button.rect().y < 60.0 && button.rect().x > 800.0
        }),
        "应有右上角「更新」按钮"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert_eq!(saved.settings().last_update_check_date, "2026-12-31");
    drop(h);

    // 同一天再次启动：不再发起检查。
    let mut h = harness(make_app("2026-12-31", Duration::ZERO));
    h.frame();
    h.advance(Duration::from_millis(300));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(update_available_version(&h.app), None);
    assert!(!h.app.log_text().contains("发现新版本"));
    drop(h);

    // 关闭“自动检查更新”后：跨天启动也不发起检查。
    {
        let mut store = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
        store.set_auto_update_check(false).unwrap();
    }
    let mut h = harness(make_app("2027-01-01", Duration::ZERO));
    h.frame();
    h.advance(Duration::from_millis(300));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(update_available_version(&h.app), None);
    assert!(!h.app.update_auto_check);
    drop(h);

    // 重新开启自动检查后：当天首次启动再次检查，并更新日期。
    {
        let mut store = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
        store.set_auto_update_check(true).unwrap();
    }
    let mut h = harness(make_app("2027-01-01", Duration::ZERO));
    h.frame();
    wait_new_version(&mut h, "next day daily update check");
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert_eq!(saved.settings().last_update_check_date, "2027-01-01");
}

#[test]
fn about_auto_update_check_toggle_persists() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg_dir = tmp.path().join("cfg");
    let legacy = tmp.path().join("legacy.json");
    let store = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    let app = WorkbenchApp::with_config(Instant::now(), None, registry, String::new(), Some(store))
        .with_preview_data();
    let mut h = harness(app);
    h.frame();
    h.click(Role::Button, "更多操作");
    settle_ms(&mut h, 160);
    let menu_label = format!("关于 SVNWorkBench v{}…", env!("CARGO_PKG_VERSION"));
    h.click(Role::MenuItem, menu_label.as_str());
    settle_ms(&mut h, 160);
    assert!(h.app.update_auto_check);
    h.click(Role::CheckBox, "自动检查更新");
    settle_ms(&mut h, 80);
    assert!(!h.app.update_auto_check);
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(!saved.settings().auto_update_check);
    h.click(Role::CheckBox, "自动检查更新");
    settle_ms(&mut h, 80);
    assert!(h.app.update_auto_check);
    let saved = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
    assert!(saved.settings().auto_update_check);
}
