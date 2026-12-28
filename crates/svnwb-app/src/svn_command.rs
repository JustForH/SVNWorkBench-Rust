//! 终端提示符行编辑与 svn 命令解析。
//!
//! 用户输入的是 svn 子命令及参数（如 `propget svn:ignore .`），解析结果只作为
//! 参数数组交给 svn 进程，不经过 shell，因此 `;`、`|`、`&&` 等只是普通参数，
//! 不会变成任意命令执行。支持单/双引号包裹带空格的参数，反斜杠转义下一个字符。

/// 终端提示符行编辑器：文本 + 光标（字节下标，始终落在字符边界）。
///
/// 只做单行编辑状态机，不依赖 UI，便于单元测试；界面层把键盘/IME 事件
/// 翻译成这里的方法调用，再按 `text` 与 `caret` 绘制提示符行和块光标。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerminalLine {
    text: String,
    caret: usize,
}

impl TerminalLine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// 光标字节下标（0..=text.len()，字符边界）。
    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// 整体替换内容（历史翻阅/收藏填入），光标移到末尾。
    pub fn set(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.caret = self.text.len();
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.caret = 0;
    }

    /// 在光标处插入文本（打字/粘贴/IME 提交）；换行符直接丢弃，保持单行。
    pub fn insert(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        if filtered.is_empty() {
            return;
        }
        self.text.insert_str(self.caret, &filtered);
        self.caret += filtered.len();
    }

    /// Backspace：删光标前一个字符。
    pub fn backspace(&mut self) {
        if let Some(prev) = prev_boundary(&self.text, self.caret) {
            self.text.replace_range(prev..self.caret, "");
            self.caret = prev;
        }
    }

    /// Delete：删光标后一个字符。
    pub fn delete(&mut self) {
        if let Some(next) = next_boundary(&self.text, self.caret) {
            self.text.replace_range(self.caret..next, "");
        }
    }

    pub fn move_left(&mut self) {
        if let Some(prev) = prev_boundary(&self.text, self.caret) {
            self.caret = prev;
        }
    }

    pub fn move_right(&mut self) {
        if let Some(next) = next_boundary(&self.text, self.caret) {
            self.caret = next;
        }
    }

    pub fn move_home(&mut self) {
        self.caret = 0;
    }

    pub fn move_end(&mut self) {
        self.caret = self.text.len();
    }

    /// Ctrl/Option+←：跳到上一个词首。
    pub fn move_word_left(&mut self) {
        let before = &self.text[..self.caret];
        let trimmed = before.trim_end();
        self.caret = trimmed
            .rfind(char::is_whitespace)
            .map(|i| i + trimmed[i..].chars().next().map_or(1, char::len_utf8))
            .unwrap_or(0);
    }

    /// Ctrl/Option+→：跳到下一个词首（无下一词则到末尾）。
    pub fn move_word_right(&mut self) {
        let after = &self.text[self.caret..];
        // 先跳过当前词，再跳过空白，停在下一词首。
        let word = after.find(char::is_whitespace).unwrap_or(after.len());
        let rest = &after[word..];
        let spaces = rest.len() - rest.trim_start().len();
        self.caret += word + spaces;
    }

    /// Ctrl+U：删光标前全部。
    pub fn delete_to_start(&mut self) {
        self.text.replace_range(..self.caret, "");
        self.caret = 0;
    }

    /// 应用补全：光标前内容换成候选的整行前缀，光标移到其末尾。
    pub fn apply_completion(&mut self, applied_prefix: &str) {
        let tail = self.text[self.caret..].to_owned();
        self.text = format!("{applied_prefix}{tail}");
        self.caret = applied_prefix.len();
    }

    /// Ctrl+K：删光标后全部。
    pub fn delete_to_end(&mut self) {
        self.text.truncate(self.caret);
    }
}

fn prev_boundary(text: &str, at: usize) -> Option<usize> {
    text[..at].char_indices().next_back().map(|(i, _)| i)
}

fn next_boundary(text: &str, at: usize) -> Option<usize> {
    text[at..].chars().next().map(|c| at + c.len_utf8())
}

