//! 配置持久化：单文件 `_settings.json`，默认在 `~/.config/SVNWorkBench/`。
//!
//! 与原 SVNWorkBench 兼容：字段名、默认值、规范化规则、旧版 `configs/_settings.json`
//! 一次性迁移（只补空字段、旧文件原样保留），写入采用“同目录临时文件 + fsync + rename”原子替换。

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use svnwb_core::paths::{APP_NAME, config_dir, subversion_auth_dir, themes_dir};
use svnwb_core::theme::{THEME_DEFAULT, migrate_legacy_theme_name};
use svnwb_core::urlutil::{
    RECENT_URL_LIMIT, clean_excludes, decode_svn_url, normalize_recent_urls, push_recent_url,
};

/// 配置文件名。
pub const SETTINGS_FILE: &str = "_settings.json";

/// 最近使用的工作副本路径最多保留条数。
pub const RECENT_WC_LIMIT: usize = 10;

/// 最近提交说明最多保留条数。
pub const COMMIT_HISTORY_LIMIT: usize = 20;

/// 终端命令历史最多保留条数。
pub const COMMAND_HISTORY_LIMIT: usize = 50;

/// 规范化提交说明历史：去空白、去重并保留最新在前的顺序与条数上限。
pub fn normalize_commit_message_history(values: &[String], limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in values {
        let message = raw.trim();
        if message.is_empty() || !seen.insert(message.to_owned()) {
            continue;
        }
        out.push(message.to_owned());
        if limit > 0 && out.len() >= limit {
            break;
        }
    }
    out
}

/// 把一条提交说明放到历史最前（去重后）并截断。
pub fn push_commit_message_history(values: &[String], message: &str, limit: usize) -> Vec<String> {
    let current = normalize_commit_message_history(values, limit);
    let message = message.trim();
    if message.is_empty() {
        return current;
    }
    let mut next = Vec::with_capacity(current.len() + 1);
    next.push(message.to_owned());
    next.extend(current);
    normalize_commit_message_history(&next, limit)
}

/// 规范化终端命令历史：去空白、去空、去重并保留最新在前的顺序与条数上限。
pub fn normalize_command_history(values: &[String], limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in values {
        let command = raw.trim();
        if command.is_empty() || !seen.insert(command.to_owned()) {
            continue;
        }
        out.push(command.to_owned());
        if limit > 0 && out.len() >= limit {
            break;
        }
    }
    out
}

/// 把一条终端命令放到历史最前（去重后）并截断。
pub fn push_command_history(values: &[String], command: &str, limit: usize) -> Vec<String> {
    let current = normalize_command_history(values, limit);
    let command = command.trim();
    if command.is_empty() {
        return current;
    }
    let mut next = Vec::with_capacity(current.len() + 1);
    next.push(command.to_owned());
    next.extend(current);
    normalize_command_history(&next, limit)
}

/// 规范化最近工作副本路径：去空、去尾部斜杠、去重并限制条数。
pub fn normalize_recent_wc_paths(values: &[String], limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in values {
        let mut path = raw.trim();
        while path.len() > 1 && path.ends_with('/') {
            path = &path[..path.len() - 1];
        }
        if path.is_empty() || !seen.insert(path.to_owned()) {
            continue;
        }
        out.push(path.to_owned());
        if limit > 0 && out.len() >= limit {
            break;
        }
    }
    out
}

/// 把最近使用的工作副本路径放到最前并截断。
pub fn push_recent_wc_path(values: &[String], path: &str, limit: usize) -> Vec<String> {
    let current = normalize_recent_wc_paths(values, limit);
    let normalized = normalize_wc_path(path);
    if normalized.is_empty() {
        return current;
    }
    let mut next = Vec::with_capacity(current.len() + 1);
    next.push(normalized);
    next.extend(current);
    normalize_recent_wc_paths(&next, limit)
}

/// 规范化单条工作副本路径：去空白与末尾斜杠。
pub fn normalize_wc_path(raw: &str) -> String {
    let mut path = raw.trim();
    while path.len() > 1 && path.ends_with('/') {
        path = &path[..path.len() - 1];
    }
    path.to_owned()
}

/// 规范化工作副本别名：去空白并把控制字符替换为空格；空字符串表示未设置别名。
pub fn normalize_wc_alias(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

/// 工作副本列表条目：路径与别名成对保存，并带置顶标记。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WcEntry {
    pub path: String,
    pub alias: String,
    pub pinned: bool,
}

impl WcEntry {
    /// 界面显示名称：有别名用别名，否则用路径末级文件夹名。
    pub fn display_name(&self) -> String {
        if !self.alias.is_empty() {
            return self.alias.clone();
        }
        let path = Path::new(self.path.as_str());
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.path.clone())
    }
}

/// 规范化工作副本条目：路径去空/尾斜杠、别名去空白、按路径去重（合并别名与置顶标记），
/// 置顶项稳定排在前面，非置顶项最多保留 `limit` 条。
pub fn normalize_wc_entries(values: &[WcEntry], limit: usize) -> Vec<WcEntry> {
    let mut merged: Vec<WcEntry> = Vec::new();
    for raw in values {
        let path = normalize_wc_path(&raw.path);
        if path.is_empty() {
            continue;
        }
        let alias = normalize_wc_alias(&raw.alias);
        if let Some(existing) = merged.iter_mut().find(|entry| entry.path == path) {
            if existing.alias.is_empty() && !alias.is_empty() {
                existing.alias = alias;
            }
            existing.pinned |= raw.pinned;
        } else {
            merged.push(WcEntry {
                path,
                alias,
                pinned: raw.pinned,
            });
        }
    }
    // 稳定排序：置顶项保持原有相对顺序排在前面，最近项保持最新在前。
    merged.sort_by_key(|entry| !entry.pinned);
    let mut out = Vec::with_capacity(merged.len());
    let mut unpinned = 0usize;
    for entry in merged {
        if entry.pinned {
            out.push(entry);
        } else if limit == 0 || unpinned < limit {
            unpinned += 1;
            out.push(entry);
        }
    }
    out
}

/// 把一条路径放到最近列表最前，保留已有别名与置顶标记；置顶项不会被最近上限挤掉。
pub fn push_recent_wc_entry(values: &[WcEntry], path: &str, limit: usize) -> Vec<WcEntry> {
    let normalized_path = normalize_wc_path(path);
    let mut entries = normalize_wc_entries(values, limit);
    if normalized_path.is_empty() {
        return entries;
    }
    if let Some(index) = entries
        .iter()
        .position(|entry| entry.path == normalized_path)
    {
        if entries[index].pinned {
            // 置顶项保持在置顶区（不因为最近使用被取消置顶）。
            return entries;
        }
        let mut entry = entries.remove(index);
        entry.alias = normalize_wc_alias(&entry.alias);
        let pinned_count = entries.iter().take_while(|item| item.pinned).count();
        entries.insert(pinned_count, entry);
        return normalize_wc_entries(&entries, limit);
    }
    let pinned_count = entries.iter().take_while(|item| item.pinned).count();
    entries.insert(
        pinned_count,
        WcEntry {
            path: normalized_path,
            alias: String::new(),
            pinned: false,
        },
    );
    normalize_wc_entries(&entries, limit)
}

/// 配置错误（仅 I/O）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl From<std::io::Error> for ConfigError {
    fn from(err: std::io::Error) -> Self {
        Self(err.to_string())
    }
}

/// 差异对比独立窗口的默认内容尺寸（逻辑像素）。
pub const DIFF_WINDOW_DEFAULT_WIDTH: i32 = 1120;
/// 差异对比独立窗口的默认内容高度（逻辑像素）。
pub const DIFF_WINDOW_DEFAULT_HEIGHT: i32 = 640;
/// 差异对比独立窗口允许的最小内容宽度（逻辑像素）。
pub const DIFF_WINDOW_MIN_WIDTH: i32 = 640;
/// 差异对比独立窗口允许的最小内容高度（逻辑像素）。
pub const DIFF_WINDOW_MIN_HEIGHT: i32 = 480;
/// 差异对比独立窗口允许的最大内容宽度（逻辑像素）。
pub const DIFF_WINDOW_MAX_WIDTH: i32 = 3840;
/// 差异对比独立窗口允许的最大内容高度（逻辑像素）。
pub const DIFF_WINDOW_MAX_HEIGHT: i32 = 2160;
const DIFF_WINDOW_POSITION_LIMIT: i32 = 32768;

