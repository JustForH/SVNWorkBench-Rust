//! SVNWorkBench 可执行入口。
//!
//! 用法：`svnworkbench [工作副本目录]`；`--help`、`--version` 不需要图形环境。

// Windows 下按 GUI 程序链接，避免双击启动时弹出控制台黑窗。
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::ffi::OsString;
use std::time::Instant;

const USAGE: &str = "\
SVNWorkBench — SVN 工作台（Rust / CPUI）

用法：
  svnworkbench [工作副本目录]

说明：
  可选参数是一个工作副本目录；阶段 1 只会把它填入“工作副本”输入框。
  环境变量：
    SVNWB_CONFIG_DIR     覆盖配置目录（默认按平台：Linux XDG、macOS Application Support、Windows APPDATA）
    SVNWB_SUBVERSION_DIR 覆盖 Subversion 配置根目录（凭据缓存解析用）
    SVNWB_THEME          启动主题名（内置或自定义主题）
    SVNWB_TRACE_STARTUP  设为任意值时，在标准错误输出去首帧耗时
";

fn main() {
    attach_parent_console();
    let started_at = Instant::now();
    let mut wc = None;
    for arg in std::env::args_os().skip(1) {
        let text = arg.to_string_lossy();
        match text.as_ref() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return;
            }
            "-V" | "--version" => {
                println!("svnworkbench {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            other if other.starts_with('-') => {
                eprintln!("未知选项：{other}\n\n{USAGE}");
                std::process::exit(2);
            }
            _ => {
                if wc.is_none() {
                    wc = Some(arg.to_string_lossy().into_owned());
                } else {
                    eprintln!("只接受一个工作副本目录参数\n\n{USAGE}");
                    std::process::exit(2);
                }
            }
        }
    }

    if let Err(message) = preflight() {
        eprintln!("{message}");
        std::process::exit(1);
    }

    if let Err(err) = svnwb_app::run(started_at, wc) {
        eprintln!("SVNWorkBench 启动失败：{err}");
        std::process::exit(1);
    }
}

/// 启动前依赖预检。
///
/// 图形库缺失时，底层窗口库会在加载动态库时直接 panic，用户只看到
/// 「点了没反应」或一串堆栈。这里提前检查关键动态库，缺失时用
/// 人话说明缺什么、怎么装，并以普通错误退出。`svn` 命令缺失只警告
/// 不拦截：主界面仍可打开，SVN 功能会不可用。
fn preflight() -> Result<(), String> {
    if !command_available("svn") {
        eprintln!("{}", missing_svn_warning_for(cfg!(windows)));
    }
    preflight_gui_libs()
}

/// 从命令行启动时接上父进程控制台，让 `--help`、`--version` 与启动错误仍能显示在终端；
/// 双击启动没有父控制台时调用失败且无副作用。
#[cfg(windows)]
#[allow(unsafe_code)]
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: 只尝试接上父进程的控制台；没有父控制台时调用失败且无副作用。
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

fn missing_svn_warning_for(windows: bool) -> &'static str {
    if windows {
        "警告：未找到 svn 命令，SVN 功能将不可用。\
         请安装 TortoiseSVN（勾选命令行工具）或 SlikSVN，并将 svn.exe 所在目录加入 PATH。"
    } else {
        "警告：未找到 svn 命令，SVN 功能将不可用。\
         Debian/Ubuntu 可执行 sudo apt install subversion 安装。"
    }
}

#[cfg(target_os = "linux")]
fn preflight_gui_libs() -> Result<(), String> {
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    if !has_wayland && !has_x11 {
        // 没有图形会话时交给窗口库自己报错，这里不猜测。
        return Ok(());
    }
    let cache = std::fs::read("/etc/ld.so.cache").unwrap_or_default();
    let search_dirs = library_search_dirs();
    let missing = missing_gui_libs(has_wayland && !has_x11, |name| {
        soname_available(name, &cache, &search_dirs)
    });
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing_libs_message(&missing))
    }
}

/// 哪些图形库缺失到会让窗口库 panic。
///
/// 本地实测两种形态都会在加载 `libxkbcommon-x11.so` 时 panic：
/// 该库整体不存在，或它存在但依赖 `libxcb-xkb` 缺失。因此 X11 下
/// 三个库缺一不可，提前报出来比崩溃堆栈友好。
#[cfg(target_os = "linux")]
fn missing_gui_libs(wayland_only: bool, available: impl Fn(&str) -> bool) -> Vec<&'static str> {
    let required: &[&'static str] = if wayland_only {
        &["libxkbcommon.so.0"]
    } else {
        &[
            "libxkbcommon-x11.so.0",
            "libxcb-xkb.so.1",
            "libxkbcommon.so.0",
        ]
    };
    required
        .iter()
        .copied()
        .filter(|name| !available(name))
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn preflight_gui_libs() -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "linux")]
fn missing_libs_message(missing: &[&str]) -> String {
    format!(
        "SVNWorkBench 无法启动：缺少图形库 {}。\n\
         Debian/Ubuntu 可执行：sudo apt install libxkbcommon-x11-0 libxcb-xkb1\n\
         UOS/麒麟等发行版请用系统软件包管理器安装同名软件包后重试。",
        missing.join("、")
    )
}

