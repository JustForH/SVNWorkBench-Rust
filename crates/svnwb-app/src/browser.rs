//! 仓库浏览后台服务：独立于主任务 Hub 的 `svn list` / `svn cat` / 集合根 HTTP 索引读取。

use std::cmp::Ordering;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use svnwb_core::auth::cached_credentials;
use svnwb_core::paths::subversion_auth_dir;
use svnwb_core::urlutil::{join_url, looks_like_collection_error};
use svnwb_core::xml::{ListEntry, file_suffix, parse_list_xml};
use svnwb_svn::collection::{CollectionError, fetch_collection_index_with_credentials};
use svnwb_svn::{AUTH_HINTS, Credentials, contains_any, process};

/// 浏览器认证失败时最多弹窗询问的次数，避免输错密码死循环弹窗。
const MAX_AUTH_PROMPTS: usize = 3;

/// 浏览器后台线程向 UI 请求登录凭据；UI 弹窗后通过 `respond` 回复，
/// `None` 表示用户取消。后台线程阻塞等待回复。
pub struct BrowserAuthRequest {
    pub message: String,
    respond: Sender<Option<Credentials>>,
}

impl BrowserAuthRequest {
    pub fn respond(self, credentials: Option<Credentials>) {
        let _ = self.respond.send(credentials);
    }
}

/// 仓库浏览右侧列表可排序的列。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserSortColumn {
    Name,
    Suffix,
    Revision,
    Author,
    Size,
    Date,
}

/// 当前列排序状态：列与升/降序。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrowserSortState {
    pub column: BrowserSortColumn,
    pub ascending: bool,
}

