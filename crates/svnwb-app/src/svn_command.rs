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
}
