//! 子进程创建辅助。
//!
//! Windows 下 GUI 程序启动 `svn` / `curl` 等控制台程序时，如果不设置
//! `CREATE_NO_WINDOW`，系统会为子进程创建可见的控制台窗口。

use std::ffi::OsStr;
use std::process::Command;

/// 创建命令；Windows 下隐藏子进程控制台窗口。
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let cmd = Command::new(program);
    #[cfg(windows)]
    let mut cmd = cmd;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
