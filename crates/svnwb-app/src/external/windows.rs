//! Windows 默认程序打开。
//!
//! 通过 Shell 的 `ShellExecuteExW` 打开文件，不拼接 `cmd /C start` 命令，避免文件名中的
//! `&`、`|`、`%` 等字符被命令行解释。Shell 扩展可能依赖 COM，因此先在当前后台线程初始化
//! 单线程套间（STA）。

#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub(super) fn open_with_default_app(path: &Path) -> Result<(), String> {
    open_target(path.as_os_str())
}

pub(super) fn open_url(url: &str) -> Result<(), String> {
    open_target(OsStr::new(url))
}

fn open_target(target: &OsStr) -> Result<(), String> {
    let verb: Vec<u16> = OsStr::new("open").encode_wide().chain([0]).collect();
    let file: Vec<u16> = target.encode_wide().chain([0]).collect();

    // SAFETY: 空指针是 `CoInitializeEx` 允许的保留参数，`dwCoInit` 由两个有效标志组合。
    let init = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    if init < 0 {
        return Err(format!(
            "初始化 Windows Shell 失败（HRESULT 0x{:08X}）",
            init as u32
        ));
    }

    // SAFETY: `SHELLEXECUTEINFOW` 是纯数据结构，零初始化合法；随后设置必需的 `cbSize` 和
    // 指向本函数栈上 UTF-16 缓冲区的指针，缓冲区在调用期间保持存活。
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    // `SEE_MASK_NOASYNC` 保证在当前线程（随后会退出）结束前完成 Shell 调用。
    info.fMask = SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.nShow = SW_SHOWNORMAL;

    // SAFETY: `info` 已按结构要求初始化，`verb` 和 `file` 都是以 NUL 结尾的 UTF-16 缓冲区，
    // 且在本调用返回前不会被修改或释放。
    let result = if unsafe { ShellExecuteExW(&mut info) } != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error().to_string())
    };

    // SAFETY: 与上面成功的 `CoInitializeEx` 调用配对。
    unsafe { CoUninitialize() };
    result
}

/// 在系统终端中打开指定目录：优先 Windows Terminal，其次退回 cmd 控制台窗口。
pub(super) fn open_terminal(dir: &Path) -> Result<(), String> {
    let wt_args = [OsString::from("-d"), dir.as_os_str().to_os_string()];
    match super::spawn_detached(OsStr::new("wt.exe"), &wt_args, Some(dir)) {
        Ok(()) => Ok(()),
        Err(wt_err) => {
            let command = format!("cd /d \"{}\"", dir.display());
            let cmd_args = [OsString::from("/K"), OsString::from(command)];
            super::spawn_detached(OsStr::new("cmd.exe"), &cmd_args, Some(dir)).map_err(|cmd_err| {
                format!("启动 Windows Terminal 失败（{wt_err}）；启动 cmd.exe 失败（{cmd_err}）")
            })
        }
    }
}