/// 动态库是否可用：在 ld.so 缓存中出现，或在搜索目录中存在同名文件。
#[cfg(target_os = "linux")]
fn soname_available(name: &str, ld_cache: &[u8], search_dirs: &[std::path::PathBuf]) -> bool {
    if !ld_cache.is_empty()
        && ld_cache
            .windows(name.len())
            .any(|window| window == name.as_bytes())
    {
        return true;
    }
    search_dirs.iter().any(|dir| dir.join(name).exists())
}

#[cfg(target_os = "linux")]
fn library_search_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("LD_LIBRARY_PATH")
        .map(|paths| std::env::split_paths(&paths).collect())
        .unwrap_or_default();
    for dir in [
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/lib/x86_64-linux-gnu",
        "/lib/aarch64-linux-gnu",
        "/usr/lib64",
        "/usr/lib",
        "/usr/local/lib",
        "/lib",
    ] {
        dirs.push(std::path::PathBuf::from(dir));
    }
    dirs
}

fn command_available(name: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    let path_ext = std::env::var("PATHEXT").ok();
    let candidates = command_candidates(name, cfg!(windows), path_ext.as_deref());
    std::env::split_paths(&paths).any(|dir| {
        candidates
            .iter()
            .any(|candidate| dir.join(candidate).is_file())
    })
}

/// 查找命令时需要考虑的文件名列表：Windows 按 `PATHEXT` 补全 `.EXE` 等后缀。
fn command_candidates(name: &str, windows: bool, path_ext: Option<&str>) -> Vec<OsString> {
    let mut candidates = vec![OsString::from(name)];
    if !windows || std::path::Path::new(name).extension().is_some() {
        return candidates;
    }
    let extensions = path_ext
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(".COM;.EXE;.BAT;.CMD");
    for extension in extensions.split(';') {
        let extension = extension.trim().trim_start_matches('.');
        if !extension.is_empty() {
            candidates.push(OsString::from(format!("{name}.{extension}")));
        }
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn soname_found_in_ld_cache() {
        let cache = b"....libxkbcommon-x11.so.0....libxcb-xkb.so.1....";
        assert!(soname_available("libxkbcommon-x11.so.0", cache, &[]));
        assert!(soname_available("libxcb-xkb.so.1", cache, &[]));
        assert!(!soname_available("libxkbcommon.so.0", cache, &[]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn soname_found_in_search_dir() {
        let dir = std::env::temp_dir().join("svnwb-preflight-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("libxkbcommon.so.0"), b"").unwrap();
        assert!(soname_available(
            "libxkbcommon.so.0",
            &[],
            std::slice::from_ref(&dir)
        ));
        assert!(!soname_available("libxcb-xkb.so.1", &[], &[dir]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn x11_lib_present_but_dependency_missing_is_reported() {
        let missing = missing_gui_libs(false, |name| name != "libxcb-xkb.so.1");
        assert_eq!(missing, vec!["libxcb-xkb.so.1"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn x11_lib_absent_entirely_is_reported() {
        // 本地实测：libxkbcommon-x11 整体不存在同样会 panic。
        let missing = missing_gui_libs(false, |name| name == "libxkbcommon.so.0");
        assert_eq!(missing, vec!["libxkbcommon-x11.so.0", "libxcb-xkb.so.1"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wayland_requires_libxkbcommon() {
        assert_eq!(missing_gui_libs(true, |_| false), vec!["libxkbcommon.so.0"]);
        assert!(missing_gui_libs(true, |_| true).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn missing_message_names_libs_and_install_command() {
        let message = missing_libs_message(&["libxkbcommon-x11.so.0", "libxcb-xkb.so.1"]);
        assert!(message.contains("libxkbcommon-x11.so.0"));
        assert!(message.contains("libxcb-xkb.so.1"));
        assert!(message.contains("sudo apt install"));
        assert!(!message.contains("panic"));
    }

    #[test]
    fn missing_svn_warning_matches_platform() {
        let windows = missing_svn_warning_for(true);
        assert!(windows.contains("TortoiseSVN"));
        assert!(windows.contains("SlikSVN"));
        assert!(!windows.contains("apt install"));
        let unix = missing_svn_warning_for(false);
        assert!(unix.contains("sudo apt install subversion"));
    }

    #[test]
    fn windows_command_lookup_uses_pathext() {
        let candidates = command_candidates("svn", true, Some(".COM;.EXE;.BAT;.CMD"));
        assert_eq!(
            candidates,
            vec![
                OsString::from("svn"),
                OsString::from("svn.COM"),
                OsString::from("svn.EXE"),
                OsString::from("svn.BAT"),
                OsString::from("svn.CMD"),
            ]
        );
        let defaults = command_candidates("svn", true, None);
        assert!(defaults.contains(&OsString::from("svn.EXE")));
        assert_eq!(
            command_candidates("svn.exe", true, Some(".EXE")),
            vec![OsString::from("svn.exe")]
        );
        assert_eq!(
            command_candidates("svn", false, Some(".EXE")),
            vec![OsString::from("svn")]
        );
    }
}