/// 仓库浏览预览独立窗口的默认内容尺寸（逻辑像素）。
pub const CAT_WINDOW_DEFAULT_WIDTH: i32 = 960;
/// 仓库浏览预览独立窗口的默认内容高度（逻辑像素）。
pub const CAT_WINDOW_DEFAULT_HEIGHT: i32 = 640;
/// 仓库浏览预览独立窗口允许的最小内容宽度（逻辑像素）。
pub const CAT_WINDOW_MIN_WIDTH: i32 = 640;
/// 仓库浏览预览独立窗口允许的最小内容高度（逻辑像素）。
pub const CAT_WINDOW_MIN_HEIGHT: i32 = 480;
/// 仓库浏览预览独立窗口允许的最大内容宽度（逻辑像素）。
pub const CAT_WINDOW_MAX_WIDTH: i32 = 3840;
/// 仓库浏览预览独立窗口允许的最大内容高度（逻辑像素）。
pub const CAT_WINDOW_MAX_HEIGHT: i32 = 2160;
const CAT_WINDOW_POSITION_LIMIT: i32 = 32768;

/// 仓库浏览左侧目录树默认宽度（逻辑像素）。
pub const BROWSER_TREE_DEFAULT_WIDTH: i32 = 236;
/// 仓库浏览左侧目录树最小宽度（逻辑像素）。
pub const BROWSER_TREE_MIN_WIDTH: i32 = 160;
/// 仓库浏览左侧目录树最大宽度（逻辑像素）。
pub const BROWSER_TREE_MAX_WIDTH: i32 = 460;

/// 把目录树宽度收敛到允许范围。
pub fn clamp_browser_tree_width(width: i32) -> i32 {
    width.clamp(BROWSER_TREE_MIN_WIDTH, BROWSER_TREE_MAX_WIDTH)
}

fn clamp_diff_window_width(width: i32) -> i32 {
    width.clamp(DIFF_WINDOW_MIN_WIDTH, DIFF_WINDOW_MAX_WIDTH)
}

fn clamp_diff_window_height(height: i32) -> i32 {
    height.clamp(DIFF_WINDOW_MIN_HEIGHT, DIFF_WINDOW_MAX_HEIGHT)
}

fn clamp_diff_window_position((x, y): (i32, i32)) -> (i32, i32) {
    (
        x.clamp(-DIFF_WINDOW_POSITION_LIMIT, DIFF_WINDOW_POSITION_LIMIT),
        y.clamp(-DIFF_WINDOW_POSITION_LIMIT, DIFF_WINDOW_POSITION_LIMIT),
    )
}

fn clamp_cat_window_width(width: i32) -> i32 {
    width.clamp(CAT_WINDOW_MIN_WIDTH, CAT_WINDOW_MAX_WIDTH)
}

fn clamp_cat_window_height(height: i32) -> i32 {
    height.clamp(CAT_WINDOW_MIN_HEIGHT, CAT_WINDOW_MAX_HEIGHT)
}

fn clamp_cat_window_position((x, y): (i32, i32)) -> (i32, i32) {
    (
        x.clamp(-CAT_WINDOW_POSITION_LIMIT, CAT_WINDOW_POSITION_LIMIT),
        y.clamp(-CAT_WINDOW_POSITION_LIMIT, CAT_WINDOW_POSITION_LIMIT),
    )
}

/// 配置内容（与 Python 版 `_settings.json` 字段一致）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub svn_url: String,
    pub dst: String,
    pub excludes: Vec<String>,
    pub trust_server_cert: bool,
    pub theme: String,
    /// 差异对比独立窗口上次关闭/调整后的内容宽度。
    pub diff_window_width: i32,
    /// 差异对比独立窗口上次关闭/调整后的内容高度。
    pub diff_window_height: i32,
    /// 差异对比独立窗口上次在屏幕上的左上角位置。
    pub diff_window_position: Option<(i32, i32)>,
    /// 差异对比独立窗口上次是否处于最大化状态。
    pub diff_window_maximized: bool,
    /// 差异对比独立窗口上次是否处于全屏状态。
    pub diff_window_fullscreen: bool,
    /// 仓库浏览预览独立窗口上次关闭/调整后的内容宽度。
    pub cat_window_width: i32,
    /// 仓库浏览预览独立窗口上次关闭/调整后的内容高度。
    pub cat_window_height: i32,
    /// 仓库浏览预览独立窗口上次在屏幕上的左上角位置。
    pub cat_window_position: Option<(i32, i32)>,
    /// 仓库浏览预览独立窗口上次是否处于最大化状态。
    pub cat_window_maximized: bool,
    /// 仓库浏览预览独立窗口上次是否处于全屏状态。
    pub cat_window_fullscreen: bool,
    pub recent_repo_urls: Vec<String>,
    pub recent_wc_paths: Vec<String>,
    /// 工作副本条目（路径 + 别名 + 置顶），与 `recent_wc_paths` 保持同步。
    pub wc_entries: Vec<WcEntry>,
    pub commit_message_history: Vec<String>,
    /// 终端命令历史（最新在前，已去重）。
    pub command_history: Vec<String>,
    /// 是否自动检查更新：启动时及每天检查一次，有新版本时在状态栏提示。
    pub auto_update_check: bool,
    /// 最近一次“每日首次启动检查更新”的本地日期（`YYYY-MM-DD`）。
    pub last_update_check_date: String,
    /// 仓库浏览左侧目录树宽度（逻辑像素，持久化）。
    pub browser_tree_width: i32,
    /// 仓库浏览左侧目录树是否折叠。
    pub browser_tree_collapsed: bool,
    /// 主界面左侧导航栏是否折叠为图标栏。
    pub sidebar_collapsed: bool,
    pub migrated: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            svn_url: String::new(),
            dst: String::new(),
            excludes: Vec::new(),
            trust_server_cert: false,
            theme: THEME_DEFAULT.to_owned(),
            diff_window_width: DIFF_WINDOW_DEFAULT_WIDTH,
            diff_window_height: DIFF_WINDOW_DEFAULT_HEIGHT,
            diff_window_position: None,
            diff_window_maximized: false,
            diff_window_fullscreen: false,
            cat_window_width: CAT_WINDOW_DEFAULT_WIDTH,
            cat_window_height: CAT_WINDOW_DEFAULT_HEIGHT,
            cat_window_position: None,
            cat_window_maximized: false,
            cat_window_fullscreen: false,
            recent_repo_urls: Vec::new(),
            recent_wc_paths: Vec::new(),
            wc_entries: Vec::new(),
            commit_message_history: Vec::new(),
            command_history: Vec::new(),
            auto_update_check: true,
            last_update_check_date: String::new(),
            browser_tree_width: BROWSER_TREE_DEFAULT_WIDTH,
            browser_tree_collapsed: false,
            sidebar_collapsed: false,
            migrated: false,
        }
    }
}

fn normalize_theme_setting(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 32 || trimmed.chars().any(char::is_control) {
        THEME_DEFAULT.to_owned()
    } else if let Some(mapped) = migrate_legacy_theme_name(trimmed) {
        mapped.to_owned()
    } else {
        trimmed.to_owned()
    }
}

