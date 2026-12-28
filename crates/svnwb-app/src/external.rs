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
    let (stderr_path, stderr_file) = create_stderr_capture()?;
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let child = command
        .arg(path)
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

/// Linux 终端候选：(程序名, 指定工作目录的参数模板)。
/// 模板中 `{dir}` 替换为目录路径；空模板表示靠子进程工作目录定位。
const LINUX_TERMINALS: &[(&str, &[&str])] = &[
    ("x-terminal-emulator", &[]),
    ("gnome-terminal", &["--working-directory={dir}"]),
    ("konsole", &["--workdir", "{dir}"]),
    ("xfce4-terminal", &["--working-directory={dir}"]),
    ("deepin-terminal", &["--working-directory={dir}"]),
    ("ukui-terminal", &["--working-directory={dir}"]),
    ("mate-terminal", &["--working-directory={dir}"]),
    ("kitty", &["--directory={dir}"]),
    ("alacritty", &["--working-directory={dir}"]),
    ("wezterm", &["start", "--cwd", "{dir}"]),
    ("xterm", &[]),
];

/// 按候选顺序生成 Linux 终端启动命令（程序 + 参数），`$TERMINAL` 优先。
fn linux_terminal_candidates(dir: &Path, terminal_env: Option<&str>) -> Vec<(String, Vec<String>)> {
    let dir_text = dir.to_string_lossy().into_owned();
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    if let Some(program) = terminal_env.map(str::trim).filter(|v| !v.is_empty()) {
        out.push((program.to_owned(), Vec::new()));
    }
    for (program, template) in LINUX_TERMINALS {
        if out.iter().any(|(existing, _)| existing == program) {
            continue;
        }
        let args = template
            .iter()
            .map(|arg| arg.replace("{dir}", &dir_text))
            .collect();
        out.push((program.to_string(), args));
    }
    out
}

/// 在系统终端中打开目录（命令面板兜底入口）。成功返回终端程序名。
///
/// Linux 依次尝试 `$TERMINAL` 与常见终端；macOS 用 `open -a Terminal`；
/// Windows 新开 `cmd` 窗口并继承工作目录。找不到可用终端时返回中文错误。
pub fn open_terminal(dir: &Path) -> Result<String, String> {
    if !dir.is_dir() {
        return Err(format!("目录不存在: {}", dir.display()));
    }
    #[cfg(target_os = "macos")]
    {
        spawn_detached("open", &["-a", "Terminal", &dir.to_string_lossy()], dir)?;
        Ok("Terminal".to_owned())
    }
    #[cfg(target_os = "windows")]
    {
        spawn_detached("cmd", &["/C", "start", "cmd"], dir)?;
        Ok("cmd".to_owned())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let terminal_env = std::env::var("TERMINAL").ok();
        let candidates = linux_terminal_candidates(dir, terminal_env.as_deref());
        let mut tried: Vec<String> = Vec::new();
        for (program, args) in &candidates {
            tried.push(program.clone());
            let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
            if spawn_detached(program, &arg_refs, dir).is_ok() {
                return Ok(program.clone());
            }
        }
        Err(format!(
            "未找到可用的系统终端（已尝试 {}），请手动在 {} 打开终端",
            tried.join("、"),
            dir.display()
        ))
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = dir;
        Err("当前平台不支持在系统终端打开目录".to_owned())
    }
}

/// 分离启动终端进程（不等待退出，标准流断开）。
fn spawn_detached(program: &str, args: &[&str], dir: &Path) -> Result<(), String> {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("启动 {program} 失败：{err}"))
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
    fn linux_terminal_candidates_prefer_env_and_expand_dir() {
        let dir = Path::new("/tmp/wc dir");
        let candidates = linux_terminal_candidates(dir, Some("my-term"));
        assert_eq!(candidates[0].0, "my-term");
        let gnome = candidates
            .iter()
            .find(|(program, _)| program == "gnome-terminal")
            .unwrap();
        assert_eq!(gnome.1, ["--working-directory=/tmp/wc dir"]);
        let konsole = candidates
            .iter()
            .find(|(program, _)| program == "konsole")
            .unwrap();
        assert_eq!(konsole.1, ["--workdir", "/tmp/wc dir"]);
        // 环境变量与候选同名时不重复。
        let dedup = linux_terminal_candidates(dir, Some("kitty"));
        assert_eq!(
            dedup
                .iter()
                .filter(|(program, _)| program == "kitty")
                .count(),
            1
        );
        assert_eq!(dedup[0].0, "kitty");
    }

    #[test]
    fn open_terminal_rejects_missing_dir() {
        let err = open_terminal(Path::new("/definitely/not/a/dir")).unwrap_err();
        assert!(err.contains("目录不存在"), "{err}");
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
}