/// 解析终端提示符行输入为 svn 参数数组（不含 `svn` 本身）。
///
/// - 开头误写的 `svn` 前缀自动去掉（`svn status` 与 `status` 等价）；
/// - 引号内的空格保留在同一个参数里，引号本身不保留；
/// - 空输入、只有 `svn`、引号未闭合时返回中文错误提示。
pub fn parse_svn_command(input: &str) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut has_current = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if ch == '\\' && q == '"' {
                    match chars.next() {
                        Some(next) => current.push(next),
                        None => return Err("命令以反斜杠结尾，缺少后续字符".to_owned()),
                    }
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    has_current = true;
                }
                '\\' => {
                    has_current = true;
                    match chars.next() {
                        Some(next) => current.push(next),
                        None => return Err("命令以反斜杠结尾，缺少后续字符".to_owned()),
                    }
                }
                c if c.is_whitespace() => {
                    if has_current {
                        args.push(std::mem::take(&mut current));
                        has_current = false;
                    }
                }
                c => {
                    has_current = true;
                    current.push(c);
                }
            },
        }
    }
    if quote.is_some() {
        return Err("引号未闭合，请补齐后再执行".to_owned());
    }
    if has_current {
        args.push(current);
    }
    // 界面已固定带 svn 前缀，用户再写一遍时去掉，避免变成 `svn svn ...`。
    if args.first().is_some_and(|first| first == "svn") {
        args.remove(0);
    }
    if args.is_empty() {
        return Err("请输入要执行的 svn 子命令（例如 status、propget svn:ignore .）".to_owned());
    }
    Ok(args)
}

/// 补全候选：显示文本 + 应用后光标前的整行文本。
///
/// 统一用「整行前缀替换」表达，避免子命令/历史/路径三种补全的替换范围不一致：
/// 应用时把光标前内容换成 `applied_prefix`，光标后内容原样保留。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionCandidate {
    /// 候选列表里显示的文本（子命令名、选项、历史整条或路径）。
    pub label: String,
    /// 候选类别说明（子命令/选项/历史/路径），列表右侧小字显示。
    pub kind: &'static str,
    /// 应用后光标前的整行文本。
    pub applied_prefix: String,
}

/// svn 子命令名（以 `svn help` 实际列表为准，不含别名）。
pub const SVN_SUBCOMMANDS: &[&str] = &[
    "add",
    "auth",
    "blame",
    "cat",
    "changelist",
    "checkout",
    "cleanup",
    "commit",
    "copy",
    "delete",
    "diff",
    "export",
    "help",
    "import",
    "info",
    "list",
    "lock",
    "log",
    "merge",
    "mergeinfo",
    "mkdir",
    "move",
    "patch",
    "propdel",
    "propedit",
    "propget",
    "proplist",
    "propset",
    "relocate",
    "resolve",
    "resolved",
    "revert",
    "status",
    "switch",
    "unlock",
    "update",
    "upgrade",
];

/// 各子命令常用选项（只维护高频项，不求全；补全不到的选项照常手打）。
fn common_options(subcommand: &str) -> &'static [&'static str] {
    match subcommand {
        "status" => &[
            "-u",
            "-v",
            "-q",
            "--xml",
            "--ignore-externals",
            "--no-ignore",
        ],
        "commit" => &[
            "-m",
            "--message",
            "-F",
            "--file",
            "--depth",
            "--keep-changelists",
        ],
        "log" => &[
            "-l",
            "--limit",
            "-v",
            "--verbose",
            "-r",
            "--revision",
            "-q",
            "--xml",
            "--stop-on-copy",
        ],
        "update" => &[
            "-r",
            "--revision",
            "--depth",
            "--accept",
            "--ignore-externals",
        ],
        "checkout" => &["-r", "--revision", "--depth", "--ignore-externals"],
        "diff" => &["-r", "--revision", "-c", "--change", "--summarize", "--git"],
        "info" => &["-r", "--revision", "--xml", "--show-item"],
        "list" => &[
            "-r",
            "--revision",
            "-v",
            "--verbose",
            "-R",
            "--recursive",
            "--xml",
        ],
        "cat" => &["-r", "--revision"],
        "blame" => &["-r", "--revision", "-v", "--verbose", "--xml"],
        "add" => &["--force", "--parents", "--depth", "--no-ignore"],
        "delete" => &["--force", "--keep-local"],
        "copy" | "move" => &["-m", "--message", "--parents"],
        "merge" => &[
            "-r",
            "--revision",
            "-c",
            "--change",
            "--reintegrate",
            "--accept",
            "--dry-run",
        ],
        "switch" => &[
            "-r",
            "--revision",
            "--depth",
            "--accept",
            "--ignore-externals",
        ],
        "revert" => &["-R", "--recursive", "--depth"],
        "cleanup" => &[
            "--remove-unversioned",
            "--remove-ignored",
            "--vacuum-pristines",
        ],
        "propget" => &["-r", "--revision", "-R", "--recursive", "--strict", "--xml"],
        "proplist" => &[
            "-r",
            "--revision",
            "-R",
            "--recursive",
            "-v",
            "--verbose",
            "--xml",
        ],
        "propset" => &["-F", "--file", "-R", "--recursive", "--force"],
        "propdel" => &["-R", "--recursive", "--strict"],
        "lock" => &["-m", "--message", "--force"],
        "unlock" => &["--force"],
        "resolve" => &["--accept", "-R", "--recursive"],
        "export" => &["-r", "--revision", "--force", "--ignore-externals"],
        "import" => &["-m", "--message", "--depth", "--no-ignore"],
        "mkdir" => &["-m", "--message", "--parents"],
        "relocate" => &[],
        _ => &[],
    }
}