impl Settings {
    /// 按原版 `_normalize()` 规范化各字段（保留自定义主题名，合法性由界面结合主题注册表判定）。
    pub fn normalize(&mut self) {
        self.svn_url = decode_svn_url(self.svn_url.trim());
        self.dst = self.dst.trim().to_owned();
        self.excludes = clean_excludes(&self.excludes);
        self.theme = normalize_theme_setting(&self.theme);
        self.diff_window_width = clamp_diff_window_width(self.diff_window_width);
        self.diff_window_height = clamp_diff_window_height(self.diff_window_height);
        self.diff_window_position = self.diff_window_position.map(clamp_diff_window_position);
        self.cat_window_width = clamp_cat_window_width(self.cat_window_width);
        self.cat_window_height = clamp_cat_window_height(self.cat_window_height);
        self.cat_window_position = self.cat_window_position.map(clamp_cat_window_position);
        self.recent_repo_urls = normalize_recent_urls(&self.recent_repo_urls, RECENT_URL_LIMIT);
        // 旧配置只保存 recent_wc_paths：平滑迁移为条目，不丢历史记录。
        let mut entries = self.wc_entries.clone();
        if entries.is_empty() {
            entries = normalize_recent_wc_paths(&self.recent_wc_paths, RECENT_WC_LIMIT)
                .into_iter()
                .map(|path| WcEntry {
                    path,
                    alias: String::new(),
                    pinned: false,
                })
                .collect();
        } else {
            for path in normalize_recent_wc_paths(&self.recent_wc_paths, RECENT_WC_LIMIT) {
                if !entries
                    .iter()
                    .any(|entry| normalize_wc_path(&entry.path) == path)
                {
                    entries.push(WcEntry {
                        path,
                        alias: String::new(),
                        pinned: false,
                    });
                }
            }
        }
        self.wc_entries = normalize_wc_entries(&entries, RECENT_WC_LIMIT);
        self.recent_wc_paths = self
            .wc_entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
        self.commit_message_history =
            normalize_commit_message_history(&self.commit_message_history, COMMIT_HISTORY_LIMIT);
        self.command_history =
            normalize_command_history(&self.command_history, COMMAND_HISTORY_LIMIT);
        let check_date = self.last_update_check_date.trim();
        self.last_update_check_date =
            if check_date.len() <= 32 && !check_date.chars().any(char::is_control) {
                check_date.to_owned()
            } else {
                String::new()
            };
        self.browser_tree_width = clamp_browser_tree_width(self.browser_tree_width);
    }
}

/// 旧版配置迁移源：`SVNWB_LEGACY_SETTINGS` 优先；否则可执行文件旁 `configs/_settings.json`。
pub fn legacy_settings_path() -> PathBuf {
    if let Some(path) = std::env::var_os("SVNWB_LEGACY_SETTINGS").filter(|v| !v.is_empty()) {
        return PathBuf::from(path);
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.parent()
                .map(|dir| dir.join("configs").join(SETTINGS_FILE))
        })
        .unwrap_or_else(|| PathBuf::from("configs").join(SETTINGS_FILE))
}

/// 默认配置目录（按平台：Linux XDG、macOS Application Support、Windows APPDATA）。
pub fn default_config_dir() -> PathBuf {
    config_dir()
}

/// 默认旧配置迁移源。
pub fn default_legacy_path() -> PathBuf {
    legacy_settings_path()
}