fn compare_text(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

fn revision_number(item: &BrowserItem) -> u64 {
    item.revision.trim().parse::<u64>().unwrap_or(0)
}

fn size_bytes(item: &BrowserItem) -> u64 {
    item.size.trim().parse::<u64>().unwrap_or(0)
}

/// 仓库浏览右侧列表的列数。
pub const BROWSER_COLUMN_COUNT: usize = 6;
/// 默认列宽权重（名称、后缀、版本、作者、大小、日期），按可用宽度等比分配。
pub const BROWSER_COLUMN_DEFAULT_WEIGHTS: [f32; BROWSER_COLUMN_COUNT] =
    [320.0, 76.0, 68.0, 120.0, 88.0, 156.0];
/// 各列最小宽度，拖动分隔线或窗口变窄时保持可读。
pub const BROWSER_COLUMN_MIN_WIDTHS: [f32; BROWSER_COLUMN_COUNT] =
    [140.0, 44.0, 40.0, 60.0, 56.0, 96.0];
const BROWSER_COLUMN_MIN_WEIGHT: f32 = 0.01;

/// 仓库浏览列宽布局：按权重填满可用宽度，支持拖动相邻分隔线与重置。
#[derive(Debug, Clone, PartialEq)]
pub struct BrowserColumnLayout {
    weights: [f32; BROWSER_COLUMN_COUNT],
}

impl Default for BrowserColumnLayout {
    fn default() -> Self {
        Self {
            weights: BROWSER_COLUMN_DEFAULT_WEIGHTS,
        }
    }
}

impl BrowserColumnLayout {
    /// 按可用宽度计算六列的像素宽度，总和等于 `available`。
    pub fn widths(&self, available: f32) -> [f32; BROWSER_COLUMN_COUNT] {
        let available = available.max(0.0);
        if available <= 0.0 {
            return [0.0; BROWSER_COLUMN_COUNT];
        }
        let sum_min: f32 = BROWSER_COLUMN_MIN_WIDTHS.iter().sum();
        if available <= sum_min {
            return BROWSER_COLUMN_MIN_WIDTHS.map(|min| available * min / sum_min);
        }
        let mut widths = [0.0; BROWSER_COLUMN_COUNT];
        let mut clamped = [false; BROWSER_COLUMN_COUNT];
        loop {
            let used: f32 = (0..BROWSER_COLUMN_COUNT)
                .filter(|&i| clamped[i])
                .map(|i| BROWSER_COLUMN_MIN_WIDTHS[i])
                .sum();
            let remaining = (available - used).max(0.0);
            let weight_sum: f32 = (0..BROWSER_COLUMN_COUNT)
                .filter(|&i| !clamped[i])
                .map(|i| self.weights[i].max(0.0))
                .sum();
            let free = (0..BROWSER_COLUMN_COUNT).filter(|&i| !clamped[i]).count();
            let mut changed = false;
            for i in 0..BROWSER_COLUMN_COUNT {
                if clamped[i] {
                    continue;
                }
                let width = if weight_sum > 0.0 {
                    remaining * self.weights[i].max(0.0) / weight_sum
                } else {
                    remaining / free.max(1) as f32
                };
                if width < BROWSER_COLUMN_MIN_WIDTHS[i] {
                    widths[i] = BROWSER_COLUMN_MIN_WIDTHS[i];
                    clamped[i] = true;
                    changed = true;
                } else {
                    widths[i] = width;
                }
            }
            if !changed {
                break;
            }
        }
        let diff = available - widths.iter().sum::<f32>();
        if diff.abs() > f32::EPSILON {
            let index = (0..BROWSER_COLUMN_COUNT)
                .rev()
                .find(|&i| !clamped[i])
                .unwrap_or(BROWSER_COLUMN_COUNT - 1);
            widths[index] = (widths[index] + diff).max(BROWSER_COLUMN_MIN_WIDTHS[index]);
        }
        widths
    }

    /// 拖动第 `boundary` 列右侧的分隔线 `delta` 像素：只调整相邻两列，总宽不变。
    pub fn drag_boundary(&mut self, boundary: usize, delta: f32, available: f32) {
        if boundary + 1 >= BROWSER_COLUMN_COUNT || !delta.is_finite() {
            return;
        }
        let available = available.max(0.0);
        if available <= 0.0 {
            return;
        }
        let widths = self.widths(available);
        let pair = widths[boundary] + widths[boundary + 1];
        let min_left = BROWSER_COLUMN_MIN_WIDTHS[boundary];
        let min_right = BROWSER_COLUMN_MIN_WIDTHS[boundary + 1];
        if pair <= min_left + min_right {
            return;
        }
        let left = (widths[boundary] + delta).clamp(min_left, pair - min_right);
        let right = pair - left;
        let mut next = widths;
        next[boundary] = left;
        next[boundary + 1] = right;
        let total_weight: f32 = self
            .weights
            .iter()
            .sum::<f32>()
            .max(BROWSER_COLUMN_COUNT as f32 * BROWSER_COLUMN_MIN_WEIGHT);
        for i in 0..BROWSER_COLUMN_COUNT {
            self.weights[i] = (next[i] / available * total_weight).max(BROWSER_COLUMN_MIN_WEIGHT);
        }
    }

    /// 恢复默认列宽权重。
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// 按名称过滤仓库浏览条目（大小写不敏感，忽略查询两端空白；空查询返回全部）。
pub fn filter_browser_items(items: &[BrowserItem], query: &str) -> Vec<BrowserItem> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return items.to_vec();
    }
    items
        .iter()
        .filter(|item| item.name.to_lowercase().contains(&needle))
        .cloned()
        .collect()
}

/// 仓库浏览搜索计数：空查询不显示，无匹配显示“无匹配”，否则显示“第 X/N 项”。
pub fn browser_search_counter_label(query: &str, total: usize, current: usize) -> String {
    if query.trim().is_empty() {
        return String::new();
    }
    if total == 0 {
        return "无匹配".to_owned();
    }
    format!("第 {}/{} 项", current.min(total - 1) + 1, total)
}

/// 按指定列对仓库浏览条目排序；同值按名称升序稳定排序。
pub fn sort_browser_items(items: &mut [BrowserItem], sort: BrowserSortState) {
    items.sort_by(|a, b| {
        let primary = match sort.column {
            BrowserSortColumn::Name => compare_text(&a.name, &b.name),
            BrowserSortColumn::Suffix => {
                let sa = file_suffix(&a.name).to_lowercase();
                let sb = file_suffix(&b.name).to_lowercase();
                sa.cmp(&sb)
            }
            BrowserSortColumn::Revision => revision_number(a).cmp(&revision_number(b)),
            BrowserSortColumn::Author => compare_text(&a.author, &b.author),
            BrowserSortColumn::Size => size_bytes(a).cmp(&size_bytes(b)),
            BrowserSortColumn::Date => a.date.cmp(&b.date),
        };
        let primary = if sort.ascending {
            primary
        } else {
            primary.reverse()
        };
        primary.then_with(|| compare_text(&a.name, &b.name))
    });
}

