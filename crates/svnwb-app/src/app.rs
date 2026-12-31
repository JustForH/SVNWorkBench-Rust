//! 主窗口：工作副本页（真实 `svn info` / `svn status` / 提交 / 还原 / 删除 / 添加 / 更新）、
//! 后台任务事件接入、认证/证书弹窗、主题系统与自绘改动列表。
//!
//! 仅为测试/嵌入保留 `preview_data` 模式（示例改动、不调用 svn）。

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use cpui::{
    Align, App, Bitmap, Color, CursorIcon, FileDialog, FileDialogOutcome, Font, FontWeight,
    IconName, Key, Locale, Motion, Options, Painter, Place, Rect, Response, Shortcut, Side, Sizing,
    Style, Theme, Ui, Window, accesskit::Role,
};
use svnwb_config::{
    BROWSER_TREE_DEFAULT_WIDTH, BROWSER_TREE_MAX_WIDTH, BROWSER_TREE_MIN_WIDTH,
    CAT_WINDOW_DEFAULT_HEIGHT, CAT_WINDOW_DEFAULT_WIDTH, CAT_WINDOW_MAX_HEIGHT,
    CAT_WINDOW_MAX_WIDTH, CAT_WINDOW_MIN_HEIGHT, CAT_WINDOW_MIN_WIDTH, COMMAND_HISTORY_LIMIT,
    COMMIT_HISTORY_LIMIT, ConfigStore, DIFF_WINDOW_DEFAULT_HEIGHT, DIFF_WINDOW_DEFAULT_WIDTH,
    DIFF_WINDOW_MAX_HEIGHT, DIFF_WINDOW_MAX_WIDTH, DIFF_WINDOW_MIN_HEIGHT, DIFF_WINDOW_MIN_WIDTH,
    RECENT_WC_LIMIT, WcEntry, normalize_wc_alias, normalize_wc_entries, normalize_wc_path,
    push_command_history, push_commit_message_history, push_recent_wc_entry,
};
use svnwb_core::auth::{Credential, default_auth_dir, delete_credential, list_credentials};
use svnwb_core::change_list::{ChangeListState, Modifiers};
use svnwb_core::diff_view::{DiffCell, DiffDocument, DiffRow, DiffRowKind};
use svnwb_core::download::LocalKind;
use svnwb_core::encoding::{
    CAT_ENCODING_CHOICES, DiffStats, cat_display, decode_text, diff_stats, truncate_lines,
};
use svnwb_core::revert::{RevertPlan, plan_revert};
use svnwb_core::status::{ChangeEntry, ItemStatus, is_lockable_status};
use svnwb_core::theme::{Palette, Rgb, THEME_DEFAULT};
use svnwb_core::urlutil::{
    decode_svn_url, is_excluded, join_url, parent_url_within, repo_path_to_url, topmost_paths,
};
use svnwb_core::xml::LogEntry;
use svnwb_svn::command::{ConflictChoice, LogDiffTarget, UpdateDepth};
use svnwb_svn::local::{read_local_kind, read_status_have};
use svnwb_svn::{
    Event as SvnEvent, Hub, HubOptions, LogKind as SvnLogKind, Reply, SvnOp, TaskError,
    TaskErrorKind, TaskResult,
};

use crate::about;
use crate::browser::{
    BROWSER_COLUMN_COUNT, BrowserAuthRequest, BrowserColumnLayout, BrowserItem, BrowserReply,
    BrowserService, BrowserSortColumn, BrowserSortState, Listing, browser_search_counter_label,
    filter_browser_items, sort_browser_items,
};
use crate::external;
use crate::icons::{checkout_row_icon, file_icon, status_icon, theme_icon};

use crate::sample::sample_changes;
use crate::search::{
    DiffMatchCell, DiffMatches, SearchState, find_matches, match_counter_label, step_match,
};
use crate::syntax::{Token, for_each_visible_token, language_for_url, tokenize};
use crate::theme::{color, cpui_theme, syntax_colors};
use crate::theme_registry::ThemeRegistry;
use crate::widgets::change_list::{self, ChangeListFrame, RowClick};

const WINDOW_WIDTH: f32 = 1120.0;
const WINDOW_HEIGHT: f32 = 780.0;
const WINDOW_TITLE: &str = "SVNWorkBench";
/// 桌面/任务栏应用标识（与 svnworkbench.desktop 文件名一致，配置目录仍用 APP_NAME）。
const APP_ID: &str = "svnworkbench";
/// 差异对比独立窗口的标识（同一应用内固定唯一，重复打开只聚焦）。
const DIFF_WINDOW_KEY: &str = "diff_view";
/// 仓库浏览预览独立窗口的标识。
const CAT_WINDOW_KEY: &str = "cat_view";
/// 与配置层一致的窗口位置收敛范围。
const DIFF_WINDOW_POSITION_LIMIT: i32 = 32768;
const CAT_WINDOW_POSITION_LIMIT: i32 = 32768;
/// 启动后首次更新检查的延迟：让首帧与工作副本恢复先完成，避免和启动争用网络。
const UPDATE_CHECK_DELAY: Duration = Duration::from_secs(5);
/// 主界面左侧导航栏展开宽度。
const SIDEBAR_EXPANDED_WIDTH: f32 = 220.0;
/// 主界面左侧导航栏折叠为图标栏后的宽度。
const SIDEBAR_COLLAPSED_WIDTH: f32 = 64.0;
/// 左侧导航栏折叠/展开过渡时长（秒）。
const SIDEBAR_COLLAPSE_SECONDS: f32 = 0.20;

fn human_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    let value = bytes as f64;
    if value >= MIB {
        format!("{:.1} MB", value / MIB)
    } else if value >= KIB {
        format!("{:.1} KB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn diff_window() -> Window {
    Window::named(DIFF_WINDOW_KEY)
}

fn cat_window() -> Window {
    Window::named(CAT_WINDOW_KEY)
}

/// 本地修改侧（工作副本）在差异窗口中的列标题。
const DIFF_WORKSPACE_LABEL: &str = "工作区";

/// 把修订号统一写成 `rN`；缺失时用 `r?`。
fn diff_revision_label(rev: &str) -> String {
    let rev = rev.trim();
    if rev.is_empty() || rev == "-" {
        "r?".to_owned()
    } else if rev.starts_with('r') {
        rev.to_owned()
    } else {
        format!("r{rev}")
    }
}

/// 提交版本对比的左右列标题：旧版 `r{N-1}`、新版 `rN`。
fn log_diff_revision_labels(rev: &str) -> (String, String) {
    let previous = rev
        .parse::<u64>()
        .map(|n| n.saturating_sub(1).to_string())
        .unwrap_or_else(|_| "0".to_owned());
    (diff_revision_label(&previous), diff_revision_label(rev))
}

/// 结果提示的语义类型（对应状态栏右下角常驻结果）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoticeKind {
    Ok,
    Warn,
    Error,
    Info,
}

/// 终端输出行类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogKind {
    Cmd,
    Ok,
    Err,
    Warn,
    Info,
    Phase,
}

#[derive(Debug, Clone)]
struct LogLine {
    text: String,
    kind: LogKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExternalOpenKind {
    DefaultApp,
    UpdateInstaller,
    Terminal,
    Url,
}

struct ExternalOpenResult {
    display: String,
    label: String,
    result: Result<(), String>,
    kind: ExternalOpenKind,
}

enum ThemeAction {
    Select(String),
    ReloadCustom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LogRequestTarget {
    Url(String),
    WorkCopy(PathBuf),
}

impl LogRequestTarget {
    fn label(&self) -> String {
        match self {
            Self::Url(url) => short_url(url),
            Self::WorkCopy(wc) => wc
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "工作副本".to_owned()),
        }
    }
}

#[derive(Debug, Clone)]
struct LogViewState {
    entries: Vec<LogEntry>,
    target: LogRequestTarget,
    wc_url: String,
    root: String,
    label: String,
    selected: Option<usize>,
    selected_path: Option<usize>,
    limit: u32,
}

#[derive(Debug, Clone)]
struct CredentialsState {
    items: Vec<Credential>,
    selected: Option<usize>,
    notice: String,
    error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffSelectionSide {
    Left,
    Right,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DiffSelectionPos {
    row: usize,
    side: DiffSelectionSide,
    byte: usize,
}

#[derive(Debug, Clone, Default)]
struct DiffSelection {
    anchor: Option<DiffSelectionPos>,
    focus: Option<DiffSelectionPos>,
    dragging: bool,
    last_press: Option<(Duration, (f32, f32), u32)>,
    menu_target: Option<Response>,
    menu_side: Option<DiffSelectionSide>,
}

impl DiffSelection {
    fn normalized(&self) -> Option<(DiffSelectionPos, DiffSelectionPos)> {
        let (anchor, focus) = (self.anchor?, self.focus?);
        if anchor.side != focus.side {
            return None;
        }
        let key = |pos: DiffSelectionPos| (pos.row, pos.byte);
        Some(if key(anchor) <= key(focus) {
            (anchor, focus)
        } else {
            (focus, anchor)
        })
    }

    fn has_selection(&self) -> bool {
        self.normalized()
            .is_some_and(|(start, end)| start.row != end.row || start.byte != end.byte)
    }

    fn range_for_cell(
        &self,
        row: usize,
        side: DiffSelectionSide,
        text: &str,
    ) -> Option<Range<usize>> {
        let (start, end) = self.normalized()?;
        if start.side != side || end.side != side {
            return None;
        }
        diff_selection_row_range(start, end, row, text)
    }

    fn selected_text(&self, document: &DiffDocument) -> String {
        let Some((start, end)) = self.normalized() else {
            return String::new();
        };
        let mut lines = Vec::new();
        let last = end.row.min(document.rows.len().saturating_sub(1));
        for (row, diff_row) in document
            .rows
            .iter()
            .enumerate()
            .skip(start.row)
            .take(last.saturating_sub(start.row) + 1)
        {
            let Some(text) = diff_row_side_text(diff_row, start.side) else {
                continue;
            };
            if let Some(range) = diff_selection_row_range(start, end, row, text) {
                lines.push(text[range].to_owned());
            } else if row > start.row && row < end.row {
                // 中间的空行也要保留一个换行，避免复制结果把空行吞掉。
                lines.push(String::new());
            }
        }
        lines.join("\n")
    }
}

fn diff_row_side_text(row: &DiffRow, side: DiffSelectionSide) -> Option<&str> {
    match side {
        DiffSelectionSide::Left => row.left.as_ref().map(|cell| cell.text.as_str()),
        DiffSelectionSide::Right => row.right.as_ref().map(|cell| cell.text.as_str()),
        DiffSelectionSide::Full => row.note.as_deref(),
    }
}

fn clamp_char_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn diff_selection_row_range(
    start: DiffSelectionPos,
    end: DiffSelectionPos,
    row: usize,
    text: &str,
) -> Option<Range<usize>> {
    if row < start.row || row > end.row {
        return None;
    }
    let lo = if row == start.row { start.byte } else { 0 };
    let hi = if row == end.row { end.byte } else { text.len() };
    let lo = clamp_char_boundary(text, lo);
    let hi = clamp_char_boundary(text, hi);
    (lo < hi).then_some(lo..hi)
}

fn diff_word_range(text: &str, pos: usize) -> Range<usize> {
    let pos = pos.min(text.len());
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    if chars.is_empty() {
        return 0..0;
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let at = if pos < text.len() {
        chars.partition_point(|&(start, _)| start < pos)
    } else {
        chars.len().saturating_sub(1)
    };
    let found = if at < chars.len() && is_word(chars[at].1) {
        Some(at)
    } else if at > 0 && is_word(chars[at - 1].1) {
        Some(at - 1)
    } else if let Some(index) = (at..chars.len()).find(|&index| is_word(chars[index].1)) {
        Some(index)
    } else {
        (0..at).rev().find(|&index| is_word(chars[index].1))
    };
    let Some(index) = found else {
        return pos..pos;
    };
    let mut lo = index;
    while lo > 0 && is_word(chars[lo - 1].1) {
        lo -= 1;
    }
    let mut hi = index;
    while hi + 1 < chars.len() && is_word(chars[hi + 1].1) {
        hi += 1;
    }
    let start = chars[lo].0;
    let end = chars[hi].0 + chars[hi].1.len_utf8();
    start..end
}

#[derive(Debug, Clone, Copy)]
struct DiffCellHit {
    row: usize,
    side: DiffSelectionSide,
    response: Response,
}

/// 修改点跳转后的短暂脉冲高亮时长。
const DIFF_CHANGE_PULSE: Duration = Duration::from_millis(700 * 2);

#[derive(Debug, Clone, Copy)]
struct DiffJumpPulse {
    change: Option<usize>,
    start_row: usize,
    end_row: usize,
    started: Duration,
}

#[derive(Debug, Clone, Copy)]
struct DiffPulseView {
    change: Option<usize>,
    start_row: usize,
    end_row: usize,
    intensity: f32,
}

impl DiffPulseView {
    fn applies_to(&self, row_index: usize, change: Option<usize>) -> bool {
        match self.change {
            Some(index) => change == Some(index),
            None => (self.start_row..=self.end_row).contains(&row_index),
        }
    }
}

#[derive(Debug, Clone)]
struct DiffViewState {
    title: String,
    lines: Vec<String>,
    stats: DiffStats,
    left_label: String,
    right_label: String,
    document: Rc<DiffDocument>,
    selected_change: Option<usize>,
    pending_jump: Option<usize>,
    pulse: Option<DiffJumpPulse>,
    search: SearchState,
    selection: DiffSelection,
}

#[derive(Debug, Clone)]
struct WorkspaceDialogState {
    wc: String,
    url: String,
    initial_wc: String,
    initial_url: String,
}

/// 工作副本别名编辑弹窗状态。
#[derive(Debug, Clone)]
struct AliasDialogState {
    path: String,
    alias: String,
}

#[derive(Debug, Clone)]
struct UpdateToRevState {
    rev: String,
    depth: UpdateDepth,
}

/// 锁定/解锁弹窗的动作类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LockDialogAction {
    Lock,
    Unlock,
}

/// 锁定/解锁弹窗状态：列出目标路径（或手动输入路径）、可选说明与强制选项。
#[derive(Debug, Clone)]
struct LockDialogState {
    action: LockDialogAction,
    manual: bool,
    paths: Vec<String>,
    path_input: String,
    skipped: usize,
    message: String,
    force: bool,
}

#[derive(Debug, Clone)]
struct CleanupState {
    vacuum_pristines: bool,
}

#[derive(Debug, Clone)]
struct ResolveState {
    choice: ConflictChoice,
    paths: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WcChangeMode {
    Switch,
    Relocate,
}

#[derive(Debug, Clone)]
struct WcChangeState {
    mode: WcChangeMode,
    url: String,
    from: String,
    to: String,
}

#[derive(Debug, Clone)]
struct BranchTagState {
    from: String,
    to: String,
    message: String,
    switch_after: bool,
}

#[derive(Debug, Clone)]
struct CommandPaletteState {
    query: String,
    selected: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaletteCommand {
    Workspace,
    Repository,
    Refresh,
    Update,
    ShowLog,
    UpdateToRevision,
    Cleanup,
    Resolve,
    SwitchRelocate,
    BranchTag,
    Lock,
    Unlock,
    Credentials,
    WorkspaceSettings,
    CycleTheme,
    About,
}

impl PaletteCommand {
    const ALL: [(Self, IconName, &'static str); 16] = [
        (Self::Workspace, IconName::Files, "转到工作副本"),
        (Self::Repository, IconName::FolderOpen, "打开仓库浏览器"),
        (Self::Refresh, IconName::Refresh, "刷新工作副本状态"),
        (Self::Update, IconName::Sync, "更新工作副本"),
        (Self::ShowLog, IconName::History, "显示提交历史"),
        (
            Self::UpdateToRevision,
            IconName::DownloadLine,
            "更新到版本…",
        ),
        (Self::Cleanup, IconName::Eraser, "清理工作副本…"),
        (Self::Resolve, IconName::Check, "解决冲突…"),
        (
            Self::SwitchRelocate,
            IconName::ArrowLeftRight,
            "切换 / 重定位…",
        ),
        (Self::BranchTag, IconName::GitBranch, "创建分支 / 标签…"),
        (Self::Lock, IconName::Lock, "锁定所选文件…"),
        (Self::Unlock, IconName::Unlock, "解锁所选文件…"),
        (Self::Credentials, IconName::User, "管理登录凭据"),
        (
            Self::WorkspaceSettings,
            IconName::Wrench,
            "工作副本与仓库设置…",
        ),
        (Self::CycleTheme, IconName::Palette, "切换下一套主题"),
        (Self::About, IconName::Info, "关于 SVNWorkBench…"),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AboutPage {
    Info,
    License,
    Notice,
}

#[derive(Debug, Clone)]
struct AboutDialogState {
    page: AboutPage,
}

#[derive(Debug, Clone)]
enum UpdateCheckState {
    Idle,
    Checking,
    UpToDate,
    Newer(about::ReleaseInfo),
    Failed(String),
}

/// 发现新版本后的后台安装包下载状态。
#[derive(Debug, Clone)]
enum UpdateDownloadState {
    Idle,
    Downloading {
        version: String,
        path: PathBuf,
        bytes: u64,
    },
    Ready {
        version: String,
        path: PathBuf,
    },
    Failed {
        version: String,
        error: String,
    },
}

/// 后台安装包下载线程发回界面的事件。
#[derive(Debug, Clone)]
enum UpdateDownloadEvent {
    Progress {
        version: String,
        bytes: u64,
    },
    Finished {
        version: String,
        path: PathBuf,
        automatic: bool,
    },
    Failed {
        version: String,
        error: String,
        automatic: bool,
    },
}

/// 正在等待结果的任务类型（用于把 Done 事件路由回界面状态）。
#[derive(Debug, Clone)]
enum PendingKind {
    Probe {
        origin: ProbeOrigin,
        path: String,
    },
    Status {
        quiet: bool,
    },
    Update,
    Add {
        count: usize,
    },
    Revert,
    Delete,
    Commit {
        message: String,
    },
    Download {
        dst: PathBuf,
        url: String,
        excludes: Vec<String>,
    },
    Export,
    Diff {
        title: String,
        left_label: String,
        right_label: String,
    },
    Log {
        target: LogRequestTarget,
        label: String,
        limit: u32,
    },
    LogDiff {
        title: String,
        left_label: String,
        right_label: String,
    },
    UpdateToRevision {
        rev: String,
    },
    Terminal,
    Cleanup,
    Resolve {
        count: usize,
    },
    Switch {
        url: String,
    },
    Relocate {
        scope: String,
    },
    BranchTag {
        url: String,
        switch_after: bool,
    },
    ReverseMerge {
        rev: String,
    },
    Lock {
        count: usize,
    },
    Unlock {
        count: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbeOrigin {
    Startup,
    Manual,
    WcPicked,
    Switch,
}

/// 需要用户确认后才会执行的 SVN 操作。
#[derive(Debug, Clone)]
enum ConfirmAction {
    Commit {
        paths: Vec<String>,
        message: String,
    },
    Revert {
        plan: RevertPlan,
    },
    Delete {
        paths: Vec<String>,
    },
    Export {
        url: String,
        dst: PathBuf,
        force: bool,
    },
    DeleteCredentials {
        paths: Vec<PathBuf>,
    },
    ReverseMerge {
        wc: PathBuf,
        url: String,
        rev: String,
    },
    InstallUpdate {
        path: PathBuf,
        label: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuickCheckAction {
    All,
    None,
    Invert,
    Status(svnwb_core::status::ItemStatus),
}

#[derive(Debug, Clone)]
struct ConfirmDialog {
    action: ConfirmAction,
    title: String,
    body: String,
    ok_text: String,
    danger: bool,
}

enum AskDialog {
    Auth {
        message: String,
        /// 仓库浏览器发起的登录请求；`None` 表示主任务 Hub 发起。
        browser: Option<BrowserAuthRequest>,
    },
    Cert {
        message: String,
    },
}

#[derive(Debug, Clone)]
enum DirLoad {
    Loading,
    Loaded(Vec<BrowserItem>),
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrowserBlankSource {
    Card,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrowserTreePart {
    Row,
    Label,
    Arrow,
}

#[derive(Debug, Clone, Copy)]
struct BrowserTreeResponses {
    row: Response,
    label: Response,
    arrow: Response,
}

#[derive(Debug, Clone)]
struct BrowserColumnDrag {
    boundary: usize,
    start_x: f32,
    available: f32,
    start_layout: BrowserColumnLayout,
}

/// 左侧目录树宽度拖拽状态。
#[derive(Debug, Clone, Copy)]
struct BrowserTreeDrag {
    start_x: f32,
    start_width: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct BrowserHeaderAction {
    sort_clicked: bool,
    drag_started: bool,
    reset_columns: bool,
}

#[derive(Debug, Clone)]
enum BrowserMenuAction {
    Checkout(String),
    Export(String),
    ViewCat(String),
    Refresh(String),
    Copy(String),
    ViewLog(String),
}

#[derive(Debug, Clone)]
enum CheckoutUiAction {
    Select(String),
    Toggle(String),
    Expand(String),
    SelectAll,
    SelectNone,
    Invert,
}

#[derive(Debug, Clone)]
struct CatState {
    url: String,
    raw: Vec<u8>,
    encoding: Option<&'static str>,
    loading: bool,
    search: SearchState,
    syntax: Option<CatSyntax>,
}

#[derive(Debug, Clone)]
struct CatSyntax {
    encoding: Option<&'static str>,
    tokens: Vec<Token>,
}

#[derive(Debug, Clone)]
struct CheckoutNode {
    rel: String,
    name: String,
    is_dir: bool,
    url: String,
    children_loaded: bool,
    expanded: bool,
    loading: bool,
    checked: bool,
    error: Option<String>,
}

#[derive(Debug, Clone)]
struct CheckoutState {
    url: String,
    dst: String,
    nodes: BTreeMap<String, CheckoutNode>,
    selected: Option<String>,
    loading_root: bool,
    local_kind: LocalKind,
    have: BTreeSet<String>,
    last_dst: String,
    notice: String,
    initial_excludes: Vec<String>,
}

#[derive(Debug, Clone)]
struct CheckoutRow {
    rel: String,
    name: String,
    depth: usize,
    is_dir: bool,
    expanded: bool,
    loading: bool,
    checked: bool,
    error: Option<String>,
}

/// 提交说明历史浮层的交互状态：输入框聚焦时展开，点击浮层内部时跨过 press/release 两帧保持可见。
#[derive(Debug, Clone, Copy, Default)]
struct CommitHistoryDropdownState {
    /// 本帧之前有按下落在浮层内，release 帧仍需绘制浮层以完成点击。
    pressed_inside: bool,
    /// 上一帧浮层矩形，用于判断按下是否落在浮层内。
    panel_rect: Option<Rect>,
    /// 上一帧提交说明输入框是否聚焦，用于驱动展开/收起过渡。
    input_focused: bool,
}

/// 终端命令补全候选项。
#[derive(Debug, Clone, PartialEq, Eq)]
struct TerminalCompletion {
    /// 接受后插入输入框的文本。
    insert: String,
    /// 候选项说明。
    description: &'static str,
}

/// 终端补全候选集合与替换范围。
#[derive(Debug, Clone, PartialEq, Eq)]
struct TerminalCompletions {
    /// 当前 token 在输入框中的字节范围。
    range: Range<usize>,
    /// 是否在候选后补空格，方便继续输入参数。
    add_space: bool,
    candidates: Vec<TerminalCompletion>,
}

/// 一次 Tab 补全后的候选轮换状态；继续按 Tab 在多个候选之间切换。
#[derive(Debug, Clone)]
struct TerminalCompletionCycle {
    candidates: Vec<TerminalCompletion>,
    index: usize,
    /// 当前已插入文本在输入框中的范围（含可选空格），再次替换时使用。
    range: Range<usize>,
    add_space: bool,
    /// 插入后的完整输入内容，用于判断用户是否继续编辑。
    input: String,
    /// 插入后的光标位置。
    caret: usize,
}

/// 终端补全浮层的交互状态：点击浮层内部时跨过 press/release 两帧保持可见。
#[derive(Debug, Clone, Copy, Default)]
struct TerminalCompletionPopupState {
    pressed_inside: bool,
    panel_rect: Option<Rect>,
}

/// 终端输出行高（与单行文本高度一致，便于选区按行定位）。
const TERMINAL_LINE_HEIGHT: f32 = 20.0;

/// 终端文本选区坐标：行号 + 行内字节偏移。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TerminalSelectionPos {
    row: usize,
    byte: usize,
}

/// 终端输出文本的跨行选区状态（与差异视图相同的拖选/双击/右键复制体验）。
#[derive(Debug, Clone, Default)]
struct TerminalSelection {
    anchor: Option<TerminalSelectionPos>,
    focus: Option<TerminalSelectionPos>,
    dragging: bool,
    /// 按下时的指针位置；同帧多趟绘制或未移动指针时不把双击选词改写成单点拖选。
    drag_origin: Option<(f32, f32)>,
    last_press: Option<(Duration, (f32, f32), u32)>,
    menu_target: Option<Response>,
}

impl TerminalSelection {
    fn normalized(&self) -> Option<(TerminalSelectionPos, TerminalSelectionPos)> {
        let (anchor, focus) = (self.anchor?, self.focus?);
        let key = |pos: TerminalSelectionPos| (pos.row, pos.byte);
        Some(if key(anchor) <= key(focus) {
            (anchor, focus)
        } else {
            (focus, anchor)
        })
    }

    fn has_selection(&self) -> bool {
        self.normalized()
            .is_some_and(|(start, end)| start.row != end.row || start.byte != end.byte)
    }

    fn clear(&mut self) {
        self.anchor = None;
        self.focus = None;
        self.dragging = false;
        self.drag_origin = None;
        self.menu_target = None;
    }

    fn range_for_line(&self, row: usize, text: &str) -> Option<Range<usize>> {
        let (start, end) = self.normalized()?;
        terminal_selection_row_range(start, end, row, text)
    }

    fn selected_text(&self, lines: &[LogLine]) -> String {
        let Some((start, end)) = self.normalized() else {
            return String::new();
        };
        if start.row >= lines.len() {
            return String::new();
        }
        let last = end.row.min(lines.len().saturating_sub(1));
        let mut copied = Vec::new();
        for (row, line) in lines
            .iter()
            .enumerate()
            .skip(start.row)
            .take(last - start.row + 1)
        {
            if let Some(range) = terminal_selection_row_range(start, end, row, &line.text) {
                copied.push(line.text[range].to_owned());
            } else {
                // 选区覆盖到的空白行 / 空片段也保留一个换行，避免复制结果吞掉空行。
                copied.push(String::new());
            }
        }
        copied.join("\n")
    }
}

/// 终端逻辑行按可用宽度折行后的一个视觉行，用于渲染与指针命中映射。
#[derive(Debug, Clone, Copy)]
struct TerminalLineHit {
    /// 所属逻辑行号（`log_lines` 下标）。
    row: usize,
    /// 本视觉行在逻辑行文本中的字节起点。
    start: usize,
    /// 本视觉行在逻辑行文本中的字节终点（不含）。
    end: usize,
    response: Response,
}

/// 主应用状态。所有界面状态都由应用持有，主题切换只换颜色、不重建状态。
pub struct WorkbenchApp {
    started_at: Instant,
    trace_startup: bool,
    bench_quit: bool,
    first_frame_seen: bool,
    first_update_seen: bool,
    preview_data: bool,
    app_icon: Bitmap,

    hub: Hub,
    pending: Option<PendingKind>,
    url_auto: Option<String>,
    wc_ok_path: Option<String>,
    startup_pending: bool,
    startup_from_config: bool,
    confirm: Option<ConfirmDialog>,
    ask: Option<AskDialog>,
    auth_username: String,
    auth_password: String,
    auth_remember: bool,
    cert_remember: bool,
    close_ask_dialog: bool,

    config: Option<ConfigStore>,
    registry: ThemeRegistry,
    theme_name: String,
    pending_theme: Option<ThemeAction>,
    /// 主界面左侧导航栏是否折叠为图标栏（持久化）。
    sidebar_collapsed: bool,
    /// 本帧布局后的侧栏宽度，供右侧内容计算可用宽度（随折叠动画变化）。
    sidebar_rendered_width: f32,

    wc_path: String,
    svn_url: String,
    /// 工作副本列表（路径 + 别名 + 置顶，置顶在前）。
    wc_entries: Vec<WcEntry>,
    /// 与 `wc_entries` 路径顺序同步，兼容旧接口与配置字段。
    recent_wc_paths: Vec<String>,
    wc_probe_error: Option<String>,
    /// 启动/切换/刷新工作副本期间的友好加载提示；完成后清空。
    wc_loading_notice: Option<String>,
    /// 加载完成后状态栏展示的结果提示。
    wc_loading_done: Option<String>,
    commit_message: String,
    commit_message_history: Vec<String>,
    terminal_input: String,
    terminal_history: Vec<String>,
    terminal_history_index: Option<usize>,
    terminal_draft: String,
    terminal_input_focused: bool,
    terminal_maximized: bool,
    terminal_focus_requested: bool,
    terminal_completion_cycle: Option<TerminalCompletionCycle>,
    terminal_completion_dismissed: bool,
    terminal_completion_last_input: String,
    terminal_selection: TerminalSelection,
    terminal_launcher: external::TerminalLauncher,
    trust_cert: bool,
    external_opener: external::OpenLauncher,
    external_open_tx: Sender<ExternalOpenResult>,
    external_open_rx: Receiver<ExternalOpenResult>,
    external_open_pending: usize,
    /// 已成功启动更新安装程序，下一帧结束时退出主程序，避免旧进程阻塞软件包替换。
    quit_after_update_installer: bool,
    about_dialog: Option<AboutDialogState>,
    update_check: UpdateCheckState,
    update_check_url: String,
    /// 是否启用“每天第一次启动自动检查一次更新”（正式启动 `new` 开启，嵌入/预览模式默认关闭）。
    startup_update_check: bool,
    /// 用户设置：是否自动检查更新（可在“关于 SVNWorkBench”关闭）；默认开启。
    update_auto_check: bool,
    /// 用于判断“每天”的本地日期（`YYYY-MM-DD`）。
    update_check_day: String,
    /// 本次进程是否已完成每日启动检查判断，避免每帧重复触发。
    auto_update_check_done: bool,
    /// 启动后延迟检查的到期时间；到点后才发起后台请求。
    update_check_due: Option<Instant>,
    /// 启动后首次自动检查的延迟（默认 5 秒）。
    update_check_delay: Duration,
    /// 当前进行中的更新检查是否由每日启动自动触发。
    update_check_automatic: bool,
    update_check_tx: Sender<Result<about::ReleaseInfo, String>>,
    update_check_rx: Receiver<Result<about::ReleaseInfo, String>>,
    update_download: UpdateDownloadState,
    update_download_tx: Sender<UpdateDownloadEvent>,
    update_download_rx: Receiver<UpdateDownloadEvent>,
    /// 自动下载安装包的保存目录，默认 `<配置目录>/updates`。
    update_download_dir: PathBuf,
    /// Linux 当前安装方式（AppImage / deb / 未知），决定自动下载哪种安装包。
    update_linux_install_kind: about::LinuxInstallKind,

    changes: ChangeListState,
    last_list_response: Option<Response>,
    context_row: Option<usize>,
    context_target: Option<Response>,
    commit_dialog_open: bool,

    browser: BrowserService,
    browser_open: bool,
    browser_url_input: String,
    browser_root_url: String,
    browser_url: String,
    browser_items: Vec<BrowserItem>,
    browser_dirs: BTreeMap<String, DirLoad>,
    browser_collection_roots: BTreeSet<String>,
    browser_expanded: BTreeSet<String>,
    /// 右侧进入目录后，等待左侧树布局并滚动到可见区的目标节点。
    browser_tree_reveal: Option<String>,
    browser_selected: Option<String>,
    browser_loading: bool,
    browser_error: Option<String>,
    browser_pending: usize,
    /// 已有弹窗占用时排队的浏览器登录请求，弹窗关闭后依次处理。
    pending_browser_auth: Vec<BrowserAuthRequest>,
    browser_pending_recent: Option<String>,
    browser_recent: Vec<String>,
    browser_sort: Option<BrowserSortState>,
    browser_search: SearchState,
    browser_columns: BrowserColumnLayout,
    browser_column_drag: Option<BrowserColumnDrag>,
    /// 仓库浏览左侧目录树宽度（逻辑像素，持久化）。
    browser_tree_width: f32,
    browser_tree_collapsed: bool,
    browser_tree_drag: Option<BrowserTreeDrag>,
    browser_ctx_url: Option<String>,
    browser_row_resp: BTreeMap<String, Response>,
    browser_tree_ctx_url: Option<String>,
    browser_tree_ctx_part: BrowserTreePart,
    browser_tree_resp: BTreeMap<String, BrowserTreeResponses>,
    browser_blank_ctx: Option<BrowserBlankSource>,
    browser_card_resp: Option<Response>,
    browser_list_resp: Option<Response>,
    export_url: Option<String>,
    export_name: String,
    checkout: Option<CheckoutState>,
    cat: Option<CatState>,
    log_view: Option<LogViewState>,
    log_ctx_path: Option<usize>,
    diff_view: Option<DiffViewState>,
    /// 主窗口产生的新差异打开请求：只在需要打开/聚焦独立窗口时处理，不能每帧调用。
    diff_open_request: bool,
    /// 主窗口产生的仓库预览打开请求：同差异窗口，只在需要打开/聚焦时处理。
    cat_open_request: bool,
    log_limit: String,
    credentials: Option<CredentialsState>,
    auth_dir: PathBuf,
    update_to_rev: Option<UpdateToRevState>,
    lock_dialog: Option<LockDialogState>,
    cleanup_dialog: Option<CleanupState>,
    resolve_dialog: Option<ResolveState>,
    wc_change: Option<WcChangeState>,
    branch_tag: Option<BranchTagState>,
    command_palette: Option<CommandPaletteState>,
    workspace_dialog: Option<WorkspaceDialogState>,
    alias_dialog: Option<AliasDialogState>,

    log_expanded: bool,
    log_auto_open: bool,
    log_lines: Vec<LogLine>,
    status_text: String,
    toast: Option<(String, NoticeKind)>,
}

impl WorkbenchApp {
    /// 创建应用：加载配置与自定义主题；命令行传入的工作副本目录优先于配置。
    pub fn new(started_at: Instant, initial_wc: Option<String>) -> Self {
        let registry = ThemeRegistry::load();
        let (config, load_error) = match ConfigStore::try_load() {
            Ok(store) => (Some(store), None),
            Err(err) => (None, Some(err.to_string())),
        };
        let env_theme = std::env::var("SVNWB_THEME").unwrap_or_default();
        let requested = if registry.contains(&env_theme) {
            env_theme
        } else {
            config
                .as_ref()
                .map(|store| store.settings().theme.clone())
                .unwrap_or_default()
        };
        let mut app = Self::with_config(started_at, initial_wc, registry, requested, config);
        app.startup_update_check = true;
        if let Some(err) = load_error {
            app.append_log(LogKind::Warn, format!("读取配置失败，使用默认值: {err}"));
        }
        app
    }

    /// 用指定主题注册表与可选配置存储创建应用（真实模式；测试可继续
    /// `.with_preview_data()` 使用示例改动，`.with_hub()` 注入任务层）。
    pub fn with_config(
        started_at: Instant,
        initial_wc: Option<String>,
        registry: ThemeRegistry,
        requested_theme: String,
        mut config: Option<ConfigStore>,
    ) -> Self {
        let cli_wc = initial_wc
            .map(|wc| wc.trim().to_owned())
            .filter(|wc| !wc.is_empty());
        let saved_theme = config
            .as_ref()
            .map(|store| store.settings().theme.clone())
            .unwrap_or_default();
        let theme_name = if registry.contains(&requested_theme) {
            requested_theme
        } else if registry.contains(&saved_theme) {
            saved_theme
        } else {
            THEME_DEFAULT.to_owned()
        };

        let mut wc_path = String::new();
        let mut svn_url = String::new();
        if let Some(wc) = &cli_wc {
            wc_path = wc.clone();
        } else if let Some(store) = &config {
            wc_path = store.settings().dst.clone();
            svn_url = store.settings().svn_url.clone();
        }
        // 配置里的工作副本必须真实存在；失效路径连同残留地址一起清掉并回写。
        if cli_wc.is_none() && !wc_path.is_empty() && !resolve_wc_path(&wc_path).is_dir() {
            wc_path.clear();
            svn_url.clear();
            if let Some(store) = &mut config {
                let excludes = store.settings().excludes.clone();
                if let Err(err) = store.update_fields("", "", &excludes) {
                    eprintln!("SVNWorkBench: 清理失效工作副本配置失败: {err}");
                }
            }
        }
        let url_auto = if svn_url.is_empty() {
            None
        } else {
            Some(svn_url.clone())
        };
        let trust_cert = config
            .as_ref()
            .is_some_and(|store| store.settings().trust_server_cert);
        let hub = Hub::new(HubOptions {
            trust_server_cert: trust_cert,
            svn_bin: "svn".to_owned(),
        });
        let startup_pending = !wc_path.is_empty();
        let startup_from_config = cli_wc.is_none() && !wc_path.is_empty();
        let browser_recent = config
            .as_ref()
            .map(|store| store.settings().recent_repo_urls.clone())
            .unwrap_or_default();
        let recent_wc_paths = config
            .as_ref()
            .map(|store| store.settings().recent_wc_paths.clone())
            .unwrap_or_default();
        let wc_entries = config
            .as_ref()
            .map(|store| store.settings().wc_entries.clone())
            .unwrap_or_default();
        let commit_message_history = config
            .as_ref()
            .map(|store| store.settings().commit_message_history.clone())
            .unwrap_or_default();
        let terminal_history = config
            .as_ref()
            .map(|store| store.settings().command_history.clone())
            .unwrap_or_default();
        let update_auto_check = config
            .as_ref()
            .is_none_or(|store| store.settings().auto_update_check);
        let sidebar_collapsed = config
            .as_ref()
            .is_some_and(|store| store.settings().sidebar_collapsed);
        let browser_tree_width = config
            .as_ref()
            .map(|store| store.settings().browser_tree_width)
            .unwrap_or(BROWSER_TREE_DEFAULT_WIDTH);
        let browser_tree_collapsed = config
            .as_ref()
            .is_some_and(|store| store.settings().browser_tree_collapsed);
        let (external_open_tx, external_open_rx) = mpsc::channel();
        let (update_check_tx, update_check_rx) = mpsc::channel();
        let (update_download_tx, update_download_rx) = mpsc::channel();

        Self {
            started_at,
            trace_startup: std::env::var_os("SVNWB_TRACE_STARTUP").is_some(),
            bench_quit: std::env::var_os("SVNWB_BENCH_QUIT").is_some(),
            first_frame_seen: false,
            first_update_seen: false,
            preview_data: false,
            app_icon: app_icon(),
            hub,
            pending: None,
            url_auto,
            wc_ok_path: None,
            startup_pending,
            startup_from_config,
            confirm: None,
            ask: None,
            auth_username: String::new(),
            auth_password: String::new(),
            auth_remember: false,
            cert_remember: false,
            close_ask_dialog: false,
            config,
            registry,
            theme_name,
            pending_theme: None,
            sidebar_collapsed,
            sidebar_rendered_width: if sidebar_collapsed {
                SIDEBAR_COLLAPSED_WIDTH
            } else {
                SIDEBAR_EXPANDED_WIDTH
            },
            wc_path,
            svn_url,
            wc_entries,
            recent_wc_paths,
            wc_probe_error: None,
            wc_loading_notice: startup_pending.then(|| "正在读取工作副本，请稍候…".to_owned()),
            wc_loading_done: startup_pending.then(|| "工作副本已就绪".to_owned()),
            commit_message: String::new(),
            commit_message_history,
            terminal_input: String::new(),
            terminal_history,
            terminal_history_index: None,
            terminal_draft: String::new(),
            terminal_input_focused: false,
            terminal_maximized: false,
            terminal_focus_requested: false,
            terminal_completion_cycle: None,
            terminal_completion_dismissed: false,
            terminal_completion_last_input: String::new(),
            terminal_selection: TerminalSelection::default(),
            terminal_launcher: external::TerminalLauncher::PlatformDefault,
            trust_cert,
            external_opener: external::OpenLauncher::PlatformDefault,
            external_open_tx,
            external_open_rx,
            external_open_pending: 0,
            quit_after_update_installer: false,
            about_dialog: None,
            update_check: UpdateCheckState::Idle,
            update_check_url: about::LATEST_RELEASE_URL.to_owned(),
            startup_update_check: false,
            update_auto_check,
            update_check_day: about::local_today(),
            auto_update_check_done: false,
            update_check_due: None,
            update_check_delay: UPDATE_CHECK_DELAY,
            update_check_automatic: false,
            update_check_tx,
            update_check_rx,
            update_download: UpdateDownloadState::Idle,
            update_download_tx,
            update_download_rx,
            update_download_dir: svnwb_core::paths::config_dir().join("updates"),
            update_linux_install_kind: about::detect_linux_install_kind(),
            changes: ChangeListState::new(),
            last_list_response: None,
            context_row: None,
            context_target: None,
            commit_dialog_open: false,
            browser: BrowserService::new(),
            browser_open: false,
            browser_url_input: String::new(),
            browser_root_url: String::new(),
            browser_url: String::new(),
            browser_items: Vec::new(),
            browser_dirs: BTreeMap::new(),
            browser_collection_roots: BTreeSet::new(),
            browser_expanded: BTreeSet::new(),
            browser_tree_reveal: None,
            browser_selected: None,
            browser_loading: false,
            browser_error: None,
            browser_pending: 0,
            pending_browser_auth: Vec::new(),
            browser_pending_recent: None,
            browser_recent,
            browser_sort: None,
            browser_search: SearchState::default(),
            browser_columns: BrowserColumnLayout::default(),
            browser_column_drag: None,
            browser_tree_width: browser_tree_width as f32,
            browser_tree_collapsed,
            browser_tree_drag: None,
            browser_ctx_url: None,
            browser_row_resp: BTreeMap::new(),
            browser_tree_ctx_url: None,
            browser_tree_ctx_part: BrowserTreePart::Row,
            browser_tree_resp: BTreeMap::new(),
            browser_blank_ctx: None,
            browser_card_resp: None,
            browser_list_resp: None,
            export_url: None,
            export_name: String::new(),
            checkout: None,
            cat: None,
            log_view: None,
            log_ctx_path: None,
            diff_view: None,
            diff_open_request: false,
            cat_open_request: false,
            log_limit: "50".into(),
            credentials: None,
            auth_dir: default_auth_dir(),
            update_to_rev: None,
            lock_dialog: None,
            cleanup_dialog: None,
            resolve_dialog: None,
            wc_change: None,
            branch_tag: None,
            command_palette: None,
            workspace_dialog: None,
            alias_dialog: None,
            log_expanded: false,
            log_auto_open: false,
            log_lines: initial_log_lines(),
            status_text: if startup_pending {
                "正在读取工作副本，请稍候…".into()
            } else {
                "就绪".into()
            },
            toast: startup_pending
                .then(|| ("正在读取工作副本，请稍候…".to_owned(), NoticeKind::Info)),
        }
    }

    /// 注入自定义 Hub（测试用假/真实 svn）。
    pub fn with_hub(mut self, hub: Hub) -> Self {
        self.hub = hub;
        self
    }

    /// 覆盖 svn 凭据缓存目录（测试隔离真实的 ~/.subversion）。
    pub fn with_auth_dir(mut self, auth_dir: PathBuf) -> Self {
        self.auth_dir = auth_dir;
        self
    }

    /// 覆盖系统默认打开程序；不设置时按平台选择（Linux `xdg-open`、macOS `open`、
    /// Windows `ShellExecuteExW`）。测试可注入脚本。
    pub fn with_external_opener(mut self, program: impl Into<OsString>) -> Self {
        self.external_opener = external::OpenLauncher::Program(program.into());
        self
    }

    /// 覆盖“在系统终端中打开工作副本”的终端程序；不设置时按平台选择。
    /// 测试可注入脚本，避免真的弹出终端窗口。
    pub fn with_terminal_launcher(mut self, program: impl Into<OsString>) -> Self {
        self.terminal_launcher = external::TerminalLauncher::Program(program.into());
        self
    }

    /// 使用示例改动数据（不调用 svn），保留阶段 1 的列表/弹窗交互测试路径。
    pub fn with_preview_data(mut self) -> Self {
        self.preview_data = true;
        self.startup_pending = false;
        self.startup_from_config = false;
        self.wc_loading_notice = None;
        self.wc_loading_done = None;
        self.status_text = "就绪".into();
        self.toast = None;
        self.changes.reset(sample_changes());
        self
    }

    /// 用指定主题注册表与初始主题创建预览模式应用，不读写磁盘配置（测试/嵌入用）。
    pub fn with_registry(
        started_at: Instant,
        initial_wc: Option<String>,
        registry: ThemeRegistry,
        requested_theme: String,
    ) -> Self {
        Self::with_config(started_at, initial_wc, registry, requested_theme, None)
            .with_preview_data()
    }

    /// 当前主题名。
    pub fn theme_name(&self) -> &str {
        &self.theme_name
    }

    /// 当前改动列表状态（测试/只读检查）。
    pub fn change_list(&self) -> &ChangeListState {
        &self.changes
    }

    /// 当前提交说明输入内容。
    pub fn commit_message(&self) -> &str {
        &self.commit_message
    }

    /// 当前状态栏左侧文本。
    pub fn status_text(&self) -> &str {
        &self.status_text
    }

    /// 终端面板当前是否展开（兼容旧访问器命名，测试/只读检查）。
    pub fn log_panel_expanded(&self) -> bool {
        self.log_expanded
    }

    /// 终端面板是否已放大占满右侧工作区（测试/只读检查）。
    pub fn terminal_maximized(&self) -> bool {
        self.terminal_maximized && self.log_expanded
    }

    /// 终端输入框当前内容。
    pub fn terminal_input(&self) -> &str {
        &self.terminal_input
    }

    /// 终端命令历史（最新在前、已去重）。
    pub fn terminal_history(&self) -> &[String] {
        &self.terminal_history
    }

    /// 当前界面终端输出文本（不含磁盘文件，仅内存事件）。
    pub fn log_text(&self) -> String {
        self.log_lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// 状态栏右下角常驻结果文本（没有时为 `None`）。
    pub fn toast_text(&self) -> Option<&str> {
        self.toast.as_ref().map(|(message, _)| message.as_str())
    }

    fn persist_theme(&mut self) {
        let name = self.theme_name.clone();
        if let Some(config) = &mut self.config
            && let Err(err) = config.set_theme(&name)
        {
            self.append_log(LogKind::Warn, format!("保存主题设置失败: {err}"));
            self.toast = Some((format!("保存主题设置失败：{err}"), NoticeKind::Warn));
        }
    }

    fn persist_trust(&mut self) {
        let trust = self.trust_cert;
        if let Some(config) = &mut self.config
            && let Err(err) = config.set_trust_server_cert(trust)
        {
            self.append_log(LogKind::Warn, format!("保存证书信任设置失败: {err}"));
            self.toast = Some((format!("保存证书信任设置失败：{err}"), NoticeKind::Warn));
        }
    }

    /// 按当前主题生成 CPUI 主题（用于启动 `Options::themes`）。
    pub fn initial_theme(&self) -> Theme {
        cpui_theme(&self.current_palette())
    }

    /// 当前主题的语义色板。
    pub fn current_palette(&self) -> Palette {
        self.registry.palette(&self.theme_name)
    }

    fn append_log(&mut self, kind: LogKind, text: impl Into<String>) {
        let text = text.into();
        for line in text.lines() {
            self.log_lines.push(LogLine {
                text: line.to_owned(),
                kind,
            });
        }
        if self.log_lines.len() > 2000 {
            let excess = self.log_lines.len() - 2000;
            self.log_lines.drain(..excess);
            self.terminal_selection.clear();
        }
    }

    /// 状态栏右下角常驻结果 + 日志（失败/信息通知不弹阻塞框）。
    fn notify(&mut self, kind: NoticeKind, text: impl Into<String>) {
        let text = text.into();
        let first = text.lines().next().unwrap_or("").to_owned();
        self.toast = Some((first, kind));
        let log_kind = match kind {
            NoticeKind::Ok => LogKind::Ok,
            NoticeKind::Warn => LogKind::Warn,
            NoticeKind::Error => LogKind::Err,
            NoticeKind::Info => LogKind::Info,
        };
        self.append_log(log_kind, text);
    }

    /// 当前 SVN 地址（只读）。
    pub fn svn_url(&self) -> &str {
        &self.svn_url
    }

    /// 当前工作副本路径输入（只读）。
    pub fn wc_path(&self) -> &str {
        &self.wc_path
    }

    /// 最近使用的工作副本路径（最新在前，置顶项在最前）。
    pub fn recent_wc_paths(&self) -> &[String] {
        &self.recent_wc_paths
    }

    /// 工作副本条目（路径 + 别名 + 置顶，置顶在前）。
    pub fn wc_entries(&self) -> &[WcEntry] {
        &self.wc_entries
    }

    /// 启动/切换/刷新工作副本期间的加载提示（空闲时为 `None`）。
    pub fn wc_loading_notice(&self) -> Option<&str> {
        self.wc_loading_notice.as_deref()
    }

    /// 最近成功提交的说明历史（最新在前、已去重）。
    pub fn commit_message_history(&self) -> &[String] {
        &self.commit_message_history
    }

    /// 后台任务是否正在运行。
    pub fn hub_busy(&self) -> bool {
        self.hub.is_busy() || self.pending.is_some()
    }

    /// 浏览服务是否有未完成的读取请求。
    pub fn browser_busy(&self) -> bool {
        self.browser_pending > 0 || self.browser.is_busy()
    }

    /// 仓库浏览页是否打开。
    pub fn browser_open(&self) -> bool {
        self.browser_open
    }

    /// 当前仓库浏览右侧列表条目（名称, 是否目录），按当前排序状态排列。
    pub fn browser_item_names(&self) -> Vec<(String, bool)> {
        self.sorted_browser_items()
            .into_iter()
            .map(|item| {
                let is_dir = item.is_dir();
                (item.name, is_dir)
            })
            .collect()
    }

    /// 提交历史弹窗是否打开。
    pub fn log_open(&self) -> bool {
        self.log_view.is_some()
    }

    /// 提交历史里的版本号列表（最新在前）。
    pub fn log_revisions(&self) -> Vec<String> {
        self.log_view
            .as_ref()
            .map(|log| {
                log.entries
                    .iter()
                    .map(|entry| entry.revision.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 提交历史当前选中版本在改动文件列表里选中的文件路径。
    pub fn log_selected_path(&self) -> Option<String> {
        let log = self.log_view.as_ref()?;
        let entry = log.entries.get(log.selected?)?;
        let path = entry.paths.get(log.selected_path?)?;
        Some(path.path.clone())
    }

    /// 内置差异窗口是否打开。
    pub fn diff_view_open(&self) -> bool {
        self.diff_view.is_some()
    }

    /// 仓库浏览预览窗口是否打开。
    pub fn cat_view_open(&self) -> bool {
        self.cat.is_some()
    }

    /// 内置差异窗口标题。
    pub fn diff_view_title(&self) -> Option<&str> {
        self.diff_view.as_ref().map(|view| view.title.as_str())
    }

    /// 内置差异窗口内容行（原始统一 diff 行）。
    pub fn diff_lines(&self) -> Vec<String> {
        self.diff_view
            .as_ref()
            .map(|view| view.lines.clone())
            .unwrap_or_default()
    }

    /// 内置差异窗口的结构化双栏文档。
    pub fn diff_document(&self) -> Option<&DiffDocument> {
        self.diff_view.as_ref().map(|view| view.document.as_ref())
    }

    /// 内置差异窗口当前选中的修改点下标。
    pub fn diff_selected_change(&self) -> Option<usize> {
        self.diff_view
            .as_ref()
            .and_then(|view| view.selected_change)
    }

    /// 登录凭据弹窗是否打开。
    pub fn credentials_open(&self) -> bool {
        self.credentials.is_some()
    }

    /// 凭据弹窗当前列出的缓存文件名。
    pub fn credential_files(&self) -> Vec<String> {
        self.credentials
            .as_ref()
            .map(|state| state.items.iter().map(|item| item.file.clone()).collect())
            .unwrap_or_default()
    }

    /// 凭据弹窗当前提示文本。
    pub fn credentials_notice(&self) -> Option<&str> {
        self.credentials.as_ref().map(|state| state.notice.as_str())
    }

    /// 命令面板是否打开。
    pub fn command_palette_open(&self) -> bool {
        self.command_palette.is_some()
    }

    /// 新工作流弹窗当前是否打开（测试/检查）。
    pub fn workflow_dialog_open(&self) -> Option<&'static str> {
        if self.about_dialog.is_some() {
            Some("about")
        } else if self.update_to_rev.is_some() {
            Some("update_to_rev")
        } else if self.cleanup_dialog.is_some() {
            Some("cleanup")
        } else if self.resolve_dialog.is_some() {
            Some("resolve")
        } else if self.wc_change.is_some() {
            Some("wc_change")
        } else if self.branch_tag.is_some() {
            Some("branch_tag")
        } else if let Some(lock) = &self.lock_dialog {
            Some(match lock.action {
                LockDialogAction::Lock => "lock",
                LockDialogAction::Unlock => "unlock",
            })
        } else if self.workspace_dialog.is_some() {
            Some("workspace")
        } else if self.alias_dialog.is_some() {
            Some("alias")
        } else {
            None
        }
    }

    fn current_wc(&self) -> Option<PathBuf> {
        let trimmed = self.wc_path.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(resolve_wc_path(trimmed))
        }
    }

    fn wc_abs_string(&self) -> String {
        self.current_wc()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// 正在运行/等待决策时拦截新的用户操作（只弹状态栏提示，不弹阻塞框）。
    fn busy_block(&mut self) -> bool {
        if self.preview_data {
            return false;
        }
        if self.hub.is_busy() || self.pending.is_some() || self.ask.is_some() {
            self.notify(NoticeKind::Warn, "已有任务在运行，请先等待完成或取消");
            true
        } else {
            false
        }
    }

    fn clear_workspace_changes(&mut self) {
        self.changes.reset(Vec::new());
        self.last_list_response = None;
        self.context_row = None;
        self.context_target = None;
    }

    /// 用规范化后的条目替换工作副本列表并持久化，同时维护旧字段 `recent_wc_paths`。
    fn apply_wc_entries(&mut self, entries: Vec<WcEntry>) {
        let entries = normalize_wc_entries(&entries, RECENT_WC_LIMIT);
        if entries == self.wc_entries {
            return;
        }
        self.wc_entries = entries;
        self.recent_wc_paths = self
            .wc_entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
        if let Some(config) = &mut self.config
            && let Err(err) = config.set_wc_entries(&self.wc_entries)
        {
            self.append_log(LogKind::Warn, format!("保存工作副本列表失败: {err}"));
            self.toast = Some((format!("保存工作副本列表失败：{err}"), NoticeKind::Warn));
        }
    }

    fn record_recent_wc(&mut self, path: &str) {
        let next = push_recent_wc_entry(&self.wc_entries, path, RECENT_WC_LIMIT);
        self.apply_wc_entries(next);
    }

    fn clear_recent_wc_history(&mut self) {
        // 置顶项不属于“最近记录”，清除最近记录时保留。
        let pinned: Vec<WcEntry> = self
            .wc_entries
            .iter()
            .filter(|entry| entry.pinned)
            .cloned()
            .collect();
        self.apply_wc_entries(pinned);
        self.status_text = "已清除最近工作副本记录".into();
    }

    fn open_alias_dialog(&mut self, path: &str) {
        let normalized = normalize_wc_path(path);
        let alias = self
            .wc_entries
            .iter()
            .find(|entry| entry.path == normalized)
            .map(|entry| entry.alias.clone())
            .unwrap_or_default();
        self.alias_dialog = Some(AliasDialogState {
            path: normalized,
            alias,
        });
    }

    fn set_wc_alias(&mut self, path: &str, alias: &str) {
        let normalized = normalize_wc_path(path);
        let alias = normalize_wc_alias(alias);
        let mut entries = self.wc_entries.clone();
        if let Some(entry) = entries.iter_mut().find(|entry| entry.path == normalized) {
            if entry.alias == alias {
                return;
            }
            entry.alias = alias.clone();
        } else {
            return;
        }
        self.apply_wc_entries(entries);
        if alias.is_empty() {
            self.status_text = "已恢复默认工作副本名称".into();
        } else {
            self.status_text = format!("已保存工作副本别名：{alias}");
        }
    }

    fn set_wc_pinned(&mut self, path: &str, pinned: bool) {
        let normalized = normalize_wc_path(path);
        let mut entries = self.wc_entries.clone();
        let Some(entry) = entries.iter_mut().find(|entry| entry.path == normalized) else {
            return;
        };
        if entry.pinned == pinned {
            return;
        }
        entry.pinned = pinned;
        let name = entry.display_name();
        self.apply_wc_entries(entries);
        self.status_text = if pinned {
            format!("已置顶工作副本：{name}")
        } else {
            format!("已取消置顶：{name}")
        };
    }

    fn remove_wc_entry(&mut self, path: &str) {
        let normalized = normalize_wc_path(path);
        let mut entries = self.wc_entries.clone();
        let before = entries.len();
        entries.retain(|entry| entry.path != normalized);
        if entries.len() == before {
            return;
        }
        let name = self
            .wc_entries
            .iter()
            .find(|entry| entry.path == normalized)
            .map(|entry| entry.display_name())
            .unwrap_or_else(|| normalized.clone());
        self.apply_wc_entries(entries);
        self.status_text = format!("已从工作副本列表移除：{name}");
    }

    fn record_commit_message(&mut self, message: &str) {
        let next = push_commit_message_history(
            &self.commit_message_history,
            message,
            COMMIT_HISTORY_LIMIT,
        );
        if next == self.commit_message_history {
            return;
        }
        self.commit_message_history = next.clone();
        if let Some(config) = &mut self.config
            && let Err(err) = config.set_commit_message_history(&next)
        {
            self.append_log(LogKind::Warn, format!("保存提交说明历史失败: {err}"));
        }
    }

    fn remove_commit_message_history_entry(&mut self, message: &str) {
        let next: Vec<String> = self
            .commit_message_history
            .iter()
            .filter(|entry| entry.as_str() != message)
            .cloned()
            .collect();
        if next == self.commit_message_history {
            return;
        }
        self.commit_message_history = next.clone();
        if let Some(config) = &mut self.config
            && let Err(err) = config.set_commit_message_history(&next)
        {
            self.append_log(LogKind::Warn, format!("保存提交说明历史失败: {err}"));
        }
    }

    fn clear_commit_message_history(&mut self) {
        if self.commit_message_history.is_empty() {
            return;
        }
        self.commit_message_history.clear();
        if let Some(config) = &mut self.config
            && let Err(err) = config.clear_commit_message_history()
        {
            self.append_log(LogKind::Warn, format!("清除提交说明历史失败: {err}"));
        }
    }

    fn wc_display_for_path(&self, path: &str) -> String {
        let normalized = normalize_wc_path(path);
        self.wc_entries
            .iter()
            .find(|entry| entry.path == normalized)
            .map(WcEntry::display_name)
            .unwrap_or_else(|| wc_display_name_from_path(path.trim()))
    }

    fn begin_wc_loading(&mut self, notice: String, done: String) {
        self.status_text = notice.clone();
        self.toast = Some((notice.clone(), NoticeKind::Info));
        self.wc_loading_notice = Some(notice);
        self.wc_loading_done = Some(done);
    }

    fn clear_wc_loading(&mut self) {
        self.wc_loading_notice = None;
        self.wc_loading_done = None;
    }

    /// 从工作副本列表快速切换：清空旧地址/改动列表后重新探测并刷新。
    fn switch_working_copy_to_recent(&mut self, path: String) {
        if self.preview_data {
            self.wc_path = path.clone();
            self.record_recent_wc(&path);
            self.notify(NoticeKind::Info, format!("预览：已切换到工作副本 {path}"));
            return;
        }
        if self.busy_block() {
            return;
        }
        let abs = resolve_wc_path(&path);
        if !abs.is_dir() {
            self.notify(NoticeKind::Warn, format!("工作副本目录不存在: {path}"));
            let normalized = normalize_wc_path(&path);
            // 置顶项即使暂时不可用也保留，避免挂载盘/外接盘稍后恢复后丢失置顶。
            if !self
                .wc_entries
                .iter()
                .any(|entry| entry.path == normalized && entry.pinned)
            {
                let entries: Vec<WcEntry> = self
                    .wc_entries
                    .iter()
                    .filter(|entry| entry.path != normalized)
                    .cloned()
                    .collect();
                self.apply_wc_entries(entries);
            }
            return;
        }
        self.wc_path = path;
        self.svn_url.clear();
        self.url_auto = None;
        self.wc_ok_path = None;
        self.wc_probe_error = None;
        self.clear_workspace_changes();
        self.save_wc_fields();
        self.reset_browser_for_wc_change();
        self.start_probe(ProbeOrigin::Switch);
    }

    fn save_wc_fields(&mut self) {
        let url = self.svn_url.trim().to_owned();
        let wc = self.wc_path.trim().to_owned();
        if let Some(config) = &mut self.config {
            let excludes = config.settings().excludes.clone();
            if let Err(err) = config.update_fields(&url, &wc, &excludes) {
                self.append_log(LogKind::Warn, format!("保存配置失败: {err}"));
                self.toast = Some((format!("保存配置失败：{err}"), NoticeKind::Warn));
            }
        }
    }

    fn start_op(&mut self, op: SvnOp, pending: PendingKind) -> bool {
        let label = op.mode_label();
        match self.hub.start(op) {
            Ok(_run_id) => {
                self.pending = Some(pending);
                self.status_text = format!("运行中：{label}");
                self.note_svn_task_started();
                true
            }
            Err(err) => {
                self.notify(NoticeKind::Warn, err.to_string());
                false
            }
        }
    }

    /// 反查工作副本地址（`svn info --xml`）。成功后由 `on_task_done` 自动刷新改动列表。
    fn start_probe(&mut self, origin: ProbeOrigin) {
        if self.preview_data {
            return;
        }
        let Some(abs) = self.current_wc() else {
            self.clear_wc_loading();
            if matches!(
                origin,
                ProbeOrigin::Manual | ProbeOrigin::WcPicked | ProbeOrigin::Switch
            ) {
                self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            }
            return;
        };
        if !abs.is_dir() {
            self.clear_wc_loading();
            if origin == ProbeOrigin::Startup && self.startup_from_config {
                self.wc_path.clear();
                self.svn_url.clear();
                self.url_auto = None;
                self.wc_ok_path = None;
                self.save_wc_fields();
            } else {
                self.notify(
                    NoticeKind::Warn,
                    format!("工作副本目录不存在: {}", abs.display()),
                );
            }
            return;
        }
        if self.busy_block() {
            self.clear_wc_loading();
            return;
        }
        let path = abs.to_string_lossy().into_owned();
        let display = self.wc_display_for_path(&path);
        let (notice, done) = match origin {
            ProbeOrigin::Startup => (
                format!("正在读取工作副本「{display}」，请稍候…"),
                "工作副本已就绪".to_owned(),
            ),
            ProbeOrigin::Switch => (
                format!("正在切换到「{display}」并刷新状态…"),
                format!("已切换到「{display}」"),
            ),
            ProbeOrigin::WcPicked => (
                format!("正在打开工作副本「{display}」…"),
                "工作副本已就绪".to_owned(),
            ),
            ProbeOrigin::Manual => (
                format!("正在刷新工作副本「{display}」…"),
                "工作副本已刷新".to_owned(),
            ),
        };
        self.begin_wc_loading(notice, done);
        let started = self.start_op(
            SvnOp::Info {
                target: path.clone(),
            },
            PendingKind::Probe { origin, path },
        );
        if !started {
            self.clear_wc_loading();
        }
    }

    fn start_status(&mut self, quiet: bool) {
        if self.preview_data {
            return;
        }
        let Some(wc) = self.current_wc() else {
            if !quiet {
                self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            }
            return;
        };
        if self.hub.is_busy() || self.ask.is_some() {
            self.append_log(LogKind::Warn, "自动刷新被跳过：已有任务在运行");
            return;
        }
        if let Err(err) = self.hub.start(SvnOp::Status { wc }) {
            self.append_log(LogKind::Warn, format!("启动状态刷新失败: {err}"));
            return;
        }
        self.pending = Some(PendingKind::Status { quiet });
        self.note_svn_task_started();
    }

    /// 启动 SVN 命令时自动展开终端；若用户已手动展开则保持不动。
    fn note_svn_task_started(&mut self) {
        if !self.log_expanded {
            self.log_expanded = true;
            self.log_auto_open = true;
        }
    }

    /// 手动开合终端：清除自动折叠标记，之后任务结束不再自动改变。
    fn toggle_log_panel_manual(&mut self) {
        self.log_expanded = !self.log_expanded;
        self.log_auto_open = false;
        if self.log_expanded {
            self.terminal_focus_requested = true;
            self.terminal_completion_cycle = None;
            self.terminal_completion_dismissed = false;
        } else {
            self.terminal_maximized = false;
            self.terminal_focus_requested = false;
            self.terminal_input_focused = false;
            self.terminal_completion_cycle = None;
            self.terminal_completion_dismissed = false;
        }
    }

    /// 放大/还原终端面板；放大时占满右侧工作区，折叠状态会被展开。
    fn toggle_terminal_maximized(&mut self) {
        if !self.log_expanded {
            self.log_expanded = true;
        }
        self.log_auto_open = false;
        self.terminal_maximized = !self.terminal_maximized;
        self.terminal_focus_requested = true;
    }

    /// 全部任务链结束后，仅折叠由任务自动展开的终端。
    fn maybe_collapse_svn_log(&mut self) {
        if self.log_auto_open && !self.preview_data && !self.hub.is_busy() && self.pending.is_none()
        {
            self.log_expanded = false;
            self.log_auto_open = false;
            self.terminal_maximized = false;
            self.terminal_input_focused = false;
            self.terminal_completion_cycle = None;
            self.terminal_completion_dismissed = false;
        }
    }

    fn startup_refresh(&mut self) {
        if self.preview_data || self.wc_path.trim().is_empty() {
            return;
        }
        let Some(abs) = self.current_wc() else {
            self.clear_wc_loading();
            return;
        };
        if !abs.is_dir() {
            self.clear_wc_loading();
            if self.startup_from_config {
                self.wc_path.clear();
                self.svn_url.clear();
                self.url_auto = None;
                self.wc_ok_path = None;
                self.save_wc_fields();
            } else {
                self.notify(
                    NoticeKind::Warn,
                    format!("工作副本目录不存在: {}", abs.display()),
                );
            }
            return;
        }
        let origin = if self.startup_from_config {
            ProbeOrigin::Startup
        } else {
            ProbeOrigin::WcPicked
        };
        self.start_probe(origin);
    }

    fn on_refresh_clicked(&mut self) {
        if self.preview_data {
            if self.wc_path.trim().is_empty() {
                self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            } else {
                self.notify(
                    NoticeKind::Info,
                    "阶段 1 预览：阶段 2 接入 svn info 反查与 svn status 刷新",
                );
            }
            return;
        }
        self.start_probe(ProbeOrigin::Manual);
    }

    fn on_add_clicked(&mut self) {
        if self.preview_data {
            self.preview_checked_action("加入版本控制");
            return;
        }
        if self.busy_block() {
            return;
        }
        let paths: Vec<String> = self
            .changes
            .checked_paths()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if paths.is_empty() {
            self.notify(NoticeKind::Warn, "请先勾选要加入版本控制的条目");
            return;
        }
        let Some(wc) = self.current_wc() else {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        };
        let count = paths.len();
        let _ = self.start_op(SvnOp::Add { wc, paths }, PendingKind::Add { count });
    }

    fn on_delete_clicked(&mut self) {
        if self.preview_data {
            self.preview_checked_action("删除");
            return;
        }
        if self.busy_block() {
            return;
        }
        let paths: Vec<String> = self
            .changes
            .checked_paths()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if paths.is_empty() {
            self.notify(NoticeKind::Warn, "请先勾选要删除的条目");
            return;
        }
        if self.current_wc().is_none() {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        }
        let body = format!(
            "将删除以下 {} 个条目：\n{}\n\n未版本控制/忽略的条目会直接从磁盘删除；已纳入版本控制的条目会被标记删除，提交后从仓库移除。",
            paths.len(),
            paths.join("\n")
        );
        self.confirm = Some(ConfirmDialog {
            action: ConfirmAction::Delete { paths },
            title: "删除所选".into(),
            body,
            ok_text: "确认删除".into(),
            danger: true,
        });
    }

    fn on_revert_clicked(&mut self) {
        if self.preview_data {
            self.preview_checked_action("还原");
            return;
        }
        if self.busy_block() {
            return;
        }
        let entries: Vec<_> = self
            .changes
            .checked()
            .iter()
            .filter_map(|&row| self.changes.items().get(row).cloned())
            .collect();
        if entries.is_empty() {
            self.notify(NoticeKind::Warn, "请先勾选要恢复的条目");
            return;
        }
        if self.current_wc().is_none() {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        }
        let plan = plan_revert(entries.iter());
        let count = entries.len();
        let mut body = format!(
            "将丢弃以下 {} 项的本地修改，且不可撤销：\n{}",
            count,
            entries
                .iter()
                .map(|entry| entry.path.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        );
        if !plan.deep_roots.is_empty() {
            body.push_str("\n\n新增/删除/缺失的条目若为目录，会连同其下的条目一起恢复。");
        }
        self.confirm = Some(ConfirmDialog {
            action: ConfirmAction::Revert { plan },
            title: "恢复所选".into(),
            body,
            ok_text: "确认恢复".into(),
            danger: false,
        });
    }

    fn on_update_clicked(&mut self) {
        if self.preview_data {
            self.notify(
                NoticeKind::Info,
                "阶段 1 预览：更新工作副本将在阶段 3 接入 svn update",
            );
            return;
        }
        if self.busy_block() {
            return;
        }
        let Some(wc) = self.current_wc() else {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        };
        if !wc.is_dir() {
            self.notify(
                NoticeKind::Warn,
                format!("工作副本目录不存在: {}", wc.display()),
            );
            return;
        }
        let _ = self.start_op(SvnOp::Update { wc }, PendingKind::Update);
    }

    fn on_commit_clicked(&mut self) {
        if self.busy_block() {
            return;
        }
        let paths: Vec<String> = self
            .changes
            .checked_paths()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if paths.is_empty() {
            self.notify(NoticeKind::Warn, "请先勾选要提交的条目（默认一条都不勾选）");
            return;
        }
        let message = self.commit_message.trim().to_owned();
        if message.is_empty() {
            self.notify(NoticeKind::Error, "请填写提交说明");
            return;
        }
        if self.current_wc().is_none() {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        }
        let body = format!(
            "将提交以下 {} 个条目：\n{}\n\n提交说明：\n{}",
            paths.len(),
            paths.join("\n"),
            message
        );
        self.confirm = Some(ConfirmDialog {
            action: ConfirmAction::Commit { paths, message },
            title: "确认提交".into(),
            body,
            ok_text: "确认提交".into(),
            danger: false,
        });
    }

    fn execute_confirm(&mut self, action: ConfirmAction) {
        if let ConfirmAction::InstallUpdate { path, label } = action {
            self.launch_update_installer(path, label);
            return;
        }
        if let ConfirmAction::DeleteCredentials { paths } = action {
            let mut deleted = 0usize;
            let mut failed = Vec::new();
            for path in &paths {
                match delete_credential(path) {
                    Ok(()) => deleted += 1,
                    Err(err) => failed.push(format!(
                        "{}（{err}）",
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string())
                    )),
                }
            }
            let items = list_credentials(&self.auth_dir);
            let count = items.len();
            let notice = if failed.is_empty() {
                format!("已删除 {deleted} 条缓存的登录凭据（剩余 {count} 条）")
            } else {
                format!("已删除 {deleted} 条，失败：{}", failed.join("；"))
            };
            let error = !failed.is_empty();
            if let Some(state) = &mut self.credentials {
                state.items = items;
                state.selected = None;
                state.notice = notice.clone();
                state.error = error;
            }
            self.append_log(
                if error { LogKind::Warn } else { LogKind::Info },
                notice.clone(),
            );
            self.status_text = format!("就绪 · {notice}");
            return;
        }
        if let ConfirmAction::ReverseMerge { wc, url, rev } = action {
            self.start_op(
                SvnOp::ReverseMerge {
                    wc,
                    url,
                    rev: rev.clone(),
                },
                PendingKind::ReverseMerge { rev },
            );
            return;
        }
        let Some(wc) = self.current_wc() else {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        };
        match action {
            ConfirmAction::Commit { paths, message } => {
                let _ = self.start_op(
                    SvnOp::Commit {
                        wc,
                        message: message.clone(),
                        paths,
                    },
                    PendingKind::Commit { message },
                );
            }
            ConfirmAction::Revert { plan } => {
                let _ = self.start_op(
                    SvnOp::Revert {
                        wc,
                        shallow: plan.shallow,
                        deep_roots: plan.deep_roots,
                    },
                    PendingKind::Revert,
                );
            }
            ConfirmAction::Delete { paths } => {
                let _ = self.start_op(SvnOp::Delete { wc, paths }, PendingKind::Delete);
            }
            ConfirmAction::Export { url, dst, force } => {
                self.start_export(url, dst, force);
            }
            ConfirmAction::DeleteCredentials { .. }
            | ConfirmAction::ReverseMerge { .. }
            | ConfirmAction::InstallUpdate { .. } => unreachable!(),
        }
    }

    /// 记录一条成功提交的终端命令到历史并落盘。
    fn record_terminal_command(&mut self, command: &str) {
        let next = push_command_history(&self.terminal_history, command, COMMAND_HISTORY_LIMIT);
        if next == self.terminal_history {
            return;
        }
        self.terminal_history = next.clone();
        if let Some(config) = &mut self.config
            && let Err(err) = config.set_command_history(&next)
        {
            self.append_log(LogKind::Warn, format!("保存终端命令历史失败: {err}"));
        }
    }

    /// 上翻终端命令历史（最新在前）。首次上翻会暂存当前输入。
    fn terminal_history_up(&mut self) {
        if self.terminal_history.is_empty() {
            return;
        }
        match self.terminal_history_index {
            None => {
                self.terminal_draft = self.terminal_input.clone();
                self.terminal_history_index = Some(0);
                self.terminal_input = self.terminal_history[0].clone();
            }
            Some(index) if index + 1 < self.terminal_history.len() => {
                let next = index + 1;
                self.terminal_history_index = Some(next);
                self.terminal_input = self.terminal_history[next].clone();
            }
            Some(_) => {}
        }
    }

    /// 下翻终端命令历史；回到最新一条之后恢复暂存的输入。
    fn terminal_history_down(&mut self) {
        let Some(index) = self.terminal_history_index else {
            return;
        };
        if index > 0 {
            let next = index - 1;
            self.terminal_history_index = Some(next);
            self.terminal_input = self.terminal_history[next].clone();
        } else {
            self.terminal_history_index = None;
            self.terminal_input = std::mem::take(&mut self.terminal_draft);
        }
    }

    /// 提交终端输入：解析为参数数组，不经过 shell，直接以当前工作副本为 cwd 调用 svn。
    fn submit_terminal_command(&mut self) {
        let raw = std::mem::take(&mut self.terminal_input);
        self.terminal_history_index = None;
        self.terminal_draft.clear();
        self.terminal_completion_cycle = None;
        self.terminal_completion_dismissed = false;
        let command = raw.trim().to_owned();
        let args = match parse_terminal_command(&command) {
            Ok(args) => args,
            Err(err) => {
                self.append_log(LogKind::Err, format!("无法执行：{err}"));
                self.status_text = format!("就绪 · {err}");
                self.toast = Some((err, NoticeKind::Error));
                return;
            }
        };
        if self.preview_data {
            const MESSAGE: &str = "预览模式下不执行 SVN 命令";
            self.append_log(LogKind::Warn, MESSAGE);
            self.status_text = format!("就绪 · {MESSAGE}");
            self.toast = Some((MESSAGE.to_owned(), NoticeKind::Warn));
            return;
        }
        if self.hub.is_busy() || self.pending.is_some() || self.ask.is_some() {
            const MESSAGE: &str = "已有任务在运行，请等待完成或取消后再执行命令";
            self.append_log(LogKind::Warn, MESSAGE);
            self.status_text = format!("就绪 · {MESSAGE}");
            self.toast = Some((MESSAGE.to_owned(), NoticeKind::Warn));
            return;
        }
        let Some(wc) = self.current_wc() else {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径再执行命令");
            return;
        };
        if !wc.is_dir() {
            self.notify(
                NoticeKind::Warn,
                format!("工作副本目录不存在: {}", wc.display()),
            );
            return;
        }
        // 用户主动在终端提交的命令：终端保持展开，不随任务结束自动折叠。
        self.log_expanded = true;
        self.log_auto_open = false;
        if self.start_op(SvnOp::Raw { wc, args }, PendingKind::Terminal) {
            self.record_terminal_command(&command);
        }
    }

    fn push_svn_log(&mut self, kind: SvnLogKind, text: &str) {
        let kind = match kind {
            SvnLogKind::Cmd => LogKind::Cmd,
            SvnLogKind::Ok => LogKind::Ok,
            SvnLogKind::Err => LogKind::Err,
            SvnLogKind::Warn => LogKind::Warn,
            SvnLogKind::Info => LogKind::Info,
            SvnLogKind::Phase => LogKind::Phase,
        };
        self.append_log(kind, text);
    }

    fn drain_hub_events(&mut self) {
        if self.preview_data {
            return;
        }
        while let Some(event) = self.hub.try_recv() {
            match event {
                SvnEvent::Log { text, kind, .. } => {
                    // 自动刷新状态列表是 GUI 内部任务：实际仍按统一装饰执行，
                    // 但不再把附加了 --non-interactive/证书参数的内部 status 命令行刷进终端。
                    let internal_status_refresh =
                        matches!(self.pending, Some(PendingKind::Status { .. }))
                            && kind == SvnLogKind::Cmd
                            && text.contains(" status --xml");
                    if !internal_status_refresh {
                        self.push_svn_log(kind, &text);
                    }
                }
                SvnEvent::AskAuth { message, .. } => {
                    self.ask = Some(AskDialog::Auth {
                        message,
                        browser: None,
                    });
                    self.auth_username.clear();
                    self.auth_password.clear();
                    self.auth_remember = false;
                }
                SvnEvent::AskCert { message, .. } => {
                    self.ask = Some(AskDialog::Cert { message });
                    self.cert_remember = false;
                }
                SvnEvent::Done { result, .. } => {
                    // 只关闭主任务的弹窗，不误关仓库浏览器的登录弹窗。
                    let hub_ask = matches!(
                        self.ask,
                        Some(AskDialog::Cert { .. }) | Some(AskDialog::Auth { browser: None, .. })
                    );
                    if hub_ask {
                        self.ask = None;
                        self.close_ask_dialog = true;
                    }
                    self.on_task_done(result);
                }
            }
        }
    }

    fn on_task_done(&mut self, result: Result<TaskResult, TaskError>) {
        let pending = self.pending.take();
        match result {
            Ok(value) => self.on_task_success(pending, value),
            Err(err) => self.on_task_error(pending, err),
        }
        self.maybe_collapse_svn_log();
    }

    fn on_task_error(&mut self, pending: Option<PendingKind>, err: TaskError) {
        if err.kind == TaskErrorKind::Cancelled {
            self.clear_wc_loading();
            self.toast = Some(("任务已取消".into(), NoticeKind::Warn));
            self.status_text = "就绪 · 任务已取消".into();
            return;
        }
        if let Some(PendingKind::Probe { origin, path }) = pending
            && self.wc_abs_string() == path
        {
            if self.wc_ok_path.as_deref() == Some(path.as_str()) {
                self.wc_ok_path = None;
            }
            if origin == ProbeOrigin::Startup && self.startup_from_config {
                // 配置里带出的路径已失效：不显示、不刷新、不落盘。
                self.wc_path.clear();
                self.svn_url.clear();
                self.url_auto = None;
                self.wc_ok_path = None;
                self.wc_probe_error = None;
                self.clear_wc_loading();
                self.clear_workspace_changes();
                self.save_wc_fields();
                self.status_text = "就绪 · 已清理失效的工作副本配置".into();
                return;
            }
            if matches!(
                origin,
                ProbeOrigin::Manual | ProbeOrigin::WcPicked | ProbeOrigin::Switch
            ) {
                let detail = err.message.lines().last().unwrap_or("").trim();
                let message = if detail.is_empty() {
                    "该目录不是 SVN 工作副本".to_owned()
                } else {
                    format!("该目录不是 SVN 工作副本（{detail}）")
                };
                self.clear_wc_loading();
                self.clear_workspace_changes();
                self.wc_probe_error = Some(message.clone());
                self.toast = Some((message, NoticeKind::Warn));
                self.status_text = "就绪 · 不是 SVN 工作副本".into();
                return;
            }
        }
        self.clear_wc_loading();
        self.toast = Some((
            err.message.lines().next().unwrap_or("任务失败").to_owned(),
            NoticeKind::Error,
        ));
        self.status_text = "就绪 · 任务失败（详情见终端）".into();
    }

    fn on_task_success(&mut self, pending: Option<PendingKind>, value: TaskResult) {
        match (pending, value) {
            (Some(PendingKind::Probe { origin, path }), TaskResult::Info(info)) => {
                self.on_probe_success(origin, path, info);
            }
            (Some(PendingKind::Status { quiet }), TaskResult::Status(items)) => {
                let total = items.len();
                // 干净但已锁定的文件也会出现在列表里，但不计入本地改动数量。
                let clean_locked = items
                    .iter()
                    .filter(|item| matches!(item.status, ItemStatus::Normal | ItemStatus::None))
                    .count();
                let changes = total - clean_locked;
                let locked = items.iter().filter(|item| item.is_locked()).count();
                self.changes.reset(items);
                self.context_row = None;
                self.context_target = None;
                self.wc_probe_error = None;
                let had_loading = self.wc_loading_notice.take().is_some();
                if had_loading && let Some(done) = self.wc_loading_done.take() {
                    self.append_log(LogKind::Info, done.clone());
                    self.toast = Some((done, NoticeKind::Ok));
                }
                let prefix = if had_loading {
                    "已就绪"
                } else if quiet {
                    "就绪"
                } else {
                    "已刷新"
                };
                self.status_text = match (total, changes, locked) {
                    (0, _, _) => format!("{prefix} · 工作副本干净"),
                    (_, 0, locked) => format!("{prefix} · {locked} 项已锁定（无本地改动）"),
                    (_, changes, 0) => format!("{prefix} · {changes} 项本地改动"),
                    (_, changes, locked) => {
                        format!("{prefix} · {changes} 项本地改动 · {locked} 项已锁定")
                    }
                };
            }
            (Some(PendingKind::Update), TaskResult::Updated) => {
                self.notify(NoticeKind::Ok, "更新完成");
                self.start_status(true);
            }
            (Some(PendingKind::Add { count }), TaskResult::Completed) => {
                self.notify(NoticeKind::Ok, format!("已加入版本控制（{count} 项）"));
                self.start_status(true);
            }
            (Some(PendingKind::Revert), TaskResult::Completed) => {
                self.notify(NoticeKind::Ok, "已恢复所选条目");
                self.start_status(true);
            }
            (Some(PendingKind::Delete), TaskResult::Completed) => {
                self.notify(NoticeKind::Ok, "已删除所选条目");
                self.start_status(true);
            }
            (Some(PendingKind::Commit { message }), TaskResult::Committed { revision }) => {
                match revision {
                    Some(rev) => {
                        self.record_commit_message(&message);
                        self.notify(NoticeKind::Ok, format!("提交完成，新版本 r{rev}"));
                    }
                    None => self.notify(NoticeKind::Ok, "没有需要提交的改动"),
                }
                self.commit_message.clear();
                self.start_status(true);
            }
            (
                Some(PendingKind::Diff {
                    title,
                    left_label,
                    right_label,
                }),
                TaskResult::Diff { lines, stats },
            ) => {
                self.status_text = format!("就绪 · 差异对比：{title}");
                self.open_diff_view(title, lines, stats, left_label, right_label);
            }
            (
                Some(PendingKind::Log {
                    target,
                    label,
                    limit,
                }),
                TaskResult::Log {
                    entries,
                    wc_url,
                    root,
                },
            ) => {
                let count = entries.len();
                let selected = (!entries.is_empty()).then_some(0);
                self.log_view = Some(LogViewState {
                    entries,
                    target,
                    wc_url,
                    root,
                    label,
                    selected,
                    selected_path: None,
                    limit,
                });
                self.log_limit = limit.to_string();
                self.status_text = format!("就绪 · 已读取 {count} 条提交历史");
            }
            (
                Some(PendingKind::LogDiff {
                    title,
                    left_label,
                    right_label,
                }),
                TaskResult::Diff { lines, stats },
            ) => {
                self.status_text = format!("就绪 · 差异对比：{title}");
                self.open_diff_view(title, lines, stats, left_label, right_label);
            }
            (
                Some(PendingKind::Download { dst, url, excludes }),
                TaskResult::Downloaded { updated, .. },
            ) => {
                // 检出/更新成功：回写地址与本地目录，收起仓库浏览回到工作台并刷新。
                self.checkout = None;
                self.browser_open = false;
                self.svn_url = url.clone();
                self.url_auto = Some(url.clone());
                self.wc_path = dst.display().to_string();
                self.wc_ok_path = Some(
                    resolve_wc_path(&self.wc_path)
                        .to_string_lossy()
                        .into_owned(),
                );
                let ws = self.wc_path.clone();
                if let Some(config) = &mut self.config
                    && let Err(err) = config.update_fields(&url, &ws, &excludes)
                {
                    self.append_log(LogKind::Warn, format!("保存配置失败: {err}"));
                }
                let recent_path = resolve_wc_path(&ws).to_string_lossy().into_owned();
                self.record_recent_wc(&recent_path);
                self.notify(
                    NoticeKind::Ok,
                    if updated {
                        "更新完成，已按所选条目对齐工作副本"
                    } else {
                        "下载完成"
                    },
                );
                self.start_status(true);
            }
            (Some(PendingKind::UpdateToRevision { rev }), TaskResult::Updated) => {
                self.update_to_rev = None;
                self.notify(NoticeKind::Ok, format!("已更新到版本 r{rev}"));
                self.start_status(true);
            }
            (Some(PendingKind::Cleanup), TaskResult::Completed) => {
                self.cleanup_dialog = None;
                self.notify(NoticeKind::Ok, "清理工作副本完成");
                self.start_status(true);
            }
            (Some(PendingKind::Resolve { count }), TaskResult::Completed) => {
                self.resolve_dialog = None;
                self.notify(NoticeKind::Ok, format!("已解决 {count} 项冲突（待提交）"));
                self.start_status(true);
            }
            (Some(PendingKind::Switch { url }), TaskResult::Completed) => {
                self.wc_change = None;
                self.svn_url = url.clone();
                self.url_auto = Some(url.clone());
                self.wc_ok_path = None;
                self.notify(NoticeKind::Ok, format!("已切换到 {}", short_url(&url)));
                self.record_recent(&url);
                self.start_probe(ProbeOrigin::Manual);
            }
            (Some(PendingKind::Relocate { scope }), TaskResult::Completed) => {
                self.wc_change = None;
                self.svn_url.clear();
                self.url_auto = None;
                self.wc_ok_path = None;
                self.notify(NoticeKind::Ok, format!("已重定位到 {scope}"));
                self.start_probe(ProbeOrigin::Manual);
            }
            (
                Some(PendingKind::BranchTag { url, switch_after }),
                TaskResult::Committed { revision },
            ) => {
                self.branch_tag = None;
                let rev = revision.map(|r| format!(" r{r}")).unwrap_or_default();
                if switch_after {
                    self.notify(NoticeKind::Ok, format!("已创建分支/标签{rev}，正在切换…"));
                    let wc = self.current_wc().unwrap_or_default();
                    let _ = self.start_op(
                        SvnOp::Switch {
                            wc,
                            url: url.clone(),
                        },
                        PendingKind::Switch { url },
                    );
                } else {
                    self.notify(NoticeKind::Ok, format!("已创建分支/标签{rev}"));
                }
            }
            (Some(PendingKind::ReverseMerge { rev }), TaskResult::Completed) => {
                self.notify(
                    NoticeKind::Ok,
                    format!("已撤销 r{rev} 的改动（本地待提交）"),
                );
                self.start_status(true);
            }
            (Some(PendingKind::Lock { count }), TaskResult::Completed) => {
                self.notify(NoticeKind::Ok, format!("已锁定 {count} 个文件"));
                self.start_status(true);
            }
            (Some(PendingKind::Unlock { count }), TaskResult::Completed) => {
                self.notify(NoticeKind::Ok, format!("已解锁 {count} 个文件"));
                self.start_status(true);
            }
            (Some(PendingKind::Terminal), TaskResult::Completed) => {
                // 终端命令执行完成后自动刷新工作副本状态列表。
                self.start_status(true);
            }
            (Some(PendingKind::Export), TaskResult::Exported(path)) => {
                self.notify(NoticeKind::Ok, format!("导出完成：{}", path.display()));
            }
            (_, other) => {
                self.append_log(LogKind::Warn, format!("收到未预期的任务结果: {other:?}"));
            }
        }
    }

    fn on_probe_success(&mut self, origin: ProbeOrigin, path: String, info: svnwb_core::xml::Info) {
        // 结果过期（用户已改路径或清空）：丢弃。
        if self.wc_abs_string() != path {
            return;
        }
        let fetched = decode_svn_url(&info.url);
        let changed = self.wc_ok_path.as_deref() != Some(path.as_str());
        let manual = matches!(
            origin,
            ProbeOrigin::Manual | ProbeOrigin::WcPicked | ProbeOrigin::Switch
        );
        let previous_url = self.svn_url.clone();
        let current_url = self.svn_url.trim().to_owned();
        if current_url.is_empty() || self.url_auto.as_deref() == Some(current_url.as_str()) {
            self.svn_url = fetched.clone();
            self.url_auto = Some(fetched);
            if manual {
                self.notify(NoticeKind::Ok, "已按工作副本读取 SVN 地址");
            }
        } else if manual {
            self.notify(
                NoticeKind::Warn,
                format!("工作副本地址为 {}（已保留你填写的地址）", fetched),
            );
        }
        self.wc_ok_path = Some(path.clone());
        self.wc_probe_error = None;
        self.record_recent_wc(&path);
        self.save_wc_fields();
        // 工作副本/地址变化（设置保存、切换、重定位、清理配置等）后，仓库浏览必须换到新地址并重新读取。
        if origin != ProbeOrigin::Startup || self.svn_url != previous_url {
            let target = self.svn_url.trim().trim_end_matches('/').to_owned();
            self.reset_browser_for_wc_change();
            if self.browser_open && !target.is_empty() {
                self.browser_go(target, false);
            }
        }
        if manual || origin == ProbeOrigin::Startup || changed {
            if self.wc_loading_notice.is_some() {
                let notice = "正在刷新工作副本状态…".to_owned();
                self.wc_loading_notice = Some(notice.clone());
                self.status_text = notice.clone();
                self.toast = Some((notice, NoticeKind::Info));
            }
            self.start_status(origin == ProbeOrigin::Startup);
        } else {
            self.clear_wc_loading();
        }
    }

    fn on_cancel_clicked(&mut self) {
        if self.preview_data {
            self.notify(NoticeKind::Info, "阶段 1 没有正在运行的任务");
            return;
        }
        if self.hub.is_busy() {
            self.hub.cancel();
            self.status_text = "正在取消任务…".into();
        }
    }

    // ---------------- 仓库浏览 / 检出 / 查看内容 ----------------

    fn clear_browser_menus(&mut self) {
        self.browser_ctx_url = None;
        self.browser_tree_ctx_url = None;
        self.browser_tree_ctx_part = BrowserTreePart::Row;
        self.browser_blank_ctx = None;
    }

    fn reset_browser_context(&mut self) {
        self.clear_browser_menus();
        self.browser_row_resp.clear();
        self.browser_tree_resp.clear();
        self.browser_card_resp = None;
        self.browser_list_resp = None;
    }

    fn browser_parent_url(&self) -> Option<String> {
        parent_url_within(&self.browser_url, &self.browser_root_url)
    }

    fn sorted_browser_items(&self) -> Vec<BrowserItem> {
        let mut items = filter_browser_items(&self.browser_items, &self.browser_search.query);
        if let Some(sort) = self.browser_sort {
            sort_browser_items(&mut items, sort);
        }
        items
    }

    fn toggle_browser_sort(&mut self, column: BrowserSortColumn) {
        self.browser_sort = Some(match self.browser_sort {
            Some(state) if state.column == column => BrowserSortState {
                column,
                ascending: !state.ascending,
            },
            _ => BrowserSortState {
                column,
                ascending: true,
            },
        });
    }

    /// 仓库浏览列标签：点击切换升/降序，活动列显示箭头；拖动右侧分隔线调整相邻列宽，双击重置。
    #[allow(clippy::too_many_arguments)]
    fn browser_sort_header(
        ui: &mut Ui<'_>,
        palette: &Palette,
        label: &str,
        width: f32,
        column: BrowserSortColumn,
        current: Option<BrowserSortState>,
        indent: f32,
        resizable: bool,
        handle_active: bool,
    ) -> BrowserHeaderAction {
        let palette = palette.clone();
        let active = current.filter(|state| state.column == column);
        let description = match active {
            Some(state) if state.ascending => "当前升序，点击切换为降序",
            Some(_) => "当前降序，点击切换为升序",
            None => "点击按此列升序排序",
        };
        let description = if resizable {
            format!("{description}；拖动右侧分隔线调整列宽，双击重置")
        } else {
            description.to_owned()
        };
        let response = ui
            .canvas(width.max(1.0), 30.0)
            .aria_role(Role::Button)
            .aria_label(label)
            .aria_description(description)
            .paint(move |p| {
                let (w, h) = p.size();
                let hovered = p.response().hovered();
                if hovered && w > 2.0 {
                    p.rounded(
                        Rect::new(0.0, 2.0, w - 2.0, (h - 4.0).max(0.0)),
                        5.0,
                        color(palette.hover_bg),
                    );
                }
                let font = Font::ui(13.5).weight(if active.is_some() {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                });
                let text_color = if active.is_some() || hovered {
                    palette.text
                } else {
                    palette.dim
                };
                p.text(font, (indent, (h - 18.0) / 2.0), label, color(text_color));
                if let Some(state) = active {
                    let text_width = p.measure(font, label);
                    p.icon(
                        if state.ascending {
                            IconName::ArrowUp
                        } else {
                            IconName::ArrowDown
                        },
                        Rect::new(indent + text_width + 4.0, (h - 12.0) / 2.0, 12.0, 12.0),
                        color(if hovered {
                            palette.accent
                        } else {
                            palette.muted
                        }),
                    );
                }
                if resizable {
                    let line_color = if handle_active {
                        palette.accent
                    } else if hovered {
                        palette.border_strong
                    } else {
                        palette.border
                    };
                    p.rounded(
                        Rect::new((w - 2.0).max(0.0), 6.0, 2.0, (h - 12.0).max(0.0)),
                        1.0,
                        color(line_color),
                    );
                }
            });
        let pointer = ui.pointer();
        let rect = response.rect();
        let near_edge = resizable
            && pointer.is_some_and(|(x, _)| {
                rect.w > 0.0 && x >= rect.right() - 7.0 && x <= rect.right() + 1.0
            });
        if handle_active || near_edge {
            ui.set_cursor(CursorIcon::ResizeHorizontal);
        }
        let mut action = BrowserHeaderAction::default();
        if near_edge {
            if response.double_clicked() {
                action.reset_columns = true;
            } else if response.pressed() && !handle_active {
                action.drag_started = true;
            }
        } else if response.clicked() {
            action.sort_clicked = true;
        }
        action
    }

    fn record_recent(&mut self, url: &str) {
        let next = svnwb_core::urlutil::push_recent_url(
            &self.browser_recent,
            url,
            svnwb_core::urlutil::RECENT_URL_LIMIT,
        );
        self.browser_recent = next.clone();
        if let Some(config) = &mut self.config
            && let Err(err) = config.set_recent_urls(&next)
        {
            self.append_log(LogKind::Warn, format!("保存最近地址失败: {err}"));
        }
    }

    fn open_browser(&mut self) {
        if self.preview_data {
            self.notify(NoticeKind::Info, "阶段 1 预览：仓库浏览器将在阶段 4 接入");
            return;
        }
        self.browser_open = true;
        let url = self.svn_url.trim().trim_end_matches('/').to_owned();
        if url.is_empty() {
            if self.browser_url.is_empty() {
                self.browser_error = Some("请在地址栏填写 SVN 地址后点“转到”".into());
            }
            return;
        }
        if self.browser_root_url != url || self.browser_url != url {
            self.browser_go(url, false);
        }
    }

    fn browser_go(&mut self, url: String, record_recent: bool) {
        let url = url.trim().trim_end_matches('/').to_owned();
        if url.is_empty() {
            self.browser_error = Some("请填写 SVN 地址".into());
            return;
        }
        self.browser_root_url = url.clone();
        self.browser_url = url.clone();
        self.browser_url_input = decode_svn_url(&url);
        self.browser_dirs.clear();
        self.browser_expanded.clear();
        self.browser_tree_reveal = None;
        self.browser_collection_roots.clear();
        self.reset_browser_context();
        self.browser_selected = None;
        self.browser_search = SearchState::default();
        self.browser_column_drag = None;
        self.browser_items.clear();
        self.browser_error = None;
        self.browser_loading = true;
        self.browser_pending_recent = if record_recent {
            Some(url.clone())
        } else {
            None
        };
        self.browser_dirs.insert(url.clone(), DirLoad::Loading);
        self.browser_request_list(&url);
    }

    fn browser_request_list(&mut self, url: &str) {
        self.browser_pending += 1;
        self.browser.list(url, self.trust_cert);
    }

    fn browser_ensure_loaded(&mut self, url: &str) {
        if matches!(
            self.browser_dirs.get(url),
            Some(DirLoad::Loaded(_) | DirLoad::Loading)
        ) {
            return;
        }
        self.browser_dirs.insert(url.to_owned(), DirLoad::Loading);
        self.browser_request_list(url);
    }

    fn browser_expand_tree_ancestors(&mut self, url: &str) {
        let root = self.browser_root_url.clone();
        if root.is_empty() {
            return;
        }
        let mut ancestors = Vec::new();
        let mut cursor = url.to_owned();
        while let Some(parent) = parent_url_within(&cursor, &root) {
            ancestors.push(parent.clone());
            cursor = parent;
        }
        // 从靠近根的祖先开始展开并懒加载，保证当前目录在树中逐层出现。
        for ancestor in ancestors.into_iter().rev() {
            self.browser_expanded.insert(ancestor.clone());
            self.browser_ensure_loaded(&ancestor);
        }
    }

    fn browser_navigate_dir(&mut self, url: &str) {
        let changed_dir = self.browser_url != url;
        self.browser_url = url.to_owned();
        self.browser_url_input = decode_svn_url(url);
        self.browser_selected = Some(url.to_owned());
        if changed_dir {
            self.browser_search = SearchState::default();
            self.browser_tree_reveal = Some(url.to_owned());
            self.browser_expand_tree_ancestors(url);
        }
        self.browser_column_drag = None;
        self.reset_browser_context();
        self.browser_error = None;
        if let Some(DirLoad::Loaded(items)) = self.browser_dirs.get(url) {
            self.browser_items = items.clone();
            self.browser_loading = false;
        } else {
            self.browser_items.clear();
            self.browser_loading = true;
            if !matches!(self.browser_dirs.get(url), Some(DirLoad::Loading)) {
                self.browser_dirs.insert(url.to_owned(), DirLoad::Loading);
                self.browser_request_list(url);
            }
        }
    }

    fn browser_refresh_url(&mut self, url: &str) {
        self.browser_dirs.insert(url.to_owned(), DirLoad::Loading);
        self.browser_request_list(url);
        if url == self.browser_url {
            self.browser_loading = true;
            self.browser_error = None;
        }
    }

    fn browser_tree_rows(&self) -> Vec<(String, String, usize, bool, bool, bool)> {
        // (url, label, depth, expanded, loading, is_collection)
        let mut rows = Vec::new();
        let root = self.browser_root_url.clone();
        if root.is_empty() {
            return rows;
        }
        let root_label = if self.browser_collection_roots.contains(&root) {
            "仓库列表".to_owned()
        } else {
            let tail = root
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(&root);
            let decoded = decode_svn_url(tail);
            if decoded.is_empty() {
                root.clone()
            } else {
                decoded
            }
        };
        fn walk(
            state: &WorkbenchApp,
            url: &str,
            label: &str,
            depth: usize,
            rows: &mut Vec<(String, String, usize, bool, bool, bool)>,
        ) {
            let expanded = state.browser_expanded.contains(url);
            let loading = matches!(state.browser_dirs.get(url), Some(DirLoad::Loading));
            let collection = state.browser_collection_roots.contains(url);
            rows.push((
                url.to_owned(),
                label.to_owned(),
                depth,
                expanded,
                loading,
                collection,
            ));
            if !expanded {
                return;
            }
            if let Some(DirLoad::Loaded(items)) = state.browser_dirs.get(url) {
                let mut dirs: Vec<&BrowserItem> = items.iter().filter(|i| i.is_dir()).collect();
                dirs.sort_by(|a, b| a.name.cmp(&b.name));
                for item in dirs {
                    walk(state, &item.url, &item.name, depth + 1, rows);
                }
            }
        }
        walk(self, &root, &root_label, 0, &mut rows);
        rows
    }

    /// 浏览器登录请求：无弹窗占用时直接弹身份验证窗口，否则排队。
    fn drain_browser_auth(&mut self) {
        while let Some(request) = self.browser.try_recv_auth() {
            if self.ask.is_none() {
                self.show_browser_auth(request);
            } else {
                self.pending_browser_auth.push(request);
            }
        }
        if self.ask.is_none() && !self.pending_browser_auth.is_empty() {
            let request = self.pending_browser_auth.remove(0);
            self.show_browser_auth(request);
        }
    }

    fn show_browser_auth(&mut self, request: BrowserAuthRequest) {
        let message = request.message.clone();
        self.ask = Some(AskDialog::Auth {
            message,
            browser: Some(request),
        });
        self.auth_username.clear();
        self.auth_password.clear();
        self.auth_remember = false;
    }

    fn drain_browser_events(&mut self) {
        if self.preview_data {
            return;
        }
        self.drain_browser_auth();
        while let Some(reply) = self.browser.try_recv() {
            self.browser_pending = self.browser_pending.saturating_sub(1);
            match reply {
                BrowserReply::Listed { url, result } => {
                    let for_checkout = self.checkout.as_ref().is_some_and(|state| {
                        state.url == url || state.nodes.values().any(|n| n.url == url)
                    });
                    if for_checkout {
                        self.on_checkout_listing(&url, result);
                    } else {
                        self.on_browser_listing(&url, result);
                    }
                }
                BrowserReply::Cat { url, result } => match result {
                    Ok(raw) => {
                        if let Some(cat) = &mut self.cat
                            && cat.url == url
                        {
                            cat.raw = raw;
                            cat.loading = false;
                            cat.syntax = None;
                        }
                    }
                    Err(err) => {
                        if self.cat.as_ref().is_some_and(|cat| cat.url == url) {
                            self.cat = None;
                        }
                        let first = err.lines().next().unwrap_or("读取内容失败").to_owned();
                        self.toast = Some((first, NoticeKind::Error));
                        self.append_log(LogKind::Err, err);
                    }
                },
            }
        }
    }

    fn on_browser_listing(&mut self, url: &str, result: Result<Listing, String>) {
        let go_pending = self.browser_pending_recent.as_deref() == Some(url);
        match result {
            Ok(listing) => {
                if listing.collection {
                    self.browser_collection_roots.insert(url.to_owned());
                }
                self.browser_dirs
                    .insert(url.to_owned(), DirLoad::Loaded(listing.items.clone()));
                if url == self.browser_url {
                    self.browser_items = listing.items;
                    self.browser_loading = false;
                    self.browser_error = None;
                }
                if go_pending {
                    self.browser_pending_recent = None;
                    self.record_recent(url);
                }
            }
            Err(err) => {
                self.browser_dirs.insert(url.to_owned(), DirLoad::Failed);
                if url == self.browser_url {
                    self.browser_items.clear();
                    self.browser_loading = false;
                    self.browser_error = Some(err);
                }
                if go_pending {
                    self.browser_pending_recent = None;
                }
            }
        }
    }

    fn on_browser_action(&mut self, ui: &mut Ui<'_>, action: BrowserMenuAction) {
        match action {
            BrowserMenuAction::Checkout(url) => self.open_checkout(url),
            BrowserMenuAction::Export(url) => self.start_export_pick(ui, url),
            BrowserMenuAction::ViewCat(url) => self.open_cat(url),
            BrowserMenuAction::Refresh(url) => self.browser_refresh_url(&url),
            BrowserMenuAction::Copy(url) => {
                let decoded = decode_svn_url(&url);
                ui.copy_text(&decoded);
                self.status_text = format!("已复制地址：{decoded}");
            }
            BrowserMenuAction::ViewLog(url) => {
                self.open_log_for_url(url);
            }
        }
    }

    fn start_export_pick(&mut self, ui: &mut Ui<'_>, url: String) {
        if self.browser_collection_roots.contains(&url) {
            self.notify(NoticeKind::Warn, "仓库集合根不是具体仓库，不能导出");
            return;
        }
        let tail = url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("export");
        let name = decode_svn_url(tail);
        self.export_name = if name.is_empty() {
            "export".into()
        } else {
            name
        };
        self.export_url = Some(url);
        ui.show_file_dialog(
            "export_parent",
            FileDialog::open_folder().title("导出到文件夹"),
        );
    }

    fn start_export(&mut self, url: String, dst: PathBuf, force: bool) {
        let _ = self.start_op(SvnOp::Export { url, dst, force }, PendingKind::Export);
    }

    fn open_cat(&mut self, url: String) {
        if self.browser_collection_roots.contains(&url) {
            return;
        }
        self.cat = Some(CatState {
            url: url.clone(),
            raw: Vec::new(),
            encoding: None,
            loading: true,
            search: SearchState::default(),
            syntax: None,
        });
        self.browser_pending += 1;
        self.browser.cat(&url, self.trust_cert);
        // 由主窗口帧统一发出 open_window：首次创建窗口，已打开时抬升聚焦。
        self.cat_open_request = true;
    }

    fn default_checkout_dst(&self, url: &str) -> String {
        let target = url.trim_end_matches('/');
        let decoded = decode_svn_url(target);
        let name = decoded
            .rsplit('/')
            .next()
            .map(str::trim)
            .filter(|name| !name.is_empty() && *name != "." && *name != "..")
            .map(str::to_owned);
        if let Some(wc) = self.current_wc()
            && wc.is_dir()
        {
            let same_source = !self.svn_url.trim().is_empty()
                && decode_svn_url(self.svn_url.trim_end_matches('/')) == decoded;
            if same_source {
                return wc.display().to_string();
            }
            if let Some(name) = &name
                && let Some(parent) = wc.parent().filter(|p| !p.as_os_str().is_empty())
            {
                return parent.join(name).display().to_string();
            }
        }
        let base = std::env::var_os("HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::current_dir().ok());
        match (base, name) {
            (Some(base), Some(name)) => base.join(name).display().to_string(),
            _ => String::new(),
        }
    }

    fn open_checkout(&mut self, url: String) {
        if self.browser_collection_roots.contains(&url) || self.preview_data {
            self.notify(NoticeKind::Warn, "仓库集合根不是具体仓库，不能直接检出");
            return;
        }
        if self.busy_block() {
            return;
        }
        let initial_excludes = self
            .config
            .as_ref()
            .map(|c| c.settings().excludes.clone())
            .unwrap_or_default();
        let dst = self.default_checkout_dst(&url);
        self.checkout = Some(CheckoutState {
            url: url.clone(),
            dst,
            nodes: BTreeMap::new(),
            selected: None,
            loading_root: true,
            local_kind: LocalKind::None,
            have: BTreeSet::new(),
            last_dst: String::new(),
            notice: "正在读取目录…".into(),
            initial_excludes,
        });
        self.browser_pending += 1;
        self.browser.list(&url, self.trust_cert);
    }

    fn on_checkout_listing(&mut self, url: &str, result: Result<Listing, String>) {
        let Some(state) = &mut self.checkout else {
            return;
        };
        let is_root = state.url == url;
        let parent_rel = if is_root {
            String::new()
        } else {
            state
                .nodes
                .values()
                .find(|node| node.url == url)
                .map(|node| node.rel.clone())
                .unwrap_or_default()
        };
        if is_root {
            state.loading_root = false;
        } else if let Some(node) = state.nodes.get_mut(&parent_rel) {
            node.loading = false;
        }
        match result {
            Ok(listing) => {
                if !is_root && let Some(node) = state.nodes.get_mut(&parent_rel) {
                    node.children_loaded = true;
                    node.error = None;
                }
                let same = state.local_kind == LocalKind::Same;
                let parent_checked = is_root
                    || state
                        .nodes
                        .get(&parent_rel)
                        .is_some_and(|node| node.checked);
                for item in listing.items {
                    let rel = if is_root {
                        item.name.clone()
                    } else {
                        format!("{parent_rel}/{}", item.name)
                    };
                    if state.nodes.contains_key(&rel) {
                        continue;
                    }
                    let checked = if same {
                        state.have.contains(&rel)
                    } else {
                        parent_checked && !is_excluded(&rel, &state.initial_excludes)
                    };
                    let is_dir = item.is_dir();
                    state.nodes.insert(
                        rel.clone(),
                        CheckoutNode {
                            rel,
                            name: item.name,
                            is_dir,
                            url: item.url,
                            children_loaded: !is_dir,
                            expanded: false,
                            loading: false,
                            checked,
                            error: None,
                        },
                    );
                }
                if is_root {
                    if state.nodes.is_empty() {
                        state.notice = "（空目录）".into();
                    } else if state.dst.trim().is_empty() {
                        state.notice = "请填写本地目录".into();
                    }
                }
            }
            Err(err) => {
                if let Some(node) = state.nodes.get_mut(&parent_rel) {
                    node.error = Some(first_line(&err));
                    node.children_loaded = false;
                }
                if is_root {
                    state.notice = first_line(&err);
                }
            }
        }
    }

    fn refresh_checkout_local(&mut self, state: &mut CheckoutState) {
        let dst = state.dst.trim().to_owned();
        if dst == state.last_dst {
            return;
        }
        state.last_dst = dst.clone();
        state.have.clear();
        if dst.is_empty() {
            state.local_kind = LocalKind::None;
            state.notice = "请填写本地目录".into();
            return;
        }
        let path = resolve_wc_path(&dst);
        let kind = read_local_kind(&state.url, &path, "svn");
        state.local_kind = kind;
        state.notice = match kind {
            LocalKind::None => "目标目录不存在，将开始首次检出".into(),
            LocalKind::Fresh => "目标目录为空，将开始首次检出".into(),
            LocalKind::Same => match read_status_have(&path, "svn") {
                Some(have) => {
                    state.have = have;
                    // 已加载节点按本地是否存在重算勾选。
                    let have_snapshot = state.have.clone();
                    for node in state.nodes.values_mut() {
                        node.checked = have_snapshot.contains(&node.rel);
                    }
                    "目标已是同源工作副本：将更新到所选".into()
                }
                None => "目标已是同源工作副本，但读取本地排除状态失败".into(),
            },
            LocalKind::Other => "目标目录已是其他来源的工作副本，不能覆盖".into(),
            LocalKind::Unknown => "目标目录非空且不是 SVN 工作副本，无法检出".into(),
            LocalKind::File => "本地目录路径已被文件占用".into(),
        };
    }

    fn checkout_rows(state: &CheckoutState) -> Vec<CheckoutRow> {
        fn parent_of(rel: &str) -> &str {
            rel.rsplit_once('/').map_or("", |(parent, _)| parent)
        }
        fn walk(state: &CheckoutState, parent: &str, depth: usize, rows: &mut Vec<CheckoutRow>) {
            let mut children: Vec<&CheckoutNode> = state
                .nodes
                .values()
                .filter(|node| parent_of(&node.rel) == parent)
                .collect();
            children.sort_by(|a, b| {
                (u8::from(!a.is_dir), a.name.as_str()).cmp(&(u8::from(!b.is_dir), b.name.as_str()))
            });
            for node in children {
                rows.push(CheckoutRow {
                    rel: node.rel.clone(),
                    name: node.name.clone(),
                    depth,
                    is_dir: node.is_dir,
                    expanded: node.expanded,
                    loading: node.loading,
                    checked: node.checked,
                    error: node.error.clone(),
                });
                if node.is_dir && node.expanded && node.children_loaded {
                    let depth = depth + 1;
                    walk(state, &node.rel, depth, rows);
                }
            }
        }
        let mut rows = Vec::new();
        walk(state, "", 0, &mut rows);
        rows
    }

    fn apply_checkout_toggle(state: &mut CheckoutState, rel: &str) -> Option<String> {
        let node = state.nodes.get(rel)?.clone();
        let new_state = !node.checked;
        let prefix = format!("{rel}/");
        for (key, item) in state.nodes.iter_mut() {
            if key == rel || key.starts_with(&prefix) {
                item.checked = new_state;
            }
        }
        if new_state {
            // 勾选子节点时向上补齐祖先。
            let mut current = rel;
            while let Some((parent, _)) = current.rsplit_once('/') {
                if let Some(item) = state.nodes.get_mut(parent) {
                    item.checked = true;
                }
                current = parent;
            }
        }
        if new_state && node.is_dir && !node.children_loaded && !node.loading {
            if let Some(item) = state.nodes.get_mut(rel) {
                item.loading = true;
                item.error = None;
            }
            return Some(node.url);
        }
        None
    }

    fn checkout_confirm(&mut self, state: CheckoutState) {
        let dst_text = state.dst.trim().to_owned();
        if dst_text.is_empty() || !state.local_kind.can_proceed() {
            return;
        }
        let dst = resolve_wc_path(&dst_text);
        let unchecked: Vec<String> = state
            .nodes
            .values()
            .filter(|node| !node.checked)
            .map(|node| node.rel.clone())
            .collect();
        let excludes = topmost_paths(unchecked);
        let restore = if state.local_kind == LocalKind::Same {
            let restore_paths: Vec<String> = state
                .nodes
                .values()
                .filter(|node| node.checked && !state.have.contains(&node.rel))
                .map(|node| node.rel.clone())
                .collect();
            topmost_paths(restore_paths)
        } else {
            Vec::new()
        };
        let url = state.url.clone();
        let started = self.start_op(
            SvnOp::Download {
                url: url.clone(),
                dst: dst.clone(),
                excludes: excludes.clone(),
                restore,
            },
            PendingKind::Download { dst, url, excludes },
        );
        if started {
            self.checkout = None;
        }
    }

    // ---------------- 提交历史 / 差异 ----------------

    fn parse_log_limit(&self) -> u32 {
        self.log_limit
            .trim()
            .parse::<u32>()
            .map(|n| n.clamp(1, svnwb_svn::MAX_LOG_LIMIT))
            .unwrap_or(50)
    }

    fn open_credentials(&mut self) {
        let items = list_credentials(&self.auth_dir);
        let count = items.len();
        self.credentials = Some(CredentialsState {
            items,
            selected: None,
            notice: if count == 0 {
                "（没有缓存的登录凭据）".into()
            } else {
                String::new()
            },
            error: false,
        });
    }

    fn open_command_palette(&mut self) {
        self.command_palette = Some(CommandPaletteState {
            query: String::new(),
            selected: 0,
        });
    }

    fn execute_palette_command(&mut self, ui: &mut Ui<'_>, cmd: PaletteCommand) {
        match cmd {
            PaletteCommand::Workspace => self.browser_open = false,
            PaletteCommand::Repository => self.open_browser(),
            PaletteCommand::Refresh => self.on_refresh_clicked(),
            PaletteCommand::Update => self.on_update_clicked(),
            PaletteCommand::ShowLog => self.open_log_for_wc(),
            PaletteCommand::UpdateToRevision => self.open_update_to_revision_dialog(None),
            PaletteCommand::Cleanup => self.open_cleanup_dialog(),
            PaletteCommand::Resolve => self.open_resolve_dialog(),
            PaletteCommand::SwitchRelocate => self.open_wc_change_dialog(),
            PaletteCommand::BranchTag => self.open_branch_tag_dialog(),
            PaletteCommand::Lock => self.open_lock_dialog(LockDialogAction::Lock),
            PaletteCommand::Unlock => self.open_lock_dialog(LockDialogAction::Unlock),
            PaletteCommand::Credentials => self.open_credentials(),
            PaletteCommand::WorkspaceSettings => self.open_workspace_dialog(),
            PaletteCommand::About => self.open_about_dialog(),
            PaletteCommand::CycleTheme => {
                let infos: Vec<String> =
                    self.registry.infos().into_iter().map(|i| i.name).collect();
                if !infos.is_empty() {
                    let idx = infos
                        .iter()
                        .position(|name| name == &self.theme_name)
                        .unwrap_or(0);
                    let next = infos[(idx + 1) % infos.len()].clone();
                    self.queue_theme_action(ui, ThemeAction::Select(next));
                }
            }
        }
    }

    fn open_workspace_dialog(&mut self) {
        self.workspace_dialog = Some(WorkspaceDialogState {
            wc: self.wc_path.clone(),
            url: self.svn_url.clone(),
            initial_wc: self.wc_path.clone(),
            initial_url: self.svn_url.clone(),
        });
    }

    fn open_about_dialog(&mut self) {
        self.about_dialog = Some(AboutDialogState {
            page: AboutPage::Info,
        });
    }

    /// 工作副本切换后清空仓库浏览缓存，避免继续显示旧仓库内容。
    fn reset_browser_for_wc_change(&mut self) {
        self.browser_root_url.clear();
        self.browser_url.clear();
        self.browser_url_input = decode_svn_url(self.svn_url.trim());
        self.browser_items.clear();
        self.browser_dirs.clear();
        self.browser_collection_roots.clear();
        self.browser_expanded.clear();
        self.browser_tree_reveal = None;
        self.browser_selected = None;
        self.browser_loading = false;
        self.browser_error = None;
        self.browser_sort = None;
        self.browser_search = SearchState::default();
        self.browser_column_drag = None;
        self.reset_browser_context();
        self.browser_pending_recent = None;
    }

    fn open_update_to_revision_dialog(&mut self, rev: Option<String>) {
        if self.busy_block() {
            return;
        }
        if self.current_wc().is_none() {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        }
        self.update_to_rev = Some(UpdateToRevState {
            rev: rev.unwrap_or_else(|| "HEAD".into()),
            depth: UpdateDepth::Infinity,
        });
    }

    fn open_lock_dialog(&mut self, action: LockDialogAction) {
        self.open_lock_dialog_with(action, None);
    }

    fn open_lock_dialog_with(&mut self, action: LockDialogAction, context_row: Option<usize>) {
        if self.busy_block() {
            return;
        }
        if !self.preview_data && self.current_wc().is_none() {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        }
        // 右键菜单：右键行未勾选时只针对该行；已勾选时沿用勾选集合。
        let entries: Vec<ChangeEntry> = match context_row {
            Some(row) if !self.changes.is_checked(row) => {
                self.changes.items().get(row).cloned().into_iter().collect()
            }
            _ => self
                .changes
                .checked()
                .iter()
                .filter_map(|&row| self.changes.items().get(row).cloned())
                .collect(),
        };
        if entries.is_empty() {
            let suggested = context_row
                .and_then(|row| self.changes.items().get(row))
                .map(|entry| entry.path.clone());
            // 没有勾选条目时允许手动输入路径（例如锁定尚未修改的干净文件）。
            self.lock_dialog = Some(LockDialogState {
                action,
                manual: true,
                paths: Vec::new(),
                path_input: suggested.unwrap_or_default(),
                skipped: 0,
                message: String::new(),
                force: false,
            });
            return;
        }
        let (paths, skipped) = match action {
            LockDialogAction::Lock => {
                let mut paths = Vec::new();
                let mut skipped = 0usize;
                for entry in &entries {
                    if entry.is_locked() || !is_lockable_status(entry.status) {
                        skipped += 1;
                    } else {
                        paths.push(entry.path.clone());
                    }
                }
                if paths.is_empty() {
                    let message = if entries.iter().all(ChangeEntry::is_locked) {
                        "所选文件已全部锁定"
                    } else {
                        "所选条目不能锁定（仅已纳入版本控制的正常/修改文件可锁定）"
                    };
                    self.notify(NoticeKind::Warn, message);
                    return;
                }
                (paths, skipped)
            }
            LockDialogAction::Unlock => {
                let mut paths = Vec::new();
                let mut skipped = 0usize;
                for entry in &entries {
                    if entry.is_locked() {
                        paths.push(entry.path.clone());
                    } else {
                        skipped += 1;
                    }
                }
                if paths.is_empty() {
                    self.notify(NoticeKind::Warn, "所选文件未锁定");
                    return;
                }
                (paths, skipped)
            }
        };
        self.lock_dialog = Some(LockDialogState {
            action,
            manual: false,
            paths,
            path_input: String::new(),
            skipped,
            message: String::new(),
            force: false,
        });
    }

    fn open_cleanup_dialog(&mut self) {
        if self.busy_block() {
            return;
        }
        if self.current_wc().is_none() {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        }
        self.cleanup_dialog = Some(CleanupState {
            vacuum_pristines: false,
        });
    }

    fn open_resolve_dialog(&mut self) {
        if self.busy_block() {
            return;
        }
        if self.current_wc().is_none() {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        }
        let paths: Vec<String> = self
            .changes
            .items()
            .iter()
            .filter(|item| item.status == svnwb_core::status::ItemStatus::Conflicted)
            .map(|item| item.path.clone())
            .collect();
        if paths.is_empty() {
            self.notify(NoticeKind::Info, "当前列表没有冲突条目");
            return;
        }
        self.resolve_dialog = Some(ResolveState {
            choice: ConflictChoice::Working,
            paths,
        });
    }

    fn open_wc_change_dialog(&mut self) {
        if self.busy_block() {
            return;
        }
        if self.current_wc().is_none() {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        }
        self.wc_change = Some(WcChangeState {
            mode: WcChangeMode::Switch,
            url: self.svn_url.clone(),
            from: self.svn_url.clone(),
            to: String::new(),
        });
    }

    fn open_branch_tag_dialog(&mut self) {
        if self.busy_block() {
            return;
        }
        let from = if !self.svn_url.trim().is_empty() {
            self.svn_url.trim().to_owned()
        } else {
            self.browser_url.trim().to_owned()
        };
        if from.is_empty() {
            self.notify(NoticeKind::Warn, "请先填写或读取 SVN 地址");
            return;
        }
        let to = if from.ends_with("/trunk") {
            format!("{}/branches/", from.trim_end_matches("/trunk"))
        } else {
            format!("{}-branch", from.trim_end_matches('/'))
        };
        self.branch_tag = Some(BranchTagState {
            from,
            to,
            message: String::new(),
            switch_after: false,
        });
    }

    fn request_reverse_merge(&mut self, url: String, rev: String) {
        let Some(wc) = self.current_wc() else {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        };
        if self.busy_block() {
            return;
        }
        let body = format!(
            "将把 r{rev} 的改动反向合并到本地工作副本：\n{url}\n\n\n此操作只修改本地文件，不会直接提交。\n合并完成后请检查改动并提交，或使用“还原”放弃。"
        );
        self.confirm = Some(ConfirmDialog {
            action: ConfirmAction::ReverseMerge { wc, url, rev },
            title: "撤销版本改动".into(),
            body,
            ok_text: "确认撤销".into(),
            danger: true,
        });
    }

    fn open_diff_view(
        &mut self,
        title: String,
        lines: Vec<String>,
        stats: DiffStats,
        left_label: String,
        right_label: String,
    ) {
        let (shown, _) = truncate_lines(&lines, 20_000);
        let document = DiffDocument::parse(shown);
        let selected_change = document.initial_change();
        let pending_jump = selected_change.and_then(|index| document.change_row(index));
        self.diff_view = Some(DiffViewState {
            title,
            lines,
            stats,
            left_label,
            right_label,
            document: Rc::new(document),
            selected_change,
            pending_jump,
            pulse: None,
            search: SearchState::default(),
            selection: DiffSelection::default(),
        });
        // 不在这里直接开窗（此方法也可能在后台任务结果到达时调用）；由主窗口帧统一
        // 发出一次 open_window 请求，既能首次打开，也能在新内容到达时抬升已打开窗口。
        self.diff_open_request = true;
    }

    /// 独立差异窗口的创建选项：策略上仅首次创建生效，之后再次打开只用于聚焦。
    fn diff_window_options(&self, title: &str) -> Options {
        let (width, height, position, maximized, fullscreen) = self
            .config
            .as_ref()
            .map(|store| {
                let settings = store.settings();
                (
                    settings.diff_window_width,
                    settings.diff_window_height,
                    settings.diff_window_position,
                    settings.diff_window_maximized,
                    settings.diff_window_fullscreen,
                )
            })
            .unwrap_or((
                DIFF_WINDOW_DEFAULT_WIDTH,
                DIFF_WINDOW_DEFAULT_HEIGHT,
                None,
                false,
                false,
            ));
        let options = Options::new(format!("差异对比 · {title}"))
            .size(width, height)
            .min_size(DIFF_WINDOW_MIN_WIDTH, DIFF_WINDOW_MIN_HEIGHT)
            .max_size(DIFF_WINDOW_MAX_WIDTH, DIFF_WINDOW_MAX_HEIGHT)
            .maximized(maximized && !fullscreen)
            .fullscreen(fullscreen)
            .app_id(APP_ID)
            .icon(app_icon());
        match position {
            Some((x, y)) => options.position(x, y),
            None => options.centered(),
        }
    }

    /// 持久化独立差异窗口的普通尺寸/位置以及最大化、全屏状态；无变化时不写盘。
    ///
    /// 最大化/全屏期间宿主报告的尺寸是屏幕尺寸，此时不覆盖此前记录的普通几何，只记录状态，
    /// 以便下次打开按上次状态最大化或全屏，同时保留还原后的普通尺寸与位置。
    fn persist_diff_window_geometry(
        &mut self,
        width: f32,
        height: f32,
        position: Option<(f32, f32)>,
        maximized: bool,
        fullscreen: bool,
    ) {
        let maximized = maximized && !fullscreen;
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let settings = config.settings();
        let (width, height, position) = if maximized || fullscreen {
            (
                settings.diff_window_width,
                settings.diff_window_height,
                settings.diff_window_position,
            )
        } else {
            if !width.is_finite() || !height.is_finite() {
                return;
            }
            let width = width.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32;
            let height = height.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32;
            let width = width.clamp(DIFF_WINDOW_MIN_WIDTH, DIFF_WINDOW_MAX_WIDTH);
            let height = height.clamp(DIFF_WINDOW_MIN_HEIGHT, DIFF_WINDOW_MAX_HEIGHT);
            let position = match position {
                Some((x, y)) if x.is_finite() && y.is_finite() => {
                    let clamp = |value: f32| {
                        value.round().clamp(
                            -DIFF_WINDOW_POSITION_LIMIT as f32,
                            DIFF_WINDOW_POSITION_LIMIT as f32,
                        ) as i32
                    };
                    Some((clamp(x), clamp(y)))
                }
                // 宿主不提供位置（如 Wayland）时保留上次保存的位置，避免清空。
                _ => settings.diff_window_position,
            };
            (width, height, position)
        };
        if settings.diff_window_width == width
            && settings.diff_window_height == height
            && settings.diff_window_position == position
            && settings.diff_window_maximized == maximized
            && settings.diff_window_fullscreen == fullscreen
        {
            return;
        }
        let result = config.set_diff_window_state(width, height, position, maximized, fullscreen);
        if let Err(err) = result {
            self.append_log(
                LogKind::Warn,
                format!("保存差异对比窗口尺寸/位置失败: {err}"),
            );
        }
    }

    /// 独立预览窗口的创建选项：策略上仅首次创建生效，之后再次打开只用于聚焦。
    fn cat_window_options(&self, tail: &str) -> Options {
        let (width, height, position, maximized, fullscreen) = self
            .config
            .as_ref()
            .map(|store| {
                let settings = store.settings();
                (
                    settings.cat_window_width,
                    settings.cat_window_height,
                    settings.cat_window_position,
                    settings.cat_window_maximized,
                    settings.cat_window_fullscreen,
                )
            })
            .unwrap_or((
                CAT_WINDOW_DEFAULT_WIDTH,
                CAT_WINDOW_DEFAULT_HEIGHT,
                None,
                false,
                false,
            ));
        let options = Options::new(format!("查看内容 · {tail}"))
            .size(width, height)
            .min_size(CAT_WINDOW_MIN_WIDTH, CAT_WINDOW_MIN_HEIGHT)
            .max_size(CAT_WINDOW_MAX_WIDTH, CAT_WINDOW_MAX_HEIGHT)
            .maximized(maximized && !fullscreen)
            .fullscreen(fullscreen)
            .app_id(APP_ID)
            .icon(app_icon());
        match position {
            Some((x, y)) => options.position(x, y),
            None => options.centered(),
        }
    }

    /// 持久化独立预览窗口的普通尺寸/位置以及最大化、全屏状态；无变化时不写盘。
    ///
    /// 最大化/全屏期间不覆盖此前记录的普通几何，只记录状态，下次打开按上次状态还原。
    fn persist_cat_window_geometry(
        &mut self,
        width: f32,
        height: f32,
        position: Option<(f32, f32)>,
        maximized: bool,
        fullscreen: bool,
    ) {
        let maximized = maximized && !fullscreen;
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let settings = config.settings();
        let (width, height, position) = if maximized || fullscreen {
            (
                settings.cat_window_width,
                settings.cat_window_height,
                settings.cat_window_position,
            )
        } else {
            if !width.is_finite() || !height.is_finite() {
                return;
            }
            let width = width.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32;
            let height = height.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32;
            let width = width.clamp(CAT_WINDOW_MIN_WIDTH, CAT_WINDOW_MAX_WIDTH);
            let height = height.clamp(CAT_WINDOW_MIN_HEIGHT, CAT_WINDOW_MAX_HEIGHT);
            let position = match position {
                Some((x, y)) if x.is_finite() && y.is_finite() => {
                    let clamp = |value: f32| {
                        value.round().clamp(
                            -CAT_WINDOW_POSITION_LIMIT as f32,
                            CAT_WINDOW_POSITION_LIMIT as f32,
                        ) as i32
                    };
                    Some((clamp(x), clamp(y)))
                }
                _ => settings.cat_window_position,
            };
            (width, height, position)
        };
        if settings.cat_window_width == width
            && settings.cat_window_height == height
            && settings.cat_window_position == position
            && settings.cat_window_maximized == maximized
            && settings.cat_window_fullscreen == fullscreen
        {
            return;
        }
        let result = config.set_cat_window_state(width, height, position, maximized, fullscreen);
        if let Err(err) = result {
            self.append_log(LogKind::Warn, format!("保存预览窗口尺寸/位置失败: {err}"));
        }
    }

    /// 后台任务运行期间定期唤醒当前窗口收取事件（空闲时不重绘）。
    fn schedule_background_repaint(&self, ui: &mut Ui<'_>) {
        if !self.preview_data
            && (self.hub.is_busy()
                || self.pending.is_some()
                || self.ask.is_some()
                || self.browser_pending > 0
                || self.browser.is_busy())
        {
            ui.request_repaint_after(Duration::from_millis(50));
        }
        if self.external_open_pending > 0 {
            // 等待外部打开结果，以便及时更新状态栏和提示。
            ui.request_repaint_after(Duration::from_millis(50));
        }
        if matches!(self.update_check, UpdateCheckState::Checking) {
            // 等待后台检查更新结果。
            ui.request_repaint_after(Duration::from_millis(50));
        }
        if matches!(
            self.update_download,
            UpdateDownloadState::Downloading { .. }
        ) {
            // 等待后台自动下载安装包及进度更新。
            ui.request_repaint_after(Duration::from_millis(80));
        }
    }

    fn open_new_file_diff(&mut self, path: &str) {
        let Some(wc) = self.current_wc() else {
            return;
        };
        let local = wc.join(path);
        let raw = std::fs::read(&local).unwrap_or_default();
        let decoded = decode_text(&raw);
        if decoded.binary {
            self.open_diff_view(
                format!("{path}（新增文件）"),
                vec!["（二进制文件，不显示差异）".to_owned()],
                DiffStats::default(),
                "r0".to_owned(),
                DIFF_WORKSPACE_LABEL.to_owned(),
            );
            return;
        }
        let text = decoded.text.replace("\r\n", "\n").replace('\r', "\n");
        let mut body: Vec<&str> = text.split('\n').collect();
        if body.last().is_some_and(|line| line.is_empty()) {
            body.pop();
        }
        let mut lines = vec![
            format!("Index: {path}"),
            "===================================================================".to_owned(),
            "--- (revision 0)".to_owned(),
            "+++ (working copy)".to_owned(),
            format!("@@ -0,0 +1,{} @@", body.len()),
        ];
        lines.extend(body.iter().map(|line| format!("+{line}")));
        let stats = diff_stats(&lines);
        self.open_diff_view(
            format!("{path}（新增文件）"),
            lines,
            stats,
            "r0".to_owned(),
            DIFF_WORKSPACE_LABEL.to_owned(),
        );
    }

    fn external_open_path_for_row(&self, row: usize) -> Option<PathBuf> {
        let entry = self.changes.items().get(row)?;
        let wc = self.current_wc()?;
        external::change_file_path(&wc, &entry.path, entry.status)
    }

    /// 用系统默认程序打开改动列表某一行的本地文件。
    fn open_change_row_external(&mut self, row: usize) {
        let Some(entry) = self.changes.items().get(row).cloned() else {
            return;
        };
        let Some(wc) = self.current_wc() else {
            self.notify(NoticeKind::Warn, "请先设置有效的工作副本路径");
            return;
        };
        let Some(path) = external::change_file_path(&wc, &entry.path, entry.status) else {
            if !external::is_openable_status(entry.status) {
                self.notify(
                    NoticeKind::Warn,
                    format!("“{}”已缺失或删除，无法用默认程序打开", entry.path),
                );
            } else {
                self.notify(
                    NoticeKind::Warn,
                    format!("本地文件不存在，无法用默认程序打开：{}", entry.path),
                );
            }
            return;
        };
        self.launch_external_open(path, entry.path);
    }

    fn launch_external_open(&mut self, path: PathBuf, label: String) {
        self.launch_external_file(path, label, ExternalOpenKind::DefaultApp);
    }

    /// 在用户确认后再启动更新安装包，明确告知安装程序启动后程序会自动退出。
    fn request_update_installer(&mut self, path: PathBuf, label: String) {
        let body = format!(
            "将启动已下载的更新安装程序：\n{}\n\n安装程序打开后，SVNWorkBench 会自动退出，以便替换正在运行的程序。\n请先确认当前没有正在进行的提交、更新等操作。",
            path.display()
        );
        self.confirm = Some(ConfirmDialog {
            action: ConfirmAction::InstallUpdate { path, label },
            title: "安装更新".into(),
            body,
            ok_text: "启动安装并退出".into(),
            danger: false,
        });
    }

    /// 启动已下载的更新安装包；成功交给系统安装程序后程序会自动退出。
    fn launch_update_installer(&mut self, path: PathBuf, label: String) {
        self.launch_external_file(path, label, ExternalOpenKind::UpdateInstaller);
    }

    fn launch_external_file(&mut self, path: PathBuf, label: String, kind: ExternalOpenKind) {
        let launcher = self.external_opener.clone();
        let display = path.to_string_lossy().into_owned();
        let action = if kind == ExternalOpenKind::UpdateInstaller {
            "启动更新安装包"
        } else {
            "打开"
        };
        self.append_log(
            LogKind::Info,
            format!(
                "调用系统默认程序（{}）{action}：{display}",
                launcher.label()
            ),
        );
        self.status_text = if kind == ExternalOpenKind::UpdateInstaller {
            format!("正在启动更新安装包：{label}")
        } else {
            format!("正在用默认程序打开：{label}")
        };
        self.external_open_pending += 1;
        let tx = self.external_open_tx.clone();
        std::thread::spawn(move || {
            let result = external::open_external(&launcher, &path);
            let _ = tx.send(ExternalOpenResult {
                display,
                label,
                result,
                kind,
            });
        });
    }

    fn launch_external_url(&mut self, url: String, label: String) {
        let launcher = self.external_opener.clone();
        self.append_log(
            LogKind::Info,
            format!("调用系统默认浏览器（{}）打开：{url}", launcher.label()),
        );
        self.status_text = format!("正在打开链接：{label}");
        self.external_open_pending += 1;
        let tx = self.external_open_tx.clone();
        std::thread::spawn(move || {
            let result = external::open_url(&launcher, &url);
            let _ = tx.send(ExternalOpenResult {
                display: url,
                label,
                result,
                kind: ExternalOpenKind::Url,
            });
        });
    }

    fn start_update_check(&mut self) {
        self.update_check_due = None;
        self.auto_update_check_done = true;
        self.start_update_check_mode(false);
    }

    fn start_update_check_mode(&mut self, automatic: bool) {
        if matches!(self.update_check, UpdateCheckState::Checking) {
            return;
        }
        let url = self.update_check_url.clone();
        self.update_check = UpdateCheckState::Checking;
        self.update_check_automatic = automatic;
        let tx = self.update_check_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(about::fetch_latest_release(&url));
        });
    }

    /// 参照 Winc：启动后先等 5 秒再后台检查；每天第一次启动检查一次，同一天后续启动不再重复。
    fn tick_daily_update_check(&mut self, ui: &mut Ui<'_>) {
        if !self.startup_update_check || self.preview_data || self.auto_update_check_done {
            return;
        }
        if self.update_check_due.is_none() {
            if !self.update_auto_check {
                self.auto_update_check_done = true;
                return;
            }
            let today = self.update_check_day.trim().to_owned();
            if today.is_empty() {
                self.auto_update_check_done = true;
                return;
            }
            let already_checked = self
                .config
                .as_ref()
                .is_none_or(|store| store.settings().last_update_check_date == today);
            if already_checked {
                self.auto_update_check_done = true;
                return;
            }
            self.update_check_due = Some(Instant::now() + self.update_check_delay);
        }
        let Some(due) = self.update_check_due else {
            return;
        };
        if !self.update_auto_check {
            self.update_check_due = None;
            self.auto_update_check_done = true;
            return;
        }
        let now = Instant::now();
        if now >= due {
            self.update_check_due = None;
            self.auto_update_check_done = true;
            let today = self.update_check_day.trim().to_owned();
            let save_error = self
                .config
                .as_mut()
                .and_then(|store| store.set_last_update_check_date(&today).err());
            if let Some(err) = save_error {
                self.append_log(LogKind::Warn, format!("记录每日更新检查日期失败：{err}"));
            }
            self.start_update_check_mode(true);
        } else if let Some(remaining) = due.checked_duration_since(now) {
            ui.request_repaint_after(remaining);
        }
    }

    /// 发现新版本后在后台自动下载匹配当前平台的安装包；已下载或下载中则跳过。
    fn start_update_download(&mut self, info: &about::ReleaseInfo, automatic: bool) {
        let version = info.tag_name.clone();
        match &self.update_download {
            UpdateDownloadState::Downloading {
                version: existing, ..
            }
            | UpdateDownloadState::Ready {
                version: existing, ..
            } if *existing == version => return,
            // 避免同时运行多个 curl 下载；等当前下载结束即可。
            UpdateDownloadState::Downloading { .. } => return,
            UpdateDownloadState::Idle
            | UpdateDownloadState::Ready { .. }
            | UpdateDownloadState::Failed { .. } => {}
        }
        let Some(asset) = info.installer_download(self.update_linux_install_kind) else {
            let error = "当前平台暂无可自动下载的安装包".to_owned();
            self.update_download = UpdateDownloadState::Failed {
                version,
                error: error.clone(),
            };
            if !automatic {
                self.append_log(LogKind::Warn, format!("自动下载安装包失败：{error}"));
            }
            return;
        };
        let dir = self.update_download_dir.clone();
        if let Err(err) = std::fs::create_dir_all(&dir) {
            let error = format!("无法创建下载目录 {}：{err}", dir.display());
            self.update_download = UpdateDownloadState::Failed {
                version,
                error: error.clone(),
            };
            if !automatic {
                self.append_log(LogKind::Warn, format!("自动下载安装包失败：{error}"));
            }
            return;
        }
        let dest = dir.join(&asset.file_name);
        if dest
            .metadata()
            .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        {
            if !automatic {
                self.append_log(LogKind::Ok, format!("安装包已存在：{}", dest.display()));
            }
            self.update_download = UpdateDownloadState::Ready {
                version,
                path: dest,
            };
            return;
        }
        self.update_download = UpdateDownloadState::Downloading {
            version: version.clone(),
            path: dest.clone(),
            bytes: 0,
        };
        if !automatic {
            self.append_log(
                LogKind::Info,
                format!("正在后台下载安装包：{}", asset.file_name),
            );
        }
        let tx = self.update_download_tx.clone();
        let url = asset.url;
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let progress_version = version.clone();
            let result = about::download_installer(&url, &dest, |bytes| {
                let _ = progress_tx.send(UpdateDownloadEvent::Progress {
                    version: progress_version.clone(),
                    bytes,
                });
            });
            match result {
                Ok(()) => {
                    let _ = tx.send(UpdateDownloadEvent::Finished {
                        version,
                        path: dest,
                        automatic,
                    });
                }
                Err(error) => {
                    let _ = tx.send(UpdateDownloadEvent::Failed {
                        version,
                        error,
                        automatic,
                    });
                }
            }
        });
    }

    fn drain_update_download_results(&mut self) {
        while let Ok(event) = self.update_download_rx.try_recv() {
            match event {
                UpdateDownloadEvent::Progress { version, bytes } => {
                    if let UpdateDownloadState::Downloading {
                        version: current,
                        bytes: current_bytes,
                        ..
                    } = &mut self.update_download
                        && *current == version
                    {
                        *current_bytes = bytes;
                    }
                }
                UpdateDownloadEvent::Finished {
                    version,
                    path,
                    automatic,
                } => {
                    let current = matches!(
                        &self.update_download,
                        UpdateDownloadState::Downloading { version: current, .. }
                            if *current == version
                    );
                    if current {
                        self.update_download = UpdateDownloadState::Ready {
                            version: version.clone(),
                            path: path.clone(),
                        };
                        if !automatic {
                            self.append_log(
                                LogKind::Ok,
                                format!("安装包已下载：{}", path.display()),
                            );
                        }
                    }
                }
                UpdateDownloadEvent::Failed {
                    version,
                    error,
                    automatic,
                } => {
                    let current = matches!(
                        &self.update_download,
                        UpdateDownloadState::Downloading { version: current, .. }
                            if *current == version
                    );
                    if current {
                        self.update_download = UpdateDownloadState::Failed {
                            version,
                            error: error.clone(),
                        };
                        if !automatic {
                            self.append_log(LogKind::Warn, format!("自动下载安装包失败：{error}"));
                        }
                    }
                }
            }
        }
    }

    fn drain_update_check_results(&mut self) {
        while let Ok(result) = self.update_check_rx.try_recv() {
            let automatic = self.update_check_automatic;
            match result {
                Ok(info) => {
                    let tag = info.tag_name.clone();
                    if about::is_newer_version(env!("CARGO_PKG_VERSION"), &tag) {
                        if !automatic {
                            self.append_log(
                                LogKind::Ok,
                                format!("发现新版本 {tag}（当前 v{}）", env!("CARGO_PKG_VERSION")),
                            );
                        }
                        self.update_check = UpdateCheckState::Newer(info.clone());
                        self.start_update_download(&info, automatic);
                    } else {
                        self.update_check = UpdateCheckState::UpToDate;
                        if !automatic {
                            self.append_log(LogKind::Ok, format!("当前已是最新版本（{tag}）"));
                        }
                    }
                }
                Err(err) => {
                    self.update_check = UpdateCheckState::Failed(err.clone());
                    if !automatic {
                        self.append_log(LogKind::Warn, format!("检查更新失败：{err}"));
                    }
                }
            }
        }
    }

    /// 兜底入口：在系统终端中打开当前工作副本目录。
    fn open_workspace_in_system_terminal(&mut self) {
        if self.preview_data {
            self.notify(
                NoticeKind::Info,
                "预览模式：在系统终端打开当前工作副本（真实工作副本可用）",
            );
            return;
        }
        let Some(wc) = self.current_wc() else {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        };
        if !wc.is_dir() {
            self.notify(
                NoticeKind::Warn,
                format!("工作副本目录不存在: {}", wc.display()),
            );
            return;
        }
        let launcher = self.terminal_launcher.clone();
        let display = wc.to_string_lossy().into_owned();
        let label = wc
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| display.clone());
        self.append_log(
            LogKind::Info,
            format!("调用系统终端（{}）打开：{display}", launcher.label()),
        );
        self.status_text = format!("正在系统终端中打开：{label}");
        self.external_open_pending += 1;
        let tx = self.external_open_tx.clone();
        std::thread::spawn(move || {
            let result = external::open_terminal(&launcher, &wc);
            let _ = tx.send(ExternalOpenResult {
                display,
                label,
                result,
                kind: ExternalOpenKind::Terminal,
            });
        });
    }

    fn drain_external_open_results(&mut self) {
        while let Ok(done) = self.external_open_rx.try_recv() {
            self.external_open_pending = self.external_open_pending.saturating_sub(1);
            match (done.kind, done.result) {
                (ExternalOpenKind::DefaultApp, Ok(())) => {
                    self.status_text = format!("已用默认程序打开：{}", done.label);
                    self.append_log(LogKind::Ok, format!("系统默认程序已打开：{}", done.display));
                }
                (ExternalOpenKind::DefaultApp, Err(err)) => {
                    self.status_text = format!("打开失败：{}", done.label);
                    self.notify(
                        NoticeKind::Error,
                        format!("打开失败（{}）：{err}", done.label),
                    );
                }
                (ExternalOpenKind::UpdateInstaller, Ok(())) => {
                    self.status_text = "已启动更新安装程序，SVNWorkBench 即将退出…".to_owned();
                    self.append_log(
                        LogKind::Ok,
                        format!("已启动更新安装程序，程序即将退出：{}", done.display),
                    );
                    self.quit_after_update_installer = true;
                }
                (ExternalOpenKind::UpdateInstaller, Err(err)) => {
                    self.status_text = format!("启动更新安装程序失败：{}", done.label);
                    self.append_log(
                        LogKind::Warn,
                        format!("启动更新安装程序失败（{}）：{err}", done.label),
                    );
                    self.notify(
                        NoticeKind::Error,
                        format!("启动更新安装程序失败（{}）：{err}", done.label),
                    );
                }
                (ExternalOpenKind::Terminal, Ok(())) => {
                    self.status_text = format!("已在系统终端中打开：{}", done.label);
                    self.append_log(LogKind::Ok, format!("系统终端已打开：{}", done.display));
                }
                (ExternalOpenKind::Terminal, Err(err)) => {
                    self.status_text = format!("打开系统终端失败：{}", done.label);
                    self.notify(
                        NoticeKind::Error,
                        format!("打开失败（在系统终端打开 {}）：{err}", done.label),
                    );
                }
                (ExternalOpenKind::Url, Ok(())) => {
                    self.status_text = format!("已在浏览器打开：{}", done.label);
                    self.append_log(LogKind::Ok, format!("已在浏览器打开：{}", done.display));
                }
                (ExternalOpenKind::Url, Err(err)) => {
                    self.status_text = format!("打开链接失败：{}", done.label);
                    self.notify(
                        NoticeKind::Error,
                        format!("无法打开链接（{}）：{err}", done.label),
                    );
                }
            }
        }
    }

    /// 改动列表某一行的对比入口：新增/未版本控制文件用本地内容合成差异，其余走 svn diff。
    fn start_workcopy_diff(&mut self, row: usize) {
        let Some(entry) = self.changes.items().get(row).cloned() else {
            return;
        };
        let is_new = matches!(
            entry.status,
            svnwb_core::status::ItemStatus::Unversioned
                | svnwb_core::status::ItemStatus::Ignored
                | svnwb_core::status::ItemStatus::Added
        );
        if is_new {
            self.open_new_file_diff(&entry.path);
            return;
        }
        if self.busy_block() {
            return;
        }
        let Some(wc) = self.current_wc() else {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        };
        let path = entry.path.clone();
        let left_label = diff_revision_label(&entry.revision);
        let _ = self.start_op(
            SvnOp::Diff {
                wc,
                path: Some(path.clone()),
            },
            PendingKind::Diff {
                title: path,
                left_label,
                right_label: DIFF_WORKSPACE_LABEL.to_owned(),
            },
        );
    }

    fn start_log(&mut self, target: LogRequestTarget, label: String, limit: u32) {
        if self.busy_block() {
            return;
        }
        self.log_ctx_path = None;
        let source = match &target {
            LogRequestTarget::Url(url) => svnwb_svn::LogSource::Url(url.clone()),
            LogRequestTarget::WorkCopy(wc) => svnwb_svn::LogSource::WorkCopy(wc.clone()),
        };
        let _ = self.start_op(
            SvnOp::Log { source, limit },
            PendingKind::Log {
                target,
                label,
                limit,
            },
        );
    }

    fn open_log_for_wc(&mut self) {
        let limit = self.parse_log_limit();
        if let Some(wc) = self.current_wc()
            && wc.is_dir()
        {
            let label = LogRequestTarget::WorkCopy(wc.clone()).label();
            self.start_log(LogRequestTarget::WorkCopy(wc), label, limit);
        } else if !self.svn_url.trim().is_empty() {
            let url = self.svn_url.trim().trim_end_matches('/').to_owned();
            let label = short_url(&url);
            self.start_log(LogRequestTarget::Url(url), label, limit);
        } else {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径或 SVN 地址");
        }
    }

    fn open_log_for_url(&mut self, url: String) {
        if self.browser_collection_roots.contains(&url) {
            self.notify(NoticeKind::Warn, "仓库集合根不是具体仓库，不能查看提交记录");
            return;
        }
        let limit = self.parse_log_limit();
        let label = short_url(&url);
        self.start_log(LogRequestTarget::Url(url), label, limit);
    }

    fn view_log_for_path(&mut self, path: Option<&str>) {
        if let Some(path) = path
            && let Some(entry) = self.changes.items().iter().find(|item| item.path == path)
            && !matches!(
                entry.status,
                svnwb_core::status::ItemStatus::Unversioned
                    | svnwb_core::status::ItemStatus::Ignored
                    | svnwb_core::status::ItemStatus::Added
            )
            && !self.svn_url.trim().is_empty()
        {
            let url = join_url(self.svn_url.trim(), path);
            self.open_log_for_url(url);
            return;
        }
        self.open_log_for_wc();
    }

    fn start_log_whole_diff(&mut self, log: &LogViewState, entry_idx: usize) {
        let Some(entry) = log.entries.get(entry_idx) else {
            return;
        };
        let rev = entry.revision.clone();
        let prev = rev
            .parse::<u64>()
            .map(|n| n.saturating_sub(1).to_string())
            .unwrap_or_else(|_| "0".into());
        let title = format!("r{rev} 相比上一版本 r{prev}");
        let (left_label, right_label) = log_diff_revision_labels(&rev);
        let target = match &log.target {
            LogRequestTarget::Url(url) => LogDiffTarget::Whole {
                url: Some(url.clone()),
                wc: None,
            },
            LogRequestTarget::WorkCopy(wc) => LogDiffTarget::Whole {
                url: None,
                wc: Some(wc.clone()),
            },
        };
        if self.busy_block() {
            return;
        }
        let _ = self.start_op(
            SvnOp::LogDiff { rev, target },
            PendingKind::LogDiff {
                title: title.clone(),
                left_label,
                right_label,
            },
        );
    }

    fn start_log_file_diff(&mut self, file_url: String, rev: String, title: String) {
        if self.busy_block() {
            return;
        }
        let (left_label, right_label) = log_diff_revision_labels(&rev);
        let _ = self.start_op(
            SvnOp::LogDiff {
                rev,
                target: LogDiffTarget::File(file_url),
            },
            PendingKind::LogDiff {
                title,
                left_label,
                right_label,
            },
        );
    }

    fn compare_log_selected(&mut self, log: &LogViewState, file_clicked: bool) {
        let Some(entry_idx) = log.selected else {
            self.notify(NoticeKind::Warn, "请先选中要对比的版本");
            return;
        };
        if file_clicked
            && let Some(path_idx) = log.selected_path
            && let Some(entry) = log.entries.get(entry_idx)
            && let Some(path) = entry.paths.get(path_idx)
        {
            let file_url = repo_path_to_url(&log.root, &path.path);
            if file_url.is_empty() {
                self.notify(NoticeKind::Info, "未能取得仓库根地址，降级为整版本对比");
                self.start_log_whole_diff(log, entry_idx);
                return;
            }
            let prev = entry
                .revision
                .parse::<u64>()
                .map(|n| n.saturating_sub(1).to_string())
                .unwrap_or_else(|_| "0".into());
            let title = format!(
                "r{} 相比上一版本 r{prev} · {}",
                entry.revision,
                path.path.trim_start_matches('/')
            );
            self.start_log_file_diff(file_url, entry.revision.clone(), title);
            return;
        }
        // 整版本对比。
        self.start_log_whole_diff(log, entry_idx);
    }

    /// 选定主题后先挂起，在下一帧开头应用：避免在菜单项事件尚未收尾时 `set_theme`
    /// 触发重入，导致下拉菜单关不掉。
    fn queue_theme_action(&mut self, ui: &mut Ui<'_>, action: ThemeAction) {
        self.pending_theme = Some(action);
        ui.request_repaint();
    }

    fn commit_theme_action(&mut self, ui: &mut Ui<'_>, action: ThemeAction) {
        match action {
            ThemeAction::Select(name) => {
                if !self.registry.contains(&name) {
                    return;
                }
                self.theme_name = name.clone();
                ui.set_theme(cpui_theme(&self.current_palette()));
                self.status_text =
                    format!("已切换主题为“{name}” · 输入、选区、勾选与滚动位置保持不变");
                self.append_log(LogKind::Info, format!("切换主题: {name}"));
            }
            ThemeAction::ReloadCustom => {
                self.registry = ThemeRegistry::load();
                if !self.registry.contains(&self.theme_name) {
                    self.theme_name = THEME_DEFAULT.to_owned();
                }
                ui.set_theme(cpui_theme(&self.current_palette()));
                let count = self.registry.custom().len();
                let errors = self.registry.errors().to_vec();
                if errors.is_empty() {
                    self.status_text = format!("已重新加载自定义主题：共 {count} 套");
                } else {
                    for err in &errors {
                        self.append_log(LogKind::Warn, format!("自定义主题加载失败: {err}"));
                    }
                    self.toast = Some((
                        format!("自定义主题 {count} 套可用，{} 个文件加载失败", errors.len()),
                        NoticeKind::Warn,
                    ));
                    self.status_text = format!("自定义主题已重新加载（{count} 套可用）");
                }
                self.append_log(LogKind::Info, format!("重新加载自定义主题：{count} 套可用"));
            }
        }
        self.persist_theme();
        ui.request_repaint();
    }

    fn handle_file_dialogs(&mut self, ui: &mut Ui<'_>) {
        match ui.file_dialog_outcome("wc_folder") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let Some(path) = paths.first() {
                    self.wc_path = path.display().to_string();
                    if let Some(state) = &mut self.workspace_dialog {
                        state.wc = self.wc_path.clone();
                    } else if self.preview_data {
                        self.status_text =
                            "已选择工作副本目录（预览模式；真实模式会自动反查地址）".into();
                        self.append_log(LogKind::Info, format!("选择目录: {}", path.display()));
                    } else {
                        self.wc_ok_path = None;
                        self.wc_probe_error = None;
                        self.clear_workspace_changes();
                        self.append_log(LogKind::Info, format!("选择目录: {}", path.display()));
                        self.start_probe(ProbeOrigin::WcPicked);
                    }
                    ui.request_repaint();
                }
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.notify(
                    NoticeKind::Warn,
                    "系统没有可用的目录选择对话框（需要 xdg-desktop-portal / zenity / kdialog）；可直接手动输入路径",
                );
                ui.request_repaint();
            }
            _ => {}
        }
        match ui.file_dialog_outcome("export_parent") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let (Some(parent), Some(url)) = (paths.first(), self.export_url.take()) {
                    let dst = parent.join(self.export_name.trim());
                    if dst.exists() {
                        self.confirm = Some(ConfirmDialog {
                            action: ConfirmAction::Export {
                                url,
                                dst: dst.clone(),
                                force: true,
                            },
                            title: "目标已存在".into(),
                            body: format!(
                                "目标已存在：{}\n\n确认后使用 --force 导出，仅覆盖同名文件，目标里的其他文件保留。",
                                dst.display()
                            ),
                            ok_text: "覆盖导出".into(),
                            danger: true,
                        });
                    } else {
                        self.start_export(url, dst, false);
                    }
                }
                ui.request_repaint();
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.export_url = None;
                self.notify(
                    NoticeKind::Warn,
                    "系统没有可用的文件夹选择对话框，无法选择导出位置",
                );
                ui.request_repaint();
            }
            Some(FileDialogOutcome::Cancelled) => {
                self.export_url = None;
            }
            _ => {}
        }
        match ui.file_dialog_outcome("checkout_folder") {
            Some(FileDialogOutcome::Chosen(paths)) => {
                if let (Some(path), Some(state)) = (paths.first(), self.checkout.as_mut()) {
                    state.dst = path.display().to_string();
                    ui.request_repaint();
                }
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.notify(
                    NoticeKind::Warn,
                    "系统没有可用的目录选择对话框（需要 xdg-desktop-portal / zenity / kdialog）；可直接手动输入路径",
                );
                ui.request_repaint();
            }
            _ => {}
        }
    }

    fn draw_top_bar(&mut self, ui: &mut Ui<'_>, palette: &Palette) -> Option<ThemeAction> {
        let theme = ui.theme();
        let mut action = None;
        let mut toggle_trust = false;
        let mut more_action: Option<&'static str> = None;
        let mut update_clicked = false;
        let update_action = match &self.update_check {
            UpdateCheckState::Newer(info) => {
                let tag = &info.tag_name;
                let (tooltip, local) = match &self.update_download {
                    UpdateDownloadState::Downloading { version, bytes, .. } if version == tag => {
                        let progress = if *bytes > 0 {
                            format!("（已下载 {}）", human_bytes(*bytes))
                        } else {
                            String::new()
                        };
                        (
                            format!("有可用的新版本：{tag}，正在后台下载安装包{progress}…"),
                            None,
                        )
                    }
                    UpdateDownloadState::Ready { version, path } if version == tag => {
                        let name = path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("安装包");
                        (
                            format!("有可用的新版本：{tag}，安装包已下载：{name}（点击打开）"),
                            Some(path.clone()),
                        )
                    }
                    UpdateDownloadState::Failed { version, error } if version == tag => (
                        format!(
                            "有可用的新版本：{tag}，自动下载安装包失败：{error}（点击打开下载页）"
                        ),
                        None,
                    ),
                    _ => (format!("有可用的新版本：{tag}（点击打开下载页）"), None),
                };
                Some((info.html_url.clone(), tooltip, local))
            }
            _ => None,
        };
        let maximized = ui.window_maximized();
        ui.row()
            .w_fill()
            .h(48.0)
            .px(theme.spacing + 4.0)
            .gap(theme.spacing - 2.0)
            .items_center()
            .bg(color(palette.frame_bg))
            .drag_window()
            .children(|ui| {
                // 品牌标识：圆角小块 + 分支图标
                let p_brand = palette.clone();
                ui.canvas(26.0, 26.0).paint(move |p| {
                    p.rounded(
                        Rect::new(0.0, 0.0, 26.0, 26.0),
                        7.0,
                        color(p_brand.accent_fill),
                    );
                    p.icon(
                        IconName::Worktree,
                        Rect::new(5.5, 5.5, 15.0, 15.0),
                        color(p_brand.on_accent),
                    );
                });
                ui.text(WINDOW_TITLE)
                    .font_bold()
                    .text_size(16.0)
                    .text_color(color(palette.text));
                ui.spacer();

                // 当前仓库/工作副本摘要 pill：限制最大宽度，超长自动省略，悬停查看完整内容。
                let summary = if !self.svn_url.trim().is_empty() {
                    short_url(&self.svn_url)
                } else if !self.wc_path.trim().is_empty() {
                    PathBuf::from(self.wc_path.trim())
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| self.wc_path.clone())
                } else {
                    String::new()
                };
                if !summary.is_empty() {
                    let pill_palette = palette.clone();
                    let full_summary = summary.clone();
                    let (_, pill_response) = ui
                        .row()
                        .max_w(230.0)
                        .h(theme.control_height_sm)
                        .px(theme.spacing + 2.0)
                        .gap(theme.spacing - 2.0)
                        .items_center()
                        .bg(color(palette.head_bg))
                        .rounded(7.0)
                        .children_with_response(|ui| {
                            ui.icon(IconName::FolderOpen)
                                .size(13.0)
                                .text_color(color(pill_palette.muted));
                            ui.text(summary.as_str())
                                .text_size(13.5)
                                .text_color(color(pill_palette.muted))
                                .truncate();
                        });
                    ui.tooltip(&pill_response, full_summary);
                }

                if ui
                    .button("命令面板")
                    .icon(IconName::Search)
                    .ghost()
                    .icon_only()
                    .tooltip("命令面板 (Ctrl+K)")
                    .clicked()
                {
                    self.open_command_palette();
                }

                let more_btn = ui
                    .button("更多操作")
                    .icon(IconName::More)
                    .ghost()
                    .icon_only()
                    .tooltip("更多操作")
                    .response();
                let trust = self.trust_cert;
                let _ = ui
                    .dropdown_menu(&more_btn)
                    .align(Align::End)
                    .children(|ui| {
                        if ui.menu_item("刷新").icon(IconName::Refresh).clicked() {
                            more_action = Some("refresh");
                        }
                        ui.submenu("主题")
                            .icon(theme_icon(palette.dark))
                            .children(|ui| {
                                let infos = self.registry.infos();
                                for info in infos {
                                    let label = if info.custom {
                                        format!("{}（自定义）", info.name)
                                    } else {
                                        info.name.clone()
                                    };
                                    let item =
                                        ui.menu_item(label).icon(if self.theme_name == info.name {
                                            IconName::Check
                                        } else {
                                            theme_icon(info.dark)
                                        });
                                    if item.clicked() {
                                        action = Some(ThemeAction::Select(info.name.clone()));
                                    }
                                }
                                ui.menu_separator();
                                if ui
                                    .menu_item("重新加载自定义主题")
                                    .icon(IconName::RotateCcw)
                                    .clicked()
                                {
                                    action = Some(ThemeAction::ReloadCustom);
                                }
                                let errors = self.registry.errors().len();
                                if errors > 0 {
                                    ui.menu_item(format!("{errors} 个自定义主题加载失败"))
                                        .disabled(true);
                                }
                                ui.menu_item(format!(
                                    "自定义主题目录：{}",
                                    svnwb_core::paths::themes_dir().display()
                                ))
                                .disabled(true);
                            });
                        if ui.menu_item("账号管理…").icon(IconName::User).clicked() {
                            more_action = Some("credentials");
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item("更新到版本…")
                            .icon(IconName::DownloadLine)
                            .clicked()
                        {
                            more_action = Some("update_rev");
                        }
                        if ui
                            .menu_item("切换 / 重定位…")
                            .icon(IconName::ArrowLeftRight)
                            .clicked()
                        {
                            more_action = Some("switch");
                        }
                        if ui
                            .menu_item("创建分支 / 标签…")
                            .icon(IconName::GitBranch)
                            .clicked()
                        {
                            more_action = Some("branch");
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item("工作副本与仓库设置…")
                            .icon(IconName::Wrench)
                            .clicked()
                        {
                            more_action = Some("workspace_settings");
                        }
                        if ui
                            .menu_item("清理工作副本…")
                            .icon(IconName::Eraser)
                            .clicked()
                        {
                            more_action = Some("cleanup");
                        }
                        if ui.menu_item("解决冲突…").icon(IconName::Check).clicked() {
                            more_action = Some("resolve");
                        }
                        ui.menu_separator();
                        let trust_label = if trust {
                            "已信任自签名证书（点击取消）"
                        } else {
                            "信任自签名证书"
                        };
                        if ui
                            .menu_item(trust_label)
                            .icon(if trust {
                                IconName::ShieldCheck
                            } else {
                                IconName::Shield
                            })
                            .clicked()
                        {
                            toggle_trust = true;
                        }
                        if ui
                            .menu_item(if self.log_expanded {
                                "收起终端"
                            } else {
                                "展开终端"
                            })
                            .icon(IconName::PanelBottom)
                            .clicked()
                        {
                            more_action = Some("toggle_log");
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item(format!(
                                "关于 {} v{}…",
                                WINDOW_TITLE,
                                env!("CARGO_PKG_VERSION")
                            ))
                            .icon(IconName::Info)
                            .clicked()
                        {
                            more_action = Some("about");
                        }
                    });

                // 发现新版本时在右上角显示带强调底色的「更新」按钮。
                if let Some((_, tooltip, _)) = &update_action
                    && ui
                        .button("更新")
                        .icon(IconName::DownloadLine)
                        .primary()
                        .small()
                        .tooltip(tooltip.clone())
                        .clicked()
                {
                    update_clicked = true;
                }

                // 业务操作与窗口按钮之间的分隔线。
                ui.row()
                    .w(1.0)
                    .h(20.0)
                    .mx(2.0)
                    .bg(color(palette.border))
                    .children(|_| {});

                // 自绘窗口按钮：主窗口无系统边框，按钮成组融入顶栏右侧。
                ui.row().gap(2.0).items_center().children(|ui| {
                    if ui
                        .button("最小化")
                        .icon(IconName::Minus)
                        .ghost()
                        .icon_only()
                        .tab_stop(false)
                        .tooltip("最小化")
                        .clicked()
                    {
                        ui.minimize_window();
                    }
                    let maximize_label = if maximized { "还原" } else { "最大化" };
                    let maximize_icon = if maximized {
                        IconName::WindowRestore
                    } else {
                        IconName::WindowMaximize
                    };
                    if ui
                        .button(maximize_label)
                        .icon(maximize_icon)
                        .ghost()
                        .icon_only()
                        .tab_stop(false)
                        .maximize_button()
                        .tooltip(maximize_label)
                        .clicked()
                    {
                        ui.set_window_maximized(!maximized);
                    }
                    if ui
                        .button("关闭")
                        .icon(IconName::Close)
                        .ghost()
                        .icon_only()
                        .tab_stop(false)
                        .tooltip("关闭")
                        .clicked()
                    {
                        ui.request_close();
                    }
                });
            });
        if update_clicked && let Some((url, _, local)) = update_action {
            if let Some(path) = local {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("安装包")
                    .to_owned();
                self.request_update_installer(path, format!("更新安装包 {name}"));
            } else {
                self.launch_external_url(url, "新版本发布页面".to_owned());
            }
        }
        if toggle_trust {
            self.trust_cert = !self.trust_cert;
            self.hub.set_trust_server_cert(self.trust_cert);
            self.persist_trust();
        }
        match more_action {
            Some("refresh") => {
                if self.browser_open && !self.browser_url.trim().is_empty() {
                    let url = self.browser_url.clone();
                    self.browser_refresh_url(&url);
                } else {
                    self.on_refresh_clicked();
                }
            }
            Some("credentials") => self.open_credentials(),
            Some("update_rev") => self.open_update_to_revision_dialog(None),
            Some("switch") => self.open_wc_change_dialog(),
            Some("branch") => self.open_branch_tag_dialog(),
            Some("cleanup") => self.open_cleanup_dialog(),
            Some("resolve") => self.open_resolve_dialog(),
            Some("toggle_log") => self.toggle_log_panel_manual(),
            Some("workspace_settings") => self.open_workspace_dialog(),
            Some("about") => self.open_about_dialog(),
            _ => {}
        }
        action
    }

    /// 侧栏自绘项（图标 + 文字 + 可选计数）；折叠为图标栏时居中放大图标并显示悬停提示。
    fn sidebar_item(
        ui: &mut Ui<'_>,
        palette: &Palette,
        icon: IconName,
        label: &str,
        badge: Option<usize>,
        active: bool,
        collapsed: bool,
    ) -> bool {
        let row_height = if collapsed {
            ui.theme().row_height.max(40.0)
        } else {
            ui.theme().row_height
        };
        let palette = palette.clone();
        let label = label.to_owned();
        let paint_label = label.clone();
        let response = ui
            .canvas(Sizing::FILL, row_height)
            .aria_role(Role::Button)
            .aria_label(label.as_str())
            .paint(move |p| {
                let (w, h) = p.size();
                let hovered = p.response().hovered();
                if active || hovered {
                    let bg = if active {
                        if collapsed {
                            palette.accent_fill
                        } else {
                            palette.up_cur_bg
                        }
                    } else {
                        palette.hover_bg
                    };
                    p.rounded(Rect::new(0.0, 0.0, w, h), 7.0, color(bg));
                }
                if collapsed {
                    let icon_color = if active {
                        palette.on_accent
                    } else if hovered {
                        palette.text
                    } else {
                        palette.muted.mix(palette.text, 0.30)
                    };
                    let size = 22.0;
                    p.icon(
                        icon,
                        Rect::new((w - size) / 2.0, (h - size) / 2.0, size, size),
                        color(icon_color),
                    );
                    if badge.is_some_and(|count| count > 0) {
                        p.rounded(
                            Rect::new((w - 13.0).max(0.0), 6.0, 7.0, 7.0),
                            3.5,
                            color(if active {
                                palette.on_accent
                            } else {
                                palette.warning
                            }),
                        );
                    }
                    return;
                }
                let icon_color = if active {
                    palette.accent
                } else if hovered {
                    palette.text
                } else {
                    palette.muted.mix(palette.text, 0.30)
                };
                p.icon(
                    icon,
                    Rect::new(10.0, (h - 17.0) / 2.0, 17.0, 17.0),
                    color(icon_color),
                );
                let font = Font::ui(15.0).weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                });
                p.text(
                    font,
                    (36.0, (h - 20.0) / 2.0),
                    &paint_label,
                    color(palette.text),
                );
                if let Some(count) = badge {
                    let text = count.to_string();
                    let f = Font::ui(13.0);
                    let tw = p.measure(f, &text);
                    let bw = (tw + 14.0).max(22.0);
                    let bx = w - bw - 8.0;
                    p.rounded(
                        Rect::new(bx, (h - 20.0) / 2.0, bw, 20.0),
                        10.0,
                        color(palette.head_bg),
                    );
                    p.text(
                        f,
                        (bx + (bw - tw) / 2.0, (h - 17.0) / 2.0),
                        text,
                        color(palette.muted),
                    );
                }
            });
        if collapsed {
            ui.tooltip(&response, label.as_str());
        }
        response.clicked()
    }

    fn section_label(ui: &mut Ui<'_>, palette: &Palette, text: &str) {
        ui.text(text).text_size(13.0).text_color(color(palette.dim));
    }

    /// 绘制自绘旋转加载指示器（用于下拉选择器右侧，随加载阶段旋转）。
    fn paint_spinner(p: &mut Painter<'_>, center: (f32, f32), size: f32, phase: f32, color: Color) {
        const SPOKES: usize = 10;
        let head = ((phase * 1.6 * SPOKES as f32).floor() as usize) % SPOKES;
        for i in 0..SPOKES {
            let angle = i as f32 / SPOKES as f32 * std::f32::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            let at = |r: f32| (center.0 + r * cos, center.1 + r * sin);
            let age = (head + SPOKES - i) % SPOKES;
            let alpha = 1.0 - age as f32 / SPOKES as f32 * 0.85;
            p.line(
                at(size * 0.22),
                at(size * 0.45),
                size * 0.1,
                color.alpha(alpha),
            );
        }
    }

    /// 侧栏工作副本下拉选择器：主行显示别名（未设置时为文件夹名），小字附完整路径。
    #[allow(clippy::too_many_arguments)]
    fn sidebar_wc_selector(
        ui: &mut Ui<'_>,
        palette: &Palette,
        title: &str,
        path: &str,
        pinned: bool,
        loading: bool,
        loading_phase: f32,
        collapsed: bool,
    ) -> Response {
        let palette = palette.clone();
        let title = title.to_owned();
        let path = path.to_owned();
        let description = if path.is_empty() {
            "切换或选择工作副本".to_owned()
        } else {
            format!("切换工作副本 · {path}")
        };
        ui.canvas(Sizing::FILL, if collapsed { 44.0 } else { 58.0 })
            .aria_role(Role::Button)
            .aria_label(title.as_str())
            .aria_description(description)
            .paint(move |p| {
                let (w, h) = p.size();
                let hovered = p.response().hovered();
                let border = if loading {
                    palette.accent
                } else {
                    palette.border
                };
                let bg = if hovered {
                    palette.hover_bg
                } else {
                    palette.popup_bg
                };
                p.rounded(Rect::new(0.0, 0.0, w, h), 9.0, color(border));
                p.rounded(
                    Rect::new(1.0, 1.0, (w - 2.0).max(0.0), (h - 2.0).max(0.0)),
                    8.0,
                    color(bg),
                );
                if collapsed {
                    if loading {
                        Self::paint_spinner(
                            p,
                            (w / 2.0, h / 2.0),
                            20.0,
                            loading_phase,
                            color(palette.accent),
                        );
                    } else {
                        let size = 24.0;
                        p.icon(
                            IconName::FolderOpen,
                            Rect::new((w - size) / 2.0, (h - size) / 2.0, size, size),
                            color(if hovered {
                                palette.text
                            } else {
                                palette.accent
                            }),
                        );
                    }
                    if pinned {
                        p.icon(
                            IconName::Pin,
                            Rect::new((w - 13.0).max(0.0), 4.0, 10.0, 10.0),
                            color(palette.accent),
                        );
                    }
                    return;
                }
                p.icon(
                    IconName::FolderOpen,
                    Rect::new(10.0, (h - 22.0) / 2.0, 22.0, 22.0),
                    color(palette.accent),
                );
                let text_x = 42.0;
                let reserve_right = if pinned { 44.0 } else { 28.0 };
                let max_w = (w - text_x - reserve_right).max(0.0);
                let title_font = Font::ui(14.5).weight(FontWeight::MEDIUM);
                let title_text = fit_painted_text(p, title_font, &title, max_w);
                p.text(title_font, (text_x, 9.0), &title_text, color(palette.text));
                let path_font = Font::ui(11.5);
                let path_text = fit_painted_text(
                    p,
                    path_font,
                    if path.is_empty() {
                        "点击选择本地目录"
                    } else {
                        &path
                    },
                    max_w,
                );
                p.text(path_font, (text_x, 31.0), &path_text, color(palette.muted));
                if pinned {
                    p.icon(
                        IconName::Pin,
                        Rect::new((w - 42.0).max(0.0), 10.0, 12.0, 12.0),
                        color(palette.accent),
                    );
                }
                if loading {
                    Self::paint_spinner(
                        p,
                        ((w - 16.0).max(8.0), h / 2.0),
                        18.0,
                        loading_phase,
                        color(palette.accent),
                    );
                } else {
                    p.icon(
                        IconName::ChevronDown,
                        Rect::new((w - 23.0).max(0.0), (h - 14.0) / 2.0, 14.0, 14.0),
                        color(palette.muted),
                    );
                }
            })
    }

    fn draw_sidebar(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let spacing = ui.theme().spacing;
        let wc_name = if self.wc_path.trim().is_empty() {
            "尚未设置工作副本".to_owned()
        } else {
            let current = normalize_wc_path(&self.wc_path);
            self.wc_entries
                .iter()
                .find(|entry| entry.path == current)
                .map(WcEntry::display_name)
                .unwrap_or_else(|| wc_display_name_from_path(self.wc_path.trim()))
        };
        let change_count = self.changes.len();
        let browser_open = self.browser_open;
        let mut open_log = false;
        let mut toggle_trust = false;
        let mut open_settings = false;
        let mut pick_wc_folder = false;
        let mut switch_wc: Option<String> = None;
        let mut edit_alias: Option<String> = None;
        let mut toggle_pin: Option<(String, bool)> = None;
        let mut remove_wc: Option<String> = None;
        let mut clear_recent_wc = false;
        let wc_entries = self.wc_entries.clone();
        let current_wc = normalize_wc_path(&self.wc_path);
        let current_entry = wc_entries
            .iter()
            .find(|entry| entry.path == current_wc)
            .cloned();
        let selector_name = current_entry
            .as_ref()
            .map(WcEntry::display_name)
            .unwrap_or_else(|| wc_name.clone());
        let selector_path = current_entry
            .as_ref()
            .map(|entry| entry.path.clone())
            .unwrap_or_else(|| self.wc_path.trim().to_owned());
        let selector_pinned = current_entry.as_ref().is_some_and(|entry| entry.pinned);
        let wc_loading = self.wc_loading_notice.is_some();
        let loading_phase = self.started_at.elapsed().as_secs_f32();
        let mut toggle_sidebar = false;
        let collapse_t = ui.animate_with(
            "sidebar_collapse",
            if self.sidebar_collapsed { 1.0 } else { 0.0 },
            Motion::new(SIDEBAR_COLLAPSE_SECONDS).ease_in_out(),
        );
        let sidebar_width = SIDEBAR_EXPANDED_WIDTH
            + (SIDEBAR_COLLAPSED_WIDTH - SIDEBAR_EXPANDED_WIDTH) * collapse_t;
        self.sidebar_rendered_width = sidebar_width;
        let collapsed = self.sidebar_collapsed;

        ui.column()
            .w(sidebar_width)
            .h_fill()
            .overflow_hidden()
            .bg(color(palette.card_bg))
            .border(1.0, color(palette.border))
            .rounded(12.0)
            .p(spacing + 2.0)
            .gap(3.0)
            .children(|ui| {
                // 左上角唯一入口：展示当前工作副本，并在下拉菜单中快速切换、选择新目录或打开设置。
                let selector_resp = Self::sidebar_wc_selector(
                    ui,
                    palette,
                    selector_name.as_str(),
                    selector_path.as_str(),
                    selector_pinned,
                    wc_loading,
                    loading_phase,
                    collapsed,
                );
                if collapsed {
                    let tip = if selector_path.is_empty() {
                        selector_name.clone()
                    } else {
                        format!("{selector_name} · {selector_path}")
                    };
                    ui.tooltip(&selector_resp, tip);
                }
                let _ = ui.dropdown_menu(&selector_resp).w(272.0).children(|ui| {
                    if wc_entries.is_empty() {
                        ui.menu_item("（暂无工作副本记录）").disabled(true);
                    } else {
                        ui.menu_label("切换工作副本");
                        for entry in &wc_entries {
                            let is_current = entry.path == current_wc;
                            let item = ui
                                .menu_item(entry.display_name())
                                .icon(if is_current {
                                    IconName::Check
                                } else if entry.pinned {
                                    IconName::Pin
                                } else {
                                    IconName::FolderOpen
                                })
                                .description(entry.path.as_str());
                            if item.clicked() {
                                switch_wc = Some(entry.path.clone());
                            }
                        }
                    }
                    ui.menu_separator();
                    if ui
                        .menu_item("选择其他本地目录…")
                        .icon(IconName::FolderOpen)
                        .clicked()
                    {
                        pick_wc_folder = true;
                    }
                    if ui
                        .menu_item("工作副本与仓库设置…")
                        .icon(IconName::Wrench)
                        .clicked()
                    {
                        open_settings = true;
                    }
                    if !wc_entries.is_empty() {
                        ui.menu_separator();
                        ui.submenu("管理工作副本")
                            .icon(IconName::Edit)
                            .children(|ui| {
                                for entry in &wc_entries {
                                    let path = entry.path.clone();
                                    let pinned = entry.pinned;
                                    ui.submenu(format!("管理「{}」", entry.display_name()))
                                        .icon(if pinned {
                                            IconName::Pin
                                        } else {
                                            IconName::FolderOpen
                                        })
                                        .description(entry.path.as_str())
                                        .children(|ui| {
                                            if ui
                                                .menu_item("修改别名")
                                                .icon(IconName::Edit)
                                                .clicked()
                                            {
                                                edit_alias = Some(path.clone());
                                            }
                                            let pin_label =
                                                if pinned { "取消置顶" } else { "置顶" };
                                            if ui.menu_item(pin_label).icon(IconName::Pin).clicked()
                                            {
                                                toggle_pin = Some((path.clone(), !pinned));
                                            }
                                            ui.menu_separator();
                                            if ui
                                                .menu_item("移除")
                                                .icon(IconName::Trash)
                                                .danger()
                                                .clicked()
                                            {
                                                remove_wc = Some(path.clone());
                                            }
                                        });
                                }
                            });
                        if ui
                            .menu_item("清除最近记录")
                            .icon(IconName::Eraser)
                            .clicked()
                        {
                            clear_recent_wc = true;
                        }
                    }
                });
                let _ = ui.context_menu(&selector_resp).children(|ui| {
                    if let Some(entry) = current_entry.as_ref() {
                        if ui.menu_item("修改别名").icon(IconName::Edit).clicked() {
                            edit_alias = Some(entry.path.clone());
                        }
                        let pin_label = if entry.pinned {
                            "取消置顶"
                        } else {
                            "置顶"
                        };
                        if ui.menu_item(pin_label).icon(IconName::Pin).clicked() {
                            toggle_pin = Some((entry.path.clone(), !entry.pinned));
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item("移除")
                            .icon(IconName::Trash)
                            .danger()
                            .clicked()
                        {
                            remove_wc = Some(entry.path.clone());
                        }
                        ui.menu_separator();
                    }
                    if ui
                        .menu_item("选择其他本地目录…")
                        .icon(IconName::FolderOpen)
                        .clicked()
                    {
                        pick_wc_folder = true;
                    }
                    if ui
                        .menu_item("工作副本与仓库设置…")
                        .icon(IconName::Wrench)
                        .clicked()
                    {
                        open_settings = true;
                    }
                });
                ui.container(Style::column().h(4.0)).children(|_| {});
                ui.separator();
                if !collapsed {
                    Self::section_label(ui, palette, "导航");
                }
                if Self::sidebar_item(
                    ui,
                    palette,
                    IconName::Files,
                    "工作副本",
                    Some(change_count),
                    !browser_open,
                    collapsed,
                ) {
                    self.browser_open = false;
                }
                if Self::sidebar_item(
                    ui,
                    palette,
                    IconName::FolderOpen,
                    "仓库浏览",
                    None,
                    browser_open,
                    collapsed,
                ) {
                    self.open_browser();
                }
                if Self::sidebar_item(
                    ui,
                    palette,
                    IconName::History,
                    "显示日志",
                    None,
                    false,
                    collapsed,
                ) {
                    open_log = true;
                }
                ui.container(Style::column().h(4.0)).children(|_| {});
                if !collapsed {
                    Self::section_label(ui, palette, "快速操作");
                }
                if Self::sidebar_item(ui, palette, IconName::Sync, "更新", None, false, collapsed)
                {
                    self.on_update_clicked();
                }
                if Self::sidebar_item(
                    ui,
                    palette,
                    IconName::FilePlus,
                    "添加",
                    None,
                    false,
                    collapsed,
                ) {
                    self.on_add_clicked();
                }
                if Self::sidebar_item(
                    ui,
                    palette,
                    IconName::Rollback,
                    "还原",
                    None,
                    false,
                    collapsed,
                ) {
                    self.on_revert_clicked();
                }
                if Self::sidebar_item(ui, palette, IconName::Trash, "删除", None, false, collapsed)
                {
                    self.on_delete_clicked();
                }
                if Self::sidebar_item(ui, palette, IconName::Lock, "锁定", None, false, collapsed)
                {
                    self.open_lock_dialog(LockDialogAction::Lock);
                }
                if Self::sidebar_item(
                    ui,
                    palette,
                    IconName::Unlock,
                    "解锁",
                    None,
                    false,
                    collapsed,
                ) {
                    self.open_lock_dialog(LockDialogAction::Unlock);
                }
                ui.spacer();
                ui.separator();
                if collapsed {
                    if Self::sidebar_item(
                        ui,
                        palette,
                        IconName::ShieldCheck,
                        "信任自签名证书",
                        None,
                        self.trust_cert,
                        true,
                    ) {
                        self.trust_cert = !self.trust_cert;
                        toggle_trust = true;
                    }
                } else {
                    if ui
                        .checkbox(&mut self.trust_cert, "信任自签名证书")
                        .changed()
                    {
                        toggle_trust = true;
                    }
                    ui.text("极简主题 · 简洁工作台")
                        .text_size(12.0)
                        .text_color(color(palette.dim));
                }
                if Self::sidebar_item(
                    ui,
                    palette,
                    if collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronLeft
                    },
                    if collapsed {
                        "展开侧栏"
                    } else {
                        "折叠侧栏"
                    },
                    None,
                    false,
                    collapsed,
                ) {
                    toggle_sidebar = true;
                }
            });
        if toggle_sidebar {
            let collapsed = !self.sidebar_collapsed;
            self.sidebar_collapsed = collapsed;
            if let Some(config) = &mut self.config
                && let Err(err) = config.set_sidebar_collapsed(collapsed)
            {
                self.append_log(LogKind::Warn, format!("保存侧栏折叠状态失败: {err}"));
            }
            ui.request_repaint();
        }
        if toggle_trust {
            self.hub.set_trust_server_cert(self.trust_cert);
            self.persist_trust();
        }
        if let Some(path) = edit_alias {
            self.open_alias_dialog(&path);
        }
        if let Some((path, pinned)) = toggle_pin {
            self.set_wc_pinned(&path, pinned);
        }
        if let Some(path) = remove_wc {
            self.remove_wc_entry(&path);
        }
        if clear_recent_wc {
            self.clear_recent_wc_history();
        }
        if let Some(path) = switch_wc {
            self.switch_working_copy_to_recent(path);
        }
        if open_log {
            if self.preview_data {
                self.notify(NoticeKind::Info, "阶段 1 预览：提交历史窗口");
            } else {
                self.open_log_for_wc();
            }
        }
        if pick_wc_folder {
            ui.show_file_dialog(
                "wc_folder",
                FileDialog::open_folder().title("选择工作副本目录"),
            );
            ui.request_repaint();
        }
        if open_settings {
            self.open_workspace_dialog();
        }
    }

    fn draw_list_header(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let theme = ui.theme();
        let checked = self.changes.checked_count();
        let total = self.changes.len();
        ui.row()
            .w_fill()
            .h(theme.row_height - 4.0)
            .px(theme.spacing - 2.0)
            .gap(0.0)
            .items_center()
            .children(|ui| {
                ui.text("勾选")
                    .w(change_list::STATUS_X)
                    .text_size(13.5)
                    .text_color(color(palette.dim));
                ui.text("状态 · 修订")
                    .w(change_list::STATUS_WIDTH + change_list::REV_WIDTH)
                    .text_size(13.5)
                    .text_color(color(palette.dim));
                ui.text(format!("路径 · 已勾选 {checked} / {total}"))
                    .text_size(13.5)
                    .text_color(color(palette.dim));
            });
    }

    fn draw_log_panel(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        self.draw_terminal_panel(ui, palette, false);
    }

    fn draw_terminal_maximized(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        self.draw_terminal_panel(ui, palette, true);
    }

    /// 底部可呼出的终端面板；`maximized` 时占满右侧工作区。
    fn draw_terminal_panel(&mut self, ui: &mut Ui<'_>, palette: &Palette, maximized: bool) {
        let theme = ui.theme();
        // 输出区左右内边距、边框与滚动条占用的宽度余量；用外层已知宽度预先折行，
        // 避免滚动容器内首帧拿不到已测量宽度而把面板撑宽。
        let terminal_wrap_width = (ui.available_width() - 32.0).max(1.0);
        let expanded = self.log_expanded;
        let is_maximized = maximized && expanded;
        if !expanded {
            self.terminal_input_focused = false;
        }
        let line_count = self.log_lines.len();
        let dot_rgb = if self.hub.is_busy() || self.pending.is_some() {
            palette.log.warn
        } else if self.preview_data {
            palette.muted
        } else {
            palette.log.ok
        };
        let work_dir = self
            .current_wc()
            .map(|wc| format!("工作目录：{}", wc.display()))
            .unwrap_or_else(|| "未设置工作副本".to_owned());
        let mut toggle_clicked = false;
        let mut clear_clicked = false;
        let mut maximize_clicked = false;
        let mut scroll_bottom_clicked = false;
        let mut system_terminal_clicked = false;
        let mut submit_clicked = false;
        let mut history_step = 0_i8;
        let focus_request = self.terminal_focus_requested;
        if focus_request && expanded {
            self.terminal_focus_requested = false;
        }

        let palette_snapshot = palette.clone();
        let mut completion_cycle = self.terminal_completion_cycle.clone();
        let mut completion_dismissed = self.terminal_completion_dismissed;
        let mut completion_last_input = self.terminal_completion_last_input.clone();
        let mut terminal_selection = std::mem::take(&mut self.terminal_selection);
        let mut terminal_line_hits: Vec<TerminalLineHit> = Vec::new();
        let mut terminal_scroll: Option<Response> = None;
        let lines = &self.log_lines;
        let input_value = &mut self.terminal_input;
        let input_focused = &mut self.terminal_input_focused;
        let container = if is_maximized {
            ui.column().fill()
        } else {
            ui.column().w_fill()
        };
        container
            .gap(if is_maximized { theme.spacing } else { 4.0 })
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(theme.row_height - 4.0)
                    .gap(theme.spacing - 2.0)
                    .items_center()
                    .children(|ui| {
                        ui.canvas(8.0, 8.0).paint(move |p| {
                            p.rounded(Rect::new(0.0, 0.0, 8.0, 8.0), 4.0, color(dot_rgb));
                        });
                        let arrow = if expanded { "▾" } else { "▸" };
                        if ui
                            .button(format!("{arrow} 终端 · {line_count} 行"))
                            .ghost()
                            .small()
                            .clicked()
                        {
                            toggle_clicked = true;
                        }
                        if expanded {
                            ui.text(work_dir.as_str())
                                .mono()
                                .text_size(12.5)
                                .text_color(color(palette_snapshot.muted))
                                .truncate();
                        } else {
                            ui.text("按 Ctrl+` 呼出/收起，直接执行 svn 子命令")
                                .text_size(13.0)
                                .text_color(color(palette_snapshot.dim))
                                .truncate();
                        }
                        ui.spacer();
                        if expanded {
                            let (max_label, max_icon, max_tip) = if is_maximized {
                                ("还原终端", IconName::WindowRestore, "还原终端到工作区底部")
                            } else {
                                (
                                    "放大终端",
                                    IconName::WindowMaximize,
                                    "放大终端，占满右侧工作区",
                                )
                            };
                            if ui
                                .button(max_label)
                                .icon(max_icon)
                                .ghost()
                                .icon_only()
                                .tooltip(max_tip)
                                .clicked()
                            {
                                maximize_clicked = true;
                            }
                            if ui
                                .button("滚动到底部")
                                .icon(IconName::ArrowDown)
                                .ghost()
                                .icon_only()
                                .tooltip("滚动到底部")
                                .clicked()
                            {
                                scroll_bottom_clicked = true;
                            }
                            if ui
                                .button("清空终端")
                                .icon(IconName::Eraser)
                                .ghost()
                                .icon_only()
                                .tooltip("清空终端输出")
                                .clicked()
                            {
                                clear_clicked = true;
                            }
                            if ui
                                .button("在系统终端打开当前工作副本")
                                .icon(IconName::Terminal)
                                .ghost()
                                .icon_only()
                                .tooltip("在系统终端打开当前工作副本")
                                .clicked()
                            {
                                system_terminal_clicked = true;
                            }
                        }
                    });

                if expanded {
                    let selection_bg = ui.theme().selection;
                    let scroll = if is_maximized {
                        ui.scroll().fill()
                    } else {
                        ui.scroll().w_fill().h(160.0)
                    };
                    let output_palette = palette_snapshot.clone();
                    let ((), scroll_response) = scroll
                        .bg(color(palette_snapshot.frame_bg))
                        .border(1.0, color(palette_snapshot.border))
                        .rounded(8.0)
                        .p(8.0)
                        .gap(2.0)
                        .stick_to_end()
                        .children_with_response(|ui| {
                            if lines.is_empty() {
                                ui.text("（暂无终端输出）")
                                    .mono()
                                    .text_size(13.0)
                                    .text_color(color(output_palette.muted));
                            } else {
                                let wrapped: Vec<Vec<Range<usize>>> = {
                                    let fonts = ui.font_system();
                                    lines
                                        .iter()
                                        .map(|line| {
                                            terminal_wrapped_ranges(
                                                &line.text,
                                                terminal_wrap_width,
                                                fonts,
                                            )
                                        })
                                        .collect()
                                };
                                for (row, line) in lines.iter().enumerate() {
                                    let c = log_color(line.kind, &output_palette);
                                    let selected =
                                        terminal_selection.range_for_line(row, &line.text);
                                    for range in wrapped[row].clone() {
                                        let snippet = &line.text[range.clone()];
                                        let snippet_selection =
                                            selected.as_ref().and_then(|selected| {
                                                let lo = selected.start.max(range.start);
                                                let hi = selected.end.min(range.end);
                                                (lo < hi).then_some(
                                                    (lo - range.start)..(hi - range.start),
                                                )
                                            });
                                        let response = draw_terminal_line(
                                            ui,
                                            snippet,
                                            c,
                                            snippet_selection,
                                            selection_bg,
                                        );
                                        terminal_line_hits.push(TerminalLineHit {
                                            row,
                                            start: range.start,
                                            end: range.end,
                                            response,
                                        });
                                    }
                                }
                            }
                        });
                    terminal_scroll = Some(scroll_response);

                    let input_palette = palette_snapshot.clone();
                    ui.row()
                        .w_fill()
                        .h(34.0)
                        .px(8.0)
                        .gap(6.0)
                        .items_center()
                        .bg(color(input_palette.card_bg))
                        .border(1.0, color(input_palette.border_strong))
                        .rounded(7.0)
                        .children(|ui| {
                            ui.text("svn")
                                .mono()
                                .text_size(13.5)
                                .text_color(color(input_palette.log.cmd));
                            let mut popup_ui = ui.local_mut(
                                "terminal_completion_popup",
                                TerminalCompletionPopupState::default,
                                std::mem::take,
                            );
                            // 补全浮层可见时先截获 Esc，只关闭浮层，不让输入框失焦。
                            if *input_focused
                                && popup_ui.panel_rect.is_some()
                                && ui.take_key(Key::Escape)
                            {
                                completion_dismissed = true;
                                ui.request_repaint();
                            }
                            let response = ui
                                .text_input(input_value)
                                .mono()
                                .small()
                                .unframed()
                                .w_fill()
                                .placeholder(
                                    "输入子命令，例如 status / info / update（Tab 补全，回车执行）",
                                )
                                .aria_label("SVN 命令输入")
                                .response();
                            if focus_request {
                                ui.focus(&response);
                            }
                            if focus_request || (response.focused() && ui.input().pressed) {
                                terminal_selection.clear();
                            }
                            *input_focused = response.focused();
                            let focused = response.focused();
                            if focused {
                                if ui.take_key(Key::Up) {
                                    history_step = -1;
                                }
                                if ui.take_key(Key::Down) {
                                    history_step = 1;
                                }
                            }
                            if response.submitted() {
                                submit_clicked = true;
                            }
                            if ui.button("执行").small().primary().clicked() {
                                submit_clicked = true;
                            }

                            let pointer_inside = ui.input().pointer.is_some_and(|(x, y)| {
                                popup_ui.panel_rect.is_some_and(|rect| rect.contains(x, y))
                            });
                            if ui.input().pressed {
                                popup_ui.pressed_inside = pointer_inside;
                            }

                            if completion_last_input.as_str() != input_value.as_str() {
                                if completion_cycle.as_ref().is_none_or(|cycle| {
                                    cycle.input.as_str() != input_value.as_str()
                                }) {
                                    completion_cycle = None;
                                }
                                completion_dismissed = false;
                                completion_last_input = input_value.clone();
                            }
                            let caret = ui
                                .text_selection(&response)
                                .map(|selection| selection.caret.min(input_value.len()))
                                .unwrap_or(input_value.len());
                            if completion_cycle.as_ref().is_some_and(|cycle| {
                                cycle.input.as_str() != input_value.as_str() || cycle.caret != caret
                            }) {
                                completion_cycle = None;
                            }

                            if history_step == 0 && !submit_clicked {
                                let cycle_valid = completion_cycle.clone();
                                let completed = terminal_completions(input_value, caret);
                                let display_candidates = if let Some(cycle) = &cycle_valid {
                                    cycle.candidates.clone()
                                } else {
                                    completed.candidates.clone()
                                };
                                let selected_index =
                                    cycle_valid.as_ref().map(|cycle| cycle.index).unwrap_or(0);
                                let mut popup_visible = (focused || popup_ui.pressed_inside)
                                    && !completion_dismissed
                                    && !display_candidates.is_empty();

                                if focused
                                    && !display_candidates.is_empty()
                                    && ui.take_key(Key::Tab)
                                {
                                    completion_dismissed = false;
                                    if let Some(cycle) = cycle_valid.as_ref() {
                                        let next_index = (cycle.index + 1) % cycle.candidates.len();
                                        let replace_range = cycle.range.clone();
                                        let (replacement, next_cycle) = complete_terminal_input(
                                            input_value.as_str(),
                                            replace_range.clone(),
                                            cycle.add_space,
                                            &cycle.candidates,
                                            next_index,
                                        );
                                        ui.replace_text(&response, replace_range, &replacement);
                                        completion_cycle = next_cycle;
                                    } else {
                                        let replace_range = completed.range.clone();
                                        let (replacement, next_cycle) = complete_terminal_input(
                                            input_value.as_str(),
                                            replace_range.clone(),
                                            completed.add_space,
                                            &completed.candidates,
                                            0,
                                        );
                                        ui.replace_text(&response, replace_range, &replacement);
                                        completion_cycle = next_cycle;
                                    }
                                    popup_visible = false;
                                    ui.request_repaint();
                                }

                                if popup_visible {
                                    let anchor = response.rect();
                                    let width = anchor.w.clamp(280.0, 520.0);
                                    let popup_palette = palette_snapshot.clone();
                                    let mut clicked = None;
                                    let ((), panel_resp) = ui
                                        .overlay(Place::Anchored {
                                            anchor,
                                            side: Side::Top,
                                            align: Align::Start,
                                        })
                                        .w(width)
                                        .bg(color(popup_palette.popup_bg))
                                        .border(1.0, color(popup_palette.border))
                                        .rounded(8.0)
                                        .shadow(16, 4, Color::hex(0x000000).alpha(0.22))
                                        .p(4.0)
                                        .gap(2.0)
                                        .children_with_response(|ui| {
                                            ui.menu_label(
                                                "命令补全 · Tab 接受 / 再按切换 · Esc 关闭",
                                            );
                                            ui.scroll().w_fill().max_h(220.0).gap(2.0).children(
                                                |ui| {
                                                    for (index, candidate) in
                                                        display_candidates.iter().enumerate()
                                                    {
                                                        let mut item = ui
                                                            .menu_item(candidate.insert.as_str())
                                                            .description(candidate.description);
                                                        if index == selected_index {
                                                            item = item.icon(IconName::Check);
                                                        }
                                                        if item.clicked() {
                                                            clicked = Some(index);
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                    if panel_resp.rect().w > 0.0 && panel_resp.rect().h > 0.0 {
                                        popup_ui.panel_rect = Some(panel_resp.rect());
                                    }
                                    if let Some(index) = clicked {
                                        let (replace_range, add_space, candidates) =
                                            if let Some(cycle) = cycle_valid.as_ref() {
                                                (
                                                    cycle.range.clone(),
                                                    cycle.add_space,
                                                    cycle.candidates.as_slice(),
                                                )
                                            } else {
                                                (
                                                    completed.range.clone(),
                                                    completed.add_space,
                                                    completed.candidates.as_slice(),
                                                )
                                            };
                                        let (replacement, next_cycle) = complete_terminal_input(
                                            input_value.as_str(),
                                            replace_range.clone(),
                                            add_space,
                                            candidates,
                                            index,
                                        );
                                        ui.replace_text(&response, replace_range, &replacement);
                                        completion_cycle = next_cycle;
                                        completion_dismissed = false;
                                        ui.focus(&response);
                                        ui.request_repaint();
                                    }
                                } else {
                                    popup_ui.panel_rect = None;
                                }
                            } else {
                                popup_ui.panel_rect = None;
                            }

                            if popup_ui.pressed_inside {
                                ui.focus(&response);
                            }
                            if ui.input().released {
                                popup_ui.pressed_inside = false;
                            }
                            ui.local_mut(
                                "terminal_completion_popup",
                                TerminalCompletionPopupState::default,
                                |stored| *stored = popup_ui,
                            );
                        });
                }
            });

        if expanded {
            handle_terminal_selection_input(
                ui,
                lines,
                &terminal_line_hits,
                &mut terminal_selection,
            );
            if scroll_bottom_clicked && let Some(scroll_response) = terminal_scroll {
                ui.scroll_to_end(&scroll_response);
                ui.request_repaint();
            }
        }
        self.terminal_selection = terminal_selection;

        self.terminal_completion_cycle = completion_cycle;
        self.terminal_completion_dismissed = completion_dismissed;
        self.terminal_completion_last_input = completion_last_input;

        if history_step < 0 {
            self.terminal_history_up();
            self.terminal_completion_cycle = None;
            self.terminal_completion_dismissed = false;
            ui.request_repaint();
        } else if history_step > 0 {
            self.terminal_history_down();
            self.terminal_completion_cycle = None;
            self.terminal_completion_dismissed = false;
            ui.request_repaint();
        }
        if toggle_clicked {
            self.toggle_log_panel_manual();
            ui.request_repaint();
        }
        if maximize_clicked {
            self.toggle_terminal_maximized();
            ui.request_repaint();
        }
        if clear_clicked {
            self.log_lines.clear();
            self.terminal_selection.clear();
            self.status_text = "已清空终端输出".into();
            ui.request_repaint();
        }
        if system_terminal_clicked {
            self.open_workspace_in_system_terminal();
            ui.request_repaint();
        }
        if submit_clicked {
            self.submit_terminal_command();
            ui.request_repaint();
        }
    }

    fn draw_commit_composer(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let theme = ui.theme();
        let spacing = theme.spacing;
        let gap = spacing + 2.0;
        let checked = self.changes.checked_count();
        let total = self.changes.len();
        // 与 CPUI 多行输入相同的行高推导：单行保持原控件高度，聚焦展开为 3 行。
        let input_font = theme.font_size;
        let metrics = ui.font_system().metrics(Font::ui(input_font));
        let line = (metrics.ascent + metrics.descent).ceil();
        let pad_y = ((theme.control_height - line) / 2.0).max(2.0);
        let line_advance = (input_font * 1.5).max(line).round();
        let single_line_height = line + 2.0 * pad_y;
        let expanded_height = line + 2.0 * line_advance + 2.0 * pad_y;
        let mut submit_requested = false;
        ui.column()
            .w_fill()
            .bg(color(palette.head_bg))
            .rounded(10.0)
            .p(spacing + 2.0)
            .gap(2.0)
            .children(|ui| {
                ui.text("提交说明")
                    .text_size(13.0)
                    .text_color(color(palette.muted));
                ui.row().w_fill().gap(gap).items_end().children(|ui| {
                    let mut history_ui = ui.local_mut(
                        "commit_history_dropdown",
                        CommitHistoryDropdownState::default,
                        std::mem::take,
                    );
                    let expand_target = if history_ui.input_focused || history_ui.pressed_inside {
                        1.0
                    } else {
                        0.0
                    };
                    let expand = ui.animate_with(
                        "commit_message_expand",
                        expand_target,
                        Motion::new(0.18).ease_out(),
                    );
                    let input_height =
                        single_line_height + (expanded_height - single_line_height) * expand;
                    let submit_shortcut = history_ui.input_focused
                        && ui.input().command
                        && !ui.input().shift
                        && ui.input().keys.contains(&Key::Enter);
                    if submit_shortcut {
                        ui.take_key(Key::Enter);
                    }
                    let input_resp = ui
                        .text_input(&mut self.commit_message)
                        .multiline(1)
                        .h(input_height)
                        .w_fill()
                        .aria_label("提交说明")
                        .placeholder("描述本次提交（必填）…")
                        .response();
                    history_ui.input_focused = input_resp.focused();
                    if !input_resp.focused()
                        && !history_ui.pressed_inside
                        && ui.scroll_offset(&input_resp) > 0.0
                    {
                        ui.set_scroll_offset(&input_resp, 0.0);
                    }
                    let pointer_inside_panel = ui.input().pointer.is_some_and(|(x, y)| {
                        history_ui
                            .panel_rect
                            .is_some_and(|rect| rect.contains(x, y))
                    });
                    if ui.input().pressed {
                        history_ui.pressed_inside = pointer_inside_panel;
                    }
                    let history_visible = input_resp.focused() || history_ui.pressed_inside;
                    let history_snapshot = self.commit_message_history.clone();
                    let query = self.commit_message.trim().to_lowercase();
                    let filtered_history: Vec<&String> = history_snapshot
                        .iter()
                        .filter(|message| {
                            query.is_empty() || message.to_lowercase().contains(query.as_str())
                        })
                        .collect();
                    let mut pick_history: Option<String> = None;
                    let mut remove_history: Option<String> = None;
                    let mut clear_history = false;
                    if history_visible {
                        let anchor = input_resp.rect();
                        let ((), panel_resp) = ui
                            .overlay(Place::Below(anchor))
                            .w(anchor.w)
                            .bg(color(palette.popup_bg))
                            .border(1.0, color(palette.border))
                            .rounded(8.0)
                            .shadow(16, 4, Color::hex(0x000000).alpha(0.22))
                            .p(4.0)
                            .gap(2.0)
                            .children_with_response(|ui| {
                                if history_snapshot.is_empty() {
                                    ui.menu_item("（暂无提交说明历史）").disabled(true);
                                } else {
                                    if filtered_history.is_empty() {
                                        ui.menu_item("（没有匹配的提交说明历史）").disabled(true);
                                    } else {
                                        ui.scroll().w_fill().max_h(220.0).gap(2.0).children(|ui| {
                                            for message in &filtered_history {
                                                ui.row().w_fill().items_center().gap(2.0).children(
                                                    |ui| {
                                                        if ui.menu_item(message.as_str()).clicked()
                                                        {
                                                            pick_history = Some((*message).clone());
                                                        }
                                                        if ui
                                                            .button("删除")
                                                            .icon(IconName::Trash)
                                                            .ghost()
                                                            .small()
                                                            .icon_only()
                                                            .aria_label(format!(
                                                                "删除历史：{message}"
                                                            ))
                                                            .tooltip("删除此条")
                                                            .clicked()
                                                        {
                                                            remove_history =
                                                                Some((*message).clone());
                                                        }
                                                    },
                                                );
                                            }
                                        });
                                    }
                                    ui.menu_separator();
                                    if ui.menu_item("清空历史记录").icon(IconName::Trash).clicked()
                                    {
                                        clear_history = true;
                                    }
                                }
                            });
                        if panel_resp.rect().w > 0.0 && panel_resp.rect().h > 0.0 {
                            history_ui.panel_rect = Some(panel_resp.rect());
                        }
                    } else {
                        history_ui.panel_rect = None;
                    }
                    if let Some(message) = pick_history.take() {
                        self.commit_message = message;
                        ui.focus(&input_resp);
                        ui.request_repaint();
                    }
                    if let Some(message) = remove_history.take() {
                        self.remove_commit_message_history_entry(&message);
                        ui.focus(&input_resp);
                        ui.request_repaint();
                    }
                    if clear_history {
                        self.clear_commit_message_history();
                        ui.focus(&input_resp);
                        ui.request_repaint();
                    }
                    if history_ui.pressed_inside {
                        ui.focus(&input_resp);
                    }
                    if ui.input().released {
                        history_ui.pressed_inside = false;
                    }
                    ui.local_mut(
                        "commit_history_dropdown",
                        CommitHistoryDropdownState::default,
                        |stored| *stored = history_ui,
                    );
                    let busy = !self.preview_data
                        && (self.hub.is_busy() || self.pending.is_some() || self.ask.is_some());
                    let can_commit = checked > 0
                        && !self.commit_message.trim().is_empty()
                        && (self.preview_data || self.current_wc().is_some())
                        && !busy;
                    if submit_shortcut && can_commit {
                        submit_requested = true;
                    }
                    ui.row()
                        .h(theme.control_height)
                        .items_center()
                        .children(|ui| {
                            ui.text(format!("已勾选 {checked} / {total}"))
                                .text_size(13.5)
                                .text_color(color(palette.muted));
                        });
                    if ui
                        .button("提交")
                        .icon(IconName::Commit)
                        .primary()
                        .w(94.0)
                        .disabled(!can_commit)
                        .clicked()
                    {
                        submit_requested = true;
                    }
                });
            });
        if submit_requested {
            if self.preview_data {
                if checked == 0 {
                    self.notify(NoticeKind::Warn, "请先勾选要提交的条目（默认一条都不勾选）");
                } else if self.commit_message.trim().is_empty() {
                    self.notify(NoticeKind::Error, "请填写提交说明");
                } else {
                    self.commit_dialog_open = true;
                    ui.open_dialog("commit_confirm");
                }
            } else {
                self.on_commit_clicked();
            }
        }
    }

    fn draw_workspace(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let spacing = ui.theme().spacing;
        let gap_lg = spacing + 2.0;
        let gap = spacing;
        ui.column().w_fill().h_fill().gap(gap_lg).children(|ui| {
            // 页头 + 快速勾选
            let status_counts: Vec<(svnwb_core::status::ItemStatus, usize)> = {
                let items = self.changes.items();
                svnwb_core::status::ItemStatus::SORTED
                    .iter()
                    .filter_map(|&status| {
                        let count = items.iter().filter(|item| item.status == status).count();
                        (count > 0).then_some((status, count))
                    })
                    .collect()
            };
            let mut quick_action: Option<QuickCheckAction> = None;
            let mut recent_wc_switch: Option<String> = None;
            let mut clear_recent_wc = false;
            ui.row().w_fill().gap(gap).items_center().children(|ui| {
                ui.column().w_fill().gap(2.0).children(|ui| {
                    ui.text("本地改动")
                        .font_bold()
                        .text_size(20.0)
                        .text_color(color(palette.text));
                    let subtitle = if self.wc_path.trim().is_empty() {
                        "尚未选择工作副本".to_owned()
                    } else {
                        self.wc_path.trim().to_owned()
                    };
                    ui.text(subtitle)
                        .mono()
                        .text_size(13.5)
                        .text_color(color(palette.muted))
                        .truncate();
                });
                let recent_wc_list = self.wc_entries.clone();
                let current_wc = normalize_wc_path(&self.wc_path);
                let recent_wc_btn = ui
                    .button("最近")
                    .icon(IconName::History)
                    .outline()
                    .small()
                    .tooltip("最近使用的工作副本")
                    .response();
                let _ = ui
                    .dropdown_menu(&recent_wc_btn)
                    .align(Align::End)
                    .children(|ui| {
                        if recent_wc_list.is_empty() {
                            ui.menu_item("（没有最近记录）").disabled(true);
                        } else {
                            for entry in &recent_wc_list {
                                let is_current = entry.path == current_wc;
                                let mut item =
                                    ui.menu_item(wc_entry_menu_label(entry))
                                        .icon(if is_current {
                                            IconName::Check
                                        } else if entry.pinned {
                                            IconName::Pin
                                        } else {
                                            IconName::FolderOpen
                                        });
                                if !entry.alias.trim().is_empty() {
                                    item = item.description(entry.path.as_str());
                                }
                                if item.clicked() {
                                    recent_wc_switch = Some(entry.path.clone());
                                }
                            }
                            ui.menu_separator();
                            if ui.menu_item("清除最近记录").icon(IconName::Trash).clicked() {
                                clear_recent_wc = true;
                            }
                        }
                    });
                let quick_btn = ui
                    .button("快速勾选")
                    .icon(IconName::SquareCheck)
                    .outline()
                    .small()
                    .tooltip("按状态快速勾选、全选或反选")
                    .response();
                let counts = status_counts.clone();
                let has_items = !self.changes.is_empty();
                let _ = ui
                    .dropdown_menu(&quick_btn)
                    .align(Align::End)
                    .children(|ui| {
                        if ui
                            .menu_item("全部勾选")
                            .icon(IconName::Check)
                            .disabled(!has_items)
                            .clicked()
                        {
                            quick_action = Some(QuickCheckAction::All);
                        }
                        if ui
                            .menu_item("全部取消")
                            .icon(IconName::Minus)
                            .disabled(!has_items)
                            .clicked()
                        {
                            quick_action = Some(QuickCheckAction::None);
                        }
                        if ui
                            .menu_item("反选")
                            .icon(IconName::ArrowLeftRight)
                            .disabled(!has_items)
                            .clicked()
                        {
                            quick_action = Some(QuickCheckAction::Invert);
                        }
                        if !counts.is_empty() {
                            ui.menu_separator();
                            ui.menu_item("按状态勾选").disabled(true);
                            for (status, count) in &counts {
                                let label = status
                                    .label()
                                    .split_once(' ')
                                    .map_or(status.label().to_owned(), |(_, name)| name.to_owned());
                                if ui
                                    .menu_item(format!("勾选{label}（{count} 项）"))
                                    .icon(status_icon(*status))
                                    .clicked()
                                {
                                    quick_action = Some(QuickCheckAction::Status(*status));
                                }
                            }
                        }
                    });
            });
            if clear_recent_wc {
                self.clear_recent_wc_history();
            }
            if let Some(path) = recent_wc_switch {
                self.switch_working_copy_to_recent(path);
            }
            if let Some(action) = quick_action {
                match action {
                    QuickCheckAction::All => {
                        self.changes.check_all();
                        self.status_text = format!("已勾选全部 {} 项", self.changes.len());
                    }
                    QuickCheckAction::None => {
                        self.changes.uncheck_all();
                        self.status_text = "已取消全部勾选".into();
                    }
                    QuickCheckAction::Invert => {
                        self.changes.invert_checked();
                        self.status_text =
                            format!("已反选：当前勾选 {} 项", self.changes.checked_count());
                    }
                    QuickCheckAction::Status(status) => {
                        let count = self.changes.check_status(status);
                        let label = status
                            .label()
                            .split_once(' ')
                            .map_or(status.label().to_owned(), |(_, name)| name.to_owned());
                        self.status_text = format!("已勾选{label}：{count} 项");
                    }
                }
            }

            // 改动列表卡片
            ui.column()
                .w_fill()
                .h_fill()
                .bg(color(palette.popup_bg))
                .border(1.0, color(palette.border))
                .rounded(10.0)
                .pt(spacing - 2.0)
                .gap(0.0)
                .children(|ui| {
                    self.draw_list_header(ui, palette);
                    let mut pending_frame: Option<ChangeListFrame> = None;
                    if self.changes.is_empty() {
                        ui.container(
                            Style::column()
                                .fill()
                                .items_center()
                                .justify_center()
                                .gap(spacing - 2.0),
                        )
                        .children(|ui| {
                            if let Some(notice) = &self.wc_loading_notice {
                                ui.row().text_color(color(palette.accent)).children(|ui| {
                                    ui.spinner().size(36.0);
                                });
                                ui.text("正在加载工作副本")
                                    .font_bold()
                                    .text_size(16.0)
                                    .text_color(color(palette.text));
                                ui.text(notice.as_str())
                                    .text_size(14.0)
                                    .text_color(color(palette.muted))
                                    .truncate();
                                ui.progress(None).w(200.0);
                                ui.text("首次读取或目录较大时可能需要几秒，请稍候…")
                                    .text_size(13.0)
                                    .text_color(color(palette.dim));
                            } else if let Some(err) = &self.wc_probe_error {
                                ui.icon(IconName::Alert)
                                    .size(34.0)
                                    .text_color(color(palette.error));
                                ui.text("当前路径不是 SVN 工作副本")
                                    .font_bold()
                                    .text_size(16.0)
                                    .text_color(color(palette.text));
                                ui.text(err.as_str())
                                    .text_size(14.0)
                                    .text_color(color(palette.muted))
                                    .truncate();
                            } else {
                                ui.icon(IconName::Check)
                                    .size(34.0)
                                    .text_color(color(palette.success));
                                ui.text("工作副本干净")
                                    .font_bold()
                                    .text_size(16.0)
                                    .text_color(color(palette.text));
                                ui.text("没有本地改动，一切已提交")
                                    .text_size(14.0)
                                    .text_color(color(palette.muted));
                            }
                        });
                    } else {
                        pending_frame = Some(change_list::show(
                            ui,
                            &self.changes,
                            palette,
                            self.context_row,
                        ));
                    }
                    if let Some(frame) = pending_frame {
                        self.apply_change_list_frame(ui, frame);
                    }
                    self.draw_context_menu(ui);
                });

            self.draw_commit_composer(ui, palette);
            self.draw_log_panel(ui, palette);
        });
    }

    fn preview_checked_action(&mut self, action: &str) {
        let count = self.changes.checked_count();
        if count == 0 {
            self.notify(NoticeKind::Warn, "请先勾选要操作的条目（默认一条都不勾选）");
        } else {
            self.notify(
                NoticeKind::Info,
                format!(
                    "阶段 1 预览：将对已勾选的 {count} 项执行“{action}”（阶段 3 接入 svn 命令）"
                ),
            );
        }
    }

    fn apply_change_list_frame(&mut self, ui: &mut Ui<'_>, frame: ChangeListFrame) {
        self.last_list_response = Some(frame.list_response);
        self.changes.set_hover(frame.hovered);

        let mut clicked_list = false;
        if let Some((row, click)) = frame.clicked {
            clicked_list = true;
            match click {
                RowClick::Body(mods) => self.changes.click_body(row, mods),
                RowClick::Checkbox => self.changes.click_checkbox(row),
            }
        }
        if let Some(row) = frame.double_clicked {
            clicked_list = true;
            self.changes.click_body(row, Modifiers::default());
            if self.preview_data {
                if let Some(item) = self.changes.items().get(row) {
                    let path = item.path.clone();
                    self.notify(
                        NoticeKind::Info,
                        format!("阶段 1 预览：双击“{path}”打开差异窗口（阶段 5 接入）"),
                    );
                }
            } else {
                self.start_workcopy_diff(row);
            }
        }
        if let Some((row, response)) = frame.secondary {
            clicked_list = true;
            self.changes.right_click_row(row);
            self.context_row = Some(row);
            self.context_target = Some(response);
        } else if self.context_row.is_some() {
            // 菜单要在后续每一帧继续声明；用该行本帧的最新响应，避免旧的
            // `secondary_clicked=true` 让菜单反复“重新打开”。
            self.context_target = frame.context_response;
            if self.context_target.is_none() {
                self.context_row = None;
            }
        }
        if clicked_list {
            ui.clear_focus();
        }
    }

    fn draw_context_menu(&mut self, ui: &mut Ui<'_>) {
        let (Some(row), Some(response)) = (self.context_row, self.context_target) else {
            return;
        };
        // 菜单开合有过渡动画：`children` 在首帧/淡出帧可能返回 None，
        // 不能据此立刻清空目标响应，否则菜单会在下一帧前被撤销。
        let _ = self.show_context_menu(ui, row, &response);
    }

    /// 声明右键菜单；返回菜单是否仍在显示（下一帧继续声明，关闭后清空状态）。
    fn show_context_menu(&mut self, ui: &mut Ui<'_>, row: usize, response: &Response) -> bool {
        let entry = self.changes.items().get(row).cloned();
        let path = entry
            .as_ref()
            .map(|item| item.path.clone())
            .unwrap_or_default();
        let preview = self.preview_data;
        let can_open_external = match &entry {
            Some(item) if preview => external::is_openable_status(item.status),
            Some(_) => self.external_open_path_for_row(row).is_some(),
            None => false,
        };
        let mut open_external = false;
        let menu_open = ui
            .context_menu(response)
            .children(|ui| {
                if ui
                    .menu_item("对比改动")
                    .icon(IconName::ArrowLeftRight)
                    .clicked()
                {
                    if preview {
                        self.notify(
                            NoticeKind::Info,
                            format!("阶段 1 预览：对比“{path}”（阶段 5 接入）"),
                        );
                    } else {
                        self.start_workcopy_diff(row);
                    }
                }
                if ui.menu_item("查看提交历史").clicked() {
                    if preview {
                        self.notify(
                            NoticeKind::Info,
                            format!("阶段 1 预览：查看“{path}”的提交历史（阶段 5 接入）"),
                        );
                    } else {
                        let path_opt = path.clone();
                        self.view_log_for_path(Some(&path_opt));
                    }
                }
                if ui
                    .menu_item("用默认程序打开")
                    .icon(IconName::ExternalLink)
                    .disabled(!can_open_external)
                    .clicked()
                {
                    open_external = true;
                }
                ui.menu_separator();
                if ui.menu_item("勾选所选条目").clicked() {
                    self.changes.set_selection_checked(true);
                }
                if ui.menu_item("取消勾选所选条目").clicked() {
                    self.changes.set_selection_checked(false);
                }
                ui.menu_separator();
                if ui.menu_item("更新").icon(IconName::Sync).clicked() {
                    self.on_update_clicked();
                }
                if ui.menu_item("添加").icon(IconName::FilePlus).clicked() {
                    self.on_add_clicked();
                }
                if ui.menu_item("还原").icon(IconName::Rollback).clicked() {
                    self.on_revert_clicked();
                }
                if ui.menu_item("删除").icon(IconName::Trash).clicked() {
                    self.on_delete_clicked();
                }
                ui.menu_separator();
                if ui.menu_item("锁定").icon(IconName::Lock).clicked() {
                    self.open_lock_dialog_with(LockDialogAction::Lock, Some(row));
                }
                if ui.menu_item("解锁").icon(IconName::Unlock).clicked() {
                    self.open_lock_dialog_with(LockDialogAction::Unlock, Some(row));
                }
            })
            .is_some();
        if open_external {
            if preview {
                self.notify(
                    NoticeKind::Info,
                    format!("阶段 1 预览：用默认程序打开“{path}”（阶段 5 接入）"),
                );
            } else {
                self.open_change_row_external(row);
            }
        }
        menu_open
    }

    fn draw_commit_dialog(&mut self, ui: &mut Ui<'_>) {
        if !self.preview_data || !self.commit_dialog_open {
            return;
        }
        let paths: Vec<String> = self
            .changes
            .checked_paths()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let message = self.commit_message.clone();
        let count = paths.len();
        let palette = self.current_palette();
        let mut confirm = false;
        let mut cancel = false;

        let _ = ui
            .dialog("commit_confirm")
            .w(620.0)
            .title("确认提交")
            .children(|ui| {
                ui.text(format!(
                    "将提交以下 {count} 个条目（阶段 1 只演示确认流程，不会调用 svn）："
                ))
                .text_color(color(palette.text));
                ui.scroll()
                    .w_fill()
                    .max_h(132.0)
                    .bg(color(palette.surface))
                    .border(1.0, color(palette.border))
                    .rounded(8.0)
                    .p(8.0)
                    .gap(2.0)
                    .children(|ui| {
                        for path in &paths {
                            ui.text(path)
                                .mono()
                                .text_size(14.0)
                                .text_color(color(palette.text))
                                .truncate();
                        }
                    });
                ui.text("提交说明")
                    .text_sm()
                    .text_color(color(palette.muted));
                let mut readonly = message.clone();
                let _ = ui.textarea(&mut readonly).read_only().mono();
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button("取消").outline().clicked() {
                        cancel = true;
                    }
                    if ui.button("确认提交（演示）").primary().clicked() {
                        confirm = true;
                    }
                });
            });

        let dismissed = ui.dialog_dismissed("commit_confirm");
        if confirm || cancel || dismissed {
            ui.close_dialog("commit_confirm");
            self.commit_dialog_open = false;
            if confirm {
                self.record_commit_message(&message);
                self.notify(
                    NoticeKind::Ok,
                    format!("演示：已确认提交 {count} 个条目（阶段 3 接入 svn commit）"),
                );
            } else if cancel || dismissed {
                self.status_text = "已取消提交".into();
            }
            ui.request_repaint();
        }
    }

    fn browser_selected_item(&self) -> Option<BrowserItem> {
        let selected = self.browser_selected.as_deref()?;
        if let Some(item) = self.browser_items.iter().find(|i| i.url == selected) {
            return Some(item.clone());
        }
        for load in self.browser_dirs.values() {
            if let DirLoad::Loaded(items) = load
                && let Some(item) = items.iter().find(|i| i.url == selected)
            {
                return Some(item.clone());
            }
        }
        None
    }

    fn draw_repo_browser(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let browser_row_height = ui.theme().row_height;
        let mismatch_url = self.browser_url.clone();
        let parent_url = self.browser_parent_url();
        let current_collection_root = self
            .browser_collection_roots
            .contains(self.browser_url.trim_end_matches('/'));
        let pointer = ui.pointer();
        let mut drag_was_active = false;
        if let Some(drag) = self.browser_column_drag.take() {
            drag_was_active = true;
            if let Some((x, _)) = pointer {
                let mut layout = drag.start_layout.clone();
                layout.drag_boundary(drag.boundary, x - drag.start_x, drag.available);
                self.browser_columns = layout;
            }
            if ui.input().down {
                self.browser_column_drag = Some(drag);
            }
        }
        // 左侧目录树宽度拖拽：实时收敛到最小/最大范围，松手后落盘。
        let mut tree_drag_was_active = false;
        let mut tree_drag_persist: Option<f32> = None;
        if let Some(drag) = self.browser_tree_drag.take() {
            tree_drag_was_active = true;
            if let Some((x, _)) = pointer {
                self.browser_tree_width = (drag.start_width + (x - drag.start_x))
                    .clamp(BROWSER_TREE_MIN_WIDTH as f32, BROWSER_TREE_MAX_WIDTH as f32);
            }
            if ui.input().down {
                self.browser_tree_drag = Some(drag);
            } else {
                tree_drag_persist = Some(self.browser_tree_width);
            }
        }
        let tree_collapsed = self.browser_tree_collapsed;
        let tree_width = self.browser_tree_width;
        let columns_snapshot = self.browser_columns.clone();
        // 右侧列表面板内宽 = 窗口宽 - 外层左右边距(20) - 侧栏实际宽度 - 间距(10) -
        // 工作区卡片内边距(28) - 左侧目录树与可拖拽分隔条 - 列表左右内边距(16)。
        // 不用 available_width：仓库浏览首次打开时该控件尚未测量，会暂时返回窗口宽并撑宽布局。
        let browser_columns_chrome = 20.0
            + self.sidebar_rendered_width
            + 10.0
            + 28.0
            + if tree_collapsed {
                0.0
            } else {
                tree_width + 10.0
            }
            + 16.0;
        let (window_width, _) = ui.window_size();
        let header_available = (window_width - browser_columns_chrome).max(0.0);
        ui.column().w_fill().h_fill().gap(10.0).children(|ui| {
            // 页头
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text("仓库浏览")
                    .font_bold()
                    .text_size(20.0)
                    .text_color(color(palette.text));
                if !self.browser_url.trim().is_empty() {
                    ui.text(short_url(&self.browser_url))
                        .mono()
                        .text_size(13.5)
                        .text_color(color(palette.muted))
                        .truncate();
                }
                ui.spacer();
                if current_collection_root {
                    ui.row()
                        .h(22.0)
                        .px(8.0)
                        .items_center()
                        .bg(color(palette.head_bg))
                        .rounded(6.0)
                        .children(|ui| {
                            ui.text("仓库集合根")
                                .text_size(13.0)
                                .text_color(color(palette.warning));
                        });
                }
            });

            // 地址栏
            let mut go = false;
            let mut go_from_recent: Option<String> = None;
            let mut clear_recent = false;
            let mut recent_btn_resp: Option<Response> = None;
            let ((), address_row) = ui
                .row()
                .w_fill()
                .gap(6.0)
                .items_center()
                .children_with_response(|ui| {
                    let input = ui
                        .text_input(&mut self.browser_url_input)
                        .icon(IconName::FolderOpen)
                        .w_fill()
                        .aria_label("仓库地址")
                        .placeholder("https://svn.example.com/repos/project/trunk");
                    if input.response().submitted() {
                        go = true;
                    }
                    if ui
                        .button("转到")
                        .icon(IconName::ArrowRight)
                        .primary()
                        .clicked()
                    {
                        go = true;
                    }
                    recent_btn_resp = Some(
                        ui.button("最近")
                            .icon(IconName::History)
                            .outline()
                            .response(),
                    );
                });
            if let Some(recent_btn) = recent_btn_resp {
                // 下拉框左缘与地址输入框外框（整行起点）对齐，右缘与「最近」按钮对齐。
                let recent_menu_width =
                    (recent_btn.rect().right() - address_row.rect().x).max(192.0);
                let recent = self.browser_recent.clone();
                let _ = ui
                    .dropdown_menu(&recent_btn)
                    .align(Align::End)
                    .w(recent_menu_width)
                    .children(|ui| {
                        if recent.is_empty() {
                            ui.menu_item("（没有最近记录）").disabled(true);
                        } else {
                            for url in &recent {
                                if ui
                                    .menu_item(url.as_str())
                                    .icon(IconName::FolderOpen)
                                    .clicked()
                                {
                                    go_from_recent = Some(url.clone());
                                }
                            }
                            ui.menu_separator();
                            if ui.menu_item("清除最近记录").icon(IconName::Trash).clicked() {
                                clear_recent = true;
                            }
                        }
                    });
            }
            if go {
                let url = self.browser_url_input.clone();
                self.browser_go(url, true);
            } else if let Some(url) = go_from_recent {
                self.browser_url_input = url.clone();
                self.browser_go(url, true);
            }
            if clear_recent {
                self.browser_recent.clear();
                if let Some(config) = &mut self.config {
                    let _ = config.clear_recent_urls();
                }
                self.status_text = "已清除最近浏览记录".into();
            }

            // 选中项操作条
            let selected = self.browser_selected_item();
            let selected_is_collection = selected
                .as_ref()
                .is_some_and(|item| self.browser_collection_roots.contains(&item.url));
            let mut toolbar_action: Option<BrowserMenuAction> = None;
            ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                let item = selected.clone();
                let is_dir = item.as_ref().is_some_and(BrowserItem::is_dir);
                let is_file = item.as_ref().is_some_and(|i| !i.is_dir());
                if ui
                    .button("检出到…")
                    .icon(IconName::DownloadLine)
                    .outline()
                    .small()
                    .disabled(!is_dir || selected_is_collection)
                    .clicked()
                    && let Some(item) = &item
                {
                    toolbar_action = Some(BrowserMenuAction::Checkout(item.url.clone()));
                }
                if ui
                    .button("导出到…")
                    .icon(IconName::UploadLine)
                    .outline()
                    .small()
                    .disabled(item.is_none() || selected_is_collection)
                    .clicked()
                    && let Some(item) = &item
                {
                    toolbar_action = Some(BrowserMenuAction::Export(item.url.clone()));
                }
                if ui
                    .button("查看内容")
                    .icon(IconName::Eye)
                    .outline()
                    .small()
                    .disabled(!is_file || selected_is_collection)
                    .clicked()
                    && let Some(item) = &item
                {
                    toolbar_action = Some(BrowserMenuAction::ViewCat(item.url.clone()));
                }
                let more_actions = ui
                    .button("仓库更多操作")
                    .icon(IconName::More)
                    .outline()
                    .small()
                    .icon_only()
                    .tooltip("刷新节点 / 复制地址")
                    .response();
                let more_item = item.clone();
                let _ = ui
                    .dropdown_menu(&more_actions)
                    .align(Align::Start)
                    .children(|ui| {
                        if ui
                            .menu_item("刷新节点")
                            .icon(IconName::Refresh)
                            .disabled(more_item.is_none())
                            .clicked()
                            && let Some(item) = &more_item
                        {
                            toolbar_action = Some(BrowserMenuAction::Refresh(item.url.clone()));
                        }
                        if ui
                            .menu_item("复制地址")
                            .icon(IconName::Copy)
                            .disabled(more_item.is_none())
                            .clicked()
                            && let Some(item) = &more_item
                        {
                            toolbar_action = Some(BrowserMenuAction::Copy(item.url.clone()));
                        }
                    });
                ui.spacer();
                let hint = if current_collection_root {
                    "集合根：右侧列出服务器索引里的仓库，进入后可浏览/检出"
                } else if item.is_some() {
                    "已选中 · 右键可用更多操作"
                } else {
                    "双击打开 · 首行返回 · 空白右键 · 列名排序"
                };
                ui.text(hint)
                    .text_size(13.0)
                    .text_color(color(palette.dim))
                    .truncate();
            });

            // 左树右列表
            let tree_rows = self.browser_tree_rows();
            let tree_reveal_target = self.browser_tree_reveal.clone();
            let tree_reveal_row = tree_reveal_target
                .as_deref()
                .and_then(|target| tree_rows.iter().position(|(url, ..)| url == target));
            let mut tree_reveal_visible = false;
            let sort_state = self.browser_sort;
            let mut sort_clicked: Option<BrowserSortColumn> = None;
            let mut tree_actions: Vec<(bool, String)> = Vec::new();
            let mut tree_resp: BTreeMap<String, BrowserTreeResponses> = BTreeMap::new();
            let mut tree_ctx_new: Option<(String, BrowserTreePart)> = None;
            let mut items: Vec<BrowserItem> = Vec::new();
            let mut column_widths = [0.0f32; BROWSER_COLUMN_COUNT];
            let mut drag_start: Option<(usize, f32, f32)> = None;
            let mut reset_columns = false;
            let mut search_open_item: Option<BrowserItem> = None;
            let mut scroll_row: Option<usize> = None;
            let mut list_actions: Vec<(u8, usize)> = Vec::new();
            let mut row_resp: BTreeMap<String, Response> = BTreeMap::new();
            let mut card_resp: Option<Response> = None;
            let mut list_resp: Option<Response> = None;
            let mut parent_go = false;
            let mut selected_url = self.browser_selected.clone();
            let loading = self.browser_loading;
            let error = self.browser_error.clone();
            let mut tree_drag_start: Option<(f32, f32)> = None;
            let mut toggle_tree: Option<bool> = None;
            ui.row().w_fill().h_fill().gap(0.0).children(|ui| {
                // 左侧目录树（折叠时完全隐藏，右侧列表占满全宽）
                if !tree_collapsed {
                    ui.column()
                        .w(tree_width)
                        .h_fill()
                        .bg(color(palette.popup_bg))
                        .border(1.0, color(palette.border))
                        .rounded(10.0)
                        .p(6.0)
                        .gap(2.0)
                        .children(|ui| {
                            ui.row()
                                .w_fill()
                                .h(24.0)
                                .px(6.0)
                                .gap(6.0)
                                .items_center()
                                .children(|ui| {
                                    ui.icon(IconName::ListTree)
                                        .size(13.0)
                                        .text_color(color(palette.dim));
                                    ui.text("目录")
                                        .text_size(13.0)
                                        .text_color(color(palette.dim));
                                    ui.spacer();
                                    if ui
                                        .button("折叠目录树")
                                        .icon(IconName::ChevronLeft)
                                        .ghost()
                                        .small()
                                        .icon_only()
                                        .tooltip("折叠目录树")
                                        .clicked()
                                    {
                                        toggle_tree = Some(true);
                                    }
                                });
                            if self.browser_root_url.is_empty() {
                                ui.container(
                                    Style::column()
                                        .fill()
                                        .items_center()
                                        .justify_center()
                                        .gap(6.0),
                                )
                                .children(|ui| {
                                    ui.icon(IconName::FolderOpen)
                                        .size(28.0)
                                        .text_color(color(palette.dim));
                                    ui.text("输入地址并点“转到”开始浏览")
                                        .text_size(13.5)
                                        .text_color(color(palette.muted));
                                });
                                return;
                            }
                            if tree_rows.is_empty() {
                                ui.text("（暂无目录）")
                                    .text_size(13.5)
                                    .text_color(color(palette.muted));
                                return;
                            }
                            let tree_list = ui
                                .list(tree_rows.len())
                                .row_height(browser_row_height - 4.0)
                                .fill()
                                .show(|ui, row| {
                                    let (url, label, depth, expanded, is_loading, collection) =
                                        &tree_rows[row];
                                    let is_current = mismatch_url == *url;
                                    let bg = if is_current {
                                        palette.up_cur_bg
                                    } else {
                                        palette.popup_bg
                                    };
                                    let ((arrow_resp, btn_resp), resp) = ui
                                        .row()
                                        .w_fill()
                                        .h(30.0)
                                        .gap(3.0)
                                        .items_center()
                                        .rounded(6.0)
                                        .bg(color(bg))
                                        .children_with_response(|ui| {
                                            ui.container(Style::row().w(*depth as f32 * 13.0))
                                                .children(|_| {});
                                            let arrow_icon = if *is_loading {
                                                IconName::Loader
                                            } else if *expanded {
                                                IconName::ChevronDown
                                            } else {
                                                IconName::ChevronRight
                                            };
                                            let arrow_resp = ui
                                                .button(if *expanded { "折叠" } else { "展开" })
                                                .icon(arrow_icon)
                                                .ghost()
                                                .small()
                                                .icon_only()
                                                .tooltip(if *expanded {
                                                    "折叠目录"
                                                } else {
                                                    "展开目录"
                                                })
                                                .response();
                                            if arrow_resp.secondary_clicked() {
                                                tree_ctx_new =
                                                    Some((url.clone(), BrowserTreePart::Arrow));
                                            } else if arrow_resp.clicked() {
                                                tree_actions.push((true, url.clone()));
                                            }
                                            ui.icon(if *expanded {
                                                IconName::FolderOpen
                                            } else {
                                                IconName::Folder
                                            })
                                            .size(15.0)
                                            .text_color(color(if *collection {
                                                palette.warning
                                            } else if is_current {
                                                palette.accent
                                            } else {
                                                palette.folder
                                            }));
                                            let btn = ui
                                                .button(label.as_str())
                                                .ghost()
                                                .small()
                                                .response();
                                            if btn.secondary_clicked() {
                                                tree_ctx_new =
                                                    Some((url.clone(), BrowserTreePart::Label));
                                            } else if btn.clicked() {
                                                if btn.clicks() >= 2 {
                                                    tree_actions.push((true, url.clone()));
                                                } else {
                                                    tree_actions.push((false, url.clone()));
                                                }
                                            }
                                            (arrow_resp, btn)
                                        });
                                    tree_resp.insert(
                                        url.clone(),
                                        BrowserTreeResponses {
                                            row: resp,
                                            label: btn_resp,
                                            arrow: arrow_resp,
                                        },
                                    );
                                    if resp.secondary_clicked() {
                                        tree_ctx_new = Some((url.clone(), BrowserTreePart::Row));
                                    } else if resp.clicked() {
                                        if resp.clicks() >= 2 {
                                            tree_actions.push((true, url.clone()));
                                        } else {
                                            tree_actions.push((false, url.clone()));
                                        }
                                    }
                                });
                            if let Some(row) = tree_reveal_row {
                                ui.scroll_to_row(&tree_list, row);
                            }
                            if let Some(target) = &tree_reveal_target {
                                tree_reveal_visible = tree_resp.contains_key(target);
                            }
                        });
                    // 目录树与右侧列表之间的可拖拽分隔条
                    let handle_palette = palette.clone();
                    let handle_active = tree_drag_was_active;
                    let handle = ui
                        .canvas(10.0, Sizing::FILL)
                        .aria_role(Role::Splitter)
                        .aria_label("调整目录树宽度")
                        .paint(move |p| {
                            let (w, h) = p.size();
                            let hovered = p.response().hovered();
                            let active = handle_active || hovered;
                            let line_color = if handle_active {
                                handle_palette.accent
                            } else if hovered {
                                handle_palette.border_strong
                            } else {
                                handle_palette.border
                            };
                            let line_w = if active { 3.0 } else { 2.0 };
                            let line_h = if active { 48.0 } else { 32.0 };
                            p.rounded(
                                Rect::new((w - line_w) / 2.0, (h - line_h) / 2.0, line_w, line_h),
                                line_w / 2.0,
                                color(line_color),
                            );
                        });
                    if handle_active || handle.hovered() {
                        ui.set_cursor(CursorIcon::ResizeHorizontal);
                    }
                    if !handle_active
                        && handle.pressed()
                        && let Some((x, _)) = ui.pointer()
                    {
                        tree_drag_start = Some((x, tree_width));
                    }
                }
                // 右侧条目列表
                let ((), right_resp) = ui
                    .column()
                    .w_fill()
                    .h_fill()
                    .bg(color(palette.popup_bg))
                    .border(1.0, color(palette.border))
                    .rounded(10.0)
                    .gap(0.0)
                    .children_with_response(|ui| {
                        // 搜索当前目录
                        ui.row()
                            .w_fill()
                            .px(8.0)
                            .pt(8.0)
                            .pb(4.0)
                            .gap(6.0)
                            .items_center()
                            .children(|ui| {
                                if tree_collapsed
                                    && ui
                                        .button("展开目录树")
                                        .icon(IconName::ChevronRight)
                                        .ghost()
                                        .small()
                                        .icon_only()
                                        .tooltip("展开目录树")
                                        .clicked()
                                {
                                    toggle_tree = Some(false);
                                }
                                let focus_search = ui.shortcut_pressed(Shortcut::command('f'));
                                let input = ui
                                    .text_input(&mut self.browser_search.query)
                                    .icon(IconName::Search)
                                    .small()
                                    .w_fill()
                                    .aria_label("搜索当前目录")
                                    .placeholder("搜索当前目录（↑↓ 定位，Enter 打开，Esc 清除）")
                                    .clearable()
                                    .response();
                                if focus_search {
                                    ui.focus(&input);
                                }
                                let mut changed = input.changed();
                                let focused = input.focused();
                                if ui.key_pressed(Key::Escape) {
                                    if !self.browser_search.query.is_empty() {
                                        self.browser_search.query.clear();
                                        changed = true;
                                        ui.request_repaint();
                                    } else if focused {
                                        ui.clear_focus();
                                    }
                                }
                                let visible = self.sorted_browser_items();
                                let total = visible.len();
                                let query_active = !self.browser_search.query.trim().is_empty();
                                let current = self.browser_search.normalize(total, changed);
                                if query_active && total > 0 {
                                    self.browser_selected = Some(visible[current].url.clone());
                                    let up = ui.key_pressed_on(&input, Key::Up)
                                        || ui.key_pressed(Key::Up);
                                    let down = ui.key_pressed_on(&input, Key::Down)
                                        || ui.key_pressed(Key::Down);
                                    let forward = if down {
                                        Some(true)
                                    } else if up {
                                        Some(false)
                                    } else {
                                        None
                                    };
                                    if let Some(forward) = forward
                                        && let Some(next) =
                                            step_match(total, self.browser_search.current, forward)
                                    {
                                        self.browser_search.current = next;
                                        self.browser_selected = Some(visible[next].url.clone());
                                        scroll_row = Some(next);
                                    }
                                }
                                if changed && query_active {
                                    scroll_row = Some(self.browser_search.current);
                                }
                                if query_active {
                                    let label = browser_search_counter_label(
                                        &self.browser_search.query,
                                        total,
                                        self.browser_search.current,
                                    );
                                    ui.text(label.as_str()).text_sm().text_color(color(
                                        if total == 0 {
                                            palette.error
                                        } else {
                                            palette.muted
                                        },
                                    ));
                                    if input.submitted() && total > 0 {
                                        search_open_item =
                                            Some(visible[self.browser_search.current].clone());
                                    }
                                } else {
                                    let up = ui.key_pressed(Key::Up);
                                    let down = ui.key_pressed(Key::Down);
                                    if up || down {
                                        if total > 0 {
                                            let selected_index =
                                                self.browser_selected.as_deref().and_then(|sel| {
                                                    visible.iter().position(|item| item.url == sel)
                                                });
                                            let next = if down {
                                                selected_index.map_or(0, |i| (i + 1).min(total - 1))
                                            } else {
                                                selected_index
                                                    .map_or(total - 1, |i| i.saturating_sub(1))
                                            };
                                            self.browser_selected = Some(visible[next].url.clone());
                                            scroll_row = Some(next);
                                            ui.request_repaint();
                                        }
                                        // 键盘已交给右侧列表，移走侧栏/按钮上残留的焦点，避免 Enter 被旧控件截获。
                                        ui.clear_focus();
                                    } else if ui.key_pressed(Key::Enter) {
                                        let selected_index =
                                            self.browser_selected.as_deref().and_then(|sel| {
                                                visible.iter().position(|item| item.url == sel)
                                            });
                                        if let Some(index) = selected_index {
                                            search_open_item = Some(visible[index].clone());
                                        }
                                    }
                                    if (ui.key_pressed(Key::Backspace)
                                        || ui.shortcut_pressed(Shortcut::new(Key::Left).alt()))
                                        && parent_url.is_some()
                                    {
                                        parent_go = true;
                                        ui.clear_focus();
                                    }
                                }
                                selected_url = self.browser_selected.clone();
                                items = visible;
                            });
                        ui.row()
                            .w_fill()
                            .h(30.0)
                            .px(8.0)
                            .gap(0.0)
                            .items_center()
                            .children(|ui| {
                                column_widths = columns_snapshot.widths(header_available);
                                let headers: [(&str, BrowserSortColumn); BROWSER_COLUMN_COUNT] = [
                                    ("名称", BrowserSortColumn::Name),
                                    ("后缀", BrowserSortColumn::Suffix),
                                    ("版本", BrowserSortColumn::Revision),
                                    ("作者", BrowserSortColumn::Author),
                                    ("大小", BrowserSortColumn::Size),
                                    ("日期", BrowserSortColumn::Date),
                                ];
                                for (i, (label, column)) in headers.into_iter().enumerate() {
                                    let handle_active = self
                                        .browser_column_drag
                                        .as_ref()
                                        .is_some_and(|drag| drag.boundary == i);
                                    let action = Self::browser_sort_header(
                                        ui,
                                        palette,
                                        label,
                                        column_widths[i],
                                        column,
                                        sort_state,
                                        if column == BrowserSortColumn::Name {
                                            22.0
                                        } else {
                                            0.0
                                        },
                                        i + 1 < BROWSER_COLUMN_COUNT,
                                        handle_active,
                                    );
                                    if action.reset_columns {
                                        reset_columns = true;
                                    }
                                    if action.drag_started {
                                        let start_x = ui.pointer().map(|(x, _)| x).unwrap_or(0.0);
                                        drag_start = Some((i, start_x, header_available));
                                    }
                                    if action.sort_clicked {
                                        sort_clicked = Some(column);
                                    }
                                }
                            });
                        let parent_enabled = parent_url.is_some();
                        let parent_hover = palette.hover_bg;
                        let ((), parent_resp) = ui
                            .row()
                            .w_fill()
                            .h(34.0)
                            .px(8.0)
                            .gap(0.0)
                            .items_center()
                            .rounded(6.0)
                            .bg(color(palette.popup_bg))
                            .hover(move |style| {
                                if parent_enabled {
                                    style.bg(color(parent_hover))
                                } else {
                                    style
                                }
                            })
                            .children_with_response(|ui| {
                                ui.icon(IconName::ArrowUp).size(16.0).text_color(color(
                                    if parent_enabled {
                                        palette.folder
                                    } else {
                                        palette.dim
                                    },
                                ));
                                ui.container(Style::row().w(6.0)).children(|_| {});
                                ui.text("返回上一层")
                                    .aria_label("返回上一层")
                                    .w_fill()
                                    .text_size(15.0)
                                    .text_color(color(if parent_enabled {
                                        palette.text
                                    } else {
                                        palette.dim
                                    }));
                            });
                        if parent_enabled && parent_resp.clicked() && parent_resp.clicks() >= 2 {
                            parent_go = true;
                        }
                        if let Some(err) = &error {
                            ui.container(Style::column().fill().p(14.0).gap(6.0))
                                .children(|ui| {
                                    ui.icon(IconName::Alert)
                                        .size(28.0)
                                        .text_color(color(palette.error));
                                    ui.text("读取失败")
                                        .font_bold()
                                        .text_color(color(palette.error));
                                    for line in err.lines() {
                                        ui.text(line)
                                            .text_size(13.5)
                                            .text_color(color(palette.muted));
                                    }
                                });
                        } else if loading && self.browser_items.is_empty() {
                            ui.container(
                                Style::column()
                                    .fill()
                                    .items_center()
                                    .justify_center()
                                    .gap(6.0),
                            )
                            .children(|ui| {
                                ui.icon(IconName::Loader)
                                    .size(28.0)
                                    .text_color(color(palette.muted));
                                ui.text("正在加载目录…")
                                    .text_size(14.0)
                                    .text_color(color(palette.muted));
                            });
                        } else if items.is_empty() {
                            let search_active = !self.browser_search.query.trim().is_empty();
                            ui.container(
                                Style::column()
                                    .fill()
                                    .items_center()
                                    .justify_center()
                                    .gap(6.0),
                            )
                            .children(|ui| {
                                if search_active {
                                    ui.icon(IconName::Search)
                                        .size(28.0)
                                        .text_color(color(palette.dim));
                                    ui.text("没有匹配的条目")
                                        .text_size(14.0)
                                        .text_color(color(palette.muted));
                                    ui.text("按 Esc 或点击清除按钮恢复完整列表")
                                        .text_size(13.0)
                                        .text_color(color(palette.dim));
                                } else {
                                    ui.icon(IconName::Inbox)
                                        .size(30.0)
                                        .text_color(color(palette.dim));
                                    ui.text("空目录")
                                        .text_size(14.0)
                                        .text_color(color(palette.muted));
                                }
                            });
                        } else {
                            let resp = ui
                                .list(items.len())
                                .row_height(browser_row_height)
                                .fill()
                                .show(|ui, row| {
                                    let item = &items[row];
                                    let is_selected =
                                        selected_url.as_deref() == Some(item.url.as_str());
                                    let bg = if is_selected {
                                        palette.up_cur_bg
                                    } else {
                                        palette.popup_bg
                                    };
                                    let aria_name = if item.is_dir() {
                                        format!("▸ {}", item.name)
                                    } else {
                                        format!("  {}", item.name)
                                    };
                                    let ((), resp) = ui
                                        .row()
                                        .w_fill()
                                        .h(34.0)
                                        .px(8.0)
                                        .gap(0.0)
                                        .items_center()
                                        .rounded(6.0)
                                        .bg(color(bg))
                                        .children_with_response(|ui| {
                                            ui.icon(file_icon(&item.name, item.is_dir()))
                                                .size(16.0)
                                                .text_color(color(if item.is_dir() {
                                                    palette.folder
                                                } else {
                                                    palette.muted
                                                }));
                                            ui.container(Style::row().w(6.0)).children(|_| {});
                                            ui.text(item.name.as_str())
                                                .aria_label(aria_name)
                                                .w((column_widths[0] - 22.0).max(0.0))
                                                .text_size(15.0)
                                                .text_color(color(palette.text))
                                                .truncate();
                                            ui.text(svnwb_core::xml::file_suffix(&item.name))
                                                .w(column_widths[1])
                                                .text_size(13.5)
                                                .text_color(color(palette.dim))
                                                .truncate();
                                            ui.text(item.revision.as_str())
                                                .w(column_widths[2])
                                                .mono()
                                                .text_size(13.5)
                                                .text_color(color(palette.muted))
                                                .truncate();
                                            ui.text(item.author.as_str())
                                                .w(column_widths[3])
                                                .text_size(13.5)
                                                .text_color(color(palette.muted))
                                                .truncate();
                                            ui.text(svnwb_core::xml::fmt_size(
                                                (!item.size.is_empty())
                                                    .then_some(item.size.as_str()),
                                            ))
                                            .w(column_widths[4])
                                            .text_size(13.5)
                                            .text_color(color(palette.muted))
                                            .truncate();
                                            ui.text(svnwb_core::xml::fmt_date(&item.date))
                                                .w(column_widths[5])
                                                .text_size(13.5)
                                                .text_color(color(palette.muted))
                                                .truncate();
                                        });
                                    row_resp.insert(item.url.clone(), resp);
                                    if resp.secondary_clicked() {
                                        list_actions.push((2, row));
                                    } else if resp.clicked() {
                                        if resp.clicks() >= 2 {
                                            list_actions.push((1, row));
                                        } else {
                                            list_actions.push((0, row));
                                        }
                                    }
                                });
                            if let Some(row) = scroll_row {
                                ui.scroll_to_row(&resp, row);
                            }
                            list_resp = Some(resp);
                        }
                    });
                card_resp = Some(right_resp);
            });
            self.browser_row_resp = row_resp;
            self.browser_tree_resp = tree_resp;
            self.browser_card_resp = card_resp;
            self.browser_list_resp = list_resp;
            if let Some((start_x, start_width)) = tree_drag_start {
                self.browser_tree_drag = Some(BrowserTreeDrag {
                    start_x,
                    start_width,
                });
            }
            if let Some(width) = tree_drag_persist
                && let Some(config) = &mut self.config
                && let Err(err) = config.set_browser_tree_width(width.round() as i32)
            {
                self.append_log(LogKind::Warn, format!("保存目录树宽度失败: {err}"));
            }
            if let Some(collapsed) = toggle_tree {
                self.browser_tree_collapsed = collapsed;
                self.browser_tree_drag = None;
                if let Some(config) = &mut self.config
                    && let Err(err) = config.set_browser_tree_collapsed(collapsed)
                {
                    self.append_log(LogKind::Warn, format!("保存目录树折叠状态失败: {err}"));
                }
                ui.request_repaint();
            }
            if self.browser_tree_reveal.is_some()
                && (tree_reveal_visible || (tree_reveal_row.is_none() && !self.browser_busy()))
            {
                self.browser_tree_reveal = None;
            }
            if reset_columns {
                self.browser_columns.reset();
                self.browser_column_drag = None;
            } else if let Some((boundary, start_x, available)) = drag_start {
                self.browser_columns = columns_snapshot.clone();
                self.browser_column_drag = Some(BrowserColumnDrag {
                    boundary,
                    start_x,
                    available,
                    start_layout: columns_snapshot,
                });
            }
            if let Some(column) = sort_clicked
                && !drag_was_active
                && !reset_columns
            {
                self.toggle_browser_sort(column);
                ui.request_repaint();
            }
            // 应用树操作
            for (is_toggle, url) in tree_actions {
                if is_toggle {
                    self.clear_browser_menus();
                    if self.browser_expanded.contains(&url) {
                        self.browser_expanded.remove(&url);
                    } else {
                        self.browser_expanded.insert(url.clone());
                        self.browser_ensure_loaded(&url);
                    }
                } else {
                    self.browser_navigate_dir(&url);
                }
            }
            // 应用列表操作
            let mut ctx_new: Option<String> = None;
            let mut open_item: Option<BrowserItem> = search_open_item;
            let mut select_url: Option<String> = None;
            for (kind, row) in list_actions {
                if let Some(item) = items.get(row) {
                    match kind {
                        0 => select_url = Some(item.url.clone()),
                        1 => open_item = Some(item.clone()),
                        _ => ctx_new = Some(item.url.clone()),
                    }
                }
            }
            let tree_ctx_opened = tree_ctx_new.is_some();
            let list_ctx_opened = ctx_new.is_some();
            if let Some((url, part)) = tree_ctx_new {
                self.clear_browser_menus();
                self.browser_tree_ctx_url = Some(url);
                self.browser_tree_ctx_part = part;
            }
            if let Some(url) = select_url {
                self.browser_selected = Some(url.clone());
                if !self.browser_search.query.trim().is_empty()
                    && let Some(index) = items.iter().position(|item| item.url == url)
                {
                    self.browser_search.current = index;
                }
                self.clear_browser_menus();
            }
            if let Some(url) = ctx_new {
                self.clear_browser_menus();
                self.browser_selected = Some(url.clone());
                if !self.browser_search.query.trim().is_empty()
                    && let Some(index) = items.iter().position(|item| item.url == url)
                {
                    self.browser_search.current = index;
                }
                self.browser_ctx_url = Some(url);
            }
            if let Some(item) = open_item {
                if item.is_dir() {
                    self.browser_navigate_dir(&item.url);
                } else {
                    self.open_cat(item.url.clone());
                }
            }
            if parent_go && let Some(parent) = parent_url.as_deref() {
                self.browser_navigate_dir(parent);
            }
            if !tree_ctx_opened && !list_ctx_opened {
                if list_resp.is_some_and(|resp| resp.secondary_clicked()) {
                    self.clear_browser_menus();
                    self.browser_blank_ctx = Some(BrowserBlankSource::List);
                } else if card_resp.is_some_and(|resp| resp.secondary_clicked()) {
                    self.clear_browser_menus();
                    self.browser_blank_ctx = Some(BrowserBlankSource::Card);
                }
            }
            // 左侧目录树右键菜单
            if let Some(ctx_url) = self.browser_tree_ctx_url.clone() {
                let part = self.browser_tree_ctx_part;
                let resp = self
                    .browser_tree_resp
                    .get(&ctx_url)
                    .map(|responses| match part {
                        BrowserTreePart::Row => responses.row,
                        BrowserTreePart::Label => responses.label,
                        BrowserTreePart::Arrow => responses.arrow,
                    });
                if let Some(resp) = resp {
                    let is_collection = self.browser_collection_roots.contains(&ctx_url);
                    let mut menu_action: Option<BrowserMenuAction> = None;
                    let menu = ui.context_menu(&resp).children(|ui| {
                        if !is_collection
                            && ui
                                .menu_item("检出到…")
                                .icon(IconName::DownloadLine)
                                .clicked()
                        {
                            menu_action = Some(BrowserMenuAction::Checkout(ctx_url.clone()));
                        }
                        if !is_collection
                            && ui.menu_item("导出到…").icon(IconName::UploadLine).clicked()
                        {
                            menu_action = Some(BrowserMenuAction::Export(ctx_url.clone()));
                        }
                        if ui
                            .menu_item("查看提交记录")
                            .icon(IconName::History)
                            .disabled(is_collection)
                            .clicked()
                        {
                            menu_action = Some(BrowserMenuAction::ViewLog(ctx_url.clone()));
                        }
                        ui.menu_separator();
                        if ui.menu_item("刷新此节点").icon(IconName::Refresh).clicked() {
                            menu_action = Some(BrowserMenuAction::Refresh(ctx_url.clone()));
                        }
                        if ui.menu_item("复制地址").icon(IconName::Copy).clicked() {
                            menu_action = Some(BrowserMenuAction::Copy(ctx_url.clone()));
                        }
                    });
                    if let Some(action) = menu_action {
                        self.clear_browser_menus();
                        self.on_browser_action(ui, action);
                    } else {
                        let _ = menu;
                    }
                } else {
                    self.browser_tree_ctx_url = None;
                }
            }
            // 右侧条目行右键菜单（每帧用该行最新响应继续声明）
            if let Some(ctx_url) = self.browser_ctx_url.clone() {
                if let Some(resp) = self.browser_row_resp.get(&ctx_url).copied() {
                    let is_collection = self.browser_collection_roots.contains(&ctx_url);
                    let is_dir = self
                        .browser_items
                        .iter()
                        .find(|i| i.url == ctx_url)
                        .map(BrowserItem::is_dir)
                        .unwrap_or(true);
                    let mut menu_action: Option<BrowserMenuAction> = None;
                    let menu = ui.context_menu(&resp).children(|ui| {
                        if is_dir
                            && !is_collection
                            && ui
                                .menu_item("检出到…")
                                .icon(IconName::DownloadLine)
                                .clicked()
                        {
                            menu_action = Some(BrowserMenuAction::Checkout(ctx_url.clone()));
                        }
                        if !is_collection
                            && ui.menu_item("导出到…").icon(IconName::UploadLine).clicked()
                        {
                            menu_action = Some(BrowserMenuAction::Export(ctx_url.clone()));
                        }
                        if !is_dir
                            && !is_collection
                            && ui.menu_item("查看内容").icon(IconName::Eye).clicked()
                        {
                            menu_action = Some(BrowserMenuAction::ViewCat(ctx_url.clone()));
                        }
                        if ui
                            .menu_item("查看提交记录")
                            .icon(IconName::History)
                            .disabled(is_collection)
                            .clicked()
                        {
                            menu_action = Some(BrowserMenuAction::ViewLog(ctx_url.clone()));
                        }
                        ui.menu_separator();
                        if is_dir && ui.menu_item("刷新此节点").icon(IconName::Refresh).clicked()
                        {
                            menu_action = Some(BrowserMenuAction::Refresh(ctx_url.clone()));
                        }
                        if ui.menu_item("复制地址").icon(IconName::Copy).clicked() {
                            menu_action = Some(BrowserMenuAction::Copy(ctx_url.clone()));
                        }
                    });
                    if let Some(action) = menu_action {
                        self.clear_browser_menus();
                        self.on_browser_action(ui, action);
                    } else {
                        let _ = menu;
                    }
                } else {
                    self.browser_ctx_url = None;
                }
            }
            // 右侧列表空白区域右键菜单
            if let Some(source) = self.browser_blank_ctx {
                let target = match source {
                    BrowserBlankSource::Card => self.browser_card_resp,
                    BrowserBlankSource::List => self.browser_list_resp,
                };
                if let Some(resp) = target {
                    let parent = self.browser_parent_url();
                    let url = self.browser_url.clone();
                    let is_collection_root = self
                        .browser_collection_roots
                        .contains(url.trim_end_matches('/'));
                    let mut menu_action: Option<BrowserMenuAction> = None;
                    let mut go_parent = false;
                    let menu = ui.context_menu(&resp).children(|ui| {
                        if ui
                            .menu_item("返回上一层")
                            .icon(IconName::ArrowUp)
                            .disabled(parent.is_none())
                            .clicked()
                        {
                            go_parent = true;
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item("查看提交记录")
                            .icon(IconName::History)
                            .disabled(url.is_empty() || is_collection_root)
                            .clicked()
                        {
                            menu_action = Some(BrowserMenuAction::ViewLog(url.clone()));
                        }
                        if ui
                            .menu_item("刷新当前目录")
                            .icon(IconName::Refresh)
                            .disabled(url.is_empty())
                            .clicked()
                        {
                            menu_action = Some(BrowserMenuAction::Refresh(url.clone()));
                        }
                        if ui
                            .menu_item("复制当前地址")
                            .icon(IconName::Copy)
                            .disabled(url.is_empty())
                            .clicked()
                        {
                            menu_action = Some(BrowserMenuAction::Copy(url.clone()));
                        }
                    });
                    if go_parent {
                        self.clear_browser_menus();
                        if let Some(parent) = parent.as_deref() {
                            self.browser_navigate_dir(parent);
                        }
                    } else if let Some(action) = menu_action {
                        self.clear_browser_menus();
                        self.on_browser_action(ui, action);
                    } else {
                        let _ = menu;
                    }
                } else {
                    self.browser_blank_ctx = None;
                }
            }
            if let Some(action) = toolbar_action {
                self.on_browser_action(ui, action);
            }
            self.draw_log_panel(ui, palette);
        });
    }

    /// 检出内容树的自绘复选框：20px 方框 + 28px 命中区，避免小字号字符发虚。
    fn checkout_checkbox(ui: &mut Ui<'_>, checked: bool, palette: &Palette, row_bg: Rgb) -> bool {
        let palette = palette.clone();
        let aria = if checked { "☑" } else { "☐" };
        ui.canvas(28.0, 28.0)
            .aria_role(Role::Button)
            .aria_label(aria)
            .paint(move |p| {
                let (w, h) = p.size();
                let hovered = p.response().hovered();
                let side = 20.0;
                let x = (w - side) / 2.0;
                let y = (h - side) / 2.0;
                let rect = Rect::new(x, y, side, side);
                if checked {
                    let fill = if hovered {
                        palette.accent_fill_hover
                    } else {
                        palette.accent_fill
                    };
                    p.rounded(rect, 5.0, color(fill));
                    let tick = color(palette.on_accent);
                    p.line((x + 4.8, y + 10.2), (x + 8.6, y + 14.0), 2.4, tick);
                    p.line((x + 8.6, y + 14.0), (x + 15.2, y + 6.0), 2.4, tick);
                } else {
                    let border = if hovered {
                        palette.accent
                    } else {
                        palette.border_strong
                    };
                    p.rounded(rect, 5.0, color(border));
                    p.rounded(
                        Rect::new(x + 1.8, y + 1.8, side - 3.6, side - 3.6),
                        3.6,
                        color(row_bg),
                    );
                }
            })
            .clicked()
    }

    fn draw_checkout_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let row_height = ui.theme().row_height;
        let Some(mut state) = self.checkout.take() else {
            return;
        };
        self.refresh_checkout_local(&mut state);
        let key = "checkout";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let rows = Self::checkout_rows(&state);
        let mut cancel = false;
        let mut confirm = false;
        let mut pending_urls: Vec<String> = Vec::new();
        let mut changed = false;
        let mut browse_folder = false;
        let palette = palette.clone();
        let title = format!("检出 / 更新 · {}", short_url(&state.url));
        let _ = ui.dialog(key).w(780.0).title(title).children(|ui| {
            ui.text(decode_svn_url(&state.url))
                .text_sm()
                .text_color(color(palette.muted))
                .truncate();
            let mut bulk: Option<CheckoutUiAction> = None;
            ui.column().w_fill().gap(8.0).children(|ui| {
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text("本地目录").text_color(color(palette.text));
                    let _ = ui
                        .text_input(&mut state.dst)
                        .w_fill()
                        .aria_label("本地目录")
                        .placeholder("/path/to/local/checkout");
                    if ui
                        .button("浏览")
                        .icon(IconName::FolderOpen)
                        .outline()
                        .small()
                        .tooltip("选择本地目录")
                        .clicked()
                    {
                        browse_folder = true;
                    }
                });
                if !state.notice.is_empty() {
                    let notice_color = match state.local_kind {
                        LocalKind::Other | LocalKind::Unknown | LocalKind::File => {
                            palette.tree.deleted
                        }
                        LocalKind::Same => palette.log.info,
                        _ => palette.muted,
                    };
                    ui.text(state.notice.as_str())
                        .text_sm()
                        .text_color(color(notice_color));
                }
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    if ui.button("全部勾选").outline().small().clicked() {
                        bulk = Some(CheckoutUiAction::SelectAll);
                    }
                    if ui.button("全部取消").outline().small().clicked() {
                        bulk = Some(CheckoutUiAction::SelectNone);
                    }
                    if ui.button("反选").outline().small().clicked() {
                        bulk = Some(CheckoutUiAction::Invert);
                    }
                    ui.spacer();
                    let total = state.nodes.len();
                    let checked = state.nodes.values().filter(|n| n.checked).count();
                    ui.text(format!("已勾选 {checked}/{total}"))
                        .text_sm()
                        .text_color(color(palette.muted));
                });
            });
            ui.column()
                .w_fill()
                .h(300.0)
                .bg(color(palette.surface))
                .border(1.0, color(palette.border))
                .rounded(8.0)
                .children(|ui| {
                    if state.loading_root && rows.is_empty() {
                        ui.container(Style::column().fill().p(10.0)).children(|ui| {
                            ui.text("（加载中…）").text_color(color(palette.muted));
                        });
                        return;
                    }
                    if rows.is_empty() {
                        ui.container(Style::column().fill().p(10.0)).children(|ui| {
                            ui.text("（空目录）").text_color(color(palette.muted));
                        });
                        return;
                    }
                    let rows_snapshot = rows.clone();
                    let mut actions: Vec<CheckoutUiAction> = Vec::new();
                    let _ = ui
                        .list(rows_snapshot.len())
                        .row_height(row_height)
                        .fill()
                        .show(|ui, idx| {
                            let row = &rows_snapshot[idx];
                            let selected = state.selected.as_deref() == Some(row.rel.as_str());
                            let bg = if selected {
                                palette.up_cur_bg
                            } else {
                                palette.surface
                            };
                            let mut do_select = false;
                            let mut do_toggle = false;
                            let mut do_expand = false;
                            ui.row()
                                .w_fill()
                                .h(34.0)
                                .gap(4.0)
                                .items_center()
                                .bg(color(bg))
                                .children(|ui| {
                                    ui.container(Style::row().w(row.depth as f32 * 14.0 + 4.0))
                                        .children(|_| {});
                                    if row.is_dir {
                                        let arrow = if row.loading {
                                            "…"
                                        } else if row.expanded {
                                            "▾"
                                        } else {
                                            "▸"
                                        };
                                        if ui.button(arrow).ghost().small().clicked() {
                                            do_expand = true;
                                        }
                                    } else {
                                        ui.container(Style::row().w(22.0)).children(|_| {});
                                    }
                                    if Self::checkout_checkbox(ui, row.checked, &palette, bg) {
                                        do_toggle = true;
                                    }
                                    ui.icon(checkout_row_icon(&row.name, row.is_dir, row.expanded))
                                        .size(16.0)
                                        .text_color(color(if row.is_dir {
                                            palette.folder
                                        } else {
                                            palette.muted
                                        }));
                                    let label = if row.loading {
                                        "（加载中…）".to_owned()
                                    } else if row.error.is_some() {
                                        format!("{}（读取失败）", row.name)
                                    } else if row.is_dir {
                                        format!("{}/", row.name)
                                    } else {
                                        row.name.clone()
                                    };
                                    let response = ui.button(label).ghost().small().response();
                                    if response.clicked() {
                                        if response.clicks() >= 2 && row.is_dir {
                                            do_expand = true;
                                        } else {
                                            do_select = true;
                                        }
                                    }
                                });
                            if do_toggle {
                                actions.push(CheckoutUiAction::Toggle(row.rel.clone()));
                            } else if do_expand {
                                actions.push(CheckoutUiAction::Expand(row.rel.clone()));
                            } else if do_select {
                                actions.push(CheckoutUiAction::Select(row.rel.clone()));
                            }
                        });
                    for action in actions {
                        changed = true;
                        match action {
                            CheckoutUiAction::Select(rel) => state.selected = Some(rel),
                            CheckoutUiAction::Toggle(rel) => {
                                if let Some(url) = Self::apply_checkout_toggle(&mut state, &rel) {
                                    pending_urls.push(url);
                                }
                            }
                            CheckoutUiAction::Expand(rel) => {
                                if let Some(node) = state.nodes.get_mut(&rel) {
                                    node.expanded = !node.expanded;
                                    if node.expanded
                                        && node.is_dir
                                        && !node.children_loaded
                                        && !node.loading
                                    {
                                        node.loading = true;
                                        node.error = None;
                                        let url = node.url.clone();
                                        pending_urls.push(url);
                                    }
                                }
                            }
                            CheckoutUiAction::SelectAll
                            | CheckoutUiAction::SelectNone
                            | CheckoutUiAction::Invert => {}
                        }
                    }
                    if let Some(action) = bulk {
                        changed = true;
                        match action {
                            CheckoutUiAction::SelectAll => {
                                for node in state.nodes.values_mut() {
                                    node.checked = true;
                                }
                            }
                            CheckoutUiAction::SelectNone => {
                                for node in state.nodes.values_mut() {
                                    node.checked = false;
                                }
                            }
                            CheckoutUiAction::Invert => {
                                for node in state.nodes.values_mut() {
                                    node.checked = !node.checked;
                                }
                            }
                            _ => {}
                        }
                    }
                });
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text("勾选=下载，取消勾选=排除；单击只选中，点复选框或展开箭头")
                    .text_sm()
                    .text_color(color(palette.muted))
                    .truncate();
                ui.spacer();
            });
            let can_confirm = state.local_kind.can_proceed() && !state.dst.trim().is_empty();
            ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                if ui.button("取消").outline().clicked() {
                    cancel = true;
                }
                let label = if state.local_kind.is_update() {
                    "更新到所选"
                } else {
                    "开始下载"
                };
                if ui.button(label).primary().disabled(!can_confirm).clicked() {
                    confirm = true;
                }
            });
        });
        let dismissed = ui.dialog_dismissed(key);
        if confirm || cancel || dismissed {
            ui.close_dialog(key);
            if confirm {
                self.checkout = None;
                self.checkout_confirm(state);
            } else {
                self.checkout = None;
                self.status_text = "已取消检出/更新".into();
            }
            ui.request_repaint();
            return;
        }
        if browse_folder {
            let mut dialog = FileDialog::open_folder().title("选择检出目录");
            let current = state.dst.trim();
            if !current.is_empty() {
                let path = PathBuf::from(current);
                if path.is_dir() {
                    dialog = dialog.directory(path);
                }
            }
            ui.show_file_dialog("checkout_folder", dialog);
            self.checkout = Some(state);
            ui.request_repaint();
            return;
        }
        for url in pending_urls {
            self.browser_pending += 1;
            self.browser.list(&url, self.trust_cert);
        }
        if changed {
            ui.request_repaint();
        }
        self.checkout = Some(state);
    }

    fn draw_cat_window(&mut self, ui: &mut Ui<'_>) {
        let Some(mut cat) = self.cat.take() else {
            // 数据已清空但窗口仍存在（例如读取失败或主窗口收尾），直接关掉独立窗口。
            ui.close_window();
            return;
        };
        let palette = self.current_palette();
        let (text, _enc, note, binary) = cat_display(&cat.raw, cat.encoding);
        let loading = cat.loading;
        let searchable = !loading && !binary;
        let mut shown = if loading {
            "正在读取…".to_owned()
        } else {
            text
        };
        let syntax_palette = syntax_colors(&palette);
        let syntax_cache = if searchable {
            match cat.syntax.take() {
                Some(cache) if cache.encoding == cat.encoding => cache,
                _ => {
                    let language = language_for_url(&cat.url, &shown);
                    CatSyntax {
                        encoding: cat.encoding,
                        tokens: tokenize(language, &shown),
                    }
                }
            }
        } else {
            cat.syntax = None;
            CatSyntax {
                encoding: cat.encoding,
                tokens: Vec::new(),
            }
        };
        let mut close = false;
        let mut encoding_choice: Option<Option<&'static str>> = None;
        let mut search_dirty = false;
        let mut jump_to: Option<std::ops::Range<usize>> = None;
        let tail = short_url(&cat.url);
        let title = format!("查看内容 · {tail}");
        ui.set_title(title.as_str());
        let match_bg = color(palette.warning).alpha(0.30);
        let current_bg = color(palette.accent).alpha(0.55);
        let (window_width, window_height) = ui.window_size();
        let maximized = ui.window_maximized();
        let fullscreen = ui.window_fullscreen();
        ui.column()
            .fill()
            .bg(color(palette.frame_bg))
            .p(20.0)
            .gap(16.0)
            .children(|ui| {
                ui.text(decode_svn_url(&cat.url))
                    .mono()
                    .text_size(14.0)
                    .text_color(color(palette.muted))
                    .truncate();
                let mut matches = Vec::new();
                if searchable {
                    ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                        let focus_search = ui.shortcut_pressed(Shortcut::command('f'));
                        let input = ui
                            .text_input(&mut cat.search.query)
                            .w_fill()
                            .small()
                            .aria_label("搜索内容")
                            .placeholder("搜索内容（Enter 下一个，Shift+Enter 上一个）")
                            .icon(IconName::Search)
                            .clearable()
                            .response();
                        if focus_search {
                            ui.focus(&input);
                        }
                        let query_changed = input.changed();
                        matches = find_matches(&shown, &cat.search.query);
                        let total = matches.len();
                        cat.search.normalize(total, query_changed);
                        if query_changed && !matches.is_empty() {
                            jump_to = matches.first().cloned();
                        }
                        let mut step = None;
                        if input.submitted() {
                            step = Some(!ui.input().shift);
                        }
                        if !cat.search.query.is_empty() {
                            let label =
                                match_counter_label(&cat.search.query, total, cat.search.current);
                            ui.text(label.as_str())
                                .text_sm()
                                .text_color(color(if total == 0 {
                                    palette.error
                                } else {
                                    palette.muted
                                }));
                        }
                        if ui
                            .button("上一个")
                            .icon(IconName::ArrowUp)
                            .outline()
                            .small()
                            .disabled(total == 0)
                            .clicked()
                        {
                            step = Some(false);
                        }
                        if ui
                            .button("下一个")
                            .icon(IconName::ArrowDown)
                            .outline()
                            .small()
                            .disabled(total == 0)
                            .clicked()
                        {
                            step = Some(true);
                        }
                        if let Some(forward) = step
                            && let Some(next) = step_match(total, cat.search.current, forward)
                        {
                            cat.search.current = next;
                            jump_to = matches.get(next).cloned();
                        }
                        if query_changed || step.is_some() {
                            search_dirty = true;
                        }
                    });
                }
                let area = {
                    let mut builder = Some(
                        ui.textarea(&mut shown)
                            .read_only()
                            .mono()
                            .no_wrap()
                            .w_fill()
                            .h_fill(),
                    );
                    if searchable {
                        for_each_visible_token(&syntax_cache.tokens, &matches, |range, kind| {
                            let input = builder.take().expect("textarea builder");
                            builder =
                                Some(input.text_color_range(range, syntax_palette.for_token(kind)));
                        });
                        for (index, range) in matches.iter().enumerate() {
                            let highlight = if index == cat.search.current {
                                current_bg
                            } else {
                                match_bg
                            };
                            let input = builder.take().expect("textarea builder");
                            builder = Some(input.highlight(range.clone(), highlight));
                        }
                    }
                    builder.take().expect("textarea builder").response()
                };
                if let Some(range) = jump_to.take() {
                    ui.select_text(&area, range);
                }
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text(note.as_str())
                        .text_sm()
                        .text_color(color(palette.muted))
                        .truncate();
                    ui.spacer();
                    ui.text("只读预览 · Ctrl+F 搜索")
                        .text_size(13.0)
                        .text_color(color(palette.dim));
                    let enc_btn = ui.button("编码").outline().small().w(84.0).response();
                    let current = cat.encoding;
                    let _ = ui.dropdown_menu(&enc_btn).align(Align::End).children(|ui| {
                        let auto = ui.menu_item("自动识别");
                        let auto = if current.is_none() {
                            auto.icon(IconName::Check)
                        } else {
                            auto
                        };
                        if auto.clicked() {
                            encoding_choice = Some(None);
                        }
                        for (enc_key, label) in CAT_ENCODING_CHOICES {
                            let item = ui.menu_item(label);
                            let item = if current == Some(enc_key) {
                                item.icon(IconName::Check)
                            } else {
                                item
                            };
                            if item.clicked() {
                                encoding_choice = Some(Some(enc_key));
                            }
                        }
                    });
                });
            });
        if !close && ui.key_pressed(Key::Escape) {
            close = true;
        }
        if close {
            self.cat = None;
            self.cat_open_request = false;
            ui.close_window();
            return;
        }
        if search_dirty {
            ui.request_repaint();
        }
        if let Some(choice) = encoding_choice {
            cat.encoding = choice;
            cat.search.current = 0;
            cat.syntax = None;
            ui.request_repaint();
        } else {
            cat.syntax = Some(syntax_cache);
        }
        self.cat = Some(cat);
        // 与差异窗口一致：记录普通尺寸/位置和最大化/全屏状态；最大化/全屏期间
        // 不覆盖已保存的普通几何，下次打开按上次状态还原。
        let (width, height) = (window_width, window_height);
        let position = ui.window_position();
        self.persist_cat_window_geometry(width, height, position, maximized, fullscreen);
    }

    fn draw_diff_window(&mut self, ui: &mut Ui<'_>) {
        let Some(mut diff) = self.diff_view.take() else {
            // 数据已清空但窗口仍存在（例如关闭主窗口后的收尾），直接关掉独立窗口。
            ui.close_window();
            return;
        };
        let palette = self.current_palette();
        let row_height = ui.theme().row_height;
        let total = diff.lines.len();
        let truncated = total > 20_000;
        let document = Rc::clone(&diff.document);
        let mut close = false;
        let mut search_dirty = false;
        let mut change_dirty = false;
        let mut jump_line = diff.pending_jump.take();
        let mut jump_pulse_row: Option<usize> = None;
        let title = format!("差异对比 · {}", diff.title);
        ui.set_title(title.as_str());
        let match_bg = color(palette.warning).alpha(0.30);
        let current_bg = color(palette.accent).alpha(0.55);
        let (window_width, window_height) = ui.window_size();
        let maximized = ui.window_maximized();
        let fullscreen = ui.window_fullscreen();
        ui.column()
            .fill()
            .bg(color(palette.frame_bg))
            .p(20.0)
            .gap(16.0)
            .children(|ui| {
                let change_count = document.change_count();
                let selected_change = diff.selected_change;
                let change_label = if change_count == 0 {
                    "无修改点".to_owned()
                } else {
                    format!(
                        "修改点 {}/{}",
                        selected_change.map_or(0, |index| index + 1),
                        change_count
                    )
                };
                let can_prev = selected_change.is_some_and(|index| index > 0);
                let can_next = change_count > 0
                    && selected_change.is_none_or(|index| index + 1 < change_count);
                let mut change_step: Option<bool> = None;
                ui.row().w_fill().gap(10.0).items_center().children(|ui| {
                    ui.row()
                        .h(22.0)
                        .px(7.0)
                        .gap(4.0)
                        .items_center()
                        .bg(color(palette.diff.added_bg))
                        .rounded(5.0)
                        .children(|ui| {
                            ui.icon(IconName::Plus)
                                .size(12.0)
                                .text_color(color(palette.diff.added_fg));
                            ui.text(format!("+{}", diff.stats.added))
                                .mono()
                                .text_size(13.5)
                                .text_color(color(palette.diff.added_fg));
                        });
                    ui.row()
                        .h(22.0)
                        .px(7.0)
                        .gap(4.0)
                        .items_center()
                        .bg(color(palette.diff.deleted_bg))
                        .rounded(5.0)
                        .children(|ui| {
                            ui.icon(IconName::Minus)
                                .size(12.0)
                                .text_color(color(palette.diff.deleted_fg));
                            ui.text(format!("-{}", diff.stats.removed))
                                .mono()
                                .text_size(13.5)
                                .text_color(color(palette.diff.deleted_fg));
                        });
                    ui.text(format!("{} 个变更块", diff.stats.hunks))
                        .text_size(13.5)
                        .text_color(color(palette.muted));
                    ui.spacer();
                    ui.text(change_label.as_str())
                        .text_size(13.0)
                        .text_color(color(palette.muted));
                    if ui
                        .button("上一个修改点")
                        .icon(IconName::ArrowUp)
                        .outline()
                        .small()
                        .disabled(!can_prev)
                        .clicked()
                    {
                        change_step = Some(false);
                    }
                    if ui
                        .button("下一个修改点")
                        .icon(IconName::ArrowDown)
                        .outline()
                        .small()
                        .disabled(!can_next)
                        .clicked()
                    {
                        change_step = Some(true);
                    }
                    ui.text(format!("共 {total} 行"))
                        .text_size(13.0)
                        .text_color(color(palette.dim));
                });
                let mut matches = DiffMatches::default();
                if !document.rows.is_empty() {
                    ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                        let focus_search = ui.shortcut_pressed(Shortcut::command('f'));
                        let input = ui
                            .text_input(&mut diff.search.query)
                            .w_fill()
                            .small()
                            .aria_label("搜索差异")
                            .placeholder("搜索差异内容（Enter 下一个，Shift+Enter 上一个）")
                            .icon(IconName::Search)
                            .clearable()
                            .response();
                        if focus_search {
                            ui.focus(&input);
                        }
                        let query_changed = input.changed();
                        matches = DiffMatches::new(&document, &diff.search.query);
                        let total_matches = matches.len();
                        diff.search.normalize(total_matches, query_changed);
                        if query_changed && let Some(first) = matches.get(0) {
                            jump_line = Some(first.row);
                            jump_pulse_row = Some(first.row);
                        }
                        let mut step = None;
                        if input.submitted() {
                            step = Some(!ui.input().shift);
                        }
                        if !diff.search.query.is_empty() {
                            let label = match_counter_label(
                                &diff.search.query,
                                total_matches,
                                diff.search.current,
                            );
                            ui.text(label.as_str()).text_sm().text_color(color(
                                if total_matches == 0 {
                                    palette.error
                                } else {
                                    palette.muted
                                },
                            ));
                        }
                        if ui
                            .button("上一个")
                            .icon(IconName::ArrowUp)
                            .outline()
                            .small()
                            .disabled(total_matches == 0)
                            .clicked()
                        {
                            step = Some(false);
                        }
                        if ui
                            .button("下一个")
                            .icon(IconName::ArrowDown)
                            .outline()
                            .small()
                            .disabled(total_matches == 0)
                            .clicked()
                        {
                            step = Some(true);
                        }
                        if let Some(forward) = step
                            && let Some(next) =
                                step_match(total_matches, diff.search.current, forward)
                        {
                            diff.search.current = next;
                            if let Some(m) = matches.get(next) {
                                jump_line = Some(m.row);
                                jump_pulse_row = Some(m.row);
                            }
                        }
                        if query_changed || step.is_some() {
                            search_dirty = true;
                        }
                    });
                }
                if ui.shortcut_pressed(Shortcut::new(Key::Up).alt()) {
                    change_step = Some(false);
                }
                if ui.shortcut_pressed(Shortcut::new(Key::Down).alt()) {
                    change_step = Some(true);
                }
                if let Some(forward) = change_step
                    && let Some(next) = document.step_change(diff.selected_change, forward)
                {
                    diff.selected_change = Some(next);
                    if let Some(row) = document.change_row(next) {
                        jump_line = Some(row);
                        jump_pulse_row = Some(row);
                    }
                    change_dirty = true;
                }
                if let Some(row) = jump_pulse_row {
                    let row = row.min(document.rows.len().saturating_sub(1));
                    let (change, start_row, end_row) =
                        match document.rows.get(row).and_then(|row| row.change) {
                            Some(change) => {
                                let (start, end) = diff_change_block_bounds(&document, change)
                                    .unwrap_or((row, row));
                                (Some(change), start, end)
                            }
                            None => (None, row, row),
                        };
                    diff.pulse = Some(DiffJumpPulse {
                        change,
                        start_row,
                        end_row,
                        started: ui.elapsed(),
                    });
                }
                let pulse_view = if let Some(pulse) = diff.pulse {
                    let elapsed = ui.elapsed().saturating_sub(pulse.started);
                    if elapsed >= DIFF_CHANGE_PULSE {
                        diff.pulse = None;
                        None
                    } else {
                        let t = (elapsed.as_secs_f32() / DIFF_CHANGE_PULSE.as_secs_f32())
                            .clamp(0.0, 1.0);
                        // 两次柔和的呼吸式闪烁，结束后回到普通修改点样式。
                        let phase = (t * 2.0) % 1.0;
                        let intensity = (std::f32::consts::PI * phase).sin().max(0.0);
                        ui.request_repaint_after(Duration::from_millis(16));
                        Some(DiffPulseView {
                            change: pulse.change,
                            start_row: pulse.start_row,
                            end_row: pulse.end_row,
                            intensity,
                        })
                    }
                } else {
                    None
                };
                let mut cell_hits: Vec<DiffCellHit> = Vec::new();
                if document.rows.is_empty() {
                    ui.container(
                        Style::column()
                            .w_fill()
                            .h_fill()
                            .items_center()
                            .justify_center(),
                    )
                    .children(|ui| {
                        ui.icon(IconName::Check)
                            .size(28.0)
                            .text_color(color(palette.success));
                        ui.text("（没有差异）")
                            .text_size(14.5)
                            .text_color(color(palette.muted));
                    });
                } else {
                    let rows_for = Rc::clone(&document);
                    let matches_for = matches;
                    let palette_rows = palette.clone();
                    let current_index = diff.search.current;
                    let pulse_for_rows = pulse_view;
                    let selection_for_rows = diff.selection.clone();
                    let list_resp = ui
                        .column()
                        .w_fill()
                        .h_fill()
                        .bg(color(palette.card_bg))
                        .border(1.0, color(palette.border))
                        .rounded(8.0)
                        .children(|ui| {
                            draw_diff_column_header(
                                ui,
                                &palette_rows,
                                &diff.left_label,
                                &diff.right_label,
                            );
                            let hits_ref = &mut cell_hits;
                            let selection_rows = &selection_for_rows;
                            ui.list(rows_for.rows.len())
                                .row_height(row_height - 10.0)
                                .fill()
                                .show(move |ui, row_index| {
                                    let row = &rows_for.rows[row_index];
                                    draw_diff_row(
                                        ui,
                                        row_index,
                                        row,
                                        &matches_for,
                                        current_index,
                                        pulse_for_rows,
                                        &palette_rows,
                                        match_bg,
                                        current_bg,
                                        selection_rows,
                                        hits_ref,
                                    );
                                })
                        });
                    if let Some(row) = jump_line.take() {
                        let row = row.min(document.rows.len().saturating_sub(1));
                        let (start, end) = document
                            .rows
                            .get(row)
                            .and_then(|row| row.change)
                            .and_then(|change| diff_change_block_bounds(&document, change))
                            .unwrap_or((row, row));
                        let list_height = list_resp.rect().h;
                        let visible_rows = (list_height / 24.0).floor().max(1.0) as usize;
                        let block_rows = end.saturating_sub(start) + 1;
                        let target_top = if block_rows + 2 >= visible_rows {
                            start.saturating_sub(1)
                        } else {
                            let center = (start + end) / 2;
                            center.saturating_sub(visible_rows / 2)
                        };
                        ui.set_top_row(&list_resp, target_top, 0.0);
                    }
                }
                handle_diff_selection_input(ui, &document, &mut diff.selection, &cell_hits);
                if truncated {
                    ui.text(format!("差异过大，仅显示前 20000 行（共 {total} 行）"))
                        .text_size(13.5)
                        .text_color(color(palette.tree.conflicted));
                }
                ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                    ui.text("只读双栏对比 · Alt+↑ / Alt+↓ 切换修改点")
                        .text_size(13.0)
                        .text_color(color(palette.dim));
                });
            });
        if !close && ui.key_pressed(Key::Escape) {
            close = true;
        }
        if close {
            self.diff_view = None;
            self.diff_open_request = false;
            ui.close_window();
            return;
        }
        self.diff_view = Some(diff);
        if search_dirty || change_dirty {
            ui.request_repaint();
        }
        // 记录普通尺寸/位置以及最大化/全屏状态；最大化/全屏期间不覆盖用户此前调整的
        // 普通窗口几何，下次打开按上次状态还原。
        let (width, height) = (window_width, window_height);
        let position = ui.window_position();
        self.persist_diff_window_geometry(width, height, position, maximized, fullscreen);
    }

    fn draw_log_dialog(&mut self, ui: &mut Ui<'_>) {
        let row_height = ui.theme().row_height;
        // 从提交历史打开对比时保留历史弹窗状态；独立差异窗口不遮挡主窗口中的历史弹窗，
        // 仅对比请求等待期间暂不绘制，避免重复触发。
        let log_compare_pending = matches!(self.pending, Some(PendingKind::LogDiff { .. }));
        if log_compare_pending {
            return;
        }
        let Some(mut log) = self.log_view.take() else {
            return;
        };
        let key = "log_view";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let palette = self.current_palette();
        let entries = log.entries.clone();
        let selected = log.selected;
        let selected_path = log.selected_path;
        let mut select_entry: Option<usize> = None;
        let mut select_path: Option<usize> = None;
        let mut compare_whole = false;
        let mut compare_file = false;
        let mut refresh = false;
        let mut close = false;
        let mut update_selected = false;
        let mut revert_selected = false;
        let mut path_resp_map: BTreeMap<usize, Response> = BTreeMap::new();
        let mut path_ctx_new: Option<usize> = None;
        let mut ctx_compare_file = false;
        let title = format!("提交历史 · {}", log.label);
        let source_url = log.wc_url.clone();
        let _ = ui.dialog(key).w(880.0).title(title).children(|ui| {
            if !source_url.is_empty() {
                ui.text(source_url.as_str())
                    .mono()
                    .text_size(13.0)
                    .text_color(color(palette.muted))
                    .truncate();
            }
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text("条数").text_sm().text_color(color(palette.muted));
                let _ = ui
                    .text_input(&mut self.log_limit)
                    .w(64.0)
                    .aria_label("日志条数");
                if ui.button("刷新").outline().small().clicked() {
                    refresh = true;
                }
                ui.spacer();
                ui.text(format!(
                    "{} 条提交 · 最多 {} 条 · 最新在前",
                    entries.len(),
                    log.limit
                ))
                .text_sm()
                .text_color(color(palette.muted));
            });
            ui.column()
                .w_fill()
                .h(190.0)
                .bg(color(palette.head_bg))
                .border(1.0, color(palette.border))
                .rounded(8.0)
                .children(|ui| {
                    if entries.is_empty() {
                        ui.container(Style::column().fill().p(8.0)).children(|ui| {
                            ui.text("（没有提交历史）").text_color(color(palette.muted));
                        });
                        return;
                    }
                    let entries_for = entries.clone();
                    let _ = ui
                        .list(entries_for.len())
                        .row_height(row_height - 2.0)
                        .fill()
                        .show(|ui, row| {
                            let entry = &entries_for[row];
                            let bg = if selected == Some(row) {
                                palette.up_cur_bg
                            } else {
                                palette.head_bg
                            };
                            let first = entry.message.lines().next().unwrap_or("");
                            let date = svnwb_core::xml::fmt_date(&entry.date);
                            let line = format!(
                                "r{}  {}  {}  {}",
                                entry.revision,
                                entry.author,
                                date,
                                first
                            );
                            let ((), resp) = ui
                                .row()
                                .w_fill()
                                .h(32.0)
                                .px(8.0)
                                .gap(8.0)
                                .items_center()
                                .rounded(6.0)
                                .bg(color(bg))
                                .children_with_response(|ui| {
                                    ui.icon(IconName::Commit)
                                        .size(16.0)
                                        .text_color(color(if selected == Some(row) {
                                            palette.accent
                                        } else {
                                            palette.muted
                                        }));
                                    ui.text(line)
                                        .mono()
                                        .text_size(14.0)
                                        .text_color(color(palette.text))
                                        .truncate();
                                });
                            if resp.clicked() {
                                select_entry = Some(row);
                                if resp.clicks() >= 2 {
                                    compare_whole = true;
                                }
                            }
                        });
                });
            let current = select_entry.or(selected);
            let msg = current
                .and_then(|idx| entries.get(idx))
                .map(|e| e.message.clone())
                .unwrap_or_default();
            let mut msg_shown = if msg.is_empty() {
                "（无提交说明）".to_owned()
            } else {
                msg
            };
            ui.text("提交说明")
                .text_sm()
                .text_color(color(palette.muted));
            let _ = ui
                .textarea(&mut msg_shown)
                .read_only()
                .mono()
                .multiline(3)
                .w_fill();
            ui.text("改动文件")
                .text_sm()
                .text_color(color(palette.muted));
            ui.column()
                .w_fill()
                .h(116.0)
                .bg(color(palette.head_bg))
                .border(1.0, color(palette.border))
                .rounded(8.0)
                .children(|ui| {
                    let paths = current
                        .and_then(|idx| entries.get(idx))
                        .map(|e| e.paths.clone())
                        .unwrap_or_default();
                    if paths.is_empty() {
                        ui.container(Style::column().fill().p(8.0)).children(|ui| {
                            ui.text("（无改动文件）").text_color(color(palette.muted));
                        });
                        return;
                    }
                    let shown_selected = select_entry.is_none() && selected_path.is_some();
                    let sel_path = if shown_selected { selected_path } else { None };
                    let _ = ui
                        .list(paths.len())
                        .row_height(row_height - 6.0)
                        .fill()
                        .show(|ui, row| {
                            let path = &paths[row];
                            let bg = if sel_path == Some(row) {
                                palette.up_cur_bg
                            } else {
                                palette.head_bg
                            };
                            let ((), resp) = ui
                                .row()
                                .w_fill()
                                .h(28.0)
                                .px(8.0)
                                .items_center()
                                .rounded(5.0)
                                .bg(color(bg))
                                .children_with_response(|ui| {
                                    ui.text(format!("{} {}", path.action, path.path))
                                        .mono()
                                        .text_size(14.0)
                                        .text_color(color(palette.text))
                                        .truncate();
                                });
                            path_resp_map.insert(row, resp);
                            if resp.secondary_clicked() {
                                path_ctx_new = Some(row);
                            } else if resp.clicked() {
                                select_path = Some(row);
                                if resp.clicks() >= 2 {
                                    compare_file = true;
                                }
                            }
                        });
                });
            ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                let has_wc = self.current_wc().is_some();
                if ui
                    .button("更新到该版本")
                    .icon(IconName::DownloadLine)
                    .outline()
                    .small()
                    .disabled(selected.is_none() || !has_wc)
                    .clicked()
                {
                    update_selected = true;
                }
                if ui
                    .button("撤销此版本改动")
                    .icon(IconName::Rollback)
                    .outline()
                    .small()
                    .disabled(selected.is_none() || !has_wc)
                    .clicked()
                {
                    revert_selected = true;
                }
                ui.spacer();
                if ui.button("关闭").outline().clicked() {
                    close = true;
                }
                if ui.button("对比改动").primary().clicked() {
                    if select_entry.is_none() && (select_path.is_some() || selected_path.is_some())
                    {
                        compare_file = true;
                    } else {
                        compare_whole = true;
                    }
                }
            });
            ui.text(
                "双击版本对比上一版本；选中文件行双击或点“对比改动”比较单文件；也可更新到该版本或撤销该版本改动",
            )
            .text_size(13.0)
            .text_color(color(palette.muted))
            .truncate();
        });
        let dismissed = ui.dialog_dismissed(key);
        if let Some(idx) = select_entry {
            log.selected = Some(idx);
            log.selected_path = None;
            self.log_ctx_path = None;
        }
        if let Some(idx) = select_path {
            log.selected_path = Some(idx);
            self.log_ctx_path = None;
        }
        if let Some(row) = path_ctx_new {
            self.log_ctx_path = Some(row);
            log.selected_path = Some(row);
        }
        // 改动文件行右键菜单：直接对比所选文件的该版本改动。
        if let Some(row) = self.log_ctx_path {
            if let Some(resp) = path_resp_map.get(&row).copied() {
                let _ = ui.context_menu(&resp).children(|ui| {
                    if ui
                        .menu_item("对比改动")
                        .icon(IconName::ArrowLeftRight)
                        .clicked()
                    {
                        ctx_compare_file = true;
                    }
                });
            } else {
                self.log_ctx_path = None;
            }
        }
        if ctx_compare_file {
            self.log_ctx_path = None;
            let log_snapshot = log.clone();
            self.log_view = Some(log);
            self.compare_log_selected(&log_snapshot, true);
            ui.request_repaint();
            return;
        }
        if update_selected || revert_selected {
            let rev = log
                .selected
                .and_then(|idx| log.entries.get(idx))
                .map(|entry| entry.revision.clone())
                .unwrap_or_default();
            let target_url = match &log.target {
                LogRequestTarget::Url(url) => url.clone(),
                LogRequestTarget::WorkCopy(_) => log.wc_url.clone(),
            };
            ui.close_dialog(key);
            self.log_view = None;
            self.log_ctx_path = None;
            if rev.is_empty() {
                self.notify(NoticeKind::Warn, "请先选中一个版本");
            } else if update_selected {
                self.open_update_to_revision_dialog(Some(rev));
            } else {
                self.request_reverse_merge(target_url, rev);
            }
            ui.request_repaint();
            return;
        }
        if close || dismissed {
            ui.close_dialog(key);
            self.log_view = None;
            self.log_ctx_path = None;
            ui.request_repaint();
            return;
        }
        if refresh {
            ui.close_dialog(key);
            self.log_view = None;
            self.log_ctx_path = None;
            let limit = self.parse_log_limit();
            self.start_log(log.target.clone(), log.label.clone(), limit);
            ui.request_repaint();
            return;
        }
        if compare_whole {
            self.log_ctx_path = None;
            if let Some(idx) = log.selected {
                let log_snapshot = log.clone();
                self.log_view = Some(log);
                self.start_log_whole_diff(&log_snapshot, idx);
            } else {
                self.log_view = Some(log);
                self.notify(NoticeKind::Warn, "请先选中要对比的版本");
            }
            ui.request_repaint();
            return;
        }
        if compare_file {
            self.log_ctx_path = None;
            let log_snapshot = log.clone();
            self.log_view = Some(log);
            self.compare_log_selected(&log_snapshot, true);
            ui.request_repaint();
            return;
        }
        self.log_view = Some(log);
        if select_entry.is_some() || select_path.is_some() {
            ui.request_repaint();
        }
    }

    fn draw_command_palette(&mut self, ui: &mut Ui<'_>) {
        let row_height = ui.theme().row_height;
        let Some(mut state) = self.command_palette.take() else {
            return;
        };
        let key = "command_palette";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let palette = self.current_palette();
        let mut chosen: Option<PaletteCommand> = None;
        let close = false;
        let mut move_down = false;
        let mut move_up = false;
        let mut submitted = false;
        let _ = ui.dialog(key).w(640.0).title("命令面板").children(|ui| {
            let input = ui
                .text_input(&mut state.query)
                .w_fill()
                .aria_label("搜索命令")
                .placeholder("搜索命令或操作（例如：更新、日志、分支）…")
                .autofocus();
            let input_resp = input.response();
            if input_resp.submitted() {
                submitted = true;
            }
            if input_resp.changed() {
                state.selected = 0;
            }
            if ui.key_pressed(Key::Down) {
                move_down = true;
            }
            if ui.key_pressed(Key::Up) {
                move_up = true;
            }
            let query = state.query.trim().to_lowercase();
            let filtered: Vec<(PaletteCommand, IconName, &'static str)> = PaletteCommand::ALL
                .iter()
                .filter(|(_, _, title)| query.is_empty() || title.to_lowercase().contains(&query))
                .map(|(cmd, icon, title)| (*cmd, *icon, *title))
                .collect();
            if filtered.is_empty() {
                ui.container(Style::column().w_fill().p(12.0).items_center())
                    .children(|ui| {
                        ui.text("没有匹配的命令")
                            .text_size(14.5)
                            .text_color(color(palette.muted));
                    });
                return;
            }
            if move_down {
                state.selected = (state.selected + 1) % filtered.len();
            }
            if move_up {
                state.selected = (state.selected + filtered.len() - 1) % filtered.len();
            }
            state.selected = state.selected.min(filtered.len() - 1);
            if submitted {
                chosen = Some(filtered[state.selected].0);
            }
            let selected_idx = state.selected;
            let palette_rows = palette.clone();
            let _ = ui
                .list(filtered.len())
                .row_height(row_height + 4.0)
                .h(320.0)
                .show(|ui, row| {
                    let (cmd, icon, title) = filtered[row];
                    let selected = row == selected_idx;
                    let bg = if selected {
                        palette_rows.up_cur_bg
                    } else {
                        palette_rows.popup_bg
                    };
                    let ((), resp) = ui
                        .row()
                        .w_fill()
                        .h(38.0)
                        .px(8.0)
                        .gap(10.0)
                        .items_center()
                        .rounded(6.0)
                        .bg(color(bg))
                        .children_with_response(|ui| {
                            ui.icon(icon).size(18.0).text_color(color(if selected {
                                palette_rows.accent
                            } else {
                                palette_rows.muted
                            }));
                            ui.text(title)
                                .text_size(15.0)
                                .text_color(color(palette_rows.text));
                        });
                    if resp.clicked() {
                        chosen = Some(cmd);
                    }
                });
            ui.text("↑↓ 选择 · Enter 执行 · Esc 关闭")
                .text_size(13.0)
                .text_color(color(palette.dim));
        });
        let dismissed = ui.dialog_dismissed(key);
        if dismissed || close {
            ui.close_dialog(key);
            self.command_palette = None;
            ui.request_repaint();
            return;
        }
        if let Some(cmd) = chosen {
            ui.close_dialog(key);
            self.command_palette = None;
            self.execute_palette_command(ui, cmd);
            ui.request_repaint();
            return;
        }
        self.command_palette = Some(state);
        if move_down || move_up || submitted {
            ui.request_repaint();
        }
    }

    fn draw_workspace_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let Some(mut state) = self.workspace_dialog.take() else {
            return;
        };
        let key = "workspace_dialog";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let mut cancel = false;
        let mut submit = false;
        let mut browse = false;
        let mut clear_recent_wc = false;
        let mut pick_recent_wc: Option<String> = None;
        let mut recent_btn_resp: Option<Response> = None;
        let recent_wc_list = self.wc_entries.clone();
        let _ = ui
            .dialog(key)
            .w(620.0)
            .title("工作副本与仓库")
            .children(|ui| {
                ui.text("选择本地工作副本目录，保存后会自动执行 svn info 反查地址并刷新状态。")
                    .text_size(13.5)
                    .text_color(color(palette.muted));
                ui.text("工作副本路径")
                    .text_size(13.5)
                    .text_color(color(palette.muted));
                let ((), wc_row) = ui
                    .row()
                    .w_fill()
                    .gap(6.0)
                    .items_center()
                    .children_with_response(|ui| {
                        let _ = ui
                            .text_input(&mut state.wc)
                            .w_fill()
                            .aria_label("工作副本")
                            .placeholder("/path/to/working-copy")
                            .autofocus();
                        if ui
                            .button("浏览")
                            .icon(IconName::FolderOpen)
                            .outline()
                            .small()
                            .clicked()
                        {
                            browse = true;
                        }
                        recent_btn_resp = Some(
                            ui.button("最近使用")
                                .icon(IconName::History)
                                .outline()
                                .small()
                                .tooltip("选择最近使用的工作副本")
                                .response(),
                        );
                    });
                if let Some(recent_btn) = recent_btn_resp {
                    let menu_width = (recent_btn.rect().right() - wc_row.rect().x).max(192.0);
                    let current_wc = normalize_wc_path(&state.wc);
                    let _ = ui
                        .dropdown_menu(&recent_btn)
                        .align(Align::End)
                        .w(menu_width)
                        .children(|ui| {
                            if recent_wc_list.is_empty() {
                                ui.menu_item("（没有最近记录）").disabled(true);
                            } else {
                                for entry in &recent_wc_list {
                                    let is_current = entry.path == current_wc;
                                    let mut item = ui.menu_item(wc_entry_menu_label(entry)).icon(
                                        if is_current {
                                            IconName::Check
                                        } else if entry.pinned {
                                            IconName::Pin
                                        } else {
                                            IconName::FolderOpen
                                        },
                                    );
                                    if !entry.alias.trim().is_empty() {
                                        item = item.description(entry.path.as_str());
                                    }
                                    if item.clicked() {
                                        pick_recent_wc = Some(entry.path.clone());
                                    }
                                }
                                ui.menu_separator();
                                if ui.menu_item("清除最近记录").icon(IconName::Trash).clicked()
                                {
                                    clear_recent_wc = true;
                                }
                            }
                        });
                }
                if let Some(path) = pick_recent_wc {
                    state.wc = path;
                    state.url.clear();
                    ui.request_repaint();
                }
                ui.text("SVN 地址（留空则由工作副本自动读取）")
                    .text_size(13.5)
                    .text_color(color(palette.muted));
                let _ = ui
                    .text_input(&mut state.url)
                    .w_fill()
                    .aria_label("SVN 地址")
                    .placeholder("https://svn.example.com/repos/project/trunk");
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button("取消").outline().clicked() {
                        cancel = true;
                    }
                    if ui.button("保存并刷新").primary().clicked() {
                        submit = true;
                    }
                });
            });
        let dismissed = ui.dialog_dismissed(key);
        if clear_recent_wc {
            self.clear_recent_wc_history();
            self.workspace_dialog = Some(state);
            ui.request_repaint();
            return;
        }
        if browse {
            ui.show_file_dialog(
                "wc_folder",
                FileDialog::open_folder().title("选择工作副本目录"),
            );
            self.workspace_dialog = Some(state);
            ui.request_repaint();
            return;
        }
        if cancel || dismissed {
            ui.close_dialog(key);
            self.workspace_dialog = None;
            ui.request_repaint();
            return;
        }
        if submit {
            let wc = state.wc.trim().to_owned();
            let raw_url = state.url.trim().to_owned();
            let wc_changed = wc != state.initial_wc.trim();
            let url_edited = raw_url != state.initial_url.trim();
            // 改工作副本且未手动改地址时，清空地址由新工作副本自动反查，避免沿用旧仓库地址。
            let url = if wc_changed && !url_edited {
                String::new()
            } else {
                raw_url
            };
            if !wc.is_empty() && !resolve_wc_path(&wc).is_dir() {
                self.notify(NoticeKind::Warn, format!("工作副本目录不存在: {wc}"));
                self.workspace_dialog = Some(state);
                return;
            }
            let actual_wc_changed = wc != self.wc_path.trim();
            self.wc_path = wc;
            self.svn_url = url;
            self.url_auto = None;
            self.wc_ok_path = None;
            self.wc_probe_error = None;
            if wc_changed || actual_wc_changed {
                self.clear_workspace_changes();
            }
            self.save_wc_fields();
            self.reset_browser_for_wc_change();
            ui.close_dialog(key);
            self.workspace_dialog = None;
            if self.preview_data {
                self.status_text = "已保存工作副本设置".into();
            } else if self.wc_path.trim().is_empty() {
                self.status_text = "就绪".into();
            } else {
                self.start_probe(ProbeOrigin::Manual);
            }
            ui.request_repaint();
            return;
        }
        self.workspace_dialog = Some(state);
    }

    fn draw_about_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let Some(mut state) = self.about_dialog.take() else {
            return;
        };
        let key = "about_dialog";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let icon = self.app_icon.clone();
        let version = env!("CARGO_PKG_VERSION");
        let update_state = self.update_check.clone();
        let update_download = self.update_download.clone();
        let mut close = false;
        let mut set_page: Option<AboutPage> = None;
        let mut open_url: Option<(String, String)> = None;
        let mut open_local: Option<(PathBuf, String)> = None;
        let mut copy_text: Option<(String, String)> = None;
        let mut check_update = false;
        let mut auto_update_check = self.update_auto_check;
        let initial_auto_update_check = self.update_auto_check;

        let _ = ui
            .dialog(key)
            .w(720.0)
            .title("关于 SVNWorkBench")
            .children(|ui| {
                match state.page {
                    AboutPage::Info => {
                        ui.row().w_fill().gap(14.0).items_center().children(|ui| {
                            ui.image(&icon).size(56, 56).alt("SVNWorkBench 图标");
                            ui.column().gap(2.0).children(|ui| {
                                ui.text(WINDOW_TITLE)
                                    .font_bold()
                                    .text_size(22.0)
                                    .text_color(color(palette.text));
                                ui.text(format!("版本 v{version} · MIT License 开源"))
                                    .text_size(13.5)
                                    .text_color(color(palette.muted));
                                ui.text(
                                    "面向国产 Linux 的原生 Subversion 桌面工作台，使用 Rust 与 CPUI 构建。",
                                )
                                .text_size(13.5)
                                .text_color(color(palette.muted));
                            });
                        });

                        ui.column()
                            .w_fill()
                            .gap(8.0)
                            .p(12.0)
                            .bg(color(palette.head_bg))
                            .rounded(10.0)
                            .children(|ui| {
                                ui.row().w_fill().items_center().children(|ui| {
                                    ui.text("版本与更新")
                                        .font_bold()
                                        .text_size(15.0)
                                        .text_color(color(palette.text));
                                    ui.spacer();
                                    ui.checkbox(&mut auto_update_check, "自动检查更新");
                                });
                                ui.text(
                                    "启动时及每天检查一次，有新版本时在右上角提示，并在后台自动下载安装包。",
                                )
                                .text_size(13.5)
                                .text_color(color(palette.muted));
                                let mut newer_url: Option<(String, String)> = None;
                                let mut newer_local: Option<(PathBuf, String)> = None;
                                match &update_state {
                                    UpdateCheckState::Idle => {
                                        ui.text("尚未检查更新")
                                            .text_size(13.5)
                                            .text_color(color(palette.muted));
                                    }
                                    UpdateCheckState::Checking => {
                                        ui.row().gap(6.0).items_center().children(|ui| {
                                            ui.spinner().size(14.0);
                                            ui.text("正在检查更新…")
                                                .text_size(13.5)
                                                .text_color(color(palette.muted));
                                        });
                                    }
                                    UpdateCheckState::UpToDate => {
                                        ui.text("SVNWorkBench 已是最新版本")
                                            .text_size(13.5)
                                            .text_color(color(palette.muted));
                                    }
                                    UpdateCheckState::Newer(info) => {
                                        let tag = &info.tag_name;
                                        let (summary, local) = match &update_download {
                                            UpdateDownloadState::Downloading {
                                                version,
                                                path,
                                                bytes,
                                            } if version == tag => {
                                                let name = path
                                                    .file_name()
                                                    .and_then(|name| name.to_str())
                                                    .unwrap_or("安装包");
                                                let progress = if *bytes > 0 {
                                                    format!("，已下载 {}", human_bytes(*bytes))
                                                } else {
                                                    String::new()
                                                };
                                                (
                                                    format!(
                                                        "有可用的新版本：{tag}，正在后台下载 {name}{progress}…"
                                                    ),
                                                    None,
                                                )
                                            }
                                            UpdateDownloadState::Ready { version, path }
                                                if version == tag =>
                                            {
                                                let name = path
                                                    .file_name()
                                                    .and_then(|name| name.to_str())
                                                    .unwrap_or("安装包");
                                                (
                                                    format!(
                                                        "有可用的新版本：{tag}，安装包已下载：{name}"
                                                    ),
                                                    Some((
                                                        path.clone(),
                                                        format!("更新安装包 {name}"),
                                                    )),
                                                )
                                            }
                                            UpdateDownloadState::Failed { version, error }
                                                if version == tag =>
                                            {
                                                (
                                                    format!(
                                                        "有可用的新版本：{tag}，自动下载安装包失败：{error}"
                                                    ),
                                                    None,
                                                )
                                            }
                                            _ => (
                                                format!(
                                                    "有可用的新版本：{tag}，点击右上角的「更新」打开下载页"
                                                ),
                                                None,
                                            ),
                                        };
                                        ui.text(summary)
                                            .font_bold()
                                            .text_size(14.0)
                                            .text_color(color(palette.accent));
                                        newer_local = local;
                                        newer_url = Some((
                                            info.html_url.clone(),
                                            "新版本发布页面".to_owned(),
                                        ));
                                    }
                                    UpdateCheckState::Failed(err) => {
                                        ui.text(format!("无法检查更新：{err}"))
                                            .text_size(13.5)
                                            .text_color(color(palette.muted));
                                    }
                                }
                                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                                    let checking =
                                        matches!(update_state, UpdateCheckState::Checking);
                                    if (newer_url.is_some() || newer_local.is_some())
                                        && ui
                                            .button("更新")
                                            .icon(IconName::DownloadLine)
                                            .primary()
                                            .small()
                                            .clicked()
                                    {
                                        if let Some(local) = newer_local {
                                            open_local = Some(local);
                                        } else if let Some(url) = newer_url {
                                            open_url = Some(url);
                                        }
                                    }
                                    if ui
                                        .button("检查更新")
                                        .icon(IconName::Refresh)
                                        .outline()
                                        .small()
                                        .loading(checking)
                                        .disabled(checking)
                                        .clicked()
                                    {
                                        check_update = true;
                                    }
                                    if ui
                                        .button("查看 GitHub Releases")
                                        .icon(IconName::ExternalLink)
                                        .outline()
                                        .small()
                                        .clicked()
                                    {
                                        open_url = Some((
                                            about::RELEASES_URL.to_owned(),
                                            "GitHub Releases".to_owned(),
                                        ));
                                    }
                                });
                            });

                        ui.column().w_fill().gap(8.0).children(|ui| {
                            ui.text("项目与反馈")
                                .font_bold()
                                .text_size(15.0)
                                .text_color(color(palette.text));
                            about_link_row(
                                ui,
                                palette,
                                "GitHub 仓库",
                                about::REPOSITORY_URL,
                                ("打开 GitHub", "复制 GitHub"),
                                &mut open_url,
                                &mut copy_text,
                            );
                            about_link_row(
                                ui,
                                palette,
                                "Gitee 镜像",
                                about::GITEE_URL,
                                ("打开 Gitee", "复制 Gitee"),
                                &mut open_url,
                                &mut copy_text,
                            );
                            about_link_row(
                                ui,
                                palette,
                                "问题反馈",
                                about::ISSUES_URL,
                                ("提交反馈", "复制反馈链接"),
                                &mut open_url,
                                &mut copy_text,
                            );
                        });

                        ui.column()
                            .w_fill()
                            .gap(8.0)
                            .p(12.0)
                            .bg(color(palette.head_bg))
                            .rounded(10.0)
                            .children(|ui| {
                                ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                                    ui.text("开源许可与声明")
                                        .font_bold()
                                        .text_size(15.0)
                                        .text_color(color(palette.text));
                                    ui.spacer();
                                    if ui
                                        .button("查看 MIT 许可证")
                                        .icon(IconName::FileText)
                                        .outline()
                                        .small()
                                        .clicked()
                                    {
                                        set_page = Some(AboutPage::License);
                                    }
                                    if ui
                                        .button("查看第三方声明")
                                        .icon(IconName::Shield)
                                        .outline()
                                        .small()
                                        .clicked()
                                    {
                                        set_page = Some(AboutPage::Notice);
                                    }
                                });
                                ui.text(
                                    "SVNWorkBench 以 MIT License 开源，Copyright (c) 2026 JustForH / SVNWorkBench-Rust contributors。",
                                )
                                .text_size(13.5)
                                .text_color(color(palette.muted));
                                ui.text(
                                    "第三方组件包括 CPUI（Apache-2.0）、Rust 依赖与 vendor 补丁；运行时调用系统 Apache Subversion 命令行，本项目与 Apache Software Foundation 无关联。",
                                )
                                .text_size(13.0)
                                .text_color(color(palette.muted));
                            });

                        ui.row().w_fill().justify_end().children(|ui| {
                            if ui.button("完成").primary().clicked() {
                                close = true;
                            }
                        });
                    }
                    AboutPage::License => {
                        draw_about_text_page(
                            ui,
                            palette,
                            "MIT License 许可证全文",
                            about::LICENSE_TEXT,
                            true,
                            &mut set_page,
                            &mut close,
                        );
                    }
                    AboutPage::Notice => {
                        draw_about_text_page(
                            ui,
                            palette,
                            "第三方组件与商标声明",
                            about::NOTICE_TEXT,
                            false,
                            &mut set_page,
                            &mut close,
                        );
                    }
                }
            });
        let dismissed = ui.dialog_dismissed(key);
        if dismissed || close {
            ui.close_dialog(key);
            self.about_dialog = None;
            ui.request_repaint();
            return;
        }
        if let Some(page) = set_page {
            state.page = page;
            self.about_dialog = Some(state);
            ui.request_repaint();
            return;
        }
        if let Some((path, label)) = open_local {
            self.about_dialog = Some(state);
            self.request_update_installer(path, label);
            ui.request_repaint();
            return;
        }
        if let Some((url, label)) = open_url {
            self.about_dialog = Some(state);
            self.launch_external_url(url, label);
            ui.request_repaint();
            return;
        }
        if let Some((text, label)) = copy_text {
            ui.copy_text(&text);
            self.notify(NoticeKind::Info, format!("已复制 {label}"));
            self.about_dialog = Some(state);
            ui.request_repaint();
            return;
        }
        if auto_update_check != initial_auto_update_check {
            self.update_auto_check = auto_update_check;
            if let Some(config) = &mut self.config
                && let Err(err) = config.set_auto_update_check(auto_update_check)
            {
                self.append_log(LogKind::Warn, format!("保存自动检查更新设置失败：{err}"));
                self.notify(NoticeKind::Warn, format!("保存自动检查更新设置失败：{err}"));
            }
        }
        if check_update {
            self.about_dialog = Some(state);
            self.start_update_check();
            ui.request_repaint();
            return;
        }
        self.about_dialog = Some(state);
    }

    fn draw_alias_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let Some(mut state) = self.alias_dialog.take() else {
            return;
        };
        let key = "alias_dialog";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let mut cancel = false;
        let mut submit = false;
        let _ = ui.dialog(key).w(460.0).title("修改别名").children(|ui| {
            ui.text("为工作副本设置易识别的名称；留空则默认显示文件夹名。")
                .text_size(13.5)
                .text_color(color(palette.muted));
            ui.text(state.path.as_str())
                .mono()
                .text_size(12.5)
                .text_color(color(palette.muted))
                .truncate();
            ui.text("别名")
                .text_size(13.5)
                .text_color(color(palette.muted));
            let input = ui
                .text_input(&mut state.alias)
                .w_fill()
                .aria_label("工作副本别名")
                .placeholder("例如：主项目-trunk / 测试环境")
                .autofocus();
            if input.submitted() {
                submit = true;
            }
            ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                if ui.button("取消").outline().clicked() {
                    cancel = true;
                }
                if ui.button("保存").primary().clicked() {
                    submit = true;
                }
            });
        });
        let dismissed = ui.dialog_dismissed(key);
        if cancel || dismissed {
            ui.close_dialog(key);
            self.alias_dialog = None;
            ui.request_repaint();
            return;
        }
        if submit {
            let path = state.path.clone();
            let alias = state.alias.clone();
            self.set_wc_alias(&path, &alias);
            ui.close_dialog(key);
            self.alias_dialog = None;
            ui.request_repaint();
            return;
        }
        self.alias_dialog = Some(state);
    }

    fn draw_update_to_revision_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let Some(mut state) = self.update_to_rev.take() else {
            return;
        };
        let key = "update_to_rev";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let mut cancel = false;
        let mut submit = false;
        let _ = ui.dialog(key).w(560.0).title("更新到版本").children(|ui| {
            ui.text("将工作副本更新到指定版本（HEAD 或具体版本号），并限制递归深度。")
                .text_size(14.0)
                .text_color(color(palette.muted));
            ui.text("版本（HEAD 或版本号）")
                .text_size(13.5)
                .text_color(color(palette.muted));
            let _ = ui
                .text_input(&mut state.rev)
                .w_fill()
                .aria_label("版本")
                .placeholder("HEAD 或 1234")
                .autofocus();
            let depth_btn = ui
                .button(format!("更新深度 · {}", state.depth.label()))
                .icon(IconName::ChevronUpDown)
                .outline()
                .w_fill()
                .response();
            let _ = ui.dropdown_menu(&depth_btn).children(|ui| {
                for (depth, _) in UpdateDepth::ALL {
                    let item = ui.menu_item(depth.label());
                    let item = if state.depth == depth {
                        item.icon(IconName::Check)
                    } else {
                        item
                    };
                    if item.clicked() {
                        state.depth = depth;
                    }
                }
            });
            ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                if ui.button("取消").outline().clicked() {
                    cancel = true;
                }
                if ui
                    .button("更新到版本")
                    .primary()
                    .disabled(state.rev.trim().is_empty())
                    .clicked()
                {
                    submit = true;
                }
            });
        });
        let dismissed = ui.dialog_dismissed(key);
        if cancel || dismissed {
            ui.close_dialog(key);
            self.update_to_rev = None;
            self.status_text = "已取消更新到版本".into();
            ui.request_repaint();
            return;
        }
        if submit {
            let wc = self.current_wc().unwrap_or_default();
            let rev = state.rev.trim().to_uppercase();
            let op = SvnOp::UpdateToRevision {
                wc,
                rev: rev.clone(),
                depth: state.depth,
            };
            if let Err(err) = op.validate() {
                self.notify(NoticeKind::Warn, err);
                self.update_to_rev = Some(state);
                return;
            }
            if self.preview_data {
                self.notify(NoticeKind::Info, format!("预览：更新到版本 r{rev}"));
                self.update_to_rev = None;
            } else {
                ui.close_dialog(key);
                self.update_to_rev = Some(state);
                if self.start_op(op, PendingKind::UpdateToRevision { rev }) {
                    self.update_to_rev = None;
                }
            }
            ui.request_repaint();
            return;
        }
        self.update_to_rev = Some(state);
    }

    fn draw_lock_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let Some(mut state) = self.lock_dialog.take() else {
            return;
        };
        let key = "lock_action";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let is_lock = state.action == LockDialogAction::Lock;
        let mut cancel = false;
        let mut submit = false;
        let _ = ui
            .dialog(key)
            .w(600.0)
            .title(if is_lock {
                "锁定文件"
            } else {
                "解锁文件"
            })
            .children(|ui| {
                ui.text(if is_lock {
                    "为所选文件添加 SVN 锁；提交或手动解锁前，其他用户无法修改并提交这些文件。"
                } else {
                    "解除所选文件的 SVN 锁；若锁属于其他用户，需要勾选强制解锁。"
                })
                .text_size(14.0)
                .text_color(color(palette.muted));
                if state.manual {
                    ui.text(if is_lock {
                        "要锁定的文件路径（相对工作副本，多个用逗号或换行分隔）"
                    } else {
                        "要解锁的文件路径（相对工作副本，多个用逗号或换行分隔）"
                    })
                    .text_size(13.5)
                    .text_color(color(palette.muted));
                    let _ = ui
                        .text_input(&mut state.path_input)
                        .w_fill()
                        .aria_label("文件路径")
                        .placeholder("例如：a.txt, docs/b.md")
                        .autofocus();
                } else {
                    ui.scroll()
                        .w_fill()
                        .max_h(120.0)
                        .bg(color(palette.surface))
                        .border(1.0, color(palette.border))
                        .rounded(8.0)
                        .p(8.0)
                        .gap(2.0)
                        .children(|ui| {
                            for path in &state.paths {
                                ui.text(path.as_str())
                                    .mono()
                                    .text_size(13.5)
                                    .text_color(color(palette.text))
                                    .truncate();
                            }
                        });
                    if state.skipped > 0 {
                        ui.text(format!("已忽略 {} 个不适用或已锁定的条目", state.skipped))
                            .text_size(13.0)
                            .text_color(color(palette.dim));
                    }
                }
                if is_lock {
                    ui.text("锁定说明（可选）")
                        .text_size(13.5)
                        .text_color(color(palette.muted));
                    let _ = ui
                        .text_input(&mut state.message)
                        .w_fill()
                        .aria_label("锁定说明")
                        .placeholder("例如：正在重构模块 A")
                        .autofocus();
                }
                ui.checkbox(
                    &mut state.force,
                    if is_lock {
                        "强制锁定（--force）：抢占他人已有的锁"
                    } else {
                        "强制解锁（--force）：解除他人的锁"
                    },
                );
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button("取消").outline().clicked() {
                        cancel = true;
                    }
                    if ui
                        .button(if is_lock {
                            "确认锁定"
                        } else {
                            "确认解锁"
                        })
                        .primary()
                        .clicked()
                    {
                        submit = true;
                    }
                });
            });
        let dismissed = ui.dialog_dismissed(key);
        if cancel || dismissed {
            ui.close_dialog(key);
            self.lock_dialog = None;
            self.status_text = if is_lock {
                "已取消锁定".into()
            } else {
                "已取消解锁".into()
            };
            ui.request_repaint();
            return;
        }
        if submit {
            let paths: Vec<String> = if state.manual {
                state
                    .path_input
                    .split(['\n', '\r', ',', '，', ';', '；'])
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect()
            } else {
                state.paths.clone()
            };
            if paths.is_empty() {
                self.notify(
                    NoticeKind::Warn,
                    if is_lock {
                        "请填写要锁定的文件路径"
                    } else {
                        "请填写要解锁的文件路径"
                    },
                );
                self.lock_dialog = Some(state);
                ui.request_repaint();
                return;
            }
            if self.preview_data {
                ui.close_dialog(key);
                self.lock_dialog = None;
                self.notify(
                    NoticeKind::Info,
                    format!(
                        "预览：将{} {} 个文件",
                        if is_lock { "锁定" } else { "解锁" },
                        paths.len()
                    ),
                );
                ui.request_repaint();
                return;
            }
            let wc = self.current_wc().unwrap_or_default();
            let count = paths.len();
            let message = state.message.trim().to_owned();
            let action = state.action;
            let force = state.force;
            let op = match action {
                LockDialogAction::Lock => SvnOp::Lock {
                    wc,
                    paths,
                    message,
                    force,
                },
                LockDialogAction::Unlock => SvnOp::Unlock { wc, paths, force },
            };
            if let Err(err) = op.validate() {
                self.notify(NoticeKind::Warn, err);
                self.lock_dialog = Some(state);
                ui.request_repaint();
                return;
            }
            let pending = match action {
                LockDialogAction::Lock => PendingKind::Lock { count },
                LockDialogAction::Unlock => PendingKind::Unlock { count },
            };
            self.lock_dialog = Some(state);
            if self.start_op(op, pending) {
                ui.close_dialog(key);
                self.lock_dialog = None;
            }
            ui.request_repaint();
            return;
        }
        self.lock_dialog = Some(state);
    }

    fn draw_cleanup_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let Some(mut state) = self.cleanup_dialog.take() else {
            return;
        };
        let key = "cleanup";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let mut cancel = false;
        let mut submit = false;
        let _ = ui
            .dialog(key)
            .w(560.0)
            .title("清理工作副本")
            .children(|ui| {
                ui.text("清理会移除工作副本中的锁、未完成的临时操作并恢复中断的事务。")
                    .text_size(14.0)
                    .text_color(color(palette.muted));
                ui.checkbox(
                    &mut state.vacuum_pristines,
                    "同时压缩原始副本（--vacuum-pristines）",
                );
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button("取消").outline().clicked() {
                        cancel = true;
                    }
                    if ui.button("开始清理").primary().clicked() {
                        submit = true;
                    }
                });
            });
        let dismissed = ui.dialog_dismissed(key);
        if cancel || dismissed {
            ui.close_dialog(key);
            self.cleanup_dialog = None;
            ui.request_repaint();
            return;
        }
        if submit {
            if self.preview_data {
                self.notify(NoticeKind::Info, "预览：清理工作副本");
                self.cleanup_dialog = None;
            } else {
                ui.close_dialog(key);
                let wc = self.current_wc().unwrap_or_default();
                self.cleanup_dialog = Some(state.clone());
                if self.start_op(
                    SvnOp::Cleanup {
                        wc,
                        vacuum_pristines: state.vacuum_pristines,
                    },
                    PendingKind::Cleanup,
                ) {
                    self.cleanup_dialog = None;
                }
            }
            ui.request_repaint();
            return;
        }
        self.cleanup_dialog = Some(state);
    }

    fn draw_resolve_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let Some(mut state) = self.resolve_dialog.take() else {
            return;
        };
        let key = "resolve";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let mut cancel = false;
        let mut submit = false;
        let _ = ui.dialog(key).w(640.0).title("解决冲突").children(|ui| {
            ui.text(format!("发现 {} 个冲突条目：", state.paths.len()))
                .text_size(14.0)
                .text_color(color(palette.muted));
            ui.column()
                .w_fill()
                .max_h(140.0)
                .bg(color(palette.head_bg))
                .rounded(8.0)
                .p(8.0)
                .gap(2.0)
                .children(|ui| {
                    for path in &state.paths {
                        ui.text(path.as_str())
                            .mono()
                            .text_size(13.5)
                            .text_color(color(palette.text))
                            .truncate();
                    }
                });
            ui.text("选择处理方式")
                .text_size(13.5)
                .text_color(color(palette.muted));
            for (choice, label) in ConflictChoice::ALL {
                ui.radio(
                    &mut state.choice,
                    choice,
                    format!("{} · {}", choice.arg(), label),
                );
            }
            ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                if ui.button("取消").outline().clicked() {
                    cancel = true;
                }
                if ui.button("标记为已解决").primary().clicked() {
                    submit = true;
                }
            });
        });
        let dismissed = ui.dialog_dismissed(key);
        if cancel || dismissed {
            ui.close_dialog(key);
            self.resolve_dialog = None;
            ui.request_repaint();
            return;
        }
        if submit {
            if self.preview_data {
                self.notify(NoticeKind::Info, "预览：解决冲突");
                self.resolve_dialog = None;
            } else {
                ui.close_dialog(key);
                let wc = self.current_wc().unwrap_or_default();
                let count = state.paths.len();
                let op = SvnOp::Resolve {
                    wc,
                    paths: state.paths.clone(),
                    accept: state.choice,
                };
                self.resolve_dialog = Some(state);
                if self.start_op(op, PendingKind::Resolve { count }) {
                    self.resolve_dialog = None;
                }
            }
            ui.request_repaint();
            return;
        }
        self.resolve_dialog = Some(state);
    }

    fn draw_wc_change_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let Some(mut state) = self.wc_change.take() else {
            return;
        };
        let key = "wc_change";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let mut cancel = false;
        let mut submit = false;
        let _ = ui
            .dialog(key)
            .w(640.0)
            .title("切换 / 重定位工作副本")
            .children(|ui| {
                ui.row().w_fill().gap(8.0).children(|ui| {
                    ui.radio(&mut state.mode, WcChangeMode::Switch, "切换（Switch）");
                    ui.radio(
                        &mut state.mode,
                        WcChangeMode::Relocate,
                        "重定位（Relocate）",
                    );
                });
                match state.mode {
                    WcChangeMode::Switch => {
                        ui.text(
                            "把工作副本切换到同一仓库中的另一个分支或标签（保留本地未提交修改）。",
                        )
                        .text_size(13.5)
                        .text_color(color(palette.muted));
                        ui.text("目标地址")
                            .text_size(13.5)
                            .text_color(color(palette.muted));
                        let _ = ui
                            .text_input(&mut state.url)
                            .w_fill()
                            .aria_label("目标地址")
                            .placeholder("https://svn.example.com/repos/project/branches/feature")
                            .autofocus();
                    }
                    WcChangeMode::Relocate => {
                        ui.text("仓库整体搬迁后，只修改工作副本记录的仓库根地址，不下载新内容。")
                            .text_size(13.5)
                            .text_color(color(palette.muted));
                        ui.text("原地址")
                            .text_size(13.5)
                            .text_color(color(palette.muted));
                        let _ = ui
                            .text_input(&mut state.from)
                            .w_fill()
                            .aria_label("原地址")
                            .placeholder("https://old.example.com/repos");
                        ui.text("新地址")
                            .text_size(13.5)
                            .text_color(color(palette.muted));
                        let _ = ui
                            .text_input(&mut state.to)
                            .w_fill()
                            .aria_label("新地址")
                            .placeholder("https://new.example.com/repos");
                    }
                }
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button("取消").outline().clicked() {
                        cancel = true;
                    }
                    let label = match state.mode {
                        WcChangeMode::Switch => "执行切换",
                        WcChangeMode::Relocate => "执行重定位",
                    };
                    if ui.button(label).primary().clicked() {
                        submit = true;
                    }
                });
            });
        let dismissed = ui.dialog_dismissed(key);
        if cancel || dismissed {
            ui.close_dialog(key);
            self.wc_change = None;
            ui.request_repaint();
            return;
        }
        if submit {
            let wc = self.current_wc().unwrap_or_default();
            let result = match state.mode {
                WcChangeMode::Switch => {
                    let url = state.url.trim().to_owned();
                    let op = SvnOp::Switch {
                        wc: wc.clone(),
                        url: url.clone(),
                    };
                    op.validate().map(|_| (op, PendingKind::Switch { url }))
                }
                WcChangeMode::Relocate => {
                    let from = state.from.trim().to_owned();
                    let to = state.to.trim().to_owned();
                    let op = SvnOp::Relocate {
                        wc,
                        from,
                        to: to.clone(),
                    };
                    op.validate()
                        .map(|_| (op, PendingKind::Relocate { scope: to }))
                }
            };
            match result {
                Err(err) => {
                    self.notify(NoticeKind::Warn, err);
                    self.wc_change = Some(state);
                    return;
                }
                Ok((op, _pending)) if self.preview_data => {
                    self.notify(NoticeKind::Info, format!("预览：{}", op.mode_label()));
                    self.wc_change = None;
                }
                Ok((op, pending)) => {
                    ui.close_dialog(key);
                    self.wc_change = Some(state);
                    if self.start_op(op, pending) {
                        self.wc_change = None;
                    }
                }
            }
            ui.request_repaint();
            return;
        }
        self.wc_change = Some(state);
    }

    fn draw_branch_tag_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let Some(mut state) = self.branch_tag.take() else {
            return;
        };
        let key = "branch_tag";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let mut cancel = false;
        let mut submit = false;
        let _ = ui
            .dialog(key)
            .w(680.0)
            .title("创建分支 / 标签")
            .children(|ui| {
                ui.text("在仓库内由源地址直接复制出新分支或标签（服务器端创建提交）。")
                    .text_size(13.5)
                    .text_color(color(palette.muted));
                ui.text("源地址")
                    .text_size(13.5)
                    .text_color(color(palette.muted));
                let _ = ui
                    .text_input(&mut state.from)
                    .w_fill()
                    .aria_label("源地址")
                    .placeholder("https://svn.example.com/repos/project/trunk");
                ui.text("目标地址")
                    .text_size(13.5)
                    .text_color(color(palette.muted));
                let _ = ui
                    .text_input(&mut state.to)
                    .w_fill()
                    .aria_label("目标地址")
                    .placeholder("https://svn.example.com/repos/project/branches/feature")
                    .autofocus();
                ui.text("提交说明")
                    .text_size(13.5)
                    .text_color(color(palette.muted));
                let _ = ui
                    .text_input(&mut state.message)
                    .w_fill()
                    .aria_label("分支提交说明")
                    .placeholder("创建分支/标签的说明");
                ui.checkbox(&mut state.switch_after, "创建后切换工作副本到新地址");
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button("取消").outline().clicked() {
                        cancel = true;
                    }
                    if ui.button("创建").primary().clicked() {
                        submit = true;
                    }
                });
            });
        let dismissed = ui.dialog_dismissed(key);
        if cancel || dismissed {
            ui.close_dialog(key);
            self.branch_tag = None;
            ui.request_repaint();
            return;
        }
        if submit {
            let from = state.from.trim().to_owned();
            let to = state.to.trim().to_owned();
            let message = state.message.trim().to_owned();
            let op = SvnOp::BranchTag {
                from,
                to: to.clone(),
                message,
            };
            if let Err(err) = op.validate() {
                self.notify(NoticeKind::Warn, err);
                self.branch_tag = Some(state);
                return;
            }
            if self.preview_data {
                self.notify(NoticeKind::Info, "预览：创建分支/标签");
                self.branch_tag = None;
            } else {
                ui.close_dialog(key);
                let switch_after = state.switch_after;
                self.branch_tag = Some(state);
                if self.start_op(
                    op,
                    PendingKind::BranchTag {
                        url: to,
                        switch_after,
                    },
                ) {
                    self.branch_tag = None;
                }
            }
            ui.request_repaint();
            return;
        }
        self.branch_tag = Some(state);
    }

    fn draw_credentials_dialog(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let row_height = ui.theme().row_height;
        let Some(mut state) = self.credentials.take() else {
            return;
        };
        let key = "credentials";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let palette = palette.clone();
        let auth_dir = self.auth_dir.display().to_string();
        let mut close = false;
        let mut refresh = false;
        let mut delete = false;
        let mut select: Option<usize> = None;
        let _ = ui
            .dialog(key)
            .w(780.0)
            .title("SVN 登录凭据")
            .children(|ui| {
                ui.text(format!("缓存目录: {auth_dir}"))
                    .text_sm()
                    .text_color(color(palette.muted))
                    .truncate();
                ui.text("选中后点“删除所选…”；删除后 svn 下次连接会重新询问用户名/密码")
                    .text_sm()
                    .text_color(color(palette.muted))
                    .truncate();
                ui.row()
                    .w_fill()
                    .h(28.0)
                    .px(8.0)
                    .items_center()
                    .children(|ui| {
                        ui.text("用户名")
                            .w(110.0)
                            .text_sm()
                            .text_color(color(palette.muted));
                        ui.text("凭据名称")
                            .w_fill()
                            .text_sm()
                            .text_color(color(palette.muted));
                        ui.text("缓存文件")
                            .w(130.0)
                            .text_sm()
                            .text_color(color(palette.muted));
                    });
                ui.column()
                    .w_fill()
                    .h(280.0)
                    .bg(color(palette.surface))
                    .border(1.0, color(palette.border))
                    .rounded(8.0)
                    .children(|ui| {
                        if state.items.is_empty() {
                            ui.container(Style::column().fill().p(10.0)).children(|ui| {
                                ui.text("（没有缓存的登录凭据）")
                                    .text_color(color(palette.muted));
                            });
                            return;
                        }
                        let items = state.items.clone();
                        let selected = state.selected;
                        let _ = ui
                            .list(items.len())
                            .row_height(row_height - 2.0)
                            .fill()
                            .show(|ui, row| {
                                let item = &items[row];
                                let bg = if selected == Some(row) {
                                    palette.up_cur_bg
                                } else {
                                    palette.surface
                                };
                                let ((), resp) = ui
                                    .row()
                                    .w_fill()
                                    .h(32.0)
                                    .px(8.0)
                                    .items_center()
                                    .bg(color(bg))
                                    .children_with_response(|ui| {
                                        let user = if item.username.is_empty() {
                                            "（未记录）"
                                        } else {
                                            item.username.as_str()
                                        };
                                        ui.text(user)
                                            .w(110.0)
                                            .text_sm()
                                            .text_color(color(palette.text))
                                            .truncate();
                                        ui.text(item.name.as_str())
                                            .w_fill()
                                            .text_sm()
                                            .text_color(color(palette.text))
                                            .truncate();
                                        ui.text(item.file.as_str())
                                            .w(130.0)
                                            .mono()
                                            .text_size(13.5)
                                            .text_color(color(palette.muted))
                                            .truncate();
                                    });
                                if resp.clicked() {
                                    select = Some(row);
                                }
                            });
                    });
                let notice_color = if state.error {
                    palette.tree.deleted
                } else {
                    palette.muted
                };
                ui.text(state.notice.as_str())
                    .text_sm()
                    .text_color(color(notice_color))
                    .truncate();
                ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                    if ui.button("刷新").outline().clicked() {
                        refresh = true;
                    }
                    ui.spacer();
                    if ui.button("关闭").outline().clicked() {
                        close = true;
                    }
                    if ui
                        .button("删除所选…")
                        .danger()
                        .disabled(state.selected.is_none())
                        .clicked()
                    {
                        delete = true;
                    }
                });
            });
        let dismissed = ui.dialog_dismissed(key);
        if let Some(idx) = select {
            state.selected = Some(idx);
            state.error = false;
        }
        if refresh {
            state.items = list_credentials(&self.auth_dir);
            if state.selected.is_some_and(|idx| idx >= state.items.len()) {
                state.selected = None;
            }
            state.notice = format!("已刷新（{} 条缓存凭据）", state.items.len());
            state.error = false;
            ui.request_repaint();
        }
        if delete
            && let Some(index) = state.selected
            && let Some(item) = state.items.get(index).cloned()
        {
            let count = 1;
            let body = format!(
                "将删除以下 {count} 条缓存的登录凭据：\n{}\n\n删除后 svn 下次连接会重新询问用户名/密码。",
                item.name
            );
            self.credentials = Some(state);
            self.confirm = Some(ConfirmDialog {
                action: ConfirmAction::DeleteCredentials {
                    paths: vec![item.path],
                },
                title: "删除登录凭据".into(),
                body,
                ok_text: "确认删除".into(),
                danger: true,
            });
            ui.request_repaint();
            return;
        }
        if close || dismissed {
            ui.close_dialog(key);
            self.credentials = None;
            ui.request_repaint();
            return;
        }
        self.credentials = Some(state);
        if select.is_some() || refresh {
            ui.request_repaint();
        }
    }

    /// 真实模式的确认对话框（提交/还原/删除）。
    fn draw_real_confirm_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(confirm) = self.confirm.clone() else {
            return;
        };
        let key = "confirm_action";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let palette = self.current_palette();
        let mut ok = false;
        let mut cancel = false;
        let _ = ui
            .dialog(key)
            .w(620.0)
            .title(confirm.title.as_str())
            .children(|ui| {
                ui.scroll()
                    .w_fill()
                    .max_h(220.0)
                    .bg(color(palette.surface))
                    .border(1.0, color(palette.border))
                    .rounded(8.0)
                    .p(8.0)
                    .gap(2.0)
                    .children(|ui| {
                        for line in confirm.body.lines() {
                            ui.text(line)
                                .text_size(15.0)
                                .text_color(color(palette.text));
                        }
                    });
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button("取消").outline().clicked() {
                        cancel = true;
                    }
                    let button = ui.button(confirm.ok_text.as_str());
                    let button = if confirm.danger {
                        button.danger()
                    } else {
                        button.primary()
                    };
                    if button.clicked() {
                        ok = true;
                    }
                });
            });
        let dismissed = ui.dialog_dismissed(key);
        if ok || cancel || dismissed {
            ui.close_dialog(key);
            let dialog = self.confirm.take();
            if ok {
                if let Some(dialog) = dialog {
                    self.execute_confirm(dialog.action);
                }
            } else {
                self.status_text = "已取消操作".into();
            }
            ui.request_repaint();
        }
    }

    /// 认证 / 证书弹窗（窗口内模态，后台任务等待答复）。
    fn draw_ask_dialog(&mut self, ui: &mut Ui<'_>) {
        if self.close_ask_dialog {
            ui.close_dialog("ask_auth");
            ui.close_dialog("ask_cert");
            self.close_ask_dialog = false;
        }
        let Some(ask) = &self.ask else {
            return;
        };
        // 只克隆展示所需内容；浏览器登录请求的回复通道留在 self.ask 里。
        let ask = match ask {
            AskDialog::Auth { message, .. } => AskDialog::Auth {
                message: message.clone(),
                browser: None,
            },
            AskDialog::Cert { message } => AskDialog::Cert {
                message: message.clone(),
            },
        };
        let palette = self.current_palette();
        let (key, title) = match &ask {
            AskDialog::Auth { .. } => ("ask_auth", "需要 SVN 身份验证"),
            AskDialog::Cert { .. } => ("ask_cert", "需要信任服务器证书"),
        };
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let mut ok = false;
        let mut cancel = false;
        let mut enter_submitted = false;
        match &ask {
            AskDialog::Auth { message, .. } => {
                let details = tail_message(message, 6);
                let username_missing = self.auth_username.trim().is_empty();
                let password_missing = self.auth_password.is_empty();
                let _ = ui.dialog(key).w(580.0).title(title).children(|ui| {
                    ui.scroll()
                        .w_fill()
                        .max_h(150.0)
                        .bg(color(palette.surface))
                        .border(1.0, color(palette.border))
                        .rounded(8.0)
                        .p(8.0)
                        .gap(2.0)
                        .children(|ui| {
                            for line in details.lines() {
                                ui.text(line)
                                    .mono()
                                    .text_size(14.0)
                                    .text_color(color(palette.muted))
                                    .truncate();
                            }
                        });
                    let username_field = ui.field("用户名").required().when_some(
                        username_missing.then_some("请输入用户名"),
                        |field, message| field.error(message),
                    );
                    username_field.children(|ui| {
                        if ui
                            .text_input(&mut self.auth_username)
                            .w_fill()
                            .aria_label("用户名")
                            .autofocus()
                            .submitted()
                        {
                            enter_submitted = true;
                        }
                    });
                    let password_field = ui.field("密码").required().when_some(
                        password_missing.then_some("请输入密码"),
                        |field, message| field.error(message),
                    );
                    password_field.children(|ui| {
                        if ui
                            .text_input(&mut self.auth_password)
                            .w_fill()
                            .aria_label("密码")
                            .password()
                            .revealable()
                            .submitted()
                        {
                            enter_submitted = true;
                        }
                    });
                    let can_submit =
                        !self.auth_username.trim().is_empty() && !self.auth_password.is_empty();
                    ui.checkbox(
                        &mut self.auth_remember,
                        "让 svn 记住密码（明文缓存在 ~/.subversion）",
                    );
                    ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                        if ui.button("取消").outline().clicked() {
                            cancel = true;
                        }
                        if ui.button("确定").primary().disabled(!can_submit).clicked() {
                            ok = true;
                        }
                    });
                    if enter_submitted && can_submit {
                        ok = true;
                    }
                });
            }
            AskDialog::Cert { message } => {
                let details = tail_message(message, 6);
                let _ = ui.dialog(key).w(580.0).title(title).children(|ui| {
                    ui.text("服务器的 SSL 证书无法通过校验：")
                        .text_color(color(palette.text));
                    ui.scroll()
                        .w_fill()
                        .max_h(150.0)
                        .bg(color(palette.surface))
                        .border(1.0, color(palette.border))
                        .rounded(8.0)
                        .p(8.0)
                        .gap(2.0)
                        .children(|ui| {
                            for line in details.lines() {
                                ui.text(line)
                                    .mono()
                                    .text_size(14.0)
                                    .text_color(color(palette.muted))
                                    .truncate();
                            }
                        });
                    ui.checkbox(&mut self.cert_remember, "记住此选择（后续自动信任）");
                    ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                        if ui.button("取消").outline().clicked() {
                            cancel = true;
                        }
                        if ui.button("信任并重试").primary().clicked() {
                            ok = true;
                        }
                    });
                });
            }
        }
        let dismissed = ui.dialog_dismissed(key);
        if ok || cancel || dismissed {
            ui.close_dialog(key);
            let ask = self.ask.take();
            if ok {
                match ask {
                    Some(AskDialog::Auth { browser, .. }) => {
                        let username = self.auth_username.trim().to_owned();
                        let password = std::mem::take(&mut self.auth_password);
                        let remember = self.auth_remember;
                        if let Some(request) = browser {
                            request.respond(Some(svnwb_svn::Credentials {
                                username,
                                password,
                                remember,
                            }));
                        } else {
                            let _ = self.hub.respond(Reply::Auth {
                                username,
                                password,
                                remember,
                            });
                            self.status_text = "运行中：继续验证…".into();
                        }
                        self.append_log(LogKind::Info, "已提交 SVN 身份验证信息（密码不写入日志）");
                    }
                    Some(AskDialog::Cert { .. }) => {
                        if self.cert_remember {
                            self.trust_cert = true;
                            self.persist_trust();
                            self.hub.set_trust_server_cert(true);
                        }
                        let _ = self.hub.respond(Reply::Cert { accept: true });
                        self.append_log(LogKind::Info, "已信任服务器证书并重试");
                        self.status_text = "运行中：继续验证…".into();
                    }
                    None => {}
                }
            } else {
                self.auth_password.clear();
                match ask {
                    Some(AskDialog::Auth {
                        browser: Some(request),
                        ..
                    }) => {
                        request.respond(None);
                        self.append_log(LogKind::Info, "已取消身份验证");
                    }
                    _ => {
                        let _ = self.hub.respond(Reply::Cancel);
                        self.append_log(LogKind::Info, "已取消身份验证/证书确认");
                        self.status_text = "正在取消任务…".into();
                    }
                }
            }
            ui.request_repaint();
        }
    }

    fn handle_list_keys(&mut self, ui: &mut Ui<'_>) {
        if self.commit_dialog_open
            || self.confirm.is_some()
            || self.ask.is_some()
            || self.checkout.is_some()
            || self.log_view.is_some()
            || self.credentials.is_some()
            || self.update_to_rev.is_some()
            || self.lock_dialog.is_some()
            || self.cleanup_dialog.is_some()
            || self.resolve_dialog.is_some()
            || self.wc_change.is_some()
            || self.branch_tag.is_some()
            || self.workspace_dialog.is_some()
            || self.alias_dialog.is_some()
            || self.about_dialog.is_some()
            || self.command_palette.is_some()
            || self.browser_open
            || self.terminal_input_focused
            || self.changes.is_empty()
        {
            return;
        }
        let extend = ui.input().shift;
        let page = 10_isize;
        let mut moved: Option<usize> = None;

        if ui.key_pressed(Key::Down) {
            moved = self.changes.move_cursor(1, false, false, extend);
        } else if ui.key_pressed(Key::Up) {
            moved = self.changes.move_cursor(-1, false, false, extend);
        } else if ui.key_pressed(Key::PageDown) {
            moved = self.changes.move_cursor(page, false, false, extend);
        } else if ui.key_pressed(Key::PageUp) {
            moved = self.changes.move_cursor(-page, false, false, extend);
        } else if ui.key_pressed(Key::Home) {
            moved = self.changes.move_cursor(0, true, false, extend);
        } else if ui.key_pressed(Key::End) {
            moved = self.changes.move_cursor(0, false, true, extend);
        } else if ui.key_pressed(Key::Space) {
            self.changes.toggle_space();
            ui.clear_focus();
        } else if ui.shortcut_pressed(Shortcut::command('a')) {
            self.changes.select_all();
            ui.clear_focus();
        }

        if let Some(row) = moved {
            ui.clear_focus();
            if let Some(list) = self.last_list_response {
                ui.scroll_to_row(&list, row);
            }
        }
    }

    fn draw_status_bar(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let spacing = ui.theme().spacing;
        let toast = self.toast.clone();
        let loading = self.wc_loading_notice.is_some();
        ui.row()
            .w_fill()
            .h(36.0)
            .px(spacing + 4.0)
            .gap(spacing)
            .items_center()
            .bg(color(palette.frame_bg))
            .children(|ui| {
                let dot_color = toast
                    .as_ref()
                    .map_or(palette.muted, |(_, kind)| notice_color(*kind, palette));
                ui.canvas(8.0, 8.0).paint(move |p| {
                    p.rounded(Rect::new(0.0, 0.0, 8.0, 8.0), 4.0, color(dot_color));
                });
                ui.text(&self.status_text)
                    .text_size(13.5)
                    .text_color(color(palette.muted))
                    .truncate();
                ui.spacer();
                if let Some((message, kind)) = &toast {
                    let notice_rgb = notice_color(*kind, palette);
                    let palette_bg = palette.head_bg;
                    ui.row()
                        .h(22.0)
                        .px(spacing)
                        .gap(5.0)
                        .items_center()
                        .bg(color(palette_bg))
                        .rounded(6.0)
                        .children(|ui| {
                            if loading && *kind == NoticeKind::Info {
                                ui.row().text_color(color(notice_rgb)).children(|ui| {
                                    ui.spinner().size(12.0);
                                });
                            } else {
                                ui.icon(match kind {
                                    NoticeKind::Ok => IconName::Check,
                                    NoticeKind::Warn => IconName::Warning,
                                    NoticeKind::Error => IconName::Error,
                                    NoticeKind::Info => IconName::Info,
                                })
                                .size(12.0)
                                .text_color(color(notice_rgb));
                            }
                            ui.text(message.as_str())
                                .text_size(13.5)
                                .text_color(color(notice_rgb))
                                .truncate();
                        });
                }
                if ui
                    .button("取消任务")
                    .icon(IconName::Close)
                    .outline()
                    .small()
                    .disabled(!self.busy_hint())
                    .clicked()
                {
                    self.on_cancel_clicked();
                }
            });
    }

    fn busy_hint(&self) -> bool {
        if self.preview_data {
            false
        } else {
            self.hub.is_busy()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DiffSpan {
    range: Range<usize>,
    inline: bool,
    search: Option<bool>,
}

fn push_span_bounds(bounds: &mut Vec<usize>, text: &str, range: &Range<usize>) {
    let start = range.start.min(text.len());
    let end = range.end.min(text.len());
    if start < end && text.is_char_boundary(start) && text.is_char_boundary(end) {
        bounds.push(start);
        bounds.push(end);
    }
}

fn diff_cell_spans(
    text: &str,
    inline: &[Range<usize>],
    entries: &[(usize, Range<usize>)],
    current: usize,
) -> Vec<DiffSpan> {
    let mut bounds = vec![0, text.len()];
    for range in inline {
        push_span_bounds(&mut bounds, text, range);
    }
    for (_, range) in entries {
        push_span_bounds(&mut bounds, text, range);
    }
    bounds.sort_unstable();
    bounds.dedup();
    let mut spans: Vec<DiffSpan> = Vec::new();
    for pair in bounds.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if start >= end {
            continue;
        }
        let inline_hit = inline
            .iter()
            .any(|range| range.start <= start && end <= range.end);
        let search_hit = entries
            .iter()
            .find(|(_, range)| range.start <= start && end <= range.end)
            .map(|(index, _)| *index == current);
        if let Some(last) = spans.last_mut()
            && last.range.end == start
            && last.inline == inline_hit
            && last.search == search_hit
        {
            last.range.end = end;
            continue;
        }
        spans.push(DiffSpan {
            range: start..end,
            inline: inline_hit,
            search: search_hit,
        });
    }
    spans
}

#[allow(clippy::too_many_arguments)]
fn draw_diff_text(
    ui: &mut Ui<'_>,
    text: &str,
    inline: &[Range<usize>],
    entries: &[(usize, Range<usize>)],
    current_match: usize,
    fg: Rgb,
    inline_bg: Color,
    match_bg: Color,
    current_bg: Color,
    selection: Option<Range<usize>>,
) -> Option<Response> {
    if text.is_empty() {
        return None;
    }
    let selection_span = selection.and_then(|range| {
        let start = clamp_char_boundary(text, range.start);
        let end = clamp_char_boundary(text, range.end);
        if start >= end {
            return None;
        }
        let font = Font::mono(13.5);
        let fonts = ui.font_system();
        let x0 = fonts.caret_x(font, text, cpui::TextDirection::Ltr, start);
        let x1 = fonts.caret_x(font, text, cpui::TextDirection::Ltr, end);
        Some((x0.min(x1), (x1 - x0).abs()))
    });
    let spans = if inline.is_empty() && entries.is_empty() {
        None
    } else {
        Some(diff_cell_spans(text, inline, entries, current_match))
    };
    Some(
        ui.container(Style::stack().w_fill().h(24.0))
            .children(|ui| {
                let response = ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
                    if let Some((x, width)) = selection_span {
                        p.rect(Rect::new(x, 0.0, width, 24.0), p.theme().selection);
                    }
                });
                match spans {
                    None => {
                        ui.text(text)
                            .mono()
                            .text_size(13.5)
                            .text_color(color(fg))
                            .line_height(24.0)
                            .truncate()
                            .w_fill();
                    }
                    Some(spans) => {
                        ui.rich_text::<()>(|t| {
                            for span in &spans {
                                let run = t
                                    .text(&text[span.range.clone()])
                                    .mono()
                                    .text_color(color(fg));
                                if let Some(is_current) = span.search {
                                    run.bg(if is_current { current_bg } else { match_bg });
                                } else if span.inline {
                                    run.bg(inline_bg);
                                }
                            }
                        })
                        .w_fill()
                        .truncate()
                        .text_size(13.5)
                        .line_height(24.0);
                    }
                }
                response
            }),
    )
}

fn diff_cell_colors(
    kind: DiffRowKind,
    left: bool,
    present: bool,
    palette: &Palette,
) -> (Rgb, Rgb, Rgb) {
    let base = (palette.card_bg, palette.text, palette.dim);
    if !present {
        return base;
    }
    match kind {
        DiffRowKind::Deleted if left => (
            palette.diff.deleted_bg,
            palette.diff.deleted_fg,
            palette.diff.deleted_fg,
        ),
        DiffRowKind::Added if !left => (
            palette.diff.added_bg,
            palette.diff.added_fg,
            palette.diff.added_fg,
        ),
        DiffRowKind::Modified if left => (
            palette.diff.deleted_bg,
            palette.diff.deleted_fg,
            palette.diff.deleted_fg,
        ),
        DiffRowKind::Modified => (
            palette.diff.added_bg,
            palette.diff.added_fg,
            palette.diff.added_fg,
        ),
        _ => base,
    }
}

fn diff_change_block_bounds(document: &DiffDocument, change: usize) -> Option<(usize, usize)> {
    let start = document.change_row(change)?;
    let mut end = start;
    while end + 1 < document.rows.len() && document.rows[end + 1].change == Some(change) {
        end += 1;
    }
    Some((start, end))
}

#[allow(clippy::too_many_arguments)]
fn draw_diff_cell(
    ui: &mut Ui<'_>,
    row_index: usize,
    side: DiffSelectionSide,
    cell: Option<&DiffCell>,
    requested: DiffMatchCell,
    matches: &DiffMatches,
    current_match: usize,
    bg: Rgb,
    fg: Rgb,
    line_fg: Rgb,
    line_bg: Option<Color>,
    inline_bg: Color,
    match_bg: Color,
    current_bg: Color,
    selection: &DiffSelection,
    hits: &mut Vec<DiffCellHit>,
) {
    ui.row()
        .w(Sizing::FILL)
        .h(24.0)
        .items_center()
        .gap(6.0)
        .px(4.0)
        .bg(color(bg))
        .children(|ui| {
            let mut line_style = Style::row().w(40.0).h(24.0).justify_end().items_center();
            if let Some(bg) = line_bg {
                line_style = line_style.bg(bg);
            }
            ui.container(line_style).children(|ui| {
                if let Some(line_no) = cell.and_then(|cell| cell.line_no) {
                    ui.text(line_no.to_string())
                        .mono()
                        .text_size(12.0)
                        .text_color(color(line_fg));
                }
            });
            if let Some(cell) = cell {
                let entries = matches.cell_entries(row_index, requested);
                let selected = selection.range_for_cell(row_index, side, &cell.text);
                if let Some(response) = draw_diff_text(
                    ui,
                    &cell.text,
                    &cell.inline,
                    &entries,
                    current_match,
                    fg,
                    inline_bg,
                    match_bg,
                    current_bg,
                    selected,
                ) {
                    hits.push(DiffCellHit {
                        row: row_index,
                        side,
                        response,
                    });
                }
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn draw_diff_row(
    ui: &mut Ui<'_>,
    row_index: usize,
    row: &DiffRow,
    matches: &DiffMatches,
    current_match: usize,
    pulse: Option<DiffPulseView>,
    palette: &Palette,
    match_bg: Color,
    current_bg: Color,
    selection: &DiffSelection,
    hits: &mut Vec<DiffCellHit>,
) {
    let deleted_inline_bg = color(palette.diff.deleted_inline_bg);
    let added_inline_bg = color(palette.diff.added_inline_bg);
    let pulse_for_row = pulse.filter(|p| p.applies_to(row_index, row.change));
    let pulse_intensity = pulse_for_row.map_or(0.0, |p| p.intensity);
    let row_flash_mix = f64::from((0.20 * pulse_intensity).clamp(0.0, 1.0));
    if row.is_full_width() {
        let (bg, fg) = match row.kind {
            DiffRowKind::FileHeader => (palette.head_bg, palette.diff.meta_fg),
            DiffRowKind::HunkHeader => (palette.head_bg, palette.diff.hunk_fg),
            DiffRowKind::Note => (palette.head_bg, palette.muted),
            _ => (palette.head_bg, palette.text),
        };
        let bg = if pulse_intensity > 0.0 {
            bg.mix(palette.accent, row_flash_mix)
        } else {
            bg
        };
        let text = row.note.as_deref().unwrap_or("");
        let entries = matches.cell_entries(row_index, DiffMatchCell::Full);
        let selected = selection.range_for_cell(row_index, DiffSelectionSide::Full, text);
        ui.row()
            .w_fill()
            .h(24.0)
            .items_center()
            .px(8.0)
            .bg(color(bg))
            .children(|ui| {
                if let Some(response) = draw_diff_text(
                    ui,
                    text,
                    &[],
                    &entries,
                    current_match,
                    fg,
                    deleted_inline_bg,
                    match_bg,
                    current_bg,
                    selected,
                ) {
                    hits.push(DiffCellHit {
                        row: row_index,
                        side: DiffSelectionSide::Full,
                        response,
                    });
                }
            });
        return;
    }

    let indicator_bg = row
        .change
        .map(|_| color(palette.accent).alpha(0.28 + 0.72 * pulse_intensity));
    let line_bg =
        (pulse_intensity > 0.0).then(|| color(palette.accent).alpha(0.18 * pulse_intensity));
    let line_mix = f64::from(pulse_intensity.clamp(0.0, 1.0));
    ui.row().w_fill().h(24.0).children(|ui| {
        let mut indicator = Style::row().w(4.0).h(24.0);
        if let Some(bg) = indicator_bg {
            indicator = indicator.bg(bg);
        }
        ui.container(indicator).children(|_| {});
        let (left_bg, left_fg, left_line_fg) =
            diff_cell_colors(row.kind, true, row.left.is_some(), palette);
        let left_bg = if pulse_intensity > 0.0 {
            left_bg.mix(palette.accent, row_flash_mix)
        } else {
            left_bg
        };
        let left_line_fg = left_line_fg.mix(palette.accent, line_mix);
        draw_diff_cell(
            ui,
            row_index,
            DiffSelectionSide::Left,
            row.left.as_ref(),
            DiffMatchCell::Left,
            matches,
            current_match,
            left_bg,
            left_fg,
            left_line_fg,
            line_bg,
            deleted_inline_bg,
            match_bg,
            current_bg,
            selection,
            hits,
        );
        ui.container(Style::row().w(1.0).h(24.0).bg(color(palette.border)))
            .children(|_| {});
        let (right_bg, right_fg, right_line_fg) =
            diff_cell_colors(row.kind, false, row.right.is_some(), palette);
        let right_bg = if pulse_intensity > 0.0 {
            right_bg.mix(palette.accent, row_flash_mix)
        } else {
            right_bg
        };
        let right_line_fg = right_line_fg.mix(palette.accent, line_mix);
        draw_diff_cell(
            ui,
            row_index,
            DiffSelectionSide::Right,
            row.right.as_ref(),
            DiffMatchCell::Right,
            matches,
            current_match,
            right_bg,
            right_fg,
            right_line_fg,
            line_bg,
            added_inline_bg,
            match_bg,
            current_bg,
            selection,
            hits,
        );
        let mut indicator = Style::row().w(4.0).h(24.0);
        if let Some(bg) = indicator_bg {
            indicator = indicator.bg(bg);
        }
        ui.container(indicator).children(|_| {});
    });
}

fn diff_hit_byte(ui: &Ui<'_>, hit: &DiffCellHit, text: &str, at: (f32, f32)) -> usize {
    let rect = hit.response.rect();
    let byte = ui.font_system().index_at(
        Font::mono(13.5),
        text,
        cpui::TextDirection::Ltr,
        at.0 - rect.x,
    );
    clamp_char_boundary(text, byte)
}

fn diff_drag_target(
    hits: &[DiffCellHit],
    pointer: (f32, f32),
    side: DiffSelectionSide,
) -> Option<&DiffCellHit> {
    let contains = |rect: Rect| {
        pointer.0 >= rect.x
            && pointer.0 <= rect.x + rect.w
            && pointer.1 >= rect.y
            && pointer.1 <= rect.y + rect.h
    };
    if let Some(hit) = hits
        .iter()
        .find(|hit| hit.side == side && contains(hit.response.rect()))
    {
        return Some(hit);
    }
    if let Some(row_hit) = hits.iter().find(|hit| {
        pointer.1 >= hit.response.rect().y
            && pointer.1 <= hit.response.rect().y + hit.response.rect().h
    }) && let Some(hit) = hits
        .iter()
        .find(|hit| hit.row == row_hit.row && hit.side == side)
    {
        return Some(hit);
    }
    let distance = |rect: Rect| {
        if pointer.1 < rect.y {
            rect.y - pointer.1
        } else if pointer.1 > rect.y + rect.h {
            pointer.1 - (rect.y + rect.h)
        } else {
            0.0
        }
    };
    hits.iter()
        .filter(|hit| hit.side == side)
        .min_by(|a, b| distance(a.response.rect()).total_cmp(&distance(b.response.rect())))
}

fn select_all_diff(
    document: &DiffDocument,
    selection: &mut DiffSelection,
    clicked_side: Option<DiffSelectionSide>,
) {
    let side = clicked_side
        .or_else(|| selection.anchor.map(|pos| pos.side))
        .unwrap_or_else(|| {
            if document
                .rows
                .iter()
                .any(|row| row.left.as_ref().is_some_and(|cell| !cell.text.is_empty()))
            {
                DiffSelectionSide::Left
            } else if document
                .rows
                .iter()
                .any(|row| row.right.as_ref().is_some_and(|cell| !cell.text.is_empty()))
            {
                DiffSelectionSide::Right
            } else {
                DiffSelectionSide::Full
            }
        });
    let mut first = None;
    let mut last = None;
    for (row_index, row) in document.rows.iter().enumerate() {
        if diff_row_side_text(row, side).is_some_and(|text| !text.is_empty()) {
            first.get_or_insert(row_index);
            last = Some(row_index);
        }
    }
    if let (Some(first), Some(last)) = (first, last) {
        let end = diff_row_side_text(&document.rows[last], side).map_or(0, str::len);
        selection.anchor = Some(DiffSelectionPos {
            row: first,
            side,
            byte: 0,
        });
        selection.focus = Some(DiffSelectionPos {
            row: last,
            side,
            byte: end,
        });
    }
}

fn terminal_selection_row_range(
    start: TerminalSelectionPos,
    end: TerminalSelectionPos,
    row: usize,
    text: &str,
) -> Option<Range<usize>> {
    if row < start.row || row > end.row {
        return None;
    }
    let lo = if row == start.row { start.byte } else { 0 };
    let hi = if row == end.row { end.byte } else { text.len() };
    let lo = clamp_char_boundary(text, lo);
    let hi = clamp_char_boundary(text, hi);
    (lo < hi).then_some(lo..hi)
}

/// 把一条终端逻辑行按可用宽度折成若干视觉行的字节范围（保留全部字符）。
fn terminal_wrapped_ranges(
    text: &str,
    max_width: f32,
    fonts: &cpui::FontSystem,
) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    if text.is_empty() {
        ranges.push(0..0);
        return ranges;
    }
    let font = Font::mono(13.0);
    if !max_width.is_finite() || max_width <= 0.0 || fonts.measure(font, text) <= max_width {
        ranges.push(0..text.len());
        return ranges;
    }
    let mut line_start = 0;
    let mut used = 0.0_f32;
    for (idx, ch) in text.char_indices() {
        let end = idx + ch.len_utf8();
        let width = fonts.measure(font, &text[idx..end]);
        // 至少保留一个字符，避免单字符比可用宽度还宽时产生空视觉行。
        if idx > line_start && used + width > max_width {
            ranges.push(line_start..idx);
            line_start = idx;
            used = 0.0;
        }
        used += width;
        if end == text.len() {
            ranges.push(line_start..text.len());
        }
    }
    if ranges.is_empty() {
        ranges.push(0..text.len());
    }
    ranges
}

fn draw_terminal_line(
    ui: &mut Ui<'_>,
    text: &str,
    fg: Color,
    selection: Option<Range<usize>>,
    selection_bg: Color,
) -> Response {
    let ((), response) = ui
        .container(Style::stack().h(TERMINAL_LINE_HEIGHT).w_fill())
        .children_with_response(|ui| {
            if let Some(range) = selection {
                ui.rich_text::<()>(|t| {
                    if range.start > 0 {
                        t.text(&text[..range.start]).mono().text_color(fg);
                    }
                    t.text(&text[range.clone()])
                        .mono()
                        .text_color(fg)
                        .bg(selection_bg);
                    if range.end < text.len() {
                        t.text(&text[range.end..]).mono().text_color(fg);
                    }
                })
                // 每个视觉行已按面板宽度折好；truncate 仅防止首帧宽度未稳定时把面板撑宽。
                .truncate()
                .text_size(13.0)
                .line_height(TERMINAL_LINE_HEIGHT);
            } else {
                ui.text(text)
                    .mono()
                    .text_size(13.0)
                    .text_color(fg)
                    .line_height(TERMINAL_LINE_HEIGHT)
                    .truncate();
            }
        });
    response
}

fn terminal_hit_byte(ui: &Ui<'_>, hit: &TerminalLineHit, text: &str, at: (f32, f32)) -> usize {
    let rect = hit.response.rect();
    let snippet = &text[hit.start..hit.end];
    let byte = ui.font_system().index_at(
        Font::mono(13.0),
        snippet,
        cpui::TextDirection::Ltr,
        at.0 - rect.x,
    );
    hit.start + clamp_char_boundary(snippet, byte)
}

fn terminal_drag_target(hits: &[TerminalLineHit], pointer: (f32, f32)) -> Option<&TerminalLineHit> {
    let contains = |rect: Rect| {
        pointer.0 >= rect.x
            && pointer.0 <= rect.x + rect.w
            && pointer.1 >= rect.y
            && pointer.1 <= rect.y + rect.h
    };
    if let Some(hit) = hits.iter().find(|hit| contains(hit.response.rect())) {
        return Some(hit);
    }
    let distance = |rect: Rect| {
        if pointer.1 < rect.y {
            rect.y - pointer.1
        } else if pointer.1 > rect.y + rect.h {
            pointer.1 - (rect.y + rect.h)
        } else {
            0.0
        }
    };
    hits.iter()
        .min_by(|a, b| distance(a.response.rect()).total_cmp(&distance(b.response.rect())))
}

fn select_all_terminal(lines: &[LogLine], selection: &mut TerminalSelection) {
    let Some(last) = lines.last() else {
        selection.clear();
        return;
    };
    selection.anchor = Some(TerminalSelectionPos { row: 0, byte: 0 });
    selection.focus = Some(TerminalSelectionPos {
        row: lines.len() - 1,
        byte: last.text.len(),
    });
}

fn handle_terminal_selection_input(
    ui: &mut Ui<'_>,
    lines: &[LogLine],
    hits: &[TerminalLineHit],
    selection: &mut TerminalSelection,
) {
    let pointer = ui.input().pointer;
    let pressed = ui.input().pressed;
    let down = ui.input().down;
    let released = ui.input().released;
    let shift = ui.input().shift;
    let mut changed = false;
    let mut pressed_this_frame = false;

    if let Some(target) = selection.menu_target {
        selection.menu_target = hits
            .iter()
            .find(|hit| hit.response.id() == target.id())
            .map(|hit| hit.response);
    }
    for hit in hits {
        if hit.response.secondary_clicked() {
            selection.menu_target = Some(hit.response);
            ui.clear_focus();
        }
        if pressed && hit.response.pressed() && !pressed_this_frame {
            pressed_this_frame = true;
            // 拖选终端文本时把键盘焦点从命令输入框移走，避免 Ctrl+C / Ctrl+A 被输入框截获。
            ui.clear_focus();
            let at = pointer.unwrap_or((0.0, 0.0));
            let now = ui.elapsed();
            let count = match selection.last_press {
                Some((time, pos, count))
                    if now.saturating_sub(time) <= Duration::from_millis(500)
                        && (at.0 - pos.0).abs() <= 4.0
                        && (at.1 - pos.1).abs() <= 4.0 =>
                {
                    count + 1
                }
                _ => 1,
            };
            selection.last_press = Some((now, at, count));
            let Some(line) = lines.get(hit.row) else {
                continue;
            };
            let text = line.text.as_str();
            let byte = terminal_hit_byte(ui, hit, text, at);
            match count {
                2 => {
                    let word = diff_word_range(text, byte);
                    selection.anchor = Some(TerminalSelectionPos {
                        row: hit.row,
                        byte: word.start,
                    });
                    selection.focus = Some(TerminalSelectionPos {
                        row: hit.row,
                        byte: word.end,
                    });
                }
                n if n >= 3 => {
                    selection.anchor = Some(TerminalSelectionPos {
                        row: hit.row,
                        byte: 0,
                    });
                    selection.focus = Some(TerminalSelectionPos {
                        row: hit.row,
                        byte: text.len(),
                    });
                }
                _ => {
                    let pos = TerminalSelectionPos { row: hit.row, byte };
                    if shift && selection.anchor.is_some() {
                        selection.focus = Some(pos);
                    } else {
                        selection.anchor = Some(pos);
                        selection.focus = Some(pos);
                    }
                }
            }
            selection.dragging = true;
            selection.drag_origin = Some(at);
            changed = true;
        }
    }
    if selection.dragging
        && down
        && !pressed_this_frame
        && selection.anchor.is_some()
        && let Some(pointer) = pointer
        && selection.drag_origin.is_some_and(|origin| {
            (pointer.0 - origin.0).abs() > 0.5 || (pointer.1 - origin.1).abs() > 0.5
        })
        && let Some(target) = terminal_drag_target(hits, pointer)
        && let Some(line) = lines.get(target.row)
    {
        let byte = terminal_hit_byte(ui, target, &line.text, pointer);
        let focus = TerminalSelectionPos {
            row: target.row,
            byte,
        };
        if selection.focus != Some(focus) {
            selection.focus = Some(focus);
            changed = true;
        }
    }
    if released {
        selection.dragging = false;
    }

    if let Some(target) = selection.menu_target {
        let locale = ui.locale();
        let copy_enabled = selection.has_selection();
        let mut menu_copy = false;
        let mut menu_select_all = false;
        let _ = ui.context_menu(&target).children(|ui| {
            if ui
                .menu_item(locale.copy)
                .shortcut(Shortcut::command('c'))
                .disabled(!copy_enabled)
                .clicked()
            {
                menu_copy = true;
            }
            ui.menu_separator();
            if ui
                .menu_item(locale.select_all)
                .shortcut(Shortcut::command('a'))
                .clicked()
            {
                menu_select_all = true;
            }
        });
        if menu_copy {
            let text = selection.selected_text(lines);
            if !text.is_empty() {
                ui.copy_text(text);
            }
        }
        if menu_select_all {
            select_all_terminal(lines, selection);
            ui.clear_focus();
            changed = true;
        }
    }
    if ui.shortcut_pressed(Shortcut::command('a')) {
        select_all_terminal(lines, selection);
        ui.clear_focus();
        changed = true;
    }
    if selection.has_selection() && ui.shortcut_pressed(Shortcut::command('c')) {
        let text = selection.selected_text(lines);
        if !text.is_empty() {
            ui.copy_text(text);
        }
    }
    if changed {
        ui.request_repaint();
    }
}

fn handle_diff_selection_input(
    ui: &mut Ui<'_>,
    document: &DiffDocument,
    selection: &mut DiffSelection,
    hits: &[DiffCellHit],
) {
    let pointer = ui.input().pointer;
    let pressed = ui.input().pressed;
    let down = ui.input().down;
    let released = ui.input().released;
    let shift = ui.input().shift;
    let mut changed = false;
    let mut pressed_this_frame = false;

    if let Some(target) = selection.menu_target {
        selection.menu_target = hits
            .iter()
            .find(|hit| hit.response.id() == target.id())
            .map(|hit| hit.response);
    }
    for hit in hits {
        if hit.response.secondary_clicked() {
            selection.menu_target = Some(hit.response);
            selection.menu_side = Some(hit.side);
        }
        if pressed && hit.response.pressed() && !pressed_this_frame {
            pressed_this_frame = true;
            let at = pointer.unwrap_or((0.0, 0.0));
            let now = ui.elapsed();
            let count = match selection.last_press {
                Some((time, pos, count))
                    if now.saturating_sub(time) <= Duration::from_millis(500)
                        && (at.0 - pos.0).abs() <= 4.0
                        && (at.1 - pos.1).abs() <= 4.0 =>
                {
                    count + 1
                }
                _ => 1,
            };
            selection.last_press = Some((now, at, count));
            let Some(text) = diff_row_side_text(&document.rows[hit.row], hit.side) else {
                continue;
            };
            let byte = diff_hit_byte(ui, hit, text, at);
            match count {
                2 => {
                    let word = diff_word_range(text, byte);
                    selection.anchor = Some(DiffSelectionPos {
                        row: hit.row,
                        side: hit.side,
                        byte: word.start,
                    });
                    selection.focus = Some(DiffSelectionPos {
                        row: hit.row,
                        side: hit.side,
                        byte: word.end,
                    });
                }
                n if n >= 3 => {
                    selection.anchor = Some(DiffSelectionPos {
                        row: hit.row,
                        side: hit.side,
                        byte: 0,
                    });
                    selection.focus = Some(DiffSelectionPos {
                        row: hit.row,
                        side: hit.side,
                        byte: text.len(),
                    });
                }
                _ => {
                    let pos = DiffSelectionPos {
                        row: hit.row,
                        side: hit.side,
                        byte,
                    };
                    if shift && let Some(anchor) = selection.anchor {
                        let focus = if anchor.side == pos.side {
                            DiffSelectionPos {
                                row: pos.row,
                                side: anchor.side,
                                byte: pos.byte,
                            }
                        } else {
                            DiffSelectionPos {
                                row: pos.row,
                                side: anchor.side,
                                byte: 0,
                            }
                        };
                        selection.focus = Some(focus);
                    } else {
                        selection.anchor = Some(pos);
                        selection.focus = Some(pos);
                    }
                }
            }
            selection.dragging = true;
            changed = true;
        }
    }
    if selection.dragging
        && down
        && !pressed_this_frame
        && let Some(anchor) = selection.anchor
        && let Some(pointer) = pointer
        && let Some(target) = diff_drag_target(hits, pointer, anchor.side)
        && let Some(text) = diff_row_side_text(&document.rows[target.row], anchor.side)
    {
        let byte = diff_hit_byte(ui, target, text, pointer);
        let focus = DiffSelectionPos {
            row: target.row,
            side: anchor.side,
            byte,
        };
        if selection.focus != Some(focus) {
            selection.focus = Some(focus);
            changed = true;
        }
    }
    if released {
        selection.dragging = false;
    }

    if let Some(target) = selection.menu_target {
        let locale = ui.locale();
        let copy_enabled = selection.has_selection();
        let mut menu_copy = false;
        let mut menu_select_all = false;
        let _ = ui.context_menu(&target).children(|ui| {
            if ui
                .menu_item(locale.copy)
                .shortcut(Shortcut::command('c'))
                .disabled(!copy_enabled)
                .clicked()
            {
                menu_copy = true;
            }
            ui.menu_separator();
            if ui
                .menu_item(locale.select_all)
                .shortcut(Shortcut::command('a'))
                .clicked()
            {
                menu_select_all = true;
            }
        });
        if menu_copy {
            let text = selection.selected_text(document);
            if !text.is_empty() {
                ui.copy_text(text);
            }
        }
        if menu_select_all {
            select_all_diff(document, selection, selection.menu_side);
            changed = true;
        }
    }
    if ui.shortcut_pressed(Shortcut::command('a')) {
        let side = selection.anchor.map(|pos| pos.side).or(selection.menu_side);
        select_all_diff(document, selection, side);
        changed = true;
    }
    if selection.has_selection() && ui.shortcut_pressed(Shortcut::command('c')) {
        let text = selection.selected_text(document);
        if !text.is_empty() {
            ui.copy_text(text);
        }
    }
    if changed {
        ui.request_repaint();
    }
}

fn draw_diff_column_header(
    ui: &mut Ui<'_>,
    palette: &Palette,
    left_label: &str,
    right_label: &str,
) {
    ui.row()
        .w_fill()
        .h(24.0)
        .items_center()
        .bg(color(palette.head_bg))
        .children(|ui| {
            ui.container(Style::row().w(4.0).h(24.0)).children(|_| {});
            for (index, label) in [left_label, right_label].into_iter().enumerate() {
                if index == 1 {
                    ui.container(Style::row().w(1.0).h(24.0).bg(color(palette.border)))
                        .children(|_| {});
                }
                ui.row()
                    .w(Sizing::FILL)
                    .h(24.0)
                    .items_center()
                    .gap(6.0)
                    .px(4.0)
                    .children(|ui| {
                        ui.text("#")
                            .mono()
                            .text_size(12.0)
                            .text_color(color(palette.dim))
                            .w(40.0)
                            .text_align(Align::End);
                        ui.text(label)
                            .text_size(12.0)
                            .text_color(color(palette.muted))
                            .w_fill()
                            .truncate();
                    });
            }
        });
}

impl App for WorkbenchApp {
    fn update(&mut self, app: &mut cpui::AppControl<'_>) {
        if !self.first_update_seen {
            self.first_update_seen = true;
            if self.trace_startup {
                eprintln!(
                    "SVNWB_FIRST_UPDATE_MS={:.2}",
                    self.started_at.elapsed().as_secs_f64() * 1000.0
                );
            }
        }
        // 主窗口关闭即退出应用（独立差异窗口不单独保活），没有任何窗口时同样退出。
        if !app.windows().contains(&Window::MAIN) || app.windows().is_empty() {
            app.quit();
        }
    }

    fn close_requested(&mut self, window: Window) -> bool {
        if window == diff_window() {
            // 系统标题栏关闭只关闭差异窗口，清理状态后主窗口继续可用。
            self.diff_view = None;
            self.diff_open_request = false;
        } else if window == cat_window() {
            // 预览窗口同理：关闭只清理预览状态，不退出应用也不影响仓库浏览。
            self.cat = None;
            self.cat_open_request = false;
        }
        true
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        if !self.first_frame_seen {
            self.first_frame_seen = true;
            if self.trace_startup {
                eprintln!(
                    "SVNWB_FIRST_FRAME_MS={:.2}",
                    self.started_at.elapsed().as_secs_f64() * 1000.0
                );
            }
        }
        self.tick_daily_update_check(ui);

        // 先收取后台任务与浏览事件（日志 / 认证证书请求 / 完成 / 目录 / 文件内容），再绘制本帧。
        self.drain_hub_events();
        self.drain_browser_events();
        self.drain_external_open_results();
        self.drain_update_check_results();
        self.drain_update_download_results();

        // 独立差异窗口只绘制差异内容；主窗口仍是唯一的操作入口且不被差异窗口模态阻塞。
        if ui.window() == diff_window() {
            // 已经处于差异窗口，无需再向宿主请求打开/聚焦自己。
            self.diff_open_request = false;
            if self.diff_view.is_none() {
                ui.close_window();
                return;
            }
            self.draw_diff_window(ui);
            if self.diff_view.is_some() {
                self.schedule_background_repaint(ui);
                if self.bench_quit {
                    ui.quit();
                }
            }
            return;
        }

        // 独立仓库预览窗口只绘制文件内容；关闭后主窗口仍停留在仓库浏览列表。
        if ui.window() == cat_window() {
            self.cat_open_request = false;
            if self.cat.is_none() {
                ui.close_window();
                return;
            }
            self.draw_cat_window(ui);
            if self.cat.is_some() {
                self.schedule_background_repaint(ui);
                if self.bench_quit {
                    ui.quit();
                }
            }
            return;
        }

        self.handle_file_dialogs(ui);
        if let Some(action) = self.pending_theme.take() {
            self.commit_theme_action(ui, action);
        }

        let initial_palette = self.current_palette();
        let any_modal = self.commit_dialog_open
            || self.confirm.is_some()
            || self.ask.is_some()
            || self.checkout.is_some()
            || self.cat.is_some()
            || self.log_view.is_some()
            || self.credentials.is_some()
            || self.update_to_rev.is_some()
            || self.lock_dialog.is_some()
            || self.cleanup_dialog.is_some()
            || self.resolve_dialog.is_some()
            || self.wc_change.is_some()
            || self.branch_tag.is_some()
            || self.workspace_dialog.is_some()
            || self.alias_dialog.is_some()
            || self.about_dialog.is_some();
        if !any_modal
            && self.command_palette.is_none()
            && ui.shortcut_pressed(Shortcut::command('`'))
        {
            self.toggle_log_panel_manual();
            ui.request_repaint();
        }
        if !any_modal
            && self.command_palette.is_none()
            && ui.shortcut_pressed(Shortcut::command('k'))
        {
            self.open_command_palette();
        }
        let spacing = ui.theme().spacing;
        ui.column()
            .fill()
            .bg(color(initial_palette.frame_bg))
            .children(|ui| {
                let palette = self.current_palette();
                if let Some(action) = self.draw_top_bar(ui, &palette) {
                    self.queue_theme_action(ui, action);
                }
                ui.row()
                    .w_fill()
                    .h_fill()
                    .px(spacing + 2.0)
                    .pb(spacing - 2.0)
                    .gap(spacing + 2.0)
                    .children(|ui| {
                        self.draw_sidebar(ui, &palette);
                        ui.column()
                            .w_fill()
                            .h_fill()
                            .bg(color(palette.card_bg))
                            .border(1.0, color(palette.border))
                            .rounded(12.0)
                            .children(|ui| {
                                ui.column()
                                    .w_fill()
                                    .h_fill()
                                    .p(spacing + 6.0)
                                    .gap(spacing + 2.0)
                                    .children(|ui| {
                                        if self.log_expanded && self.terminal_maximized {
                                            self.draw_terminal_maximized(ui, &palette);
                                        } else if self.browser_open {
                                            self.draw_repo_browser(ui, &palette);
                                        } else {
                                            self.draw_workspace(ui, &palette);
                                        }
                                    });
                            });
                    });
                self.draw_ask_dialog(ui);
                self.draw_checkout_dialog(ui, &palette);
                self.draw_log_dialog(ui);
                self.draw_credentials_dialog(ui, &palette);
                self.draw_update_to_revision_dialog(ui, &palette);
                self.draw_lock_dialog(ui, &palette);
                self.draw_cleanup_dialog(ui, &palette);
                self.draw_resolve_dialog(ui, &palette);
                self.draw_wc_change_dialog(ui, &palette);
                self.draw_branch_tag_dialog(ui, &palette);
                self.draw_workspace_dialog(ui, &palette);
                self.draw_alias_dialog(ui, &palette);
                self.draw_about_dialog(ui, &palette);
                self.draw_command_palette(ui);
                self.draw_real_confirm_dialog(ui);
                self.draw_commit_dialog(ui);
                self.handle_list_keys(ui);
                self.draw_status_bar(ui, &palette);
            });

        // 主窗口产生的新差异内容：向宿主请求打开独立窗口；若窗口已打开，宿主会将其抬升聚焦。
        if self.diff_open_request && self.diff_view.is_some() {
            self.diff_open_request = false;
            let title = self
                .diff_view
                .as_ref()
                .map(|view| view.title.clone())
                .unwrap_or_default();
            ui.open_window(diff_window(), self.diff_window_options(&title));
        }
        if self.cat_open_request && self.cat.is_some() {
            self.cat_open_request = false;
            let tail = self
                .cat
                .as_ref()
                .map(|cat| short_url(&cat.url))
                .unwrap_or_default();
            ui.open_window(cat_window(), self.cat_window_options(&tail));
        }

        // 启动后的首次反查放在首帧绘制之后，不拖慢冷启动。
        if self.startup_pending {
            self.startup_pending = false;
            self.startup_refresh();
        }
        self.schedule_background_repaint(ui);

        if self.quit_after_update_installer || self.bench_quit {
            ui.quit();
        }
    }
}

/// “关于”弹窗中的链接行：标题与复制/打开按钮在上，完整 URL 可选中复制。
fn about_link_row(
    ui: &mut Ui<'_>,
    palette: &Palette,
    title: &str,
    url: &str,
    labels: (&str, &str),
    open_url: &mut Option<(String, String)>,
    copy_text: &mut Option<(String, String)>,
) {
    let (open_label, copy_label) = labels;
    ui.column()
        .w_fill()
        .gap(4.0)
        .p(10.0)
        .bg(color(palette.card_bg))
        .border(1.0, color(palette.border))
        .rounded(8.0)
        .children(|ui| {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text(title)
                    .text_size(14.0)
                    .font_medium()
                    .text_color(color(palette.text));
                ui.spacer();
                if ui
                    .button(open_label)
                    .icon(IconName::ExternalLink)
                    .outline()
                    .small()
                    .clicked()
                {
                    *open_url = Some((url.to_owned(), title.to_owned()));
                }
                if ui
                    .button(copy_label)
                    .icon(IconName::Copy)
                    .outline()
                    .small()
                    .clicked()
                {
                    *copy_text = Some((url.to_owned(), format!("{title}链接")));
                }
            });
            ui.text(url)
                .mono()
                .text_size(12.5)
                .selectable()
                .text_color(color(palette.muted));
        });
}

/// “关于”弹窗中的许可证/第三方声明正文页（可滚动并支持选择复制）。
fn draw_about_text_page(
    ui: &mut Ui<'_>,
    palette: &Palette,
    title: &str,
    body: &str,
    mono: bool,
    set_page: &mut Option<AboutPage>,
    close: &mut bool,
) {
    ui.row().w_fill().items_center().children(|ui| {
        if ui
            .button("返回软件信息")
            .icon(IconName::ArrowLeft)
            .outline()
            .small()
            .clicked()
        {
            *set_page = Some(AboutPage::Info);
        }
    });
    ui.text(title)
        .font_bold()
        .text_size(16.0)
        .text_color(color(palette.text));
    ui.scroll()
        .w_fill()
        .max_h(420.0)
        .bg(color(palette.card_bg))
        .border(1.0, color(palette.border))
        .rounded(8.0)
        .p(10.0)
        .children(|ui| {
            if mono {
                ui.text(body)
                    .mono()
                    .text_size(12.5)
                    .line_height(18.0)
                    .selectable()
                    .text_color(color(palette.text));
            } else {
                ui.text(body)
                    .text_size(13.5)
                    .line_height(20.0)
                    .selectable()
                    .text_color(color(palette.text));
            }
        });
    ui.row().w_fill().justify_end().children(|ui| {
        if ui.button("完成").primary().clicked() {
            *close = true;
        }
    });
}

/// 构建启动选项（字体、应用标识、窗口尺寸、初始主题、中文内置文案）。
pub fn options(theme: Theme) -> Options {
    Options::new(WINDOW_TITLE)
        .size(WINDOW_WIDTH, WINDOW_HEIGHT)
        .min_size(780.0, 560.0)
        .decorations(false)
        .app_id(APP_ID)
        .icon(app_icon())
        .locale(Locale::zh_cn())
        .themes(theme, theme)
        .mono_font(cpui::FontSpec::Name("Noto Sans Mono CJK SC".into()))
        .mono_font(cpui::FontSpec::Name("Sarasa Mono SC".into()))
        .mono_font(cpui::FontSpec::Name("WenQuanYi Zen Hei Mono".into()))
        .mono_font(cpui::FontSpec::Name("DejaVu Sans Mono".into()))
        .mono_font(cpui::FontSpec::Name("Noto Sans Mono".into()))
        .mono_font(cpui::FontSpec::Name("Liberation Mono".into()))
}

/// 内嵌窗口/任务栏图标（128×128 PNG，同一套图标也用于桌面文件与打包产物）。
fn app_icon() -> cpui::Bitmap {
    cpui::Bitmap::from_png(include_bytes!("../../../assets/svnworkbench-128.png"))
        .expect("embedded application icon is a valid PNG")
}

fn notice_color(kind: NoticeKind, palette: &Palette) -> Rgb {
    match kind {
        NoticeKind::Ok => palette.tree.added,
        NoticeKind::Warn => palette.tree.conflicted,
        NoticeKind::Error => palette.tree.deleted,
        NoticeKind::Info => palette.log.info,
    }
}

fn log_color(kind: LogKind, palette: &Palette) -> Color {
    let rgb = match kind {
        LogKind::Cmd => palette.log.cmd,
        LogKind::Ok => palette.log.ok,
        LogKind::Err => palette.log.err,
        LogKind::Warn => palette.log.warn,
        LogKind::Info => palette.log.info,
        LogKind::Phase => palette.text,
    };
    color(rgb)
}

fn wc_display_name_from_path(path: &str) -> String {
    let path = path.trim();
    PathBuf::from(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.to_owned())
}

fn fit_painted_text(p: &Painter<'_>, font: Font, text: &str, max_width: f32) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    if p.measure(font, text) <= max_width {
        return text.to_owned();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let mut candidate = out.clone();
        candidate.push(ch);
        candidate.push('…');
        if p.measure(font, &candidate) > max_width {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    out
}

fn wc_entry_menu_label(entry: &WcEntry) -> String {
    if entry.alias.trim().is_empty() {
        entry.path.clone()
    } else {
        entry.alias.clone()
    }
}

fn resolve_wc_path(input: &str) -> PathBuf {
    let trimmed = input.trim();
    if (trimmed == "~" || trimmed.starts_with("~/"))
        && let Ok(home) = std::env::var("HOME")
    {
        let rest = trimmed.strip_prefix("~/").unwrap_or("");
        if rest.is_empty() {
            return PathBuf::from(home);
        }
        return PathBuf::from(home).join(rest);
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&path))
            .unwrap_or(path)
    }
}

/// 常用 SVN 子命令（名称、说明）。说明中标注常见别名。
const SVN_SUBCOMMANDS: &[(&str, &str)] = &[
    ("status", "查看工作副本状态（st / stat）"),
    ("update", "更新到仓库最新版本（up）"),
    ("commit", "提交本地修改（ci）"),
    ("add", "将未版本控制文件加入版本控制"),
    ("delete", "删除受版本控制的文件或目录（rm / del）"),
    ("revert", "撤销本地修改"),
    ("diff", "查看修改差异（di）"),
    ("log", "查看提交历史（-l / -r 常用）"),
    ("info", "查看工作副本或条目的信息"),
    ("cleanup", "清理未完成的锁或中断的操作"),
    ("resolve", "解决文件冲突"),
    ("resolved", "将冲突标记为已解决"),
    ("propget", "读取文件或目录属性（pg）"),
    ("propset", "设置文件或目录属性（ps）"),
    ("propdel", "删除文件或目录属性（pd）"),
    ("proplist", "列出文件或目录属性（pl）"),
    ("propedit", "编辑文件或目录属性（pe）"),
    ("merge", "合并分支或修订"),
    ("switch", "切换工作副本指向的分支或 URL（sw）"),
    ("relocate", "重定位工作副本的仓库 URL"),
    ("export", "导出干净的工作副本"),
    ("import", "导入未版本控制的文件到仓库"),
    ("checkout", "检出工作副本（co）"),
    ("cat", "输出指定版本的文件内容"),
    ("list", "列出仓库目录内容（ls）"),
    ("mkdir", "创建受版本控制的目录"),
    ("copy", "复制文件或目录（cp）"),
    ("move", "移动或重命名文件或目录（mv）"),
    ("lock", "锁定文件或目录"),
    ("unlock", "解锁文件或目录"),
    ("blame", "逐行显示文件修改信息（praise / annotate）"),
    ("changelist", "管理更改列表（cl）"),
    ("upgrade", "升级工作副本格式"),
    ("patch", "应用补丁文件"),
    ("version", "显示 SVN 版本信息"),
    ("help", "显示 SVN 帮助信息"),
];

/// SVN 常见子命令别名（别名 → 规范子命令名）。
const SVN_COMMAND_ALIASES: &[(&str, &str)] = &[
    ("st", "status"),
    ("stat", "status"),
    ("up", "update"),
    ("ci", "commit"),
    ("co", "checkout"),
    ("di", "diff"),
    ("rm", "delete"),
    ("del", "delete"),
    ("mv", "move"),
    ("cp", "copy"),
    ("ls", "list"),
    ("pl", "proplist"),
    ("sw", "switch"),
    ("cl", "changelist"),
    ("praise", "blame"),
    ("annotate", "blame"),
    ("ann", "blame"),
    ("pg", "propget"),
    ("ps", "propset"),
    ("pd", "propdel"),
    ("pe", "propedit"),
];

/// 各 SVN 子命令下最常用的选项。
fn svn_command_options(command: Option<&str>) -> &'static [(&'static str, &'static str)] {
    match command {
        Some("status") => &[
            ("--show-updates", "显示仓库中的最新状态（-u）"),
            ("-u", "显示仓库中的最新状态（--show-updates）"),
            ("--no-ignore", "不要忽略被 ignore 的文件"),
            ("--ignore-externals", "不处理外部引用"),
        ],
        Some("update") => &[
            ("--accept", "冲突处理策略"),
            ("--set-depth", "设置工作副本深度"),
            ("--ignore-externals", "不处理外部引用"),
            ("--force", "允许原地更新或切换"),
        ],
        Some("commit") => &[
            ("-m", "指定提交说明（--message）"),
            ("--message", "指定提交说明（-m）"),
            ("--with-revprop", "同时设置修订属性"),
            ("--depth", "限制提交深度"),
        ],
        Some("diff") => &[
            ("--summarize", "只输出摘要（--summarize）"),
            ("--git", "以 Git 格式显示差异"),
            ("--change", "查看单个修订的差异（-c）"),
            ("--revision", "指定修订范围（-r）"),
        ],
        Some("log") => &[
            ("-l", "限制显示的提交条数（--limit）"),
            ("--limit", "限制显示的提交条数（-l）"),
            ("--stop-on-copy", "遇到复制操作时停止"),
            ("--search", "按提交说明或作者搜索"),
            ("--verbose", "显示修改的路径（-v）"),
        ],
        Some("add") => &[
            ("--force", "忽略忽略规则强制添加"),
            ("--no-ignore", "包含被忽略的文件"),
            ("--depth", "限制添加深度"),
        ],
        Some("revert") => &[
            ("-R", "递归还原（--recursive）"),
            ("--recursive", "递归还原（-R）"),
            ("--depth", "限制还原深度"),
        ],
        Some("delete") => &[
            ("--force", "强制删除"),
            ("--keep-local", "保留本地文件"),
            ("--dry-run", "仅模拟删除"),
        ],
        Some("merge") => &[
            ("--dry-run", "仅模拟合并"),
            ("--record-only", "仅记录合并信息"),
            ("--reintegrate", "反向合并回源分支"),
            ("--allow-mixed-revisions", "允许混合修订版本合并"),
            ("-c", "指定单个修订（--change）"),
        ],
        Some("switch") => &[
            ("--accept", "冲突处理策略"),
            ("--ignore-ancestry", "忽略祖先关系"),
            ("--force", "强制切换"),
        ],
        Some("checkout") => &[
            ("--revision", "指定检出修订版本（-r）"),
            ("--depth", "限制检出深度"),
            ("--force", "允许覆盖已有文件"),
        ],
        Some("info") => &[
            ("--show-item", "只显示指定信息项"),
            ("--show-revs", "显示修订类型（eligible / merged）"),
            ("-R", "递归显示（--recursive）"),
        ],
        Some("resolve") => &[
            ("--accept", "冲突处理策略"),
            ("-R", "递归解决（--recursive）"),
        ],
        _ => &[],
    }
}

/// 所有 SVN 子命令都适用的常用选项。
const SVN_COMMON_OPTIONS: &[(&str, &str)] = &[
    ("-m", "指定提交说明（--message）"),
    ("--message", "指定提交说明（-m）"),
    ("-r", "指定修订版本（--revision）"),
    ("--revision", "指定修订版本（-r）"),
    ("-c", "指定单个修订（--change）"),
    ("--change", "指定单个修订（-c）"),
    ("-v", "输出详细信息（--verbose）"),
    ("--verbose", "输出详细信息（-v）"),
    ("-R", "递归操作（--recursive）"),
    ("--recursive", "递归操作（-R）"),
    ("--depth", "操作深度：empty / files / immediates / infinity"),
    ("--set-depth", "设置工作副本深度"),
    ("--force", "强制执行（视子命令而定）"),
    ("--dry-run", "仅模拟，不实际执行"),
    ("--accept", "冲突处理策略"),
    ("--show-item", "显示指定信息项（info）"),
    ("--xml", "以 XML 格式输出"),
    ("--changelist", "仅操作指定更改列表"),
    ("--username", "指定认证用户名"),
    ("--password", "指定认证密码"),
    ("--no-auth-cache", "不缓存认证信息"),
    ("--non-interactive", "不进行交互式认证提示"),
    ("--config-dir", "指定配置目录"),
    ("--ignore-externals", "忽略外部引用"),
    ("--include-externals", "包含外部引用"),
    ("--revprop", "操作修订属性"),
    ("-h", "显示帮助信息（--help）"),
    ("--help", "显示帮助信息（-h）"),
];

const SVN_DEPTH_VALUES: &[(&str, &str)] = &[
    ("empty", "只处理目标本身"),
    ("files", "处理目标及其文件"),
    ("immediates", "处理目标及其直接子项"),
    ("infinity", "完全递归处理"),
];

const SVN_ACCEPT_VALUES: &[(&str, &str)] = &[
    ("postpone", "稍后手动处理冲突"),
    ("base", "保留冲突前的本地版本"),
    ("mine-full", "保留全部本地修改"),
    ("theirs-full", "采用全部仓库版本"),
    ("working", "保留当前工作文件"),
    ("mine-conflict", "保留冲突处的本地修改"),
    ("theirs-conflict", "采用冲突处的仓库修改"),
];

const SVN_SHOW_ITEM_VALUES: &[(&str, &str)] = &[
    ("kind", "条目类型"),
    ("url", "完整 URL"),
    ("relative-url", "相对 URL"),
    ("repos-root-url", "仓库根 URL"),
    ("repos-uuid", "仓库 UUID"),
    ("revision", "当前修订号"),
    ("last-changed-revision", "最后修改的修订号"),
    ("last-changed-date", "最后修改时间"),
    ("last-changed-author", "最后修改作者"),
    ("wc-root", "工作副本根目录"),
];

const SVN_REVISION_VALUES: &[(&str, &str)] = &[
    ("HEAD", "仓库最新修订"),
    ("BASE", "工作副本基准修订"),
    ("COMMITTED", "最后提交的修订"),
    ("PREV", "上一个修订"),
];

const SVN_SHOW_REVS_VALUES: &[(&str, &str)] =
    &[("eligible", "尚未合并的修订"), ("merged", "已合并的修订")];

/// 某选项后应补全的常用取值。
fn terminal_option_values(option: &str) -> Option<&'static [(&'static str, &'static str)]> {
    match option {
        "--depth" | "--set-depth" => Some(SVN_DEPTH_VALUES),
        "--accept" => Some(SVN_ACCEPT_VALUES),
        "--show-item" => Some(SVN_SHOW_ITEM_VALUES),
        "-r" | "--revision" => Some(SVN_REVISION_VALUES),
        "--show-revs" => Some(SVN_SHOW_REVS_VALUES),
        _ => None,
    }
}

/// 将 SVN 子命令别名或全名映射到规范子命令名。
fn canonical_svn_subcommand(token: &str) -> Option<&'static str> {
    let lower = token.to_ascii_lowercase();
    if let Some((name, _)) = SVN_SUBCOMMANDS.iter().find(|(name, _)| *name == lower) {
        return Some(*name);
    }
    SVN_COMMAND_ALIASES
        .iter()
        .find(|(alias, _)| *alias == lower)
        .map(|(_, canonical)| *canonical)
}

/// 生成子命令补全候选；支持全名、别名与大小写不敏感匹配。
fn svn_subcommand_completions(prefix: &str) -> Vec<TerminalCompletion> {
    let lower = prefix.to_ascii_lowercase();
    let mut ranked: Vec<(u8, usize, TerminalCompletion)> = Vec::new();
    for (index, (name, description)) in SVN_SUBCOMMANDS.iter().enumerate() {
        let rank = if *name == lower {
            Some(0)
        } else if SVN_COMMAND_ALIASES
            .iter()
            .any(|(alias, canonical)| canonical == name && *alias == lower)
        {
            Some(1)
        } else if name.starts_with(&lower) {
            Some(2)
        } else if SVN_COMMAND_ALIASES
            .iter()
            .any(|(alias, canonical)| canonical == name && alias.starts_with(&lower))
        {
            Some(3)
        } else {
            None
        };
        if let Some(rank) = rank {
            ranked.push((
                rank,
                index,
                TerminalCompletion {
                    insert: (*name).to_owned(),
                    description,
                },
            ));
        }
    }
    ranked.sort_by_key(|(rank, index, _)| (*rank, *index));
    ranked.into_iter().map(|(_, _, item)| item).collect()
}

/// 生成选项补全候选：优先当前子命令相关选项，再补充全局常用选项。
fn svn_option_completions(subcommand: Option<&str>, prefix: &str) -> Vec<TerminalCompletion> {
    let lower = prefix.to_ascii_lowercase();
    let mut options: Vec<(&str, &str)> = Vec::new();
    if let Some(command) = subcommand {
        options.extend_from_slice(svn_command_options(Some(command)));
    }
    options.extend_from_slice(SVN_COMMON_OPTIONS);

    let mut seen: Vec<&str> = Vec::new();
    let mut ranked: Vec<(u8, usize, TerminalCompletion)> = Vec::new();
    for (insert, description) in options {
        if seen.contains(&insert) {
            continue;
        }
        seen.push(insert);
        let insert_lower = insert.to_ascii_lowercase();
        let rank = if insert_lower == lower {
            Some(0)
        } else if lower.is_empty() || insert_lower.starts_with(&lower) {
            Some(1)
        } else {
            None
        };
        if let Some(rank) = rank {
            ranked.push((
                rank,
                ranked.len(),
                TerminalCompletion {
                    insert: insert.to_owned(),
                    description,
                },
            ));
        }
    }
    ranked.sort_by_key(|(rank, index, _)| (*rank, *index));
    ranked.into_iter().map(|(_, _, item)| item).collect()
}

/// 生成选项取值补全候选（如 `--depth`、`--accept`、`-r`）。
fn svn_option_value_completions(option: &str, prefix: &str) -> Vec<TerminalCompletion> {
    let Some(values) = terminal_option_values(option) else {
        return Vec::new();
    };
    let lower = prefix.to_ascii_lowercase();
    let mut ranked: Vec<(u8, usize, TerminalCompletion)> = Vec::new();
    for (index, (value, description)) in values.iter().enumerate() {
        let value_lower = value.to_ascii_lowercase();
        let rank = if value_lower == lower {
            Some(0)
        } else if value_lower.starts_with(&lower) {
            Some(1)
        } else {
            None
        };
        if let Some(rank) = rank {
            ranked.push((
                rank,
                index,
                TerminalCompletion {
                    insert: (*value).to_owned(),
                    description,
                },
            ));
        }
    }
    ranked.sort_by_key(|(rank, index, _)| (*rank, *index));
    ranked.into_iter().map(|(_, _, item)| item).collect()
}

/// 光标前的终端 token 扫描结果。
struct TerminalTokenScan {
    /// 当前 token 之前的完整参数（已按引号/转义规则拆分）。
    completed: Vec<String>,
    /// 光标所在正在输入的 token。
    token: String,
    /// 当前 token 起始字节位置；末尾为空白时光标位置即插入点。
    token_start: usize,
    /// 当前位于未闭合引号或未完成转义中，此时不提供补全。
    incomplete: bool,
}

/// 扫描 `input[..caret]`，识别光标所在 token 与之前已完成的参数。
fn scan_terminal_tokens(input: &str, caret: usize) -> TerminalTokenScan {
    let prefix = &input[..caret];
    let mut completed: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut start: Option<usize> = None;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut escape_next = false;

    for (index, ch) in prefix.char_indices() {
        if let Some(q) = quote {
            if escaped {
                current.push(ch);
                escaped = false;
            } else if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        if escape_next {
            current.push(ch);
            escape_next = false;
            continue;
        }
        match ch {
            '\\' => {
                start.get_or_insert(index);
                escape_next = true;
            }
            '\'' | '"' => {
                start.get_or_insert(index);
                quote = Some(ch);
            }
            c if c.is_whitespace() => {
                if start.take().is_some() {
                    completed.push(std::mem::take(&mut current));
                }
            }
            _ => {
                start.get_or_insert(index);
                current.push(ch);
            }
        }
    }

    let incomplete = quote.is_some() || escape_next || escaped;
    match start {
        Some(token_start) => TerminalTokenScan {
            completed,
            token: current,
            token_start,
            incomplete,
        },
        None => TerminalTokenScan {
            completed,
            token: String::new(),
            token_start: caret,
            incomplete,
        },
    }
}

/// 剥离输入开头可选的 `svn` / `svn.exe` 前缀。
fn strip_svn_prefix(mut tokens: Vec<String>) -> Vec<String> {
    if tokens.first().is_some_and(|token| {
        token.eq_ignore_ascii_case("svn") || token.eq_ignore_ascii_case("svn.exe")
    }) {
        tokens.remove(0);
    }
    tokens
}

/// 按当前输入与光标位置计算终端补全候选（子命令 / 选项 / 常用取值）。
fn terminal_completions(input: &str, caret: usize) -> TerminalCompletions {
    let caret = caret.min(input.len());
    if !input.is_char_boundary(caret) || input.trim().is_empty() {
        return TerminalCompletions {
            range: caret..caret,
            add_space: false,
            candidates: Vec::new(),
        };
    }
    let scan = scan_terminal_tokens(input, caret);
    let range = scan.token_start..caret;
    let add_space = caret == input.len();
    if scan.incomplete {
        return TerminalCompletions {
            range,
            add_space,
            candidates: Vec::new(),
        };
    }
    let completed = strip_svn_prefix(scan.completed);
    let prefix = scan.token;
    let candidates = if completed.is_empty() {
        svn_subcommand_completions(&prefix)
    } else {
        let subcommand = canonical_svn_subcommand(&completed[0]);
        let previous = completed.last().map(|token| token.to_ascii_lowercase());
        if let Some(previous) = previous.as_deref()
            && terminal_option_values(previous).is_some()
            && !prefix.starts_with('-')
        {
            svn_option_value_completions(previous, &prefix)
        } else if prefix.starts_with('-') || (prefix.is_empty() && completed.len() <= 1) {
            svn_option_completions(subcommand, &prefix)
        } else {
            Vec::new()
        }
    };
    TerminalCompletions {
        range,
        add_space,
        candidates,
    }
}

/// 计算接受某个补全候选后的插入文本与轮换状态。
fn complete_terminal_input(
    input: &str,
    replace_range: Range<usize>,
    add_space: bool,
    candidates: &[TerminalCompletion],
    index: usize,
) -> (String, Option<TerminalCompletionCycle>) {
    let candidate = &candidates[index];
    let replacement = if add_space {
        format!("{} ", candidate.insert)
    } else {
        candidate.insert.clone()
    };
    let new_end = replace_range.start + replacement.len();
    let new_input = format!(
        "{}{}{}",
        &input[..replace_range.start],
        replacement,
        &input[replace_range.end..]
    );
    let cycle = (candidates.len() > 1).then(|| TerminalCompletionCycle {
        candidates: candidates.to_vec(),
        index,
        range: replace_range.start..new_end,
        add_space,
        input: new_input,
        caret: new_end,
    });
    (replacement, cycle)
}

fn initial_log_lines() -> Vec<LogLine> {
    vec![
        LogLine {
            text: "SVNWorkBench 终端 · 工作副本页".into(),
            kind: LogKind::Phase,
        },
        LogLine {
            text: "$ svn --version --quiet   # 命令层已就绪，按需调用系统 svn".into(),
            kind: LogKind::Cmd,
        },
        LogLine {
            text: "工作目录自动使用当前工作副本；输出与错误都会显示在这里".into(),
            kind: LogKind::Info,
        },
        LogLine {
            text: "按 Ctrl+` 呼出/收起终端；输入子命令（Tab 补全）后回车执行".into(),
            kind: LogKind::Info,
        },
    ]
}

/// 解析终端输入为 svn 参数数组（不经过 shell）：
/// 剥离可选的 `svn` 前缀，支持单双引号与反斜杠转义，拒绝空命令与未闭合引号。
fn parse_terminal_command(input: &str) -> Result<Vec<String>, String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
                in_token = true;
            }
            Some('\'') => {
                current.push(ch);
                in_token = true;
            }
            Some(_) => {
                if ch == '\\' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    } else {
                        current.push('\\');
                    }
                } else {
                    current.push(ch);
                }
                in_token = true;
            }
            None => match ch {
                c if c.is_whitespace() => {
                    if in_token || !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                }
                '\'' | '"' => {
                    quote = Some(ch);
                    in_token = true;
                }
                '\\' => {
                    let Some(next) = chars.next() else {
                        return Err("命令末尾存在未完成的转义字符 \\".to_owned());
                    };
                    current.push(next);
                    in_token = true;
                }
                _ => {
                    current.push(ch);
                    in_token = true;
                }
            },
        }
    }
    if quote.is_some() {
        return Err("命令中存在未闭合的引号".to_owned());
    }
    if in_token || !current.is_empty() {
        tokens.push(current);
    }
    if tokens.first().is_some_and(|token| {
        token.eq_ignore_ascii_case("svn") || token.eq_ignore_ascii_case("svn.exe")
    }) {
        tokens.remove(0);
    }
    if tokens.is_empty() || tokens[0].is_empty() {
        return Err("请输入要执行的 SVN 子命令（例如 status、info 或 update）".to_owned());
    }
    if tokens.iter().any(|arg| arg.contains('\0')) {
        return Err("命令参数不能包含空字符".to_owned());
    }
    Ok(tokens)
}

/// 取文本末尾若干非空行（认证/证书弹窗展示 svn 错误摘要）。
fn first_line(message: &str) -> String {
    message
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .to_owned()
}

fn short_url(url: &str) -> String {
    let tail = url.trim_end_matches('/').rsplit('/').next().unwrap_or(url);
    let decoded = decode_svn_url(tail);
    if decoded.is_empty() {
        url.to_owned()
    } else {
        decoded
    }
}

fn tail_message(message: &str, max_lines: usize) -> String {
    let lines: Vec<&str> = message
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.len() <= max_lines {
        lines.join("\n")
    } else {
        lines[lines.len() - max_lines..].join("\n")
    }
}

#[cfg(test)]
mod update_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use svnwb_core::status::ItemStatus;

    #[test]
    fn terminal_command_parser_strips_svn_and_handles_quotes() {
        assert_eq!(
            parse_terminal_command("svn status").unwrap(),
            vec!["status"]
        );
        assert_eq!(
            parse_terminal_command("  SVN   info  --show-item revision  ").unwrap(),
            vec!["info", "--show-item", "revision"]
        );
        assert_eq!(
            parse_terminal_command("commit -m \"含 空格 的说明\" \"a b.txt\"").unwrap(),
            vec!["commit", "-m", "含 空格 的说明", "a b.txt"]
        );
        assert_eq!(
            parse_terminal_command("commit -m 'single quoted'").unwrap(),
            vec!["commit", "-m", "single quoted"]
        );
        assert_eq!(
            parse_terminal_command(r#"commit -m "esc \" quote" path\ with\ space"#).unwrap(),
            vec!["commit", "-m", "esc \" quote", "path with space"]
        );
        assert_eq!(
            parse_terminal_command("commit -m \"\"").unwrap(),
            vec!["commit", "-m", ""]
        );
        assert!(parse_terminal_command("").is_err());
        assert!(parse_terminal_command("   ").is_err());
        assert!(parse_terminal_command("svn").is_err());
        assert!(parse_terminal_command("svn status \"unclosed").is_err());
        assert!(parse_terminal_command("status trailing\\").is_err());
        // 解析结果永不经过 shell：分号、管道、重定向保留为普通参数。
        assert_eq!(
            parse_terminal_command("status ; echo hi | cat > out").unwrap(),
            vec!["status", ";", "echo", "hi", "|", "cat", ">", "out"]
        );
    }

    #[test]
    fn terminal_completion_suggests_subcommands_options_and_values() {
        // 空输入不弹补全。
        assert!(terminal_completions("", 0).candidates.is_empty());
        assert!(terminal_completions("   ", 3).candidates.is_empty());

        // 子命令前缀与别名（st → status），插入后补空格。
        let sta = terminal_completions("sta", 3);
        assert_eq!(sta.range, 0..3);
        assert!(sta.add_space);
        assert_eq!(sta.candidates[0].insert, "status");
        assert_eq!(sta.candidates.first().unwrap().insert, "status");
        assert_eq!(sta.candidates.len(), 1);

        // 允许显式输入 svn 前缀，替换范围只覆盖当前 token。
        let prefixed = terminal_completions("svn st", 6);
        assert_eq!(prefixed.range, 4..6);
        assert_eq!(prefixed.candidates[0].insert, "status");

        // 别名精确命中排在普通前缀匹配之前：co → checkout、commit、copy。
        let co = terminal_completions("co", 2);
        let names: Vec<&str> = co
            .candidates
            .iter()
            .map(|item| item.insert.as_str())
            .collect();
        assert_eq!(&names[..3], ["checkout", "commit", "copy"]);

        // 子命令后按 Tab 提示该子命令常用选项。
        let commit = terminal_completions("commit ", 7);
        assert!(
            commit
                .candidates
                .iter()
                .any(|item| item.insert == "-m" && item.description.contains("提交说明"))
        );
        assert!(
            commit
                .candidates
                .iter()
                .any(|item| item.insert == "--depth")
        );
        let status = terminal_completions("status -", 8);
        assert!(
            status
                .candidates
                .iter()
                .any(|item| item.insert == "--show-updates")
        );

        // 选项取值补全：--depth、--accept、--show-item、-r。
        let depth = terminal_completions("commit --depth in", 17);
        assert_eq!(depth.candidates.len(), 1);
        assert_eq!(depth.candidates[0].insert, "infinity");
        let accept = terminal_completions("update --accept mine-", 21);
        let accept_names: Vec<&str> = accept
            .candidates
            .iter()
            .map(|item| item.insert.as_str())
            .collect();
        assert_eq!(accept_names, ["mine-full", "mine-conflict"]);
        let show_item = terminal_completions("info --show-item last-", 22);
        assert!(
            show_item
                .candidates
                .iter()
                .any(|item| item.insert == "last-changed-revision")
        );
        let revision = terminal_completions("log -r he", 9);
        assert_eq!(revision.candidates[0].insert, "HEAD");

        // 未闭合引号与路径参数不胡乱补全命令。
        assert!(
            terminal_completions("commit -m \"unfinished", 23)
                .candidates
                .is_empty()
        );
        assert!(
            terminal_completions("add path/to/file", 16)
                .candidates
                .is_empty()
        );
    }

    #[test]
    fn terminal_completion_replaces_token_and_cycles_candidates() {
        let candidates = terminal_completions("co", 2).candidates;
        let input = "co";
        let (replacement, cycle) = complete_terminal_input(input, 0..2, true, &candidates, 0);
        assert_eq!(replacement, "checkout ");
        let cycle = cycle.expect("多个候选应保留轮换状态");
        assert_eq!(cycle.index, 0);
        assert_eq!(cycle.range, 0..9);
        assert_eq!(cycle.input, "checkout ");
        assert_eq!(cycle.caret, 9);

        let (replacement, next) = complete_terminal_input(
            &cycle.input,
            cycle.range.clone(),
            cycle.add_space,
            &cycle.candidates,
            1,
        );
        assert_eq!(replacement, "commit ");
        let next = next.expect("继续保留轮换状态");
        assert_eq!(next.index, 1);
        assert_eq!(next.range, 0..7);
        assert_eq!(next.input, "commit ");
        assert_eq!(next.caret, 7);

        // 唯一候选不进入轮换，下一次 Tab 可继续补全后续 token。
        let single = terminal_completions("sta", 3).candidates;
        let (replacement, cycle) = complete_terminal_input("sta", 0..3, true, &single, 0);
        assert_eq!(replacement, "status ");
        assert!(cycle.is_none());
    }

    #[test]
    fn terminal_wrapped_ranges_split_long_lines_without_losing_text() {
        let fonts = cpui::FontSystem::new(&cpui_test::fonts()).unwrap();
        let font = Font::mono(13.0);
        let text = "LONGWRAPSTART-abcdefghijklmnopqrstuvwxyz-0123456789-LONGWRAPEND";
        let char_width = fonts.measure(font, "a");
        let max_width = char_width * 12.5;

        let ranges = terminal_wrapped_ranges(text, max_width, &fonts);
        assert!(ranges.len() > 1, "长行应拆成多个视觉行: {ranges:?}");
        assert_eq!(ranges.first().unwrap().start, 0);
        assert_eq!(ranges.last().unwrap().end, text.len());
        for pair in ranges.windows(2) {
            assert_eq!(pair[0].end, pair[1].start, "视觉行应连续覆盖原始字节");
        }
        for range in &ranges {
            let width = fonts.measure(font, &text[range.clone()]);
            assert!(
                width <= max_width + 0.01,
                "视觉行宽度应适配可用宽度: {range:?} width={width}"
            );
        }
        let joined: String = ranges.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(joined, text, "折行不能丢失任何字符");

        assert_eq!(terminal_wrapped_ranges("", max_width, &fonts), vec![0..0]);
        assert_eq!(
            terminal_wrapped_ranges("short", max_width, &fonts),
            vec![0..5]
        );
    }

    #[test]
    fn terminal_selection_text_preserves_blank_lines() {
        let lines = vec![
            LogLine {
                kind: LogKind::Info,
                text: "alpha".into(),
            },
            LogLine {
                kind: LogKind::Info,
                text: String::new(),
            },
            LogLine {
                kind: LogKind::Info,
                text: "omega".into(),
            },
        ];
        // 从空行开头跨到第三行末尾，复制结果应保留前导与中间空行。
        let mut selection = TerminalSelection {
            anchor: Some(TerminalSelectionPos { row: 1, byte: 0 }),
            focus: Some(TerminalSelectionPos { row: 2, byte: 5 }),
            ..TerminalSelection::default()
        };
        assert_eq!(selection.selected_text(&lines), "\nomega");

        // 从第一行末尾到第三行开头，应保留行分隔换行。
        selection.anchor = Some(TerminalSelectionPos { row: 0, byte: 5 });
        selection.focus = Some(TerminalSelectionPos { row: 2, byte: 0 });
        assert_eq!(selection.selected_text(&lines), "\n\n");

        // 跨行反向选择与正向选择结果一致。
        selection.anchor = Some(TerminalSelectionPos { row: 2, byte: 5 });
        selection.focus = Some(TerminalSelectionPos { row: 0, byte: 0 });
        assert_eq!(selection.selected_text(&lines), "alpha\n\nomega");
    }

    #[test]
    fn notice_color_keeps_semantics_across_themes() {
        let light = svnwb_core::theme::palette_for("晴昼");
        assert_eq!(notice_color(NoticeKind::Ok, &light), light.tree.added);
        assert_eq!(notice_color(NoticeKind::Error, &light), light.tree.deleted);
        let dark = svnwb_core::theme::palette_for("夜航");
        assert_ne!(notice_color(NoticeKind::Ok, &dark), light.tree.added);
        assert_ne!(notice_color(NoticeKind::Error, &dark), light.tree.deleted);
    }

    #[test]
    fn log_colors_follow_palette() {
        let p = svnwb_core::theme::palette_for("晴昼");
        assert_eq!(log_color(LogKind::Cmd, &p), color(p.log.cmd));
        assert_eq!(log_color(LogKind::Warn, &p), color(p.log.warn));
        assert_eq!(log_color(LogKind::Ok, &p), color(p.log.ok));
        assert_eq!(log_color(LogKind::Err, &p), color(p.log.err));
        assert_eq!(log_color(LogKind::Info, &p), color(p.log.info));
        assert_eq!(log_color(LogKind::Phase, &p), color(p.text));
        assert_ne!(
            log_color(LogKind::Ok, &p),
            log_color(LogKind::Err, &p),
            "成功与失败必须使用可区分的颜色"
        );
    }

    #[test]
    fn sample_data_covers_all_primary_statuses() {
        let items = sample_changes();
        let statuses: Vec<ItemStatus> = items.iter().map(|i| i.status).collect();
        assert!(statuses.contains(&ItemStatus::Modified));
        assert!(statuses.contains(&ItemStatus::Added));
        assert!(statuses.contains(&ItemStatus::Deleted));
        assert!(statuses.contains(&ItemStatus::Conflicted));
        assert!(statuses.contains(&ItemStatus::Missing));
        assert!(statuses.contains(&ItemStatus::Unversioned));
        assert!(statuses.contains(&ItemStatus::Ignored));
        assert_eq!(items.last().unwrap().status, ItemStatus::Unversioned);
    }

    #[test]
    fn font_stack_prefers_cjk_mono_then_fallbacks() {
        // options() 在无显示环境下也能构造；这里只验证配置值不依赖图形初始化。
        let p = svnwb_core::theme::palette_for("晴昼");
        let opts = options(cpui_theme(&p));
        assert_eq!(opts.title, "SVNWorkBench");
        assert_eq!(opts.app_id.as_deref(), Some(APP_ID));
        assert_eq!(opts.icon.as_ref().map(|icon| icon.size()), Some((128, 128)));
        assert!(opts.fonts.mono.len() >= 4);
    }

    #[test]
    fn app_icon_is_embedded_128px_png() {
        assert_eq!(app_icon().size(), (128, 128));
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn diff_cell_spans_merge_inline_and_search_highlights() {
        let spans = diff_cell_spans("abcdef", &[1..4], &[(0, 3..5), (1, 4..6)], 1);
        assert_eq!(
            spans
                .iter()
                .map(|span| (span.range.clone(), span.inline, span.search))
                .collect::<Vec<_>>(),
            vec![
                (0..1, false, None),
                (1..3, true, None),
                (3..4, true, Some(false)),
                (4..5, false, Some(false)),
                (5..6, false, Some(true)),
            ]
        );
    }
}
