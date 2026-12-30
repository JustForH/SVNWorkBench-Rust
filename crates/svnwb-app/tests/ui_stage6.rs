//! 阶段 6 无窗口 UI 测试：登录凭据管理窗口与输入框快捷键。

use std::fs;
use std::path::Path;
use std::time::Instant;

use cpui::{Shortcut, Theme};
use cpui_test::{Harness, Role, Setup};
use svnwb_app::WorkbenchApp;
use svnwb_app::theme_registry::ThemeRegistry;
use svnwb_core::auth::list_credentials;

fn harness(app: WorkbenchApp) -> Harness<WorkbenchApp> {
    let setup = Setup::new().size(1120, 780).theme(app.initial_theme());
    Harness::with(setup, app)
}

fn app_with_auth(auth_dir: &Path) -> WorkbenchApp {
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    WorkbenchApp::with_config(Instant::now(), None, registry, String::new(), None)
        .with_auth_dir(auth_dir.to_path_buf())
}

const AUTH_ALICE: &str = "K 8\npasstype\nV 8\nsimple\nK 8\nusername\nV 5\nalice\nK 8\npassword\nV 6\nsecret\nK 15\nsvn:realmstring\nV 44\n<https://svn.example.com:8443> Example repo\nK 8\nsvnbitmap\nV 1\n1\nEND\n";
const AUTH_BOB: &str = "K 8\npasstype\nV 8\nsimple\nK 8\nusername\nV 3\nbob\nK 8\npassword\nV 3\npw2\nK 15\nsvn:realmstring\nV 34\n<https://other.example.com> repo\nEND\n";

#[test]
fn credentials_dialog_lists_confirms_and_deletes_cached_credentials() {
    let tmp = tempfile::tempdir().unwrap();
    let auth_dir = tmp.path().join("svn.simple");
    fs::create_dir_all(&auth_dir).unwrap();
    fs::write(auth_dir.join("aaaa"), AUTH_ALICE).unwrap();
    fs::write(auth_dir.join("bbbb"), AUTH_BOB).unwrap();

    let mut harness = harness(app_with_auth(&auth_dir));
    harness.frame();
    assert_eq!(list_credentials(&auth_dir).len(), 2);

    harness.click(Role::Button, "更多操作");
    harness.frame();
    harness.click(Role::MenuItem, "账号管理…");
    harness.frame();
    assert!(harness.app.credentials_open());
    assert_eq!(harness.app.credential_files(), vec!["aaaa", "bbbb"]);
    let credentials = harness.find(Role::Dialog, "SVN 登录凭据").unwrap();
    assert!(
        credentials.rect().w >= 760.0,
        "凭据弹窗应加宽，实际 {}",
        credentials.rect().w
    );
    assert!(harness.find(Role::Label, "alice").is_some());
    assert!(
        harness
            .find(Role::Label, "<https://svn.example.com:8443> Example repo")
            .is_some()
    );
    // 未选中时删除按钮禁用
    assert!(harness.get(Role::Button, "删除所选…").node.is_disabled());

    // 选中 alice 凭据 → 删除按钮可用 → 确认框展示凭据名称
    let alice = harness.get(Role::Label, "alice").center();
    harness.click_at(alice);
    harness.frame();
    let del = harness.get(Role::Button, "删除所选…");
    assert!(!del.node.is_disabled());
    harness.click(Role::Button, "删除所选…");
    harness.frame();
    assert!(harness.find(Role::Dialog, "删除登录凭据").is_some());
    assert!(
        harness
            .all(Role::Label)
            .iter()
            .any(|e| e.name().is_some_and(|n| n.contains("Example repo")))
    );
    // 取消不删除
    harness.click(Role::Button, "取消");
    harness.frame();
    assert_eq!(list_credentials(&auth_dir).len(), 2);
    assert!(harness.app.credentials_open());

    // 再次删除并确认
    harness.click(Role::Button, "删除所选…");
    harness.frame();
    harness.click(Role::Button, "确认删除");
    harness.frame();
    assert_eq!(list_credentials(&auth_dir).len(), 1);
    assert_eq!(harness.app.credential_files(), vec!["bbbb"]);
    assert!(
        harness
            .app
            .credentials_notice()
            .unwrap_or_default()
            .contains("已删除 1 条")
    );
    assert!(harness.find(Role::Dialog, "SVN 登录凭据").is_some());

    // 关闭弹窗
    harness.click(Role::Button, "关闭");
    harness.frame();
    assert!(!harness.app.credentials_open());
    assert!(harness.find(Role::Dialog, "SVN 登录凭据").is_none());
}

#[test]
fn text_input_ctrl_a_selects_all_and_typing_replaces() {
    let registry = ThemeRegistry::load_from_dir(Path::new("/nonexistent-svnwb-themes-for-tests"));
    let app = WorkbenchApp::with_registry(Instant::now(), None, registry, "晴昼".into());
    let mut harness = Harness::with(Setup::new().size(1120, 780).theme(Theme::light()), app);
    harness.frame();
    let input = harness.get(Role::MultilineTextInput, "提交说明").center();
    harness.click_at(input);
    harness.type_text("hello");
    harness.frame();
    assert_eq!(harness.app.commit_message(), "hello");
    harness.shortcut(Shortcut::command('a'));
    harness.frame();
    harness.type_text("x");
    harness.frame();
    assert_eq!(harness.app.commit_message(), "x");
}
