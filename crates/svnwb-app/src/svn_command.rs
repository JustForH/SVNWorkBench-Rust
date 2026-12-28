//! SVN 命令面板的输入解析。
//!
//! 用户输入的是 svn 子命令及参数（如 `propget svn:ignore .`），解析结果只作为
//! 参数数组交给 svn 进程，不经过 shell，因此 `;`、`|`、`&&` 等只是普通参数，
//! 不会变成任意命令执行。支持单/双引号包裹带空格的参数，反斜杠转义下一个字符。

/// 解析命令面板输入为 svn 参数数组（不含 `svn` 本身）。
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
}
