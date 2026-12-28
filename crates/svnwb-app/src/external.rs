//! 调用系统默认程序打开本地文件（Linux 桌面使用 `xdg-open`）。

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use svnwb_core::status::ItemStatus;

/// 默认打开程序。
pub const DEFAULT_OPENER: &str = "xdg-open";

static CAPTURE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// 已启动的打开程序与它独立的 stderr 捕获文件。
pub struct SpawnedOpener {
    child: Child,
    stderr_path: PathBuf,
}

fn create_stderr_capture() -> Result<(PathBuf, File), String> {
    let dir = std::env::temp_dir();
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    for _ in 0..8 {
        let sequence = CAPTURE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(
            "svnwb-opener-{}-{nonce}-{sequence}.log",
            std::process::id()
        ));
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("创建打开程序错误捕获文件失败：{err}")),
        }
    }
    Err("无法创建打开程序错误捕获文件".to_owned())
}

/// 该状态的条目是否可能存在于本地磁盘上可被打开。
///
/// 已删除 / 缺失的条目即使磁盘上碰巧残留同名文件也不主动打开，避免误打开过期内容。
pub fn is_openable_status(status: ItemStatus) -> bool {
    !matches!(status, ItemStatus::Missing | ItemStatus::Deleted)
}

/// 把工作副本内相对路径转为可交给默认程序打开的本地绝对路径。
///
/// 拒绝绝对路径与 `..` 等越出工作副本的路径；要求条目状态可打开且文件当前存在。
pub fn change_file_path(wc: &Path, relative: &str, status: ItemStatus) -> Option<PathBuf> {
    if !is_openable_status(status) {
        return None;
    }
    let relative = relative.trim();
    if relative.is_empty() {
        return None;
    }
    let rel = Path::new(relative);
    if rel.is_absolute()
        || rel
            .components()
            .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let path = wc.join(rel);
    path.exists().then_some(path)
}

/// 启动系统默认程序打开指定路径；stderr 重定向到独立文件，避免打开的程序
/// 继承管道导致等待结束/读取输出时被长期阻塞。
pub fn spawn_opener(program: &OsStr, path: &Path) -> Result<SpawnedOpener, String> {
    let (stderr_path, stderr_file) = create_stderr_capture()?;
    let child = Command::new(program)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file))
        .spawn();
    match child {
        Ok(child) => Ok(SpawnedOpener { child, stderr_path }),
        Err(err) => {
            let _ = std::fs::remove_file(&stderr_path);
            Err(format!("启动 {} 失败：{err}", program.to_string_lossy()))
        }
    }
}

/// 等待打开程序退出；非零退出或 stderr 内容作为可读错误返回。
pub fn wait_opener(program: &OsStr, mut spawned: SpawnedOpener) -> Result<(), String> {
    let waited = spawned.child.wait();
    if waited.as_ref().is_ok_and(|status| status.success()) {
        let _ = std::fs::remove_file(&spawned.stderr_path);
        return Ok(());
    }
    let stderr = std::fs::read_to_string(&spawned.stderr_path)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let _ = std::fs::remove_file(&spawned.stderr_path);
    let status = match waited {
        Ok(status) => match status.code() {
            Some(code) => format!("退出码 {code}"),
            None => "被信号终止".to_owned(),
        },
        Err(err) => {
            return Err(format!(
                "等待 {} 退出失败：{err}",
                program.to_string_lossy()
            ));
        }
    };
    let program = program.to_string_lossy();
    if stderr.is_empty() {
        Err(format!("{program} {status}"))
    } else {
        Err(format!("{program} {status}：{stderr}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_path_rejects_missing_deleted_traversal_and_absolute() {
        let dir = tempfile::tempdir().unwrap();
        let wc = dir.path();
        std::fs::write(wc.join("a.txt"), "x").unwrap();
        assert!(change_file_path(wc, "a.txt", ItemStatus::Modified).is_some());
        assert!(change_file_path(wc, "a.txt", ItemStatus::Deleted).is_none());
        assert!(change_file_path(wc, "a.txt", ItemStatus::Missing).is_none());
        assert!(change_file_path(wc, "missing.txt", ItemStatus::Modified).is_none());
        assert!(change_file_path(wc, "../a.txt", ItemStatus::Modified).is_none());
        assert!(
            change_file_path(wc, wc.join("a.txt").to_str().unwrap(), ItemStatus::Modified)
                .is_none()
        );
        assert!(change_file_path(wc, "  ", ItemStatus::Modified).is_none());
    }

    #[test]
    fn openable_status_matches_missing_and_deleted_rules() {
        assert!(!is_openable_status(ItemStatus::Missing));
        assert!(!is_openable_status(ItemStatus::Deleted));
        assert!(is_openable_status(ItemStatus::Modified));
        assert!(is_openable_status(ItemStatus::Added));
        assert!(is_openable_status(ItemStatus::Unversioned));
    }
}
