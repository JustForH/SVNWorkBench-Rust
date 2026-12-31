//! 调用系统默认程序打开本地文件。
//!
//! 平台选择集中在这里：Linux 使用 `xdg-open`，macOS 使用 `open`，Windows 通过
//! `ShellExecuteExW` 交给系统 Shell（不经过 `cmd.exe`）。

use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use svnwb_core::status::ItemStatus;

#[cfg(target_os = "windows")]
mod windows;

/// 打开本地文件时使用的启动方式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenLauncher {
    /// 按当前平台选择默认方式。
    PlatformDefault,
    /// 显式指定启动程序（测试或自定义配置）。
    Program(OsString),
}

impl OpenLauncher {
    /// 用于日志展示的启动方式名称。
    pub fn label(&self) -> String {
        match self {
            Self::PlatformDefault => default_label().to_owned(),
            Self::Program(program) => program.to_string_lossy().into_owned(),
        }
    }
}

fn default_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "系统 Shell"
    } else {
        "xdg-open"
    }
}

/// 在系统终端中打开目录时使用的启动方式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalLauncher {
    /// 按当前平台选择系统终端。
    PlatformDefault,
    /// 显式指定终端程序（测试或自定义配置），目录同时作为工作目录与首个参数传入。
    Program(OsString),
}

impl TerminalLauncher {
    /// 用于日志展示的启动方式名称。
    pub fn label(&self) -> String {
        match self {
            Self::PlatformDefault => {
                if cfg!(target_os = "macos") {
                    "Terminal".to_owned()
                } else if cfg!(windows) {
                    "Windows Terminal".to_owned()
                } else {
                    "系统终端".to_owned()
                }
            }
            Self::Program(program) => program.to_string_lossy().into_owned(),
        }
    }
}

static CAPTURE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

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

/// 按指定启动方式打开本地文件；会等待启动命令结束，应在后台线程调用。
pub fn open_external(launcher: &OpenLauncher, path: &Path) -> Result<(), String> {
    match launcher {
        OpenLauncher::PlatformDefault => open_with_platform_default(path),
        OpenLauncher::Program(program) => run_command(program, path),
    }
}

/// 用系统默认浏览器打开 http(s) 链接；会等待启动命令结束，应在后台线程调用。
pub fn open_url(launcher: &OpenLauncher, url: &str) -> Result<(), String> {
    if !crate::about::is_safe_url(url) {
        return Err("仅支持打开 http(s) 链接".to_owned());
    }
    match launcher {
        OpenLauncher::PlatformDefault => open_url_with_platform_default(url),
        OpenLauncher::Program(program) => run_command_args(program, &[OsString::from(url)]),
    }
}

fn open_url_with_platform_default(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        run_command_args(OsStr::new("open"), &[OsString::from(url)])
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        run_command_args(OsStr::new("xdg-open"), &[OsString::from(url)])
    }
    #[cfg(target_os = "windows")]
    {
        windows::open_url(url)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = url;
        Err("当前平台不支持打开链接".to_owned())
    }
}

fn open_with_platform_default(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        run_command(OsStr::new("open"), path)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        run_command(OsStr::new("xdg-open"), path)
    }
    #[cfg(target_os = "windows")]
    {
        windows::open_with_default_app(path)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = path;
        Err("当前平台不支持打开本地文件".to_owned())
    }
}

/// 启动指定程序并等待结束；stderr 重定向到独立文件，避免目标程序继承管道。
fn run_command(program: &OsStr, path: &Path) -> Result<(), String> {
    run_command_args(program, &[path.as_os_str().to_os_string()])
}

fn run_command_args(program: &OsStr, args: &[OsString]) -> Result<(), String> {
    let (stderr_path, stderr_file) = create_stderr_capture()?;
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file))
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(err) => {
            let _ = std::fs::remove_file(&stderr_path);
            return Err(format!("启动 {} 失败：{err}", program.to_string_lossy()));
        }
    };
    let waited = child.wait();
    if waited.as_ref().is_ok_and(|status| status.success()) {
        let _ = std::fs::remove_file(&stderr_path);
        return Ok(());
    }
    let stderr = std::fs::read_to_string(&stderr_path)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let _ = std::fs::remove_file(&stderr_path);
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

/// 在系统终端中打开指定目录；会启动终端并在后台等待其退出，应在后台线程调用。
pub fn open_terminal(launcher: &TerminalLauncher, dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("工作副本目录不存在: {}", dir.display()));
    }
    match launcher {
        TerminalLauncher::PlatformDefault => open_terminal_platform_default(dir),
        TerminalLauncher::Program(program) => {
            let args = [dir.as_os_str().to_os_string()];
            spawn_detached(program, &args, Some(dir))
        }
    }
}

