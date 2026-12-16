//! 任务事件、结果与错误类型。

use std::fmt;
use std::path::PathBuf;

use svnwb_core::encoding::DiffStats;
use svnwb_core::status::ChangeEntry;
use svnwb_core::xml::{Info, ListEntry, LogEntry};

/// 运行日志标签（与界面颜色对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Cmd,
    Ok,
    Err,
    Warn,
    Info,
    Phase,
}

/// 后台任务推送到 UI 的事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Log {
        run_id: u64,
        text: String,
        kind: LogKind,
    },
    AskAuth {
        run_id: u64,
        message: String,
    },
    AskCert {
        run_id: u64,
        message: String,
    },
    Done {
        run_id: u64,
        result: Result<TaskResult, TaskError>,
        log_path: PathBuf,
    },
}

/// 认证/证书弹窗的答复。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Auth {
        username: String,
        password: String,
        remember: bool,
    },
    Cert {
        accept: bool,
    },
    Cancel,
}

/// 任务成功结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskResult {
    Info(Info),
    Status(Vec<ChangeEntry>),
    Updated,
    Completed,
    Downloaded {
        updated: bool,
        dst: PathBuf,
    },
    Committed {
        revision: Option<String>,
    },
    Diff {
        lines: Vec<String>,
        stats: DiffStats,
    },
    Cat {
        path: PathBuf,
    },
    Log {
        entries: Vec<LogEntry>,
        wc_url: String,
        root: String,
    },
    List(Vec<ListEntry>),
    Exported(PathBuf),
    Pair {
        left: PathBuf,
        right: PathBuf,
    },
}

/// 错误分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskErrorKind {
    Cancelled,
    Invalid,
    Spawn,
    Failed,
    Parse,
}

/// 任务失败原因（中文可直接显示在状态栏/日志里）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskError {
    pub kind: TaskErrorKind,
    pub message: String,
    pub exit_code: Option<i32>,
}

impl TaskError {
    pub fn cancelled() -> Self {
        Self {
            kind: TaskErrorKind::Cancelled,
            message: "任务已取消".to_owned(),
            exit_code: None,
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            kind: TaskErrorKind::Invalid,
            message: message.into(),
            exit_code: None,
        }
    }

    pub fn spawn(message: impl Into<String>) -> Self {
        Self {
            kind: TaskErrorKind::Spawn,
            message: message.into(),
            exit_code: None,
        }
    }

    pub fn failed(exit_code: Option<i32>, message: impl Into<String>) -> Self {
        Self {
            kind: TaskErrorKind::Failed,
            message: message.into(),
            exit_code,
        }
    }

    pub fn parse(message: impl Into<String>) -> Self {
        Self {
            kind: TaskErrorKind::Parse,
            message: message.into(),
            exit_code: None,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.kind == TaskErrorKind::Cancelled
    }
}

impl fmt::Display for TaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TaskError {}

/// Hub 启动任务失败原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    /// 已有任务在运行。
    Busy(String),
    /// 参数不合法（未启动任务）。
    Invalid(String),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy(message) | Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for StartError {}