/// 计算提示符行在光标处的补全候选。
///
/// 三层来源：子命令名（第一个词）、当前子命令常用选项（以 `-` 开头时）、
/// 历史整条（与已输入前缀匹配时）与工作副本内路径（参数位置）。
/// `wc` 为当前工作副本目录，路径补全只读该目录一层（参数含 `/` 时读对应子目录一层）。
/// 无候选或光标不在行尾词内时返回空。
pub fn terminal_completions(
    line: &str,
    caret: usize,
    history: &[String],
    wc: Option<&std::path::Path>,
) -> Vec<CompletionCandidate> {
    let caret = caret.min(line.len());
    if !line.is_char_boundary(caret) {
        return Vec::new();
    }
    let before = &line[..caret];
    // 当前词起点：光标前最后一个空白之后（引号内的空格不算，简单扫描跟踪引号）。
    let token_start = current_token_start(before);
    let token = &before[token_start..];
    if token.is_empty() {
        // 还没开始打当前词时不弹候选，避免刚补全完就刷出一列路径。
        return Vec::new();
    }
    let head = before[..token_start].trim_end();
    let mut head_args: Vec<&str> = head.split_whitespace().collect();
    if head_args.first() == Some(&"svn") {
        head_args.remove(0);
    }
    let mut out: Vec<CompletionCandidate> = Vec::new();
    let push = |label: String,
                kind: &'static str,
                applied_prefix: String,
                out: &mut Vec<CompletionCandidate>| {
        if applied_prefix != before && !out.iter().any(|c| c.applied_prefix == applied_prefix) {
            out.push(CompletionCandidate {
                label,
                kind,
                applied_prefix,
            });
        }
    };

    if head_args.is_empty() {
        // 第一个词：补子命令名。
        for sub in SVN_SUBCOMMANDS {
            if sub.starts_with(token) && *sub != token {
                push(
                    sub.to_string(),
                    "子命令",
                    format!("{}{sub} ", &before[..token_start]),
                    &mut out,
                );
            }
        }
    } else if let Some(option_prefix) = token.strip_prefix('-') {
        // 选项位置：补当前子命令常用选项（别名也映射到常用表）。
        let sub = canonical_subcommand(head_args[0]);
        for option in common_options(sub).iter().chain(["-h", "--help"].iter()) {
            if option.starts_with(token) && *option != token {
                push(
                    option.to_string(),
                    "选项",
                    format!("{}{option} ", &before[..token_start]),
                    &mut out,
                );
            }
        }
        let _ = option_prefix;
    } else if let Some(wc) = wc {
        // 参数位置：补工作副本内路径。
        for (label, applied_token) in path_completions(token, wc) {
            push(
                label,
                "路径",
                format!("{}{applied_token}", &before[..token_start]),
                &mut out,
            );
        }
    }

    // 历史整条：已输入内容是某条历史的前缀时作为候选（最新在前）。
    let typed = before.trim_start();
    if !typed.is_empty() {
        for entry in history {
            if entry.starts_with(typed) && entry != typed {
                push(entry.clone(), "历史", entry.clone(), &mut out);
            }
        }
    }
    out.truncate(12);
    out
}

/// 子命令别名归一（st→status 等），用于查常用选项表。
fn canonical_subcommand(name: &str) -> &str {
    match name {
        "st" | "stat" => "status",
        "ci" => "commit",
        "co" => "checkout",
        "up" => "update",
        "di" => "diff",
        "ls" => "list",
        "cp" => "copy",
        "mv" | "rename" | "ren" => "move",
        "del" | "remove" | "rm" => "delete",
        "ann" | "annotate" | "praise" => "blame",
        "cl" => "changelist",
        "sw" => "switch",
        "pg" | "pget" => "propget",
        "pl" | "plist" => "proplist",
        "ps" | "pset" => "propset",
        "pd" | "pdel" => "propdel",
        "pe" | "pedit" => "propedit",
        "h" | "?" => "help",
        other => other,
    }
}