/// 启动终端程序后立即返回（终端可能长时间保持打开），由后台线程回收子进程。
fn spawn_detached(program: &OsStr, args: &[OsString], cwd: Option<&Path>) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args);
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("启动 {} 失败：{err}", program.to_string_lossy()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn open_terminal_platform_default(dir: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        run_command_args(
            OsStr::new("open"),
            &[
                OsString::from("-a"),
                OsString::from("Terminal"),
                dir.as_os_str().to_os_string(),
            ],
        )
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut candidates: Vec<OsString> = Vec::new();
        if let Some(term) = std::env::var_os("TERMINAL").filter(|value| !value.is_empty()) {
            candidates.push(term);
        }
        for name in [
            "x-terminal-emulator",
            "gnome-terminal",
            "konsole",
            "xfce4-terminal",
            "kitty",
            "alacritty",
            "foot",
            "xterm",
        ] {
            candidates.push(OsString::from(name));
        }
        let mut last_error = String::new();
        for candidate in candidates {
            match spawn_detached(&candidate, &[], Some(dir)) {
                Ok(()) => return Ok(()),
                Err(err) => last_error = err,
            }
        }
        match run_command(OsStr::new("xdg-open"), dir) {
            Ok(()) => Ok(()),
            Err(err) => Err(format!(
                "未找到可用的系统终端（{last_error}；xdg-open 失败：{err}）"
            )),
        }
    }
    #[cfg(target_os = "windows")]
    {
        windows::open_terminal(dir)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = dir;
        Err("当前平台不支持打开系统终端".to_owned())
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

    #[test]
    fn default_launcher_label_matches_platform() {
        let label = OpenLauncher::PlatformDefault.label();
        if cfg!(target_os = "macos") {
            assert_eq!(label, "open");
        } else if cfg!(windows) {
            assert_eq!(label, "系统 Shell");
        } else {
            assert_eq!(label, "xdg-open");
        }
        assert_eq!(
            OpenLauncher::Program(OsString::from("custom-opener")).label(),
            "custom-opener"
        );
    }

    #[test]
    fn missing_explicit_program_reports_spawn_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "x").unwrap();
        let missing = if cfg!(windows) {
            dir.path().join("missing-opener.exe")
        } else {
            dir.path().join("missing-opener")
        };
        let launcher = OpenLauncher::Program(missing.clone().into_os_string());
        let err = open_external(&launcher, &path).unwrap_err();
        assert!(
            err.contains("启动") && err.contains(&missing.to_string_lossy().into_owned()),
            "{err}"
        );
    }

    #[test]
    fn url_opener_checks_scheme_and_reports_spawn_error() {
        let missing = if cfg!(windows) {
            std::env::temp_dir().join("svnwb-missing-url-opener.exe")
        } else {
            std::env::temp_dir().join("svnwb-missing-url-opener")
        };
        let launcher = OpenLauncher::Program(missing.clone().into_os_string());
        let err = open_url(&launcher, "file:///etc/passwd").unwrap_err();
        assert!(err.contains("http"), "{err}");
        let err = open_url(&launcher, "https://example.com").unwrap_err();
        assert!(
            err.contains("启动") && err.contains(&missing.to_string_lossy().into_owned()),
            "{err}"
        );
    }

    #[test]
    fn terminal_launcher_passes_directory_and_backgrounds_process() {
        let dir = tempfile::tempdir().unwrap();
        let wc = dir.path().join("wc");
        std::fs::create_dir_all(&wc).unwrap();
        let output = dir.path().join("seen.txt");
        let script = dir.path().join("fake-terminal");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n%s\\n' \"$1\" \"$(pwd)\" > {}\n",
                output.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let launcher = TerminalLauncher::Program(script.into_os_string());
        open_terminal(&launcher, &wc).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !output.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let text = std::fs::read_to_string(&output).unwrap();
        let expected = wc.to_string_lossy();
        assert!(text.contains(expected.as_ref()), "{text}");
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            vec![expected.as_ref(), expected.as_ref()]
        );
        assert!(open_terminal(&launcher, &dir.path().join("missing")).is_err());
    }

    #[test]
    fn terminal_launcher_missing_program_reports_spawn_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing-terminal");
        let launcher = TerminalLauncher::Program(missing.clone().into_os_string());
        let err = open_terminal(&launcher, dir.path()).unwrap_err();
        assert!(
            err.contains("启动") && err.contains(&missing.to_string_lossy().into_owned()),
            "{err}"
        );
        assert!(TerminalLauncher::PlatformDefault.label().contains("终端"));
    }
}