/// 仓库浏览条目（目录/文件，含完整地址）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserItem {
    pub kind: String,
    pub name: String,
    pub revision: String,
    pub author: String,
    pub date: String,
    pub size: String,
    pub url: String,
}

impl BrowserItem {
    pub fn is_dir(&self) -> bool {
        self.kind == "dir"
    }

    fn from_list(url: &str, entry: ListEntry) -> Self {
        let item_url = join_url(url, &entry.name);
        Self {
            kind: entry.kind,
            name: entry.name,
            revision: entry.revision,
            author: entry.author,
            date: entry.date,
            size: entry.size,
            url: item_url,
        }
    }
}

/// 一次列表读取的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub items: Vec<BrowserItem>,
    pub collection: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserReply {
    Listed {
        url: String,
        result: Result<Listing, String>,
    },
    Cat {
        url: String,
        result: Result<Vec<u8>, String>,
    },
}

enum BrowserRequest {
    List { url: String, trust_cert: bool },
    Cat { url: String, trust_cert: bool },
}

/// 后台浏览服务；与主 Hub 相互独立，不会触发 BusyError。
pub struct BrowserService {
    tx: Sender<BrowserRequest>,
    rx: Receiver<BrowserReply>,
    auth_rx: Receiver<BrowserAuthRequest>,
    inflight: usize,
}

impl Default for BrowserService {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserService {
    pub fn new() -> Self {
        let (req_tx, req_rx) = mpsc::channel::<BrowserRequest>();
        let (rep_tx, rep_rx) = mpsc::channel::<BrowserReply>();
        let (auth_tx, auth_rx) = mpsc::channel::<BrowserAuthRequest>();
        thread::spawn(move || {
            // 认证失败时向 UI 请求凭据并阻塞等待；UI 不可用/用户取消返回 None。
            let mut ask_auth = |message: &str| -> Option<Credentials> {
                let (respond_tx, respond_rx) = mpsc::channel::<Option<Credentials>>();
                auth_tx
                    .send(BrowserAuthRequest {
                        message: message.to_owned(),
                        respond: respond_tx,
                    })
                    .ok()?;
                respond_rx.recv().ok().flatten()
            };
            while let Ok(request) = req_rx.recv() {
                let reply = match request {
                    BrowserRequest::List { url, trust_cert } => {
                        let result = list_url(&url, trust_cert, &mut ask_auth);
                        BrowserReply::Listed { url, result }
                    }
                    BrowserRequest::Cat { url, trust_cert } => {
                        let result = cat_url(&url, trust_cert, &mut ask_auth);
                        BrowserReply::Cat { url, result }
                    }
                };
                if rep_tx.send(reply).is_err() {
                    break;
                }
            }
        });
        Self {
            tx: req_tx,
            rx: rep_rx,
            auth_rx,
            inflight: 0,
        }
    }

    pub fn list(&mut self, url: &str, trust_cert: bool) {
        if self
            .tx
            .send(BrowserRequest::List {
                url: url.to_owned(),
                trust_cert,
            })
            .is_ok()
        {
            self.inflight += 1;
        }
    }

    pub fn cat(&mut self, url: &str, trust_cert: bool) {
        if self
            .tx
            .send(BrowserRequest::Cat {
                url: url.to_owned(),
                trust_cert,
            })
            .is_ok()
        {
            self.inflight += 1;
        }
    }

    pub fn try_recv(&mut self) -> Option<BrowserReply> {
        match self.rx.try_recv() {
            Ok(reply) => {
                self.inflight = self.inflight.saturating_sub(1);
                Some(reply)
            }
            Err(_) => None,
        }
    }

    /// 取一条待处理的登录凭据请求（UI 弹窗后调用其 `respond` 回复）。
    pub fn try_recv_auth(&mut self) -> Option<BrowserAuthRequest> {
        self.auth_rx.try_recv().ok()
    }

