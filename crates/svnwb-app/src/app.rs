//! 主窗口：工作副本页（真实 `svn info` / `svn status` / 提交 / 还原 / 删除 / 添加 / 更新）、
//! 后台任务事件接入、认证/证书弹窗、主题系统与自绘改动列表。
//!
//! 仅为测试/嵌入保留 `preview_data` 模式（示例改动、不调用 svn）。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cpui::{
    Align, App, Color, FileDialog, FileDialogOutcome, IconName, Key, Locale, Options, Response,
    Shortcut, Style, Theme, Ui,
};
use svnwb_config::ConfigStore;
use svnwb_core::change_list::{ChangeListState, Modifiers};
use svnwb_core::paths::{APP_NAME, log_dir};
use svnwb_core::revert::{RevertPlan, plan_revert};
use svnwb_core::theme::{Palette, Rgb, THEME_DEFAULT};
use svnwb_core::urlutil::decode_svn_url;
use svnwb_svn::{
    Event as SvnEvent, Hub, HubOptions, LogKind as SvnLogKind, Reply, SvnOp, TaskError,
    TaskErrorKind, TaskResult,
};

use crate::sample::sample_changes;
use crate::theme::{color, cpui_theme};
use crate::theme_registry::ThemeRegistry;
use crate::widgets::change_list::{self, ChangeListFrame, RowClick};

const WINDOW_WIDTH: f32 = 1120.0;
const WINDOW_HEIGHT: f32 = 780.0;
const LABEL_WIDTH: f32 = 64.0;
const WINDOW_TITLE: &str = "SVNWorkBench";

/// 结果提示的语义类型（对应状态栏右下角常驻结果）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoticeKind {
    Ok,
    Warn,
    Error,
    Info,
}

/// 运行日志行类型。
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

/// 对比方式（`ask` / `meld` / `builtin`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffMode {
    Ask,
    Meld,
    Builtin,
}

impl DiffMode {
    const ALL: [(Self, &'static str); 3] = [
        (Self::Ask, "每次询问"),
        (Self::Meld, "总是用 meld"),
        (Self::Builtin, "总是用内置窗口"),
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Ask => "每次询问",
            Self::Meld => "meld",
            Self::Builtin => "内置窗口",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Meld => "meld",
            Self::Builtin => "builtin",
        }
    }

    fn from_key(value: &str) -> Self {
        match value {
            "meld" => Self::Meld,
            "builtin" => Self::Builtin,
            _ => Self::Ask,
        }
    }
}

enum ThemeAction {
    Select(String),
    ReloadCustom,
}

/// 正在等待结果的任务类型（用于把 Done 事件路由回界面状态）。
#[derive(Debug, Clone)]
enum PendingKind {
    Probe { origin: ProbeOrigin, path: String },
    Status { quiet: bool },
    Update,
    Add { count: usize },
    Revert,
    Delete,
    Commit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbeOrigin {
    Startup,
    Manual,
    WcPicked,
}

/// 需要用户确认后才会执行的 SVN 操作。
#[derive(Debug, Clone)]
enum ConfirmAction {
    Commit { paths: Vec<String>, message: String },
    Revert { plan: RevertPlan },
    Delete { paths: Vec<String> },
}

#[derive(Debug, Clone)]
struct ConfirmDialog {
    action: ConfirmAction,
    title: String,
    body: String,
    ok_text: String,
    danger: bool,
}

#[derive(Debug, Clone)]
enum AskDialog {
    Auth { message: String },
    Cert { message: String },
}

/// 主应用状态。所有界面状态都由应用持有，主题切换只换颜色、不重建状态。
pub struct WorkbenchApp {
    started_at: Instant,
    trace_startup: bool,
    bench_quit: bool,
    first_frame_seen: bool,
    first_update_seen: bool,
    preview_data: bool,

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
    last_log_path: Option<PathBuf>,
    close_ask_dialog: bool,

    config: Option<ConfigStore>,
    registry: ThemeRegistry,
    theme_name: String,
    pending_theme: Option<ThemeAction>,

    wc_path: String,
    svn_url: String,
    commit_message: String,
    auto_refresh: bool,
    trust_cert: bool,

    changes: ChangeListState,
    last_list_response: Option<Response>,
    context_row: Option<usize>,
    context_target: Option<Response>,
    diff_mode: DiffMode,
    commit_dialog_open: bool,