/// 当前词起点：跟踪引号状态扫描，返回最后一个词外空白之后的位置。
fn current_token_start(before: &str) -> usize {
    let mut quote: Option<char> = None;
    let mut start = 0;
    let mut chars = before.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if ch == '\\' && q == '"' {
                    let _ = chars.next();
                }
            }
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                '\\' => {
                    let _ = chars.next();
                }
                c if c.is_whitespace() => start = i + c.len_utf8(),
                _ => {}
            },
        }
    }
    start
}

/// 路径补全：返回 (显示文本, 应用后词文本)。只读一层目录，目录名带 `/`，
/// 含空格的名字自动加双引号。隐藏文件仅在已输入 `.` 开头时出现。
fn path_completions(token: &str, wc: &std::path::Path) -> Vec<(String, String)> {
    // 已带引号的词：按引号内内容补，应用时保持引号包裹。
    let (quoted, inner) = match token.strip_prefix('"').or_else(|| token.strip_prefix('\'')) {
        Some(rest) => (true, rest),
        None => (false, token),
    };
    if inner.contains("://") {
        return Vec::new();
    }
    let (dir_part, name_prefix) = match inner.rfind('/') {
        Some(i) => (&inner[..=i], &inner[i + 1..]),
        None => ("", inner),
    };
    let dir = if dir_part.is_empty() {
        wc.to_path_buf()
    } else {
        wc.join(dir_part)
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut names: Vec<(String, bool)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with(name_prefix) {
                return None;
            }
            if name.starts_with('.') && !name_prefix.starts_with('.') {
                return None;
            }
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            Some((name, is_dir))
        })
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|(name, is_dir)| {
            let mut path = format!("{dir_part}{name}");
            if is_dir {
                path.push('/');
            }
            let applied = if quoted || path.contains(char::is_whitespace) {
                format!("\"{path}\"")
            } else {
                path.clone()
            };
            (path, applied)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_subcommand_and_args() {
        assert_eq!(
            parse_svn_command("propget svn:ignore .").unwrap(),
            ["propget", "svn:ignore", "."]
        );
        assert_eq!(
            parse_svn_command("  status   -u  ").unwrap(),
            ["status", "-u"]
        );
    }

    #[test]
    fn strips_redundant_svn_prefix() {
        assert_eq!(parse_svn_command("svn status").unwrap(), ["status"]);
        assert_eq!(parse_svn_command("svn --version").unwrap(), ["--version"]);
    }

    #[test]
    fn keeps_quoted_spaces_in_one_arg() {
        assert_eq!(
            parse_svn_command("commit -m \"修复 登录 问题\" src").unwrap(),
            ["commit", "-m", "修复 登录 问题", "src"]
        );
        assert_eq!(
            parse_svn_command("propset svn:ignore '*.log' .").unwrap(),
            ["propset", "svn:ignore", "*.log", "."]
        );
        assert_eq!(
            parse_svn_command("add \"a b.txt\"").unwrap(),
            ["add", "a b.txt"]
        );
    }

    #[test]
    fn backslash_escapes_next_char() {
        assert_eq!(
            parse_svn_command(r"add a\ b.txt").unwrap(),
            ["add", "a b.txt"]
        );
        assert_eq!(
            parse_svn_command(r#"commit -m "say \"hi\"""#).unwrap(),
            ["commit", "-m", "say \"hi\""]
        );
    }

    #[test]
    fn shell_operators_stay_plain_args() {
        // 不经过 shell，分号/管道只是传给 svn 的普通参数，不会执行其他命令。
        assert_eq!(
            parse_svn_command("status ; rm -rf /").unwrap(),
            ["status", ";", "rm", "-rf", "/"]
        );
    }

    #[test]
    fn rejects_empty_and_unclosed_quote() {
        assert!(parse_svn_command("").is_err());
        assert!(parse_svn_command("   ").is_err());
        assert!(parse_svn_command("svn").is_err());
        assert!(parse_svn_command("commit -m \"未闭合").is_err());
        assert!(parse_svn_command("add a\\").is_err());
    }

    #[test]
    fn terminal_line_edits_at_caret() {
        let mut line = TerminalLine::new();
        line.insert("propget svn:ignore .");
        assert_eq!(line.text(), "propget svn:ignore .");
        assert_eq!(line.caret(), line.text().len());
        line.move_left();
        line.move_left();
        line.insert("X");
        assert_eq!(line.text(), "propget svn:ignoreX .");
        line.backspace();
        assert_eq!(line.text(), "propget svn:ignore .");
        line.delete();
        assert_eq!(line.text(), "propget svn:ignore.");
        line.move_home();
        line.delete();
        assert_eq!(line.text(), "ropget svn:ignore.");
        line.move_end();
        line.backspace();
        assert_eq!(line.text(), "ropget svn:ignore");
    }

    #[test]
    fn terminal_line_handles_chinese_and_newlines() {
        let mut line = TerminalLine::new();
        line.insert("提交\n说明\r");
        assert_eq!(line.text(), "提交说明");
        line.move_left();
        line.backspace();
        assert_eq!(line.text(), "提交明");
        assert_eq!(line.caret(), "提交".len());
        line.insert("说");
        assert_eq!(line.text(), "提交说明");
    }

    #[test]
    fn terminal_line_word_moves_and_kills() {
        let mut line = TerminalLine::new();
        line.set("commit -m fix src/main.rs");
        line.move_word_left();
        assert_eq!(&line.text()[line.caret()..], "src/main.rs");
        line.move_word_left();
        assert_eq!(&line.text()[line.caret()..], "fix src/main.rs");
        line.move_word_right();
        assert_eq!(&line.text()[line.caret()..], "src/main.rs");
        line.delete_to_start();
        assert_eq!(line.text(), "src/main.rs");
        line.move_home();
        line.move_right();
        line.delete_to_end();
        assert_eq!(line.text(), "s");
        line.clear();
        assert!(line.is_empty());
        assert_eq!(line.caret(), 0);
    }
    #[test]
    fn completes_subcommand_names() {
        let cands = terminal_completions("st", 2, &[], None);
        assert!(
            cands
                .iter()
                .any(|c| c.label == "status" && c.applied_prefix == "status ")
        );
        assert!(cands.iter().all(|c| c.kind == "子命令"));
        // 已写全的子命令本身不再作为候选。
        let cands = terminal_completions("status", 6, &[], None);
        assert!(!cands.iter().any(|c| c.label == "status"));
    }

    #[test]
    fn completes_common_options() {
        let cands = terminal_completions("status -", 8, &[], None);
        assert!(
            cands
                .iter()
                .any(|c| c.label == "-u" && c.applied_prefix == "status -u ")
        );
        assert!(cands.iter().any(|c| c.label == "--xml"));
        // 别名 st 同样能补 status 的选项。
        let cands = terminal_completions("st --x", 6, &[], None);
        assert!(cands.iter().any(|c| c.label == "--xml"));
    }

    #[test]
    fn completes_from_history() {
        let history = vec!["propget svn:ignore .".to_owned(), "status -u".to_owned()];
        let cands = terminal_completions("propget svn:", 12, &history, None);
        assert!(
            cands
                .iter()
                .any(|c| c.kind == "历史" && c.applied_prefix == "propget svn:ignore .")
        );
    }

    #[test]
    fn completes_wc_paths() {
        let dir = std::env::temp_dir().join(format!("svnwb-complete-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "").unwrap();
        std::fs::write(dir.join("notes.txt"), "").unwrap();
        std::fs::write(dir.join("my file.txt"), "").unwrap();

        let cands = terminal_completions("add sr", 6, &[], Some(&dir));
        assert!(
            cands
                .iter()
                .any(|c| c.label == "src/" && c.applied_prefix == "add src/")
        );
        let cands = terminal_completions("add src/ma", 10, &[], Some(&dir));
        assert!(cands.iter().any(|c| c.applied_prefix == "add src/main.rs"));
        // 含空格路径自动加引号。
        let cands = terminal_completions("add my", 6, &[], Some(&dir));
        assert!(
            cands
                .iter()
                .any(|c| c.applied_prefix == "add \"my file.txt\"")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_completion_replaces_prefix_keeps_tail() {
        let mut line = TerminalLine::new();
        line.set("st -u");
        line.move_home();
        line.move_right();
        line.move_right();
        line.apply_completion("status ");
        assert_eq!(line.text(), "status  -u");
        assert_eq!(line.caret(), "status ".len());
    }
}