fn read_settings_lenient(path: &Path) -> Option<Settings> {
    let text = fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    if !value.is_object() {
        return None;
    }
    // 逐个字段宽松读取：单个字段类型不对时用默认值，不拖垮整份配置。
    let mut settings = Settings::default();
    if let Some(v) = value.get("svn_url").and_then(|v| v.as_str()) {
        settings.svn_url = v.to_owned();
    }
    if let Some(v) = value.get("dst").and_then(|v| v.as_str()) {
        settings.dst = v.to_owned();
    }
    if let Some(items) = value.get("excludes").and_then(|v| v.as_array()) {
        settings.excludes = items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
    }
    if let Some(v) = value.get("trust_server_cert").and_then(|v| v.as_bool()) {
        settings.trust_server_cert = v;
    }
    if let Some(v) = value.get("theme").and_then(|v| v.as_str()) {
        settings.theme = v.to_owned();
    }
    if let Some(v) = value.get("diff_window_width").and_then(|v| v.as_i64()) {
        settings.diff_window_width =
            v.clamp(DIFF_WINDOW_MIN_WIDTH as i64, DIFF_WINDOW_MAX_WIDTH as i64) as i32;
    }
    if let Some(v) = value.get("diff_window_height").and_then(|v| v.as_i64()) {
        settings.diff_window_height =
            v.clamp(DIFF_WINDOW_MIN_HEIGHT as i64, DIFF_WINDOW_MAX_HEIGHT as i64) as i32;
    }
    if let Some(items) = value.get("diff_window_position").and_then(|v| v.as_array())
        && items.len() == 2
        && let (Some(x), Some(y)) = (
            items.first().and_then(|v| v.as_i64()),
            items.get(1).and_then(|v| v.as_i64()),
        )
    {
        let limit = i64::from(DIFF_WINDOW_POSITION_LIMIT);
        settings.diff_window_position =
            Some((x.clamp(-limit, limit) as i32, y.clamp(-limit, limit) as i32));
    }
    if let Some(v) = value.get("diff_window_maximized").and_then(|v| v.as_bool()) {
        settings.diff_window_maximized = v;
    }
    if let Some(v) = value
        .get("diff_window_fullscreen")
        .and_then(|v| v.as_bool())
    {
        settings.diff_window_fullscreen = v;
    }
    if let Some(v) = value.get("cat_window_width").and_then(|v| v.as_i64()) {
        settings.cat_window_width =
            v.clamp(CAT_WINDOW_MIN_WIDTH as i64, CAT_WINDOW_MAX_WIDTH as i64) as i32;
    }
    if let Some(v) = value.get("cat_window_height").and_then(|v| v.as_i64()) {
        settings.cat_window_height =
            v.clamp(CAT_WINDOW_MIN_HEIGHT as i64, CAT_WINDOW_MAX_HEIGHT as i64) as i32;
    }
    if let Some(items) = value.get("cat_window_position").and_then(|v| v.as_array())
        && items.len() == 2
        && let (Some(x), Some(y)) = (
            items.first().and_then(|v| v.as_i64()),
            items.get(1).and_then(|v| v.as_i64()),
        )
    {
        let limit = i64::from(CAT_WINDOW_POSITION_LIMIT);
        settings.cat_window_position =
            Some((x.clamp(-limit, limit) as i32, y.clamp(-limit, limit) as i32));
    }
    if let Some(v) = value.get("cat_window_maximized").and_then(|v| v.as_bool()) {
        settings.cat_window_maximized = v;
    }
    if let Some(v) = value.get("cat_window_fullscreen").and_then(|v| v.as_bool()) {
        settings.cat_window_fullscreen = v;
    }
    if let Some(items) = value.get("recent_repo_urls").and_then(|v| v.as_array()) {
        settings.recent_repo_urls = items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
    }
    if let Some(items) = value.get("recent_wc_paths").and_then(|v| v.as_array()) {
        settings.recent_wc_paths = items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
    }
    if let Some(items) = value.get("wc_entries").and_then(|v| v.as_array()) {
        settings.wc_entries = items
            .iter()
            .filter_map(|item| {
                let path = item.get("path").and_then(|v| v.as_str())?.trim();
                if path.is_empty() {
                    return None;
                }
                Some(WcEntry {
                    path: path.to_owned(),
                    alias: item
                        .get("alias")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    pinned: item
                        .get("pinned")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                })
            })
            .collect();
    }
    if let Some(items) = value
        .get("commit_message_history")
        .and_then(|v| v.as_array())
    {
        settings.commit_message_history = items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
    }
    if let Some(items) = value.get("command_history").and_then(|v| v.as_array()) {
        settings.command_history = items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
    }
    if let Some(v) = value.get("auto_update_check").and_then(|v| v.as_bool()) {
        settings.auto_update_check = v;
    }
    if let Some(v) = value.get("last_update_check_date").and_then(|v| v.as_str()) {
        settings.last_update_check_date = v.to_owned();
    }
    if let Some(v) = value.get("browser_tree_width").and_then(|v| v.as_i64()) {
        settings.browser_tree_width =
            v.clamp(BROWSER_TREE_MIN_WIDTH as i64, BROWSER_TREE_MAX_WIDTH as i64) as i32;
    }
    if let Some(v) = value
        .get("browser_tree_collapsed")
        .and_then(|v| v.as_bool())
    {
        settings.browser_tree_collapsed = v;
    }
    if let Some(v) = value.get("sidebar_collapsed").and_then(|v| v.as_bool()) {
        settings.sidebar_collapsed = v;
    }
    if let Some(v) = value.get("migrated").and_then(|v| v.as_bool()) {
        settings.migrated = v;
    }
    Some(settings)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(SETTINGS_FILE);
    let tmp = path.with_file_name(format!("{file_name}.tmp"));
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

/// 单文件配置存储。
#[derive(Debug, Clone)]
pub struct ConfigStore {
    dir: PathBuf,
    settings_path: PathBuf,
    legacy_path: PathBuf,
    settings: Settings,
}

impl ConfigStore {
    /// 只指定配置目录、不读取磁盘（默认值 + 默认迁移源 `<dir>/../configs` 不自动猜测，需显式传入）。
    pub fn with_dir(dir: impl Into<PathBuf>, legacy_path: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        Self {
            settings_path: dir.join(SETTINGS_FILE),
            dir,
            legacy_path: legacy_path.into(),
            settings: Settings::default(),
        }
    }

    /// 从指定目录加载配置，并按需执行一次性旧配置迁移。
    pub fn load_from(dir: &Path, legacy_path: &Path) -> Result<Self, ConfigError> {
        fs::create_dir_all(dir)?;
        let settings_path = dir.join(SETTINGS_FILE);
        let mut store = Self {
            dir: dir.to_path_buf(),
            settings_path,
            legacy_path: legacy_path.to_path_buf(),
            settings: Settings::default(),
        };
        if let Some(loaded) = read_settings_lenient(&store.settings_path) {
            store.settings = loaded;
        }
        store.settings.normalize();
        store.migrate()?;
        store.settings.normalize();
        Ok(store)
    }

    /// 使用环境约定路径加载（`SVNWB_CONFIG_DIR` / XDG，`SVNWB_LEGACY_SETTINGS` 或可执行文件旁）。
    pub fn try_load() -> Result<Self, ConfigError> {
        Self::load_from(&default_config_dir(), &legacy_settings_path())
    }

    /// 同 [`Self::try_load`]，失败时回退默认值（不中断启动）。
    pub fn load() -> Self {
        Self::try_load()
            .unwrap_or_else(|_| Self::with_dir(default_config_dir(), legacy_settings_path()))
    }

    fn migrate(&mut self) -> Result<(), ConfigError> {
        if self.settings.migrated {
            return Ok(());
        }
        if let Some(data) = read_settings_lenient(&self.legacy_path) {
            if self.settings.svn_url.is_empty() {
                self.settings.svn_url = decode_svn_url(data.svn_url.trim());
            }
            if self.settings.dst.is_empty() {
                self.settings.dst = data.dst.trim().to_owned();
            }
            if self.settings.excludes.is_empty() {
                self.settings.excludes = clean_excludes(&data.excludes);
            }
            if data.trust_server_cert {
                self.settings.trust_server_cert = true;
            }
            if self.settings.commit_message_history.is_empty() {
                self.settings.commit_message_history = normalize_commit_message_history(
                    &data.commit_message_history,
                    COMMIT_HISTORY_LIMIT,
                );
            }
            if self.settings.command_history.is_empty() {
                self.settings.command_history =
                    normalize_command_history(&data.command_history, COMMAND_HISTORY_LIMIT);
            }
            if self.settings.wc_entries.is_empty() && self.settings.recent_wc_paths.is_empty() {
                if !data.wc_entries.is_empty() {
                    self.settings.wc_entries = data.wc_entries;
                } else if !data.recent_wc_paths.is_empty() {
                    self.settings.recent_wc_paths = data.recent_wc_paths;
                }
            }
        }
        self.settings.migrated = true;
        self.save()
    }

    /// 当前配置目录。
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 配置文件路径。
    pub fn settings_path(&self) -> &Path {
        &self.settings_path
    }

    /// 只读配置。
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// 原子写入当前配置。
    pub fn save(&self) -> Result<(), ConfigError> {
        let mut text = serde_json::to_string_pretty(&self.settings)
            .map_err(|err| ConfigError(format!("序列化配置失败: {err}")))?;
        text.push('\n');
        write_atomic(&self.settings_path, text.as_bytes())
    }

    /// 写回工作副本三项（检出/更新成功或反查成功后调用）。
    pub fn update_fields(
        &mut self,
        svn_url: &str,
        dst: &str,
        excludes: &[String],
    ) -> Result<(), ConfigError> {
        self.settings.svn_url = decode_svn_url(svn_url.trim());
        self.settings.dst = dst.trim().to_owned();
        self.settings.excludes = clean_excludes(excludes);
        self.save()
    }

    /// 设置主题名并落盘。
    pub fn set_theme(&mut self, theme: &str) -> Result<(), ConfigError> {
        self.settings.theme = normalize_theme_setting(theme);
        self.save()
    }

    /// 保存差异对比独立窗口的尺寸与位置（自动收敛到合法范围）并落盘。
    pub fn set_diff_window_geometry(
        &mut self,
        width: i32,
        height: i32,
        position: Option<(i32, i32)>,
    ) -> Result<(), ConfigError> {
        self.settings.diff_window_width = clamp_diff_window_width(width);
        self.settings.diff_window_height = clamp_diff_window_height(height);
        self.settings.diff_window_position = position.map(clamp_diff_window_position);
        self.save()
    }

    /// 保存差异对比独立窗口的尺寸、位置以及最大化/全屏状态并落盘。
    pub fn set_diff_window_state(
        &mut self,
        width: i32,
        height: i32,
        position: Option<(i32, i32)>,
        maximized: bool,
        fullscreen: bool,
    ) -> Result<(), ConfigError> {
        self.settings.diff_window_width = clamp_diff_window_width(width);
        self.settings.diff_window_height = clamp_diff_window_height(height);
        self.settings.diff_window_position = position.map(clamp_diff_window_position);
        self.settings.diff_window_fullscreen = fullscreen;
        self.settings.diff_window_maximized = maximized && !fullscreen;
        self.save()
    }

    /// 保存仓库浏览预览独立窗口的尺寸与位置（自动收敛到合法范围）并落盘。
    pub fn set_cat_window_geometry(
        &mut self,
        width: i32,
        height: i32,
        position: Option<(i32, i32)>,
    ) -> Result<(), ConfigError> {
        self.settings.cat_window_width = clamp_cat_window_width(width);
        self.settings.cat_window_height = clamp_cat_window_height(height);
        self.settings.cat_window_position = position.map(clamp_cat_window_position);
        self.save()
    }

    /// 保存仓库浏览预览独立窗口的尺寸、位置以及最大化/全屏状态并落盘。
    pub fn set_cat_window_state(
        &mut self,
        width: i32,
        height: i32,
        position: Option<(i32, i32)>,
        maximized: bool,
        fullscreen: bool,
    ) -> Result<(), ConfigError> {
        self.settings.cat_window_width = clamp_cat_window_width(width);
        self.settings.cat_window_height = clamp_cat_window_height(height);
        self.settings.cat_window_position = position.map(clamp_cat_window_position);
        self.settings.cat_window_fullscreen = fullscreen;
        self.settings.cat_window_maximized = maximized && !fullscreen;
        self.save()
    }

    /// 设置是否信任服务器证书并落盘。
    pub fn set_trust_server_cert(&mut self, trust: bool) -> Result<(), ConfigError> {
        self.settings.trust_server_cert = trust;
        self.save()
    }

    /// 设置最近浏览地址（规范化、去重、最多 10 条）并落盘。
    pub fn set_recent_urls(&mut self, urls: &[String]) -> Result<(), ConfigError> {
        self.settings.recent_repo_urls = normalize_recent_urls(urls, RECENT_URL_LIMIT);
        self.save()
    }

    /// 把一次成功浏览的地址放到最近列表最前并落盘。
    pub fn push_recent_url(&mut self, url: &str) -> Result<(), ConfigError> {
        self.settings.recent_repo_urls =
            push_recent_url(&self.settings.recent_repo_urls, url, RECENT_URL_LIMIT);
        self.save()
    }

    /// 清空最近浏览地址并落盘。
    pub fn clear_recent_urls(&mut self) -> Result<(), ConfigError> {
        self.settings.recent_repo_urls.clear();
        self.save()
    }

    /// 设置工作副本条目（路径 + 别名 + 置顶）并落盘，同时同步旧字段 `recent_wc_paths`。
    pub fn set_wc_entries(&mut self, entries: &[WcEntry]) -> Result<(), ConfigError> {
        self.settings.wc_entries = normalize_wc_entries(entries, RECENT_WC_LIMIT);
        self.settings.recent_wc_paths = self
            .settings
            .wc_entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
        self.save()
    }

    /// 设置最近使用的工作副本路径并落盘（保留同路径已设置的别名与置顶标记）。
    pub fn set_recent_wc_paths(&mut self, paths: &[String]) -> Result<(), ConfigError> {
        let paths = normalize_recent_wc_paths(paths, RECENT_WC_LIMIT);
        let existing = self.settings.wc_entries.clone();
        let entries: Vec<WcEntry> = paths
            .iter()
            .map(|path| {
                existing
                    .iter()
                    .find(|entry| entry.path == *path)
                    .cloned()
                    .unwrap_or_else(|| WcEntry {
                        path: path.clone(),
                        alias: String::new(),
                        pinned: false,
                    })
            })
            .collect();
        self.set_wc_entries(&entries)
    }

    /// 把一次成功切换的工作副本路径放到最近列表最前并落盘（置顶项保留在前）。
    pub fn push_recent_wc_path(&mut self, path: &str) -> Result<(), ConfigError> {
        let entries = push_recent_wc_entry(&self.settings.wc_entries, path, RECENT_WC_LIMIT);
        self.set_wc_entries(&entries)
    }

    /// 清空最近使用的工作副本路径并落盘（保留置顶项）。
    pub fn clear_recent_wc_paths(&mut self) -> Result<(), ConfigError> {
        let pinned: Vec<WcEntry> = self
            .settings
            .wc_entries
            .iter()
            .filter(|entry| entry.pinned)
            .cloned()
            .collect();
        self.set_wc_entries(&pinned)
    }

    /// 修改工作副本别名并落盘（空别名表示恢复显示文件夹名）。
    pub fn set_wc_alias(&mut self, path: &str, alias: &str) -> Result<(), ConfigError> {
        let path = normalize_wc_path(path);
        let mut entries = self.settings.wc_entries.clone();
        if let Some(entry) = entries.iter_mut().find(|entry| entry.path == path) {
            entry.alias = normalize_wc_alias(alias);
        } else if !path.is_empty() {
            entries.push(WcEntry {
                path,
                alias: normalize_wc_alias(alias),
                pinned: false,
            });
        }
        self.set_wc_entries(&entries)
    }

    /// 置顶或取消置顶工作副本并落盘。
    pub fn set_wc_pinned(&mut self, path: &str, pinned: bool) -> Result<(), ConfigError> {
        let path = normalize_wc_path(path);
        let mut entries = self.settings.wc_entries.clone();
        if let Some(entry) = entries.iter_mut().find(|entry| entry.path == path) {
            entry.pinned = pinned;
        }
        self.set_wc_entries(&entries)
    }

    /// 从工作副本列表移除一项并落盘。
    pub fn remove_wc_entry(&mut self, path: &str) -> Result<(), ConfigError> {
        let path = normalize_wc_path(path);
        let entries: Vec<WcEntry> = self
            .settings
            .wc_entries
            .iter()
            .filter(|entry| entry.path != path)
            .cloned()
            .collect();
        self.set_wc_entries(&entries)
    }

    /// 设置提交说明历史（去重、最新在前、最多 20 条）并落盘。
    pub fn set_commit_message_history(&mut self, messages: &[String]) -> Result<(), ConfigError> {
        self.settings.commit_message_history =
            normalize_commit_message_history(messages, COMMIT_HISTORY_LIMIT);
        self.save()
    }

    /// 把一次成功提交的说明放到历史最前并落盘。
    pub fn push_commit_message_history(&mut self, message: &str) -> Result<(), ConfigError> {
        self.settings.commit_message_history = push_commit_message_history(
            &self.settings.commit_message_history,
            message,
            COMMIT_HISTORY_LIMIT,
        );
        self.save()
    }

    /// 清空提交说明历史并落盘。
    pub fn clear_commit_message_history(&mut self) -> Result<(), ConfigError> {
        self.settings.commit_message_history.clear();
        self.save()
    }

    /// 设置终端命令历史（去重、最新在前、限条数）并落盘。
    pub fn set_command_history(&mut self, commands: &[String]) -> Result<(), ConfigError> {
        self.settings.command_history = normalize_command_history(commands, COMMAND_HISTORY_LIMIT);
        self.save()
    }

    /// 把一条终端命令放到历史最前并落盘。
    pub fn push_command_history(&mut self, command: &str) -> Result<(), ConfigError> {
        self.settings.command_history = push_command_history(
            &self.settings.command_history,
            command,
            COMMAND_HISTORY_LIMIT,
        );
        self.save()
    }

    /// 清空终端命令历史并落盘。
    pub fn clear_command_history(&mut self) -> Result<(), ConfigError> {
        self.settings.command_history.clear();
        self.save()
    }

    /// 设置是否自动检查更新并落盘。
    pub fn set_auto_update_check(&mut self, enabled: bool) -> Result<(), ConfigError> {
        self.settings.auto_update_check = enabled;
        self.save()
    }

    /// 记录最近一次每日首次启动检查更新的本地日期并落盘。
    pub fn set_last_update_check_date(&mut self, date: &str) -> Result<(), ConfigError> {
        self.settings.last_update_check_date = date.trim().to_owned();
        self.save()
    }

    /// 设置仓库浏览左侧目录树宽度（收敛范围）并落盘。
    pub fn set_browser_tree_width(&mut self, width: i32) -> Result<(), ConfigError> {
        self.settings.browser_tree_width = clamp_browser_tree_width(width);
        self.save()
    }

    /// 设置仓库浏览左侧目录树是否折叠并落盘。
    pub fn set_browser_tree_collapsed(&mut self, collapsed: bool) -> Result<(), ConfigError> {
        self.settings.browser_tree_collapsed = collapsed;
        self.save()
    }

    /// 设置主界面左侧导航栏是否折叠为图标栏并落盘。
    pub fn set_sidebar_collapsed(&mut self, collapsed: bool) -> Result<(), ConfigError> {
        self.settings.sidebar_collapsed = collapsed;
        self.save()
    }
}

/// 常用路径一览（供界面显示）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub themes_dir: PathBuf,
    pub auth_dir: PathBuf,
    pub app_name: &'static str,
}