    log_expanded: bool,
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
        let diff_mode = config
            .as_ref()
            .map(|store| DiffMode::from_key(&store.settings().diff_tool))
            .unwrap_or(DiffMode::Ask);
        let hub = Hub::new(HubOptions {
            trust_server_cert: trust_cert,
            log_dir: log_dir(),
            svn_bin: "svn".to_owned(),
        });
        let startup_pending = !wc_path.is_empty();
        let startup_from_config = cli_wc.is_none() && !wc_path.is_empty();

        Self {
            started_at,
            trace_startup: std::env::var_os("SVNWB_TRACE_STARTUP").is_some(),
            bench_quit: std::env::var_os("SVNWB_BENCH_QUIT").is_some(),
            first_frame_seen: false,
            first_update_seen: false,
            preview_data: false,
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
            last_log_path: None,
            close_ask_dialog: false,
            config,
            registry,
            theme_name,
            pending_theme: None,
            wc_path,
            svn_url,
            commit_message: String::new(),
            auto_refresh: true,
            trust_cert,
            changes: ChangeListState::new(),
            last_list_response: None,
            context_row: None,
            context_target: None,
            diff_mode,
            commit_dialog_open: false,
            log_expanded: false,
            log_lines: initial_log_lines(),
            status_text: "就绪".into(),
            toast: None,
        }
    }

    /// 注入自定义 Hub（测试用假/真实 svn、专用日志目录）。
    pub fn with_hub(mut self, hub: Hub) -> Self {
        self.hub = hub;
        self
    }