    pub fn is_busy(&self) -> bool {
        self.inflight > 0
    }
}

fn trust_flags(trust_cert: bool) -> Vec<String> {
    if !trust_cert {
        return Vec::new();
    }
    let new_flag = process::command("svn")
        .args(["help", "checkout"])
        .stdin(Stdio::null())
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).contains("--trust-server-cert-failures"))
        .unwrap_or(false);
    if new_flag {
        vec![
            "--trust-server-cert-failures=unknown-ca,cn-mismatch,expired,not-yet-valid,other"
                .into(),
        ]
    } else {
        vec!["--trust-server-cert".into()]
    }
}

/// 凭据参数：弹窗输入的凭据优先；无弹窗凭据时回退到明文缓存。
/// 与 runner 的 `decorate` 语义一致：记住密码时允许 svn 明文缓存，否则 `--no-auth-cache`。
fn credential_args(url: &str, credentials: Option<&Credentials>) -> Vec<String> {
    if let Some(cred) = credentials {
        let mut args = vec!["--username".to_owned(), cred.username.clone()];
        if !cred.password.is_empty() {
            args.push("--password".to_owned());
            args.push(cred.password.clone());
        }
        if cred.remember {
            args.push("--config-option".to_owned());
            args.push("servers:global:store-plaintext-passwords=yes".to_owned());
        } else {
            args.push("--no-auth-cache".to_owned());
        }
        return args;
    }
    if let Some(cred) = cached_credentials(url, &subversion_auth_dir()) {
        let mut args = vec!["--username".to_owned(), cred.username];
        if !cred.password.is_empty() {
            args.push("--password".to_owned());
            args.push(cred.password);
        }
        args.push("--no-auth-cache".to_owned());
        return args;
    }
    Vec::new()
}

fn svn_base(url: &str, trust_cert: bool, credentials: Option<&Credentials>) -> Command {
    let mut cmd = process::command("svn");
    cmd.arg("--non-interactive");
    for flag in trust_flags(trust_cert) {
        cmd.arg(flag);
    }
    cmd.args(credential_args(url, credentials));
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

/// 输出是否表明认证失败（无可用凭据或凭据错误），与 runner 共用提示表。
fn is_auth_failure(text: &str) -> bool {
    contains_any(text, &AUTH_HINTS)
}

fn stderr_tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() <= 3 {
        lines.join("\n")
    } else {
        lines[lines.len() - 3..].join("\n")
    }
}

