//! 阶段 2 集成测试：真实 `svn` / `svnadmin` 本地 `file://` 仓库，经 Hub 后台任务层跑通核心操作。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use svnwb_core::revert::plan_revert;
use svnwb_core::status::ItemStatus;
use svnwb_svn::{Event, Hub, HubOptions, LogSource, SvnOp, TaskError, TaskResult};

fn have_tool(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

fn run_svn(cwd: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// 启动任务并泵事件直到 Done，返回（结果、日志路径、全部事件）。
fn run_task(hub: &mut Hub, op: SvnOp) -> (Result<TaskResult, TaskError>, PathBuf, Vec<Event>) {
    let run_id = hub.start(op).expect("start task");
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(Instant::now() < deadline, "task {run_id} timed out");
        match hub.recv_timeout(Duration::from_millis(100)) {
            Ok(event) => {
                events.push(event.clone());
                if let Event::Done {
                    run_id: done_id,
                    result,
                    log_path,
                } = event
                    && done_id == run_id
                {
                    return (result, log_path, events);
                }
            }
            Err(_) => continue,
        }
    }
}

fn expect_ok(hub: &mut Hub, op: SvnOp) -> (TaskResult, PathBuf) {
    let (result, log_path, _events) = run_task(hub, op);
    match result {
        Ok(value) => (value, log_path),
        Err(err) => panic!(
            "task failed: {err:?}\nlog: {}",
            fs::read_to_string(&log_path).unwrap_or_default()
        ),
    }
}

struct Fixture {
    _tmp: tempfile::TempDir,
    wc: PathBuf,
    url: String,
    hub: Hub,
}

fn setup_fixture(tag: &str) -> Option<Fixture> {
    if !have_tool("svn") || !have_tool("svnadmin") {
        eprintln!("skipping {tag}: svn/svnadmin not installed");
        return None;
    }
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    let status = Command::new("svnadmin")
        .args(["create", repo.to_str().unwrap()])
        .status()
        .expect("svnadmin create");
    assert!(status.success());
    let url = format!("file://{}", repo.display());
    let wc = tmp.path().join("wc");
    let out = Command::new("svn")
        .args(["checkout", &url, wc.to_str().unwrap()])
        .output()
        .expect("svn checkout");
    assert!(
        out.status.success(),
        "checkout failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let hub = Hub::new(HubOptions::with_log_dir(tmp.path().join("logs")));
    Some(Fixture {
        _tmp: tmp,
        wc,
        url,
        hub,
    })
}

#[test]
fn info_status_add_commit_update_and_log_flow() {
    let Some(mut fx) = setup_fixture("core") else {
        return;
    };

    // info：工作副本路径 → URL 与仓库根
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Info {
            target: fx.wc.display().to_string(),
        },
    );
    match result {
        TaskResult::Info(info) => {
            assert_eq!(svnwb_core::urlutil::normalize_svn_url(&info.url), fx.url);
            assert_eq!(svnwb_core::urlutil::normalize_svn_url(&info.root), fx.url);
            assert_eq!(info.kind, "dir");
        }
        other => panic!("unexpected: {other:?}"),
    }

    // 初始 status 为空
    let (result, _) = expect_ok(&mut fx.hub, SvnOp::Status { wc: fx.wc.clone() });
    assert_eq!(result, TaskResult::Status(Vec::new()));

    // 添加文件与目录（Hub 的 Add）
    fs::write(fx.wc.join("a.txt"), "line1\nline2\n").unwrap();
    fs::create_dir(fx.wc.join("dir")).unwrap();
    fs::write(fx.wc.join("dir/b.txt"), "b\n").unwrap();
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Add {
            wc: fx.wc.clone(),
            paths: vec!["a.txt".into(), "dir".into()],
        },
    );
    assert_eq!(result, TaskResult::Completed);

    // status：A 新增（带 --no-ignore，未版本控制/忽略在最后）
    let (result, _) = expect_ok(&mut fx.hub, SvnOp::Status { wc: fx.wc.clone() });
    let TaskResult::Status(items) = result else {
        panic!("expected status");
    };
    let pairs: Vec<(&str, ItemStatus)> =
        items.iter().map(|i| (i.path.as_str(), i.status)).collect();
    assert_eq!(
        pairs,
        vec![
            ("a.txt", ItemStatus::Added),
            ("dir", ItemStatus::Added),
            ("dir/b.txt", ItemStatus::Added)
        ]
    );

    // 提交（Hub 的 Commit）：英文/中文环境都能解析版本号
    let (result, commit_log) = expect_ok(
        &mut fx.hub,
        SvnOp::Commit {
            wc: fx.wc.clone(),
            message: "初始提交".into(),
            paths: vec!["a.txt".into(), "dir".into()],
        },
    );
    match result {
        TaskResult::Committed { revision } => {
            assert_eq!(revision.as_deref(), Some("1"));
            let log = fs::read_to_string(&commit_log).unwrap();
            assert!(log.contains("提交完成，新版本 r1"), "{log}");
        }
        other => panic!("unexpected: {other:?}"),
    }

    // 工作副本干净
    let (result, _) = expect_ok(&mut fx.hub, SvnOp::Status { wc: fx.wc.clone() });
    assert_eq!(result, TaskResult::Status(Vec::new()));

    // 更新
    let (result, _) = expect_ok(&mut fx.hub, SvnOp::Update { wc: fx.wc.clone() });
    assert_eq!(result, TaskResult::Updated);

    // 日志（工作副本目标）：最新在前、带改动路径、来源与仓库根
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Log {
            source: LogSource::WorkCopy(fx.wc.clone()),
            limit: 10,
        },
    );
    match result {
        TaskResult::Log {
            entries,
            wc_url,
            root,
        } => {
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].revision, "1");
            assert!(!entries[0].author.trim().is_empty());
            assert_eq!(entries[0].message, "初始提交");
            let paths: Vec<&str> = entries[0].paths.iter().map(|p| p.path.as_str()).collect();
            assert!(paths.contains(&"/a.txt"), "{paths:?}");
            assert!(paths.contains(&"/dir/b.txt"), "{paths:?}");
            assert_eq!(svnwb_core::urlutil::normalize_svn_url(&wc_url), fx.url);
            assert_eq!(svnwb_core::urlutil::normalize_svn_url(&root), fx.url);
        }
        other => panic!("unexpected: {other:?}"),
    }

    // 日志（URL 目标）
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Log {
            source: LogSource::Url(fx.url.clone()),
            limit: 5,
        },
    );
    match result {
        TaskResult::Log { entries, root, .. } => {
            assert_eq!(entries.len(), 1);
            assert_eq!(svnwb_core::urlutil::normalize_svn_url(&root), fx.url);
        }
        other => panic!("unexpected: {other:?}"),
    }

    // list：目录在前、文件在后
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::List {
            url: fx.url.clone(),
        },
    );
    match result {
        TaskResult::List(items) => {
            let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
            assert_eq!(names, vec!["dir", "a.txt"]);
            let dir = &items[0];
            assert_eq!(dir.kind, "dir");
            assert_eq!(dir.revision, "1");
            assert_eq!(dir.size, "");
            let file = &items[1];
            assert_eq!(file.kind, "file");
            assert_eq!(file.size, "12");
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn status_reports_modified_ignored_and_unversioned_in_order() {
    let Some(mut fx) = setup_fixture("status") else {
        return;
    };
    fs::write(fx.wc.join("a.txt"), "one\n").unwrap();
    run_svn(&fx.wc, &["add", "a.txt"]);
    run_svn(&fx.wc, &["commit", "-m", "init"]);

    fs::write(fx.wc.join("a.txt"), "one\ntwo\n").unwrap();
    fs::write(fx.wc.join("notes.txt"), "n\n").unwrap();
    fs::write(fx.wc.join("libfoo.so"), [0u8, 1, 2, 3]).unwrap();

    let (result, _) = expect_ok(&mut fx.hub, SvnOp::Status { wc: fx.wc.clone() });
    let TaskResult::Status(items) = result else {
        panic!("expected status");
    };
    let paths: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(paths, vec!["a.txt", "libfoo.so", "notes.txt"]);
    assert_eq!(items[0].status, ItemStatus::Modified);
    assert_eq!(items[0].revision, "1");
    assert_eq!(items[1].status, ItemStatus::Ignored);
    assert_eq!(items[1].revision, "");
    assert_eq!(items[2].status, ItemStatus::Unversioned);
    assert_eq!(items[2].revision, "");
}

#[test]
fn diff_cat_and_export_with_encoding_and_force() {
    let Some(mut fx) = setup_fixture("diff") else {
        return;
    };
    fs::write(fx.wc.join("a.txt"), "line1\nline2\n").unwrap();
    // GBK 编码的“中文”
    let gbk_old = [0xD6, 0xD0, 0xCE, 0xC4, b'\n'];
    fs::write(fx.wc.join("gbk.txt"), gbk_old).unwrap();
    run_svn(&fx.wc, &["add", "a.txt", "gbk.txt"]);
    run_svn(&fx.wc, &["commit", "-m", "init"]);

    // 修改 UTF-8 文件与 GBK 文件
    fs::write(fx.wc.join("a.txt"), "line1\nline2\nline3\n").unwrap();
    let gbk_new = [0xD0, 0xC2, 0xCE, 0xC4, b'\n']; // “新文”
    fs::write(fx.wc.join("gbk.txt"), gbk_new).unwrap();

    // 内置差异：原始字节交给 core 解码
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Diff {
            wc: fx.wc.clone(),
            path: Some("a.txt".into()),
        },
    );
    match result {
        TaskResult::Diff { lines, stats } => {
            assert!(lines.iter().any(|l| l == "+line3"), "{lines:?}");
            assert_eq!(stats.added, 1);
            assert_eq!(stats.hunks, 1);
        }
        other => panic!("unexpected: {other:?}"),
    }
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Diff {
            wc: fx.wc.clone(),
            path: Some("gbk.txt".into()),
        },
    );
    match result {
        TaskResult::Diff { lines, .. } => {
            assert!(lines.iter().any(|l| l == "-中文"), "{lines:?}");
            assert!(lines.iter().any(|l| l == "+新文"), "{lines:?}");
            assert!(!lines.iter().any(|l| l.contains('\u{FFFD}')), "{lines:?}");
        }
        other => panic!("unexpected: {other:?}"),
    }

    // cat BASE 到文件：原始字节与 BASE 版本一致
    let base_out = fx._tmp.path().join("base.bin");
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Cat {
            wc: fx.wc.clone(),
            path: "gbk.txt".into(),
            out: base_out.clone(),
        },
    );
    assert_eq!(
        result,
        TaskResult::Cat {
            path: base_out.clone()
        }
    );
    assert_eq!(fs::read(&base_out).unwrap(), gbk_old);

    // cat 不存在的路径：失败且不留下半截输出文件
    let bad_out = fx._tmp.path().join("bad.bin");
    let (result, _, _) = run_task(
        &mut fx.hub,
        SvnOp::Cat {
            wc: fx.wc.clone(),
            path: "no-such-file.txt".into(),
            out: bad_out.clone(),
        },
    );
    assert!(result.is_err());
    assert!(!bad_out.exists());

    // 导出（未提交的本地修改不影响 HEAD 导出）
    let export_dir = fx._tmp.path().join("export");
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Export {
            url: fx.url.clone(),
            dst: export_dir.clone(),
            force: false,
        },
    );
    assert_eq!(result, TaskResult::Exported(export_dir.clone()));
    assert_eq!(
        fs::read_to_string(export_dir.join("a.txt")).unwrap(),
        "line1\nline2\n"
    );
    assert!(!export_dir.join(".svn").exists());

    // 目标已存在：不带 --force 失败，带 --force 成功覆盖
    let (result, _, _) = run_task(
        &mut fx.hub,
        SvnOp::Export {
            url: fx.url.clone(),
            dst: export_dir.clone(),
            force: false,
        },
    );
    assert!(result.is_err());
    fs::write(export_dir.join("extra.txt"), "keep").unwrap();
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Export {
            url: fx.url.clone(),
            dst: export_dir.clone(),
            force: true,
        },
    );
    assert_eq!(result, TaskResult::Exported(export_dir.clone()));
    assert_eq!(
        fs::read_to_string(export_dir.join("extra.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn revert_handles_new_tree_and_deleted_tree_without_e155038() {
    let Some(mut fx) = setup_fixture("revert") else {
        return;
    };
    fs::create_dir(fx.wc.join("sub")).unwrap();
    fs::write(fx.wc.join("sub/d.txt"), "d\n").unwrap();
    fs::write(fx.wc.join("m.txt"), "m\n").unwrap();
    run_svn(&fx.wc, &["add", "sub", "m.txt"]);
    run_svn(&fx.wc, &["commit", "-m", "init"]);

    // 1) 新增目录整棵子树：svn add 后按 added 状态走 deep revert
    fs::create_dir(fx.wc.join("newdir")).unwrap();
    fs::write(fx.wc.join("newdir/sub.txt"), "new\n").unwrap();
    run_svn(&fx.wc, &["add", "newdir"]);
    let (result, _) = expect_ok(&mut fx.hub, SvnOp::Status { wc: fx.wc.clone() });
    let TaskResult::Status(items) = result else {
        panic!("status");
    };
    let plan = plan_revert(items.iter().filter(|i| i.path.starts_with("newdir")));
    assert!(plan.shallow.is_empty());
    assert_eq!(plan.deep_roots, vec!["newdir"]);
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Revert {
            wc: fx.wc.clone(),
            shallow: plan.shallow,
            deep_roots: plan.deep_roots,
        },
    );
    assert_eq!(result, TaskResult::Completed);
    let (result, _) = expect_ok(&mut fx.hub, SvnOp::Status { wc: fx.wc.clone() });
    let TaskResult::Status(items) = result else {
        panic!("status");
    };
    assert!(
        !items
            .iter()
            .any(|i| i.path.starts_with("newdir") && i.status == ItemStatus::Added),
        "{items:?}"
    );
    // svn revert 会把新增目录变回未版本控制文件，清理掉以免干扰后续断言。
    fs::remove_dir_all(fx.wc.join("newdir")).unwrap();

    // 2) 删除版本控制目录：svn delete --force → 按 deleted 状态整棵还原
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Delete {
            wc: fx.wc.clone(),
            paths: vec!["sub".into()],
        },
    );
    assert_eq!(result, TaskResult::Completed);
    assert!(!fx.wc.join("sub").exists());
    let (result, _) = expect_ok(&mut fx.hub, SvnOp::Status { wc: fx.wc.clone() });
    let TaskResult::Status(items) = result else {
        panic!("status");
    };
    assert!(
        items
            .iter()
            .any(|i| i.path == "sub" && i.status == ItemStatus::Deleted)
    );
    let plan = plan_revert(
        items
            .iter()
            .filter(|i| i.path == "sub" || i.path.starts_with("sub/")),
    );
    assert_eq!(plan.deep_roots, vec!["sub"]);
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Revert {
            wc: fx.wc.clone(),
            shallow: plan.shallow,
            deep_roots: plan.deep_roots,
        },
    );
    assert_eq!(result, TaskResult::Completed);
    assert_eq!(fs::read_to_string(fx.wc.join("sub/d.txt")).unwrap(), "d\n");
    let (result, _) = expect_ok(&mut fx.hub, SvnOp::Status { wc: fx.wc.clone() });
    assert_eq!(result, TaskResult::Status(Vec::new()));

    // 3) 普通修改目录用 --depth=empty 不碰子文件修改；子文件修改保留
    fs::write(fx.wc.join("sub/d.txt"), "changed\n").unwrap();
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Revert {
            wc: fx.wc.clone(),
            shallow: vec!["m.txt".into()],
            deep_roots: vec![],
        },
    );
    assert_eq!(result, TaskResult::Completed);
    assert_eq!(
        fs::read_to_string(fx.wc.join("sub/d.txt")).unwrap(),
        "changed\n"
    );
    assert_eq!(fs::read_to_string(fx.wc.join("m.txt")).unwrap(), "m\n");

    // 4) 删除未版本控制文件：--force 直接从磁盘删除
    fs::write(fx.wc.join("loose.txt"), "loose\n").unwrap();
    let (result, _) = expect_ok(
        &mut fx.hub,
        SvnOp::Delete {
            wc: fx.wc.clone(),
            paths: vec!["loose.txt".into()],
        },
    );
    assert_eq!(result, TaskResult::Completed);
    assert!(!fx.wc.join("loose.txt").exists());
}

#[test]
fn hub_validates_invalid_inputs_without_starting_task() {
    let Some(mut fx) = setup_fixture("validate") else {
        return;
    };
    let err = fx
        .hub
        .start(SvnOp::Commit {
            wc: fx.wc.clone(),
            message: "   ".into(),
            paths: vec![],
        })
        .unwrap_err();
    assert!(matches!(err, svnwb_svn::StartError::Invalid(_)));
    assert!(!fx.hub.is_busy());
    let err = fx
        .hub
        .start(SvnOp::Status {
            wc: PathBuf::from("/definitely/not/a/wc"),
        })
        .unwrap_err();
    assert!(err.to_string().contains("工作副本目录不存在"));

    // 运行日志落在指定目录，文件头含目标与模式
    let (_result, log_path, events) = run_task(&mut fx.hub, SvnOp::Status { wc: fx.wc.clone() });
    assert!(log_path.starts_with(fx._tmp.path().join("logs")));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Log { text, .. } if text.contains("--non-interactive")))
    );
    let log = fs::read_to_string(&log_path).unwrap();
    assert!(log.contains("# 目标: wc  模式: status  时间:"));
    assert!(log.contains("svn --non-interactive status --xml --no-ignore"));
}