    /// 使用示例改动数据（不调用 svn），保留阶段 1 的列表/弹窗交互测试路径。
    pub fn with_preview_data(mut self) -> Self {
        self.preview_data = true;
        self.startup_pending = false;
        self.startup_from_config = false;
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

    /// 状态栏右下角常驻结果文本（没有时为 `None`）。
    pub fn toast_text(&self) -> Option<&str> {
        self.toast.as_ref().map(|(message, _)| message.as_str())
    }

    /// 当前对比方式（`ask` / `meld` / `builtin`）。
    pub fn diff_tool(&self) -> &'static str {
        self.diff_mode.key()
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

    fn persist_diff_tool(&mut self, tool: &str) {
        if let Some(config) = &mut self.config
            && let Err(err) = config.set_diff_tool(tool)
        {
            self.append_log(LogKind::Warn, format!("保存对比方式失败: {err}"));
            self.toast = Some((format!("保存对比方式失败：{err}"), NoticeKind::Warn));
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

    /// 后台任务是否正在运行。
    pub fn hub_busy(&self) -> bool {
        self.hub.is_busy() || self.pending.is_some()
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

    fn save_form_if_verified(&mut self) {
        if self.preview_data {
            return;
        }
        if self.wc_path.trim().is_empty() {
            self.svn_url.clear();
            self.url_auto = None;
            self.wc_ok_path = None;
            self.save_wc_fields();
        } else if self.wc_ok_path.as_deref() == Some(self.wc_abs_string().as_str()) {
            self.save_wc_fields();
        }
    }

    fn start_op(&mut self, op: SvnOp, pending: PendingKind) -> bool {
        let label = op.mode_label();
        match self.hub.start(op) {
            Ok(_run_id) => {
                self.pending = Some(pending);
                self.status_text = format!("运行中：{label}");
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
            if matches!(origin, ProbeOrigin::Manual | ProbeOrigin::WcPicked) {
                self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            }
            return;
        };
        if !abs.is_dir() {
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
            return;
        }
        let path = abs.to_string_lossy().into_owned();
        let _ = self.start_op(
            SvnOp::Info {
                target: path.clone(),
            },
            PendingKind::Probe { origin, path },
        );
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
    }

    fn startup_refresh(&mut self) {
        if self.preview_data || self.wc_path.trim().is_empty() {
            return;
        }
        let Some(abs) = self.current_wc() else {
            return;
        };
        if !abs.is_dir() {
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
        let Some(wc) = self.current_wc() else {
            self.notify(NoticeKind::Warn, "请先填写工作副本路径");
            return;
        };
        match action {
            ConfirmAction::Commit { paths, message } => {
                let _ = self.start_op(SvnOp::Commit { wc, message, paths }, PendingKind::Commit);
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
                SvnEvent::Log { text, kind, .. } => self.push_svn_log(kind, &text),
                SvnEvent::AskAuth { message, .. } => {
                    self.ask = Some(AskDialog::Auth { message });
                    self.auth_username.clear();
                    self.auth_password.clear();
                    self.auth_remember = false;
                }
                SvnEvent::AskCert { message, .. } => {
                    self.ask = Some(AskDialog::Cert { message });
                    self.cert_remember = false;
                }
                SvnEvent::Done {
                    result, log_path, ..
                } => {
                    if self.ask.take().is_some() {
                        self.close_ask_dialog = true;
                    }
                    self.on_task_done(result, log_path);
                }
            }
        }
    }

    fn on_task_done(&mut self, result: Result<TaskResult, TaskError>, log_path: PathBuf) {
        self.last_log_path = Some(log_path);
        let pending = self.pending.take();
        match result {
            Ok(value) => self.on_task_success(pending, value),
            Err(err) => self.on_task_error(pending, err),
        }
    }

    fn on_task_error(&mut self, pending: Option<PendingKind>, err: TaskError) {
        if err.kind == TaskErrorKind::Cancelled {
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
                self.save_wc_fields();
                self.status_text = "就绪 · 已清理失效的工作副本配置".into();
                return;
            }
            if matches!(origin, ProbeOrigin::Manual | ProbeOrigin::WcPicked) {
                let detail = err.message.lines().last().unwrap_or("").trim();
                let message = if detail.is_empty() {
                    "该目录不是 SVN 工作副本".to_owned()
                } else {
                    format!("该目录不是 SVN 工作副本（{detail}）")
                };
                self.toast = Some((message, NoticeKind::Warn));
                self.status_text = "就绪".into();
                return;
            }
        }
        self.toast = Some((
            err.message.lines().next().unwrap_or("任务失败").to_owned(),
            NoticeKind::Error,
        ));
        self.status_text = "就绪 · 任务失败（详情见运行日志）".into();
    }

    fn on_task_success(&mut self, pending: Option<PendingKind>, value: TaskResult) {
        match (pending, value) {
            (Some(PendingKind::Probe { origin, path }), TaskResult::Info(info)) => {
                self.on_probe_success(origin, path, info);
            }
            (Some(PendingKind::Status { quiet }), TaskResult::Status(items)) => {
                let count = items.len();
                self.changes.reset(items);
                self.context_row = None;
                self.context_target = None;
                self.status_text = match (quiet, count) {
                    (true, 0) => "就绪 · 工作副本干净".into(),
                    (true, n) => format!("就绪 · {n} 项本地改动"),
                    (false, 0) => "已刷新 · 工作副本干净".into(),
                    (false, n) => format!("已刷新 · {n} 项本地改动"),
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
            (Some(PendingKind::Commit), TaskResult::Committed { revision }) => {
                match revision {
                    Some(rev) => {
                        self.notify(NoticeKind::Ok, format!("提交完成，新版本 r{rev}"));
                    }
                    None => self.notify(NoticeKind::Ok, "没有需要提交的改动"),
                }
                self.commit_message.clear();
                self.start_status(true);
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
        let manual = matches!(origin, ProbeOrigin::Manual | ProbeOrigin::WcPicked);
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
        self.wc_ok_path = Some(path);
        self.save_wc_fields();
        if manual || origin == ProbeOrigin::Startup || changed {
            self.start_status(origin == ProbeOrigin::Startup);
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

    fn on_log_files_clicked(&mut self) {
        if self.preview_data {
            self.notify(
                NoticeKind::Info,
                "阶段 1 预览：日志文件将在阶段 2 落盘到 /tmp/SVNWorkBench-<user>/logs/",
            );
            return;
        }
        match &self.last_log_path {
            Some(path) => self.notify(NoticeKind::Info, format!("最近日志：{}", path.display())),
            None => self.notify(NoticeKind::Info, "尚无运行日志"),
        }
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
                    if self.preview_data {
                        self.status_text =
                            "已选择工作副本目录（预览模式；真实模式会自动反查地址）".into();
                        self.append_log(LogKind::Info, format!("选择目录: {}", path.display()));
                    } else {
                        self.wc_ok_path = None;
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
    }

    fn draw_top_bar(&mut self, ui: &mut Ui<'_>, palette: &Palette) -> Option<ThemeAction> {
        let mut action = None;
        ui.row()
            .w_fill()
            .h(52.0)
            .px(16.0)
            .gap(10.0)
            .items_center()
            .bg(color(palette.app_bg))
            .children(|ui| {
                ui.text(WINDOW_TITLE)
                    .font_bold()
                    .text_size(18.0)
                    .text_color(color(palette.text));
                ui.text(format!("v{} · 阶段 3 工作副本", env!("CARGO_PKG_VERSION")))
                    .text_sm()
                    .text_color(color(palette.muted));
                ui.spacer();

                ui.checkbox(&mut self.auto_refresh, "自动刷新");
                if ui
                    .checkbox(&mut self.trust_cert, "信任自签名证书")
                    .changed()
                {
                    self.persist_trust();
                }

                let theme_button = ui
                    .button(format!("主题 · {}", self.theme_name))
                    .outline()
                    .response();
                let _ = ui
                    .dropdown_menu(&theme_button)
                    .align(Align::End)
                    .children(|ui| {
                        let infos = self.registry.infos();
                        for info in infos {
                            let label = if info.custom {
                                format!("{}（自定义）", info.name)
                            } else {
                                info.name.clone()
                            };
                            // 单选菜单用图标勾选，不用 `.checked()`（后者表示可连续切换的开关项，
                            // 点击后菜单会保持打开）。
                            let item = ui.menu_item(label);
                            let item = if self.theme_name == info.name {
                                item.icon(IconName::Check)
                            } else {
                                item
                            };
                            if item.clicked() {
                                action = Some(ThemeAction::Select(info.name.clone()));
                            }
                        }
                        ui.menu_separator();
                        if ui.menu_item("重新加载自定义主题").clicked() {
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

                if ui.button("账号管理").outline().clicked() {
                    self.notify(NoticeKind::Info, "账号管理（SVN 登录凭据）将在阶段 6 接入");
                }
            });
        action
    }

    fn draw_form_card(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        ui.column()
            .w_fill()
            .bg(color(palette.surface))
            .border(1.0, color(palette.border))
            .rounded(4.0)
            .p(12.0)
            .gap(8.0)
            .children(|ui| {
                let mut wc_blurred = false;
                let mut url_blurred = false;
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text("工作副本")
                        .w(LABEL_WIDTH)
                        .text_color(color(palette.text));
                    let wc_input = ui
                        .text_input(&mut self.wc_path)
                        .w_fill()
                        .aria_label("工作副本")
                        .placeholder("/path/to/working-copy");
                    wc_blurred = wc_input.response().lost_focus();
                    if ui.button("浏览").outline().clicked() {
                        ui.show_file_dialog("wc_folder", FileDialog::open_folder());
                    }
                    if ui.button("刷新").outline().clicked() {
                        self.on_refresh_clicked();
                    }
                });

                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text("SVN 地址")
                        .w(LABEL_WIDTH)
                        .text_color(color(palette.text));
                    let url_input = ui
                        .text_input(&mut self.svn_url)
                        .w_fill()
                        .aria_label("SVN 地址")
                        .placeholder("https://svn.example.com/repos/project/trunk");
                    url_blurred = url_input.response().lost_focus();
                    if ui.button("仓库浏览").outline().clicked() {
                        self.notify(NoticeKind::Info, "仓库浏览器将在阶段 4 接入");
                    }
                    if ui.button("显示日志").outline().clicked() {
                        self.notify(NoticeKind::Info, "提交历史窗口将在阶段 5 接入");
                    }
                });

                if !self.preview_data {
                    if wc_blurred && self.wc_path.trim().is_empty() {
                        // 清空工作副本：地址一并清空，避免留下无归属的地址。
                        self.save_form_if_verified();
                    }
                    if url_blurred {
                        self.save_form_if_verified();
                    }
                }

                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    if ui.button("全选").outline().clicked() {
                        self.changes.select_all();
                        self.status_text =
                            format!("已全选 {} 行（只改高亮，不改勾选）", self.changes.len());
                    }
                    if ui.button("全不选").outline().clicked() {
                        self.changes.click_blank();
                        self.status_text = "已清空高亮选区（勾选保留）".into();
                    }
                    ui.container(Style::row().w(8.0)).children(|_| {});
                    if ui.button("添加").clicked() {
                        self.on_add_clicked();
                    }
                    if ui.button("还原").clicked() {
                        self.on_revert_clicked();
                    }
                    if ui.button("删除").clicked() {
                        self.on_delete_clicked();
                    }
                    ui.spacer();
                    if ui.button("更新").clicked() {
                        self.on_update_clicked();
                    }
                });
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

    fn draw_list_header(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let checked = self.changes.checked_count();
        let total = self.changes.len();
        ui.row()
            .w_fill()
            .h(24.0)
            .gap(0.0)
            .items_center()
            .children(|ui| {
                ui.container(Style::row().w(change_list::STATUS_X).pl(12.0))
                    .children(|ui| {
                        ui.text("勾选").text_sm().text_color(color(palette.muted));
                    });
                ui.text("状态")
                    .w(change_list::STATUS_WIDTH)
                    .text_sm()
                    .text_color(color(palette.muted));
                ui.text("修订")
                    .w(change_list::REV_WIDTH)
                    .text_sm()
                    .text_color(color(palette.muted));
                ui.text(format!("路径 · 已勾选 {checked} / {total}"))
                    .text_sm()
                    .text_color(color(palette.muted));
            });
    }

    fn draw_commit_row(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        let checked = self.changes.checked_count();
        let total = self.changes.len();
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text("提交说明")
                .w(LABEL_WIDTH)
                .text_color(color(palette.text));
            ui.text_input(&mut self.commit_message)
                .w_fill()
                .aria_label("提交说明")
                .placeholder("填写本次提交说明");
            ui.text(format!("已勾选 {checked} / {total}"))
                .text_sm()
                .text_color(color(palette.muted));
            if ui.button("提交").primary().w(88.0).clicked() {
                if self.preview_data {
                    self.request_commit(ui);
                } else {
                    self.on_commit_clicked();
                }
            }
        });
    }

    fn request_commit(&mut self, ui: &mut Ui<'_>) {
        if self.changes.checked_count() == 0 {
            self.notify(NoticeKind::Warn, "请先勾选要提交的条目（默认一条都不勾选）");
        } else if self.commit_message.trim().is_empty() {
            self.notify(NoticeKind::Error, "请填写提交说明");
        } else {
            self.commit_dialog_open = true;
            ui.open_dialog("commit_confirm");
        }
    }

    fn draw_log_panel(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        ui.column().w_fill().gap(4.0).children(|ui| {
            ui.row()
                .w_fill()
                .h(28.0)
                .gap(8.0)
                .items_center()
                .children(|ui| {
                    let arrow = if self.log_expanded { "▾" } else { "▸" };
                    if ui
                        .button(format!("{arrow} 运行日志 · {} 行", self.log_lines.len()))
                        .ghost()
                        .small()
                        .clicked()
                    {
                        self.log_expanded = !self.log_expanded;
                    }
                    ui.text("默认折叠，任务启动时不自动展开")
                        .text_sm()
                        .text_color(color(palette.muted));
                    ui.spacer();
                    if ui.button("清空显示").outline().small().clicked() {
                        self.log_lines.clear();
                        self.status_text = "已清空日志显示（任务日志文件不受影响）".into();
                    }
                    if ui.button("日志文件").outline().small().clicked() {
                        self.on_log_files_clicked();
                    }
                });

            if self.log_expanded {
                let palette_snapshot = palette.clone();
                ui.column()
                    .w_fill()
                    .bg(color(palette.surface))
                    .border(1.0, color(palette.border))
                    .rounded(3.0)
                    .p(8.0)
                    .gap(2.0)
                    .children(|ui| {
                        let start = self.log_lines.len().saturating_sub(6);
                        if self.log_lines[start..].is_empty() {
                            ui.text("（暂无日志）")
                                .mono()
                                .text_size(12.0)
                                .text_color(color(palette_snapshot.muted));
                        }
                        for line in &self.log_lines[start..] {
                            let c = log_color(line.kind, &palette_snapshot);
                            ui.text(&line.text)
                                .mono()
                                .text_size(12.0)
                                .text_color(c)
                                .truncate();
                        }
                    });
            }
        });
    }

    fn draw_workspace(&mut self, ui: &mut Ui<'_>, palette: &Palette) {
        ui.column().w_fill().h_fill().gap(8.0).children(|ui| {
            self.draw_form_card(ui, palette);
            self.draw_list_header(ui, palette);

            let mut pending_frame: Option<ChangeListFrame> = None;
            ui.column()
                .w_fill()
                .h_fill()
                .bg(color(palette.surface))
                .border(1.0, color(palette.border))
                .rounded(2.0)
                .children(|ui| {
                    if self.changes.is_empty() {
                        ui.container(Style::column().fill().items_center().justify_center())
                            .children(|ui| {
                                ui.text("没有本地改动").text_color(color(palette.muted));
                            });
                    } else {
                        pending_frame = Some(change_list::show(
                            ui,
                            &self.changes,
                            palette,
                            self.context_row,
                        ));
                    }
                });

            if let Some(frame) = pending_frame {
                self.apply_change_list_frame(ui, frame);
            }
            self.draw_context_menu(ui);

            self.draw_commit_row(ui, palette);
            self.draw_log_panel(ui, palette);
        });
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
            if let Some(item) = self.changes.items().get(row) {
                let path = item.path.clone();
                self.notify(
                    NoticeKind::Info,
                    format!("阶段 1 预览：双击“{path}”打开差异窗口（阶段 5 接入）"),
                );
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
        if !self.show_context_menu(ui, row, &response) {
            self.context_row = None;
            self.context_target = None;
        }
    }

    /// 声明右键菜单；返回菜单是否仍在显示（下一帧继续声明，关闭后清空状态）。
    fn show_context_menu(&mut self, ui: &mut Ui<'_>, row: usize, response: &Response) -> bool {
        let path = self
            .changes
            .items()
            .get(row)
            .map(|item| item.path.clone())
            .unwrap_or_default();
        ui.context_menu(response)
            .children(|ui| {
                if ui.menu_item("用 meld 对比").clicked() {
                    self.notify(
                        NoticeKind::Info,
                        format!("阶段 1 预览：用 meld 对比“{path}”（阶段 5 接入）"),
                    );
                }
                if ui.menu_item("用内置窗口对比").clicked() {
                    self.notify(
                        NoticeKind::Info,
                        format!("阶段 1 预览：用内置窗口对比“{path}”（阶段 5 接入）"),
                    );
                }
                if ui.menu_item("查看提交历史").clicked() {
                    self.notify(
                        NoticeKind::Info,
                        format!("阶段 1 预览：查看“{path}”的提交历史（阶段 5 接入）"),
                    );
                }
                ui.menu_separator();
                if ui.menu_item("勾选所选条目").clicked() {
                    self.changes.set_selection_checked(true);
                }
                if ui.menu_item("取消勾选所选条目").clicked() {
                    self.changes.set_selection_checked(false);
                }
                ui.menu_separator();
                let _ = ui.submenu("对比方式").children(|ui| {
                    for (mode, label) in DiffMode::ALL {
                        let item = ui.menu_item(label);
                        let item = if self.diff_mode == mode {
                            item.icon(IconName::Check)
                        } else {
                            item
                        };
                        if item.clicked() {
                            self.diff_mode = mode;
                            self.persist_diff_tool(mode.key());
                            self.status_text = format!("对比方式：{}", mode.label());
                        }
                    }
                });
            })
            .is_some()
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
                    .rounded(3.0)
                    .p(8.0)
                    .gap(2.0)
                    .children(|ui| {
                        for path in &paths {
                            ui.text(path)
                                .mono()
                                .text_size(12.0)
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
        let _ = ui.dialog(key).title(confirm.title.as_str()).children(|ui| {
            ui.scroll()
                .w_fill()
                .max_h(220.0)
                .bg(color(palette.surface))
                .border(1.0, color(palette.border))
                .rounded(3.0)
                .p(8.0)
                .gap(2.0)
                .children(|ui| {
                    for line in confirm.body.lines() {
                        ui.text(line)
                            .text_size(13.0)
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
        let Some(ask) = self.ask.clone() else {
            return;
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
        match &ask {
            AskDialog::Auth { message } => {
                let details = tail_message(message, 6);
                let _ = ui.dialog(key).title(title).children(|ui| {
                    ui.scroll()
                        .w_fill()
                        .max_h(110.0)
                        .bg(color(palette.surface))
                        .border(1.0, color(palette.border))
                        .rounded(3.0)
                        .p(8.0)
                        .gap(2.0)
                        .children(|ui| {
                            for line in details.lines() {
                                ui.text(line)
                                    .mono()
                                    .text_size(12.0)
                                    .text_color(color(palette.muted))
                                    .truncate();
                            }
                        });
                    ui.text("用户名").text_sm().text_color(color(palette.muted));
                    let _ = ui
                        .text_input(&mut self.auth_username)
                        .w_fill()
                        .aria_label("用户名")
                        .autofocus();
                    ui.text("密码").text_sm().text_color(color(palette.muted));
                    let _ = ui
                        .text_input(&mut self.auth_password)
                        .w_fill()
                        .aria_label("密码")
                        .password()
                        .revealable();
                    ui.checkbox(
                        &mut self.auth_remember,
                        "让 svn 记住密码（明文缓存在 ~/.subversion）",
                    );
                    ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                        if ui.button("取消").outline().clicked() {
                            cancel = true;
                        }
                        if ui.button("确定").primary().clicked() {
                            ok = true;
                        }
                    });
                });
            }
            AskDialog::Cert { message } => {
                let details = tail_message(message, 6);
                let _ = ui.dialog(key).title(title).children(|ui| {
                    ui.text("服务器的 SSL 证书无法通过校验：")
                        .text_color(color(palette.text));
                    ui.scroll()
                        .w_fill()
                        .max_h(110.0)
                        .bg(color(palette.surface))
                        .border(1.0, color(palette.border))
                        .rounded(3.0)
                        .p(8.0)
                        .gap(2.0)
                        .children(|ui| {
                            for line in details.lines() {
                                ui.text(line)
                                    .mono()
                                    .text_size(12.0)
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
                    Some(AskDialog::Auth { .. }) => {
                        let username = self.auth_username.trim().to_owned();
                        let password = std::mem::take(&mut self.auth_password);
                        let remember = self.auth_remember;
                        let _ = self.hub.respond(Reply::Auth {
                            username,
                            password,
                            remember,
                        });
                        self.append_log(LogKind::Info, "已提交 SVN 身份验证信息（密码不写入日志）");
                        self.status_text = "运行中：继续验证…".into();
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
                let _ = self.hub.respond(Reply::Cancel);
                self.append_log(LogKind::Info, "已取消身份验证/证书确认");
                self.status_text = "正在取消任务…".into();
            }
            ui.request_repaint();
        }
    }

    fn handle_list_keys(&mut self, ui: &mut Ui<'_>) {
        if self.commit_dialog_open
            || self.confirm.is_some()
            || self.ask.is_some()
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
        let toast = self.toast.clone();
        ui.row()
            .w_fill()
            .h(42.0)
            .px(16.0)
            .gap(8.0)
            .items_center()
            .bg(color(palette.app_bg))
            .children(|ui| {
                let dot_color = toast
                    .as_ref()
                    .map_or(palette.muted, |(_, kind)| notice_color(*kind, palette));
                ui.canvas(10.0, 10.0).paint(move |p| {
                    p.rounded(cpui::Rect::new(0.0, 1.0, 8.0, 8.0), 4.0, color(dot_color));
                });
                ui.text(&self.status_text)
                    .text_sm()
                    .text_color(color(palette.text))
                    .truncate();
                ui.spacer();
                if let Some((message, kind)) = &toast {
                    ui.text(format!("● {message}"))
                        .text_sm()
                        .text_color(color(notice_color(*kind, palette)))
                        .truncate();
                }
                if ui
                    .button("取消任务")
                    .outline()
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
        // 与默认实现一致：最后一个窗口关闭后退出。
        if app.windows().is_empty() {
            app.quit();
        }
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

        // 先收取后台任务事件（日志 / 认证证书请求 / 完成），再绘制本帧。
        self.drain_hub_events();
        self.handle_file_dialogs(ui);
        if let Some(action) = self.pending_theme.take() {
            self.commit_theme_action(ui, action);
        }

        let initial_palette = self.current_palette();
        ui.column()
            .fill()
            .bg(color(initial_palette.app_bg))
            .children(|ui| {
                let palette = self.current_palette();
                if let Some(action) = self.draw_top_bar(ui, &palette) {
                    self.queue_theme_action(ui, action);
                }
                ui.separator();
                ui.column()
                    .w_fill()
                    .h_fill()
                    .px(14.0)
                    .pt(10.0)
                    .pb(6.0)
                    .gap(8.0)
                    .children(|ui| {
                        self.draw_workspace(ui, &palette);
                    });
                self.draw_real_confirm_dialog(ui);
                self.draw_ask_dialog(ui);
                self.draw_commit_dialog(ui);
                self.handle_list_keys(ui);
                self.draw_status_bar(ui, &palette);
            });

        // 启动后的首次反查放在首帧绘制之后，不拖慢冷启动。
        if self.startup_pending {
            self.startup_pending = false;
            self.startup_refresh();
        }
        if !self.preview_data
            && (self.hub.is_busy() || self.pending.is_some() || self.ask.is_some())
        {
            // 后台任务运行期间每 50ms 唤醒一次界面收取事件（空闲时不重绘）。
            ui.request_repaint_after(Duration::from_millis(50));
        }

        if self.bench_quit {
            ui.quit();
        }
    }
}

/// 构建启动选项（字体、应用标识、窗口尺寸、初始主题、中文内置文案）。
pub fn options(theme: Theme) -> Options {
    Options::new(WINDOW_TITLE)
        .size(WINDOW_WIDTH, WINDOW_HEIGHT)
        .min_size(780.0, 560.0)
        .app_id(APP_NAME)
        .locale(Locale::zh_cn())
        .themes(theme, theme)
        .mono_font(cpui::FontSpec::Name("Noto Sans Mono CJK SC".into()))
        .mono_font(cpui::FontSpec::Name("Sarasa Mono SC".into()))
        .mono_font(cpui::FontSpec::Name("WenQuanYi Zen Hei Mono".into()))
        .mono_font(cpui::FontSpec::Name("DejaVu Sans Mono".into()))
        .mono_font(cpui::FontSpec::Name("Noto Sans Mono".into()))
        .mono_font(cpui::FontSpec::Name("Liberation Mono".into()))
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

fn initial_log_lines() -> Vec<LogLine> {
    vec![
        LogLine {
            text: "SVNWorkBench 阶段 3 · 工作副本页".into(),
            kind: LogKind::Phase,
        },
        LogLine {
            text: "$ svn --version --quiet   # 命令层已就绪，按需调用系统 svn".into(),
            kind: LogKind::Cmd,
        },
        LogLine {
            text: "启动后自动反查工作副本地址，再刷新本地改动".into(),
            kind: LogKind::Info,
        },
        LogLine {
            text: "运行日志默认折叠；状态栏右下角保留最近一次任务结果".into(),
            kind: LogKind::Info,
        },
    ]
}

/// 取文本末尾若干非空行（认证/证书弹窗展示 svn 错误摘要）。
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
mod tests {
    use super::*;
    use svnwb_core::status::ItemStatus;

    #[test]
    fn notice_color_keeps_semantics_across_themes() {
        let light = svnwb_core::theme::palette_for("晴空");
        assert_eq!(notice_color(NoticeKind::Ok, &light), light.tree.added);
        assert_eq!(notice_color(NoticeKind::Error, &light), light.tree.deleted);
        let dark = svnwb_core::theme::palette_for("深空");
        assert_ne!(notice_color(NoticeKind::Ok, &dark), light.tree.added);
        assert_ne!(notice_color(NoticeKind::Error, &dark), light.tree.deleted);
    }

    #[test]
    fn log_colors_follow_palette() {
        let p = svnwb_core::theme::palette_for("晴空");
        assert_eq!(log_color(LogKind::Cmd, &p), color(p.log.cmd));
        assert_eq!(log_color(LogKind::Warn, &p), color(p.log.warn));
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
        let p = svnwb_core::theme::palette_for("晴空");
        let opts = options(cpui_theme(&p));
        assert_eq!(opts.title, "SVNWorkBench");
        assert_eq!(opts.app_id.as_deref(), Some("SVNWorkBench"));
        assert!(opts.fonts.mono.len() >= 4);
    }

    #[test]
    fn diff_mode_labels_are_chinese() {
        assert_eq!(DiffMode::Ask.label(), "每次询问");
        assert_eq!(DiffMode::Meld.label(), "meld");
        assert_eq!(DiffMode::Builtin.label(), "内置窗口");
    }
}