fn list_url(
    url: &str,
    trust_cert: bool,
    ask_auth: &mut dyn FnMut(&str) -> Option<Credentials>,
) -> Result<Listing, String> {
    let mut credentials: Option<Credentials> = None;
    let mut prompts = 0;
    loop {
        let output = svn_base(url, trust_cert, credentials.as_ref())
            .args(["list", "--xml", url])
            .output()
            .map_err(|err| format!("无法运行 svn list: {err}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if output.status.success() {
            let entries = parse_list_xml(&stdout).map_err(|err| err.0)?;
            return Ok(Listing {
                items: entries
                    .into_iter()
                    .map(|entry| BrowserItem::from_list(url, entry))
                    .collect(),
                collection: false,
            });
        }
        let combined = format!("{stderr}\n{stdout}");
        if looks_like_collection_error(&combined) {
            // 仓库集合根：回退到 mod_dav_svn 网页索引；需要登录时同样弹窗重试。
            let cred_pair = credentials
                .as_ref()
                .map(|cred| (cred.username.as_str(), cred.password.as_str()));
            match fetch_collection_index_with_credentials(
                url,
                trust_cert,
                &subversion_auth_dir(),
                cred_pair,
            ) {
                Ok(entries) => {
                    return Ok(Listing {
                        items: entries
                            .into_iter()
                            .map(|entry| BrowserItem {
                                kind: entry.kind,
                                name: entry.name,
                                revision: entry.revision,
                                author: entry.author,
                                date: entry.date,
                                size: entry.size,
                                url: entry.url,
                            })
                            .collect(),
                        collection: true,
                    });
                }
                Err(CollectionError::NeedAuth(message)) if prompts < MAX_AUTH_PROMPTS => {
                    prompts += 1;
                    match ask_auth(&message) {
                        Some(cred) => {
                            credentials = Some(cred);
                            continue;
                        }
                        None => return Err(format!("集合根索引需要登录: {message}")),
                    }
                }
                Err(err) => return Err(format!("{err}")),
            }
        }
        if is_auth_failure(&combined) && prompts < MAX_AUTH_PROMPTS {
            prompts += 1;
            match ask_auth(&combined) {
                Some(cred) => {
                    credentials = Some(cred);
                    continue;
                }
                None => {
                    return Err(format!(
                        "读取目录失败：\n{}",
                        stderr_tail(stderr.as_bytes())
                    ));
                }
            }
        }
        return Err(format!(
            "读取目录失败：\n{}",
            stderr_tail(stderr.as_bytes())
        ));
    }
}

fn cat_url(
    url: &str,
    trust_cert: bool,
    ask_auth: &mut dyn FnMut(&str) -> Option<Credentials>,
) -> Result<Vec<u8>, String> {
    let mut credentials: Option<Credentials> = None;
    let mut prompts = 0;
    loop {
        let output = svn_base(url, trust_cert, credentials.as_ref())
            .args(["cat", "--non-interactive", url])
            .output()
            .map_err(|err| format!("无法运行 svn cat: {err}"))?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if is_auth_failure(&stderr) && prompts < MAX_AUTH_PROMPTS {
            prompts += 1;
            match ask_auth(&stderr) {
                Some(cred) => {
                    credentials = Some(cred);
                    continue;
                }
                None => {
                    return Err(format!(
                        "读取文件内容失败：\n{}",
                        stderr_tail(&output.stderr)
                    ));
                }
            }
        }
        return Err(format!(
            "读取文件内容失败：\n{}",
            stderr_tail(&output.stderr)
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(
        name: &str,
        kind: &str,
        revision: &str,
        author: &str,
        size: &str,
        date: &str,
    ) -> BrowserItem {
        BrowserItem {
            kind: kind.to_owned(),
            name: name.to_owned(),
            revision: revision.to_owned(),
            author: author.to_owned(),
            date: date.to_owned(),
            size: size.to_owned(),
            url: format!("https://example.com/svn/repo/{name}"),
        }
    }

    fn names(items: &[BrowserItem]) -> Vec<&str> {
        items.iter().map(|item| item.name.as_str()).collect()
    }

    #[test]
    fn sorts_browser_items_by_every_column_and_direction() {
        let base = vec![
            item(
                "b.rs",
                "file",
                "10",
                "bob",
                "200",
                "2026-12-17T03:00:00.000000Z",
            ),
            item("a", "dir", "2", "alice", "", "2026-12-17T01:00:00.000000Z"),
            item(
                "c.txt",
                "file",
                "5",
                "carol",
                "50",
                "2026-12-17T02:00:00.000000Z",
            ),
        ];
        let sort = |column, ascending| BrowserSortState { column, ascending };
        let mut items = base.clone();
        sort_browser_items(&mut items, sort(BrowserSortColumn::Name, true));
        assert_eq!(names(&items), vec!["a", "b.rs", "c.txt"]);
        sort_browser_items(&mut items, sort(BrowserSortColumn::Name, false));
        assert_eq!(names(&items), vec!["c.txt", "b.rs", "a"]);

        sort_browser_items(&mut items, sort(BrowserSortColumn::Suffix, true));
        assert_eq!(names(&items), vec!["a", "b.rs", "c.txt"]);
        sort_browser_items(&mut items, sort(BrowserSortColumn::Suffix, false));
        assert_eq!(names(&items), vec!["c.txt", "b.rs", "a"]);

        sort_browser_items(&mut items, sort(BrowserSortColumn::Revision, true));
        assert_eq!(names(&items), vec!["a", "c.txt", "b.rs"]);
        sort_browser_items(&mut items, sort(BrowserSortColumn::Revision, false));
        assert_eq!(names(&items), vec!["b.rs", "c.txt", "a"]);

        sort_browser_items(&mut items, sort(BrowserSortColumn::Author, true));
        assert_eq!(names(&items), vec!["a", "b.rs", "c.txt"]);
        sort_browser_items(&mut items, sort(BrowserSortColumn::Author, false));
        assert_eq!(names(&items), vec!["c.txt", "b.rs", "a"]);

        sort_browser_items(&mut items, sort(BrowserSortColumn::Size, true));
        assert_eq!(names(&items), vec!["a", "c.txt", "b.rs"]);
        sort_browser_items(&mut items, sort(BrowserSortColumn::Size, false));
        assert_eq!(names(&items), vec!["b.rs", "c.txt", "a"]);

        sort_browser_items(&mut items, sort(BrowserSortColumn::Date, true));
        assert_eq!(names(&items), vec!["a", "c.txt", "b.rs"]);
        sort_browser_items(&mut items, sort(BrowserSortColumn::Date, false));
        assert_eq!(names(&items), vec!["b.rs", "c.txt", "a"]);
    }

    #[test]
    fn filters_browser_items_by_name_case_insensitively() {
        let items = vec![
            item("Readme.TXT", "file", "1", "a", "1", "2026-01-01"),
            item("docs", "dir", "1", "a", "", "2026-01-01"),
            item("guide.md", "file", "1", "a", "1", "2026-01-01"),
            item("项目说明.txt", "file", "1", "a", "1", "2026-01-01"),
        ];
        let filtered = filter_browser_items(&items, "README");
        assert_eq!(names(&filtered), vec!["Readme.TXT"]);
        let filtered = filter_browser_items(&items, "DOC");
        assert_eq!(names(&filtered), vec!["docs"]);
        let filtered = filter_browser_items(&items, "说明");
        assert_eq!(names(&filtered), vec!["项目说明.txt"]);
        let filtered = filter_browser_items(&items, "  ");
        assert_eq!(
            names(&filtered),
            vec!["Readme.TXT", "docs", "guide.md", "项目说明.txt"]
        );
        assert!(filter_browser_items(&items, "missing").is_empty());
        assert_eq!(browser_search_counter_label("doc", 2, 0), "第 1/2 项");
        assert_eq!(browser_search_counter_label("doc", 2, 1), "第 2/2 项");
        assert_eq!(browser_search_counter_label("doc", 0, 0), "无匹配");
        assert_eq!(browser_search_counter_label(" ", 2, 0), "");
    }

    #[test]
    fn auth_failure_recognizes_e170001() {
        assert!(is_auth_failure(
            "svn: E170013: Unable to connect\nsvn: E170001: Can't get password"
        ));
        assert!(!is_auth_failure("svn: E155010 node not found"));
    }

    #[test]
    fn credential_args_use_prompt_credentials_and_remember_semantics() {
        let cred = Credentials {
            username: "alice".to_owned(),
            password: "secret".to_owned(),
            remember: false,
        };
        assert_eq!(
            credential_args("svn://example.com/repo", Some(&cred)),
            vec![
                "--username",
                "alice",
                "--password",
                "secret",
                "--no-auth-cache"
            ]
        );
        let remember = Credentials {
            remember: true,
            ..cred
        };
        assert_eq!(
            credential_args("svn://example.com/repo", Some(&remember)),
            vec![
                "--username",
                "alice",
                "--password",
                "secret",
                "--config-option",
                "servers:global:store-plaintext-passwords=yes"
            ]
        );
    }

    #[test]
    fn column_layout_fills_width_and_drags_adjacent_columns() {
        let mut layout = BrowserColumnLayout::default();
        let available = 900.0;
        let widths = layout.widths(available);
        assert!((widths.iter().sum::<f32>() - available).abs() < 0.1);
        for (width, min) in widths.iter().zip(BROWSER_COLUMN_MIN_WIDTHS) {
            assert!(*width >= min - 0.01, "width {width} below min {min}");
        }

        let before = layout.widths(available);
        layout.drag_boundary(0, 30.0, available);
        let after = layout.widths(available);
        assert!((after[0] - before[0] - 30.0).abs() < 0.1);
        assert!((after[1] - before[1] + 30.0).abs() < 0.1);
        assert!((after.iter().sum::<f32>() - available).abs() < 0.1);
        for i in 2..BROWSER_COLUMN_COUNT {
            assert!((after[i] - before[i]).abs() < 0.1);
        }

        // 拖到最小宽度时被限制，且不挤占其它列。
        layout.drag_boundary(0, 2000.0, available);
        let clamped = layout.widths(available);
        assert!((clamped[1] - BROWSER_COLUMN_MIN_WIDTHS[1]).abs() < 0.1);
        assert!((clamped.iter().sum::<f32>() - available).abs() < 0.1);

        layout.reset();
        let reset = layout.widths(available);
        for i in 0..BROWSER_COLUMN_COUNT {
            assert!((reset[i] - before[i]).abs() < 0.1);
        }
    }
}