/// 当前环境下的配置/主题/凭据路径。
pub fn app_paths() -> AppPaths {
    AppPaths {
        config_dir: config_dir(),
        themes_dir: themes_dir(),
        auth_dir: subversion_auth_dir(),
        app_name: APP_NAME,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "svnwb-config-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_match_original() {
        let settings = Settings::default();
        assert_eq!(settings.svn_url, "");
        assert_eq!(settings.dst, "");
        assert!(settings.excludes.is_empty());
        assert!(!settings.trust_server_cert);
        assert_eq!(settings.theme, "晴昼");
        assert!(settings.recent_repo_urls.is_empty());
        assert!(settings.recent_wc_paths.is_empty());
        assert!(settings.commit_message_history.is_empty());
        assert!(settings.auto_update_check);
        assert_eq!(settings.browser_tree_width, BROWSER_TREE_DEFAULT_WIDTH);
        assert!(!settings.browser_tree_collapsed);
        assert!(!settings.sidebar_collapsed);
        assert!(!settings.migrated);
    }

    #[test]
    fn first_load_creates_file_with_migrated_flag_and_defaults() {
        let dir = temp_dir("first");
        let legacy = dir.join("legacy.json");
        let store = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert!(store.settings_path().exists());
        assert!(store.settings().migrated);
        let raw = fs::read_to_string(store.settings_path()).unwrap();
        assert!(raw.contains("\"theme\": \"晴昼\""));
        assert!(!raw.contains("diff_tool"));
        assert!(!dir.join("_settings.json.tmp").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_roundtrip_preserves_chinese_and_normalizes() {
        let dir = temp_dir("roundtrip");
        let legacy = dir.join("legacy.json");
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        store
            .update_fields(
                "https://example.com/svn/%E4%B8%AD%E6%96%87/",
                " /home/u/wc ",
                &[" lib/Win/ ".to_owned(), "lib/Win".to_owned(), "".to_owned()],
            )
            .unwrap();
        store.set_theme("深空").unwrap(); // 旧内置名迁移为 夜航
        store.set_trust_server_cert(true).unwrap();
        store.set_auto_update_check(false).unwrap();
        store.set_last_update_check_date(" 2026-12-31 ").unwrap();
        store
            .set_recent_urls(&[
                "https://example.com/svn/%E4%B8%AD/".to_owned(),
                "https://example.com/svn/中".to_owned(),
                "https://example.com/svn/other/".to_owned(),
            ])
            .unwrap();
        store
            .set_diff_window_geometry(1366, 768, Some((120, 80)))
            .unwrap();
        store
            .set_cat_window_geometry(1000, 700, Some((60, 50)))
            .unwrap();
        store
            .set_diff_window_state(1366, 768, Some((120, 80)), false, true)
            .unwrap();
        store
            .set_cat_window_state(1000, 700, Some((60, 50)), true, false)
            .unwrap();

        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        let s = loaded.settings();
        assert_eq!(s.svn_url, "https://example.com/svn/中文/");
        assert_eq!(s.dst, "/home/u/wc");
        assert_eq!(s.excludes, vec!["lib/Win"]);
        assert_eq!(s.theme, "夜航");
        assert!(s.trust_server_cert);
        assert!(!s.auto_update_check);
        assert_eq!(s.last_update_check_date, "2026-12-31");
        assert_eq!(s.diff_window_width, 1366);
        assert_eq!(s.diff_window_height, 768);
        assert_eq!(s.diff_window_position, Some((120, 80)));
        assert_eq!(s.cat_window_width, 1000);
        assert_eq!(s.cat_window_height, 700);
        assert_eq!(s.cat_window_position, Some((60, 50)));
        assert!(s.diff_window_fullscreen);
        assert!(!s.diff_window_maximized);
        assert!(s.cat_window_maximized);
        assert!(!s.cat_window_fullscreen);
        assert_eq!(
            s.recent_repo_urls,
            vec![
                "https://example.com/svn/中",
                "https://example.com/svn/other"
            ]
        );
        assert!(!dir.join("_settings.json.tmp").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_values_are_normalized() {
        let mut settings = Settings {
            svn_url: "  https://x/%E4%B8%AD/  ".into(),
            dst: "  /w  ".into(),
            excludes: vec![" a//b/ ".into(), "a/b".into()],
            trust_server_cert: false,
            theme: "   ".into(),
            diff_window_width: 10,
            diff_window_height: 99999,
            diff_window_position: Some((99999, -99999)),
            diff_window_maximized: true,
            diff_window_fullscreen: true,
            cat_window_width: 10,
            cat_window_height: 99999,
            cat_window_position: Some((99999, -99999)),
            cat_window_maximized: true,
            cat_window_fullscreen: true,
            recent_repo_urls: (0..15).map(|i| format!("https://x/{i}/")).collect(),
            recent_wc_paths: (0..15).map(|i| format!("/tmp/wc{i}/")).collect(),
            wc_entries: Vec::new(),
            commit_message_history: vec![
                "  新说明  ".into(),
                "".into(),
                "旧说明".into(),
                "新说明".into(),
            ],
            command_history: vec![
                "  status  ".into(),
                "".into(),
                "info".into(),
                "status".into(),
            ],
            auto_update_check: false,
            last_update_check_date: "  2026-12-31  ".into(),
            browser_tree_width: 99999,
            browser_tree_collapsed: true,
            sidebar_collapsed: true,
            migrated: true,
        };
        settings.normalize();
        assert_eq!(settings.svn_url, "https://x/中/");
        assert_eq!(settings.dst, "/w");
        assert_eq!(settings.excludes, vec!["a/b"]);
        assert_eq!(settings.theme, "晴昼");
        assert_eq!(
            settings.diff_window_width, DIFF_WINDOW_MIN_WIDTH,
            "过小的差异窗口宽度应收敛"
        );
        assert_eq!(
            settings.diff_window_height, DIFF_WINDOW_MAX_HEIGHT,
            "过大的差异窗口高度应收敛"
        );
        assert_eq!(
            settings.diff_window_position,
            Some((DIFF_WINDOW_POSITION_LIMIT, -DIFF_WINDOW_POSITION_LIMIT))
        );
        assert_eq!(
            settings.cat_window_width, CAT_WINDOW_MIN_WIDTH,
            "过小的预览窗口宽度应收敛"
        );
        assert_eq!(
            settings.cat_window_height, CAT_WINDOW_MAX_HEIGHT,
            "过大的预览窗口高度应收敛"
        );
        assert_eq!(
            settings.cat_window_position,
            Some((CAT_WINDOW_POSITION_LIMIT, -CAT_WINDOW_POSITION_LIMIT))
        );
        assert_eq!(settings.recent_repo_urls.len(), 10);
        assert_eq!(settings.recent_repo_urls[0], "https://x/0");
        assert_eq!(settings.recent_wc_paths.len(), 10);
        assert_eq!(settings.recent_wc_paths[0], "/tmp/wc0");
        assert_eq!(settings.commit_message_history, vec!["新说明", "旧说明"]);
        assert_eq!(settings.command_history, vec!["status", "info"]);
        assert!(!settings.auto_update_check);
        assert_eq!(settings.last_update_check_date, "2026-12-31");
        assert_eq!(settings.browser_tree_width, BROWSER_TREE_MAX_WIDTH);
        assert!(settings.browser_tree_collapsed);
        assert!(settings.sidebar_collapsed);
    }

    #[test]
    fn diff_window_geometry_roundtrip_and_lenient_load() {
        let dir = temp_dir("diff-window");
        let legacy = dir.join("legacy.json");
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(
            store.settings().diff_window_width,
            DIFF_WINDOW_DEFAULT_WIDTH
        );
        assert_eq!(
            store.settings().diff_window_height,
            DIFF_WINDOW_DEFAULT_HEIGHT
        );
        assert_eq!(store.settings().diff_window_position, None);
        store
            .set_diff_window_geometry(1280, 720, Some((40, 60)))
            .unwrap();
        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(loaded.settings().diff_window_width, 1280);
        assert_eq!(loaded.settings().diff_window_height, 720);
        assert_eq!(loaded.settings().diff_window_position, Some((40, 60)));

        // 越界或损坏字段：越界值收敛，类型错误字段回退默认。
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"diff_window_width":100,"diff_window_height":5000,"diff_window_position":[99999,-99999],"migrated":true}"#,
        )
        .unwrap();
        let lenient = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(lenient.settings().diff_window_width, DIFF_WINDOW_MIN_WIDTH);
        assert_eq!(
            lenient.settings().diff_window_height,
            DIFF_WINDOW_MAX_HEIGHT
        );
        assert_eq!(
            lenient.settings().diff_window_position,
            Some((DIFF_WINDOW_POSITION_LIMIT, -DIFF_WINDOW_POSITION_LIMIT))
        );
        // 超出 i32 范围的损坏数值也不能回绕成看似合法的值。
        fs::write(
            dir.join(SETTINGS_FILE),
            format!(
                "{{\"diff_window_width\":{}, \"diff_window_height\":{}, \"diff_window_position\":[{},{}], \"migrated\":true}}",
                i64::MAX,
                i64::MIN,
                i64::MAX,
                i64::MIN
            ),
        )
        .unwrap();
        let huge = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(huge.settings().diff_window_width, DIFF_WINDOW_MAX_WIDTH);
        assert_eq!(huge.settings().diff_window_height, DIFF_WINDOW_MIN_HEIGHT);
        assert_eq!(
            huge.settings().diff_window_position,
            Some((DIFF_WINDOW_POSITION_LIMIT, -DIFF_WINDOW_POSITION_LIMIT))
        );
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"diff_window_width":"wide","diff_window_position":"left","migrated":true}"#,
        )
        .unwrap();
        let broken = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(
            broken.settings().diff_window_width,
            DIFF_WINDOW_DEFAULT_WIDTH
        );
        assert_eq!(
            broken.settings().diff_window_height,
            DIFF_WINDOW_DEFAULT_HEIGHT
        );
        assert_eq!(broken.settings().diff_window_position, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cat_window_geometry_roundtrip_and_lenient_load() {
        let dir = temp_dir("cat-window");
        let legacy = dir.join("legacy.json");
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(store.settings().cat_window_width, CAT_WINDOW_DEFAULT_WIDTH);
        assert_eq!(
            store.settings().cat_window_height,
            CAT_WINDOW_DEFAULT_HEIGHT
        );
        assert_eq!(store.settings().cat_window_position, None);
        store
            .set_cat_window_geometry(1100, 720, Some((30, 70)))
            .unwrap();
        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(loaded.settings().cat_window_width, 1100);
        assert_eq!(loaded.settings().cat_window_height, 720);
        assert_eq!(loaded.settings().cat_window_position, Some((30, 70)));

        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"cat_window_width":100,"cat_window_height":5000,"cat_window_position":[99999,-99999],"migrated":true}"#,
        )
        .unwrap();
        let lenient = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(lenient.settings().cat_window_width, CAT_WINDOW_MIN_WIDTH);
        assert_eq!(lenient.settings().cat_window_height, CAT_WINDOW_MAX_HEIGHT);
        assert_eq!(
            lenient.settings().cat_window_position,
            Some((CAT_WINDOW_POSITION_LIMIT, -CAT_WINDOW_POSITION_LIMIT))
        );
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"cat_window_maximized":true,"cat_window_fullscreen":true,"diff_window_fullscreen":true,"migrated":true}"#,
        )
        .unwrap();
        let states = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert!(states.settings().cat_window_fullscreen);
        assert!(states.settings().cat_window_maximized);
        assert!(states.settings().diff_window_fullscreen);
        assert!(!states.settings().diff_window_maximized);
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"cat_window_width":"wide","cat_window_position":"left","migrated":true}"#,
        )
        .unwrap();
        let broken = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(broken.settings().cat_window_width, CAT_WINDOW_DEFAULT_WIDTH);
        assert_eq!(
            broken.settings().cat_window_height,
            CAT_WINDOW_DEFAULT_HEIGHT
        );
        assert_eq!(broken.settings().cat_window_position, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn browser_tree_and_sidebar_layout_roundtrip() {
        let dir = temp_dir("layout");
        let legacy = dir.join("legacy.json");
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        store.set_browser_tree_width(320).unwrap();
        store.set_browser_tree_collapsed(true).unwrap();
        store.set_sidebar_collapsed(true).unwrap();
        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(loaded.settings().browser_tree_width, 320);
        assert!(loaded.settings().browser_tree_collapsed);
        assert!(loaded.settings().sidebar_collapsed);

        // 越界宽度收敛，损坏字段回退默认。
        store.set_browser_tree_width(10).unwrap();
        assert_eq!(
            ConfigStore::load_from(&dir, &legacy)
                .unwrap()
                .settings()
                .browser_tree_width,
            BROWSER_TREE_MIN_WIDTH
        );
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"browser_tree_width":"wide","browser_tree_collapsed":true,"sidebar_collapsed":true,"migrated":true}"#,
        )
        .unwrap();
        let lenient = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(
            lenient.settings().browser_tree_width,
            BROWSER_TREE_DEFAULT_WIDTH
        );
        assert!(lenient.settings().browser_tree_collapsed);
        assert!(lenient.settings().sidebar_collapsed);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_theme_name_is_kept() {
        let dir = temp_dir("custom-theme");
        let legacy = dir.join("legacy.json");
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        store.set_theme("樱雾").unwrap();
        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(loaded.settings().theme, "樱雾");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_migration_is_one_time_and_keeps_old_file() {
        let dir = temp_dir("migrate");
        let legacy = dir.join("configs/_settings.json");
        fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        fs::write(
            &legacy,
            r#"{"svn_url":"https://x/%E4%B8%AD/trunk","dst":"/old/wc","excludes":["lib/Win","lib/Win/"],"trust_server_cert":true,"theme":"极光"}"#,
        )
        .unwrap();
        let before = fs::read(&legacy).unwrap();

        // 目标里已有 dst，迁移只补空字段。
        let cfg_dir = dir.join("cfg");
        fs::create_dir_all(&cfg_dir).unwrap();
        fs::write(
            cfg_dir.join(SETTINGS_FILE),
            r#"{"dst":"/new/wc","excludes":["docs"]}"#,
        )
        .unwrap();
        let store = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
        let s = store.settings();
        assert!(s.migrated);
        assert_eq!(s.svn_url, "https://x/中/trunk");
        assert_eq!(s.dst, "/new/wc");
        assert_eq!(s.excludes, vec!["docs"]);
        assert!(s.trust_server_cert);
        assert_eq!(s.theme, "晴昼");

        // 旧文件不被修改。
        assert_eq!(fs::read(&legacy).unwrap(), before);

        // 修改旧文件后再次加载：migrated=true，不再读取旧文件。
        fs::write(&legacy, r#"{"svn_url":"https://changed/trunk"}"#).unwrap();
        let again = ConfigStore::load_from(&cfg_dir, &legacy).unwrap();
        assert_eq!(again.settings().svn_url, "https://x/中/trunk");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_or_non_object_json_falls_back_to_defaults() {
        let dir = temp_dir("broken");
        let legacy = dir.join("legacy.json");
        fs::write(dir.join(SETTINGS_FILE), "{ not json").unwrap();
        let store = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(store.settings().theme, "晴昼");
        assert!(store.settings().migrated);

        fs::write(dir.join(SETTINGS_FILE), "[1,2,3]").unwrap();
        let store = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(store.settings().theme, "晴昼");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_object_uses_defaults_for_missing_fields() {
        let dir = temp_dir("partial");
        let legacy = dir.join("legacy.json");
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"theme":"暖阳","migrated":true,"unknown_field":123}"#,
        )
        .unwrap();
        let store = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(store.settings().theme, "晴昼");
        // 旧版暗色名迁移为 夜航；新主题名原样保留。
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"theme":"深空","migrated":true}"#,
        )
        .unwrap();
        assert_eq!(
            ConfigStore::load_from(&dir, &legacy)
                .unwrap()
                .settings()
                .theme,
            "夜航"
        );
        assert!(!store.settings().trust_server_cert);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_settings_with_diff_tool_loads_and_ignores_removed_field() {
        let dir = temp_dir("legacy-diff-tool");
        let legacy = dir.join("legacy.json");
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"svn_url":"https://x/repo","dst":"/wc","trust_server_cert":true,"diff_tool":"meld","theme":"夜航","migrated":true}"#,
        )
        .unwrap();
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        let s = store.settings();
        assert_eq!(s.svn_url, "https://x/repo");
        assert_eq!(s.dst, "/wc");
        assert!(s.trust_server_cert);
        assert_eq!(s.theme, "夜航");
        assert!(s.migrated);

        // 再次保存不再写回已移除的 diff_tool 字段。
        store.set_trust_server_cert(false).unwrap();
        let raw = fs::read_to_string(dir.join(SETTINGS_FILE)).unwrap();
        assert!(!raw.contains("diff_tool"), "{raw}");
        assert_eq!(
            ConfigStore::load_from(&dir, &legacy)
                .unwrap()
                .settings()
                .theme,
            "夜航"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_wc_paths_push_clear_and_truncate() {
        let dir = temp_dir("recent-wc");
        let legacy = dir.join("legacy.json");
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        for i in 0..12 {
            store.push_recent_wc_path(&format!("/tmp/wc{i}/")).unwrap();
        }
        assert_eq!(store.settings().recent_wc_paths.len(), 10);
        assert_eq!(store.settings().recent_wc_paths[0], "/tmp/wc11");
        store.push_recent_wc_path("/tmp/wc5").unwrap();
        assert_eq!(store.settings().recent_wc_paths[0], "/tmp/wc5");
        assert_eq!(store.settings().recent_wc_paths.len(), 10);
        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(loaded.settings().recent_wc_paths[0], "/tmp/wc5");
        store.clear_recent_wc_paths().unwrap();
        assert!(store.settings().recent_wc_paths.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_url_push_clear_and_truncate() {
        let dir = temp_dir("recent");
        let legacy = dir.join("legacy.json");
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        for i in 0..12 {
            store.push_recent_url(&format!("https://x/r{i}/")).unwrap();
        }
        assert_eq!(store.settings().recent_repo_urls.len(), 10);
        assert_eq!(store.settings().recent_repo_urls[0], "https://x/r11");
        store.push_recent_url("https://x/r5").unwrap();
        assert_eq!(store.settings().recent_repo_urls[0], "https://x/r5");
        assert_eq!(store.settings().recent_repo_urls.len(), 10);
        store.clear_recent_urls().unwrap();
        assert!(store.settings().recent_repo_urls.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn commit_message_history_dedupes_newest_first_and_persists() {
        let dir = temp_dir("commit-history");
        let legacy = dir.join("legacy.json");
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        for i in 0..22 {
            store
                .push_commit_message_history(&format!("提交说明 {i}"))
                .unwrap();
        }
        assert_eq!(
            store.settings().commit_message_history.len(),
            COMMIT_HISTORY_LIMIT
        );
        assert_eq!(store.settings().commit_message_history[0], "提交说明 21");

        // 重复说明不重复入列，并移到最前。
        store.push_commit_message_history("提交说明 16").unwrap();
        store.push_commit_message_history("  ").unwrap();
        let history = &store.settings().commit_message_history;
        assert_eq!(history.len(), COMMIT_HISTORY_LIMIT);
        assert_eq!(history[0], "提交说明 16");
        assert_eq!(
            history
                .iter()
                .filter(|entry| entry.as_str() == "提交说明 16")
                .count(),
            1
        );

        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(loaded.settings().commit_message_history[0], "提交说明 16");
        assert_eq!(
            loaded.settings().commit_message_history.len(),
            COMMIT_HISTORY_LIMIT
        );

        store
            .set_commit_message_history(&[
                "  保留  ".to_owned(),
                "保留".to_owned(),
                "".to_owned(),
                "第二条".to_owned(),
            ])
            .unwrap();
        assert_eq!(
            store.settings().commit_message_history,
            vec!["保留", "第二条"]
        );
        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(
            loaded.settings().commit_message_history,
            vec!["保留", "第二条"]
        );
        store.clear_commit_message_history().unwrap();
        assert!(store.settings().commit_message_history.is_empty());
        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert!(loaded.settings().commit_message_history.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn command_history_dedupes_newest_first_and_persists() {
        let dir = temp_dir("command-history");
        let legacy = dir.join("legacy.json");
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        for i in 0..55 {
            store.push_command_history(&format!("info -r {i}")).unwrap();
        }
        assert_eq!(
            store.settings().command_history.len(),
            COMMAND_HISTORY_LIMIT
        );
        assert_eq!(store.settings().command_history[0], "info -r 54");
        store.push_command_history("  info -r 10  ").unwrap();
        store.push_command_history("   ").unwrap();
        let history = &store.settings().command_history;
        assert_eq!(history.len(), COMMAND_HISTORY_LIMIT);
        assert_eq!(history[0], "info -r 10");
        assert_eq!(
            history
                .iter()
                .filter(|entry| entry.as_str() == "info -r 10")
                .count(),
            1
        );
        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(loaded.settings().command_history[0], "info -r 10");
        store
            .set_command_history(&[" status ".into(), "status".into(), "".into()])
            .unwrap();
        assert_eq!(
            ConfigStore::load_from(&dir, &legacy)
                .unwrap()
                .settings()
                .command_history,
            vec!["status"]
        );
        store.clear_command_history().unwrap();
        assert!(store.settings().command_history.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_recent_wc_paths_config_migrates_to_entries_without_data_loss() {
        let dir = temp_dir("wc-migrate");
        let legacy = dir.join("legacy.json");
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"recent_wc_paths":["/tmp/a/","/tmp/b","/tmp/a"],"migrated":true}"#,
        )
        .unwrap();
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert_eq!(store.settings().recent_wc_paths, vec!["/tmp/a", "/tmp/b"]);
        let entries = &store.settings().wc_entries;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, "/tmp/a");
        assert_eq!(entries[0].alias, "");
        assert!(!entries[0].pinned);
        assert_eq!(entries[1].path, "/tmp/b");

        // 设置别名并置顶后重启保留，且 JSON 里路径与别名成对保存。
        store.set_wc_alias("/tmp/b", " 主项目-trunk ").unwrap();
        store.set_wc_pinned("/tmp/b", true).unwrap();
        let raw = fs::read_to_string(dir.join(SETTINGS_FILE)).unwrap();
        assert!(raw.contains("\"path\": \"/tmp/b\""), "{raw}");
        assert!(raw.contains("\"alias\": \"主项目-trunk\""), "{raw}");
        assert!(raw.contains("\"pinned\": true"), "{raw}");

        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        let entries = &loaded.settings().wc_entries;
        assert_eq!(entries[0].path, "/tmp/b");
        assert_eq!(entries[0].alias, "主项目-trunk");
        assert!(entries[0].pinned);
        assert_eq!(entries[1].path, "/tmp/a");
        assert_eq!(loaded.settings().recent_wc_paths, vec!["/tmp/b", "/tmp/a"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pinned_wc_entry_survives_recent_truncation_and_clear_preserves_metadata() {
        let dir = temp_dir("wc-pin");
        let legacy = dir.join("legacy.json");
        let mut store = ConfigStore::load_from(&dir, &legacy).unwrap();
        store.push_recent_wc_path("/tmp/pinned").unwrap();
        store.set_wc_alias("/tmp/pinned", "测试环境").unwrap();
        store.set_wc_pinned("/tmp/pinned", true).unwrap();
        for i in 0..12 {
            store
                .push_recent_wc_path(&format!("/tmp/recent{i}"))
                .unwrap();
        }
        let entries = &store.settings().wc_entries;
        assert_eq!(entries[0].path, "/tmp/pinned");
        assert_eq!(entries[0].alias, "测试环境");
        assert!(entries[0].pinned);
        assert_eq!(entries.iter().filter(|entry| !entry.pinned).count(), 10);
        assert_eq!(entries.len(), 11);
        assert_eq!(store.settings().recent_wc_paths[0], "/tmp/pinned");

        // 更新最近条目不会挤掉置顶项，也不会丢失别名。
        store.clear_recent_wc_paths().unwrap();
        assert_eq!(store.settings().wc_entries.len(), 1);
        assert_eq!(store.settings().wc_entries[0].path, "/tmp/pinned");
        assert_eq!(store.settings().wc_entries[0].alias, "测试环境");
        assert_eq!(store.settings().recent_wc_paths, vec!["/tmp/pinned"]);

        store.remove_wc_entry("/tmp/pinned").unwrap();
        assert!(store.settings().wc_entries.is_empty());
        let loaded = ConfigStore::load_from(&dir, &legacy).unwrap();
        assert!(loaded.settings().wc_entries.is_empty());
        assert!(loaded.settings().recent_wc_paths.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wc_entry_alias_can_be_cleared_to_restore_folder_name() {
        let mut entry = WcEntry {
            path: "/home/u/main-trunk/".into(),
            alias: "主项目-trunk".into(),
            pinned: false,
        };
        assert_eq!(entry.display_name(), "主项目-trunk");
        entry.alias.clear();
        assert_eq!(entry.display_name(), "main-trunk");
        let normalized = normalize_wc_entries(
            &[
                WcEntry {
                    path: "/a/".into(),
                    alias: "一".into(),
                    pinned: false,
                },
                WcEntry {
                    path: "/a".into(),
                    alias: "新".into(),
                    pinned: true,
                },
            ],
            RECENT_WC_LIMIT,
        );
        assert_eq!(normalized.len(), 1);
        assert_eq!(normalized[0].alias, "一");
        assert!(normalized[0].pinned);
    }
}
