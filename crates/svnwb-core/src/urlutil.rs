//! 排除规则、SVN 地址与最近地址历史工具。

use std::collections::BTreeSet;

/// 最近浏览地址最多保留条数。
pub const RECENT_URL_LIMIT: usize = 10;

/// 规范化单个排除路径：统一斜杠、去掉开头的 `./`、折叠重复斜杠、去首尾斜杠。
pub fn normalize_exclude(path: &str) -> String {
    let mut p = path.trim().replace('\\', "/");
    while let Some(rest) = p.strip_prefix("./") {
        p = rest.to_owned();
    }
    while p.contains("//") {
        p = p.replace("//", "/");
    }
    p.trim_matches('/').to_owned()
}

/// 清洗排除清单：规范化、去空、按出现顺序去重。
pub fn clean_excludes(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for item in items {
        let normalized = normalize_exclude(item);
        if !normalized.is_empty() && seen.insert(normalized.clone()) {
            out.push(normalized);
        }
    }
    out
}

/// 相对路径集合 → 互不包含的最上层集合（浅者优先，同深度按字典序）。
pub fn topmost_paths<I, S>(rels: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let unique: BTreeSet<String> = rels
        .into_iter()
        .map(|r| normalize_exclude(r.as_ref()))
        .filter(|r| !r.is_empty())
        .collect();
    let mut sorted: Vec<String> = unique.into_iter().collect();
    sorted.sort_by(|a, b| {
        (a.matches('/').count(), a.as_str()).cmp(&(b.matches('/').count(), b.as_str()))
    });
    let mut out: Vec<String> = Vec::new();
    for rel in sorted {
        let covered = out
            .iter()
            .any(|kept| rel == *kept || rel.starts_with(&format!("{kept}/")));
        if !covered {
            out.push(rel);
        }
    }
    out
}

/// 某个相对路径是否被排除清单覆盖（含其祖先）。
pub fn is_excluded(rel: &str, excludes: &[String]) -> bool {
    excludes
        .iter()
        .any(|e| rel == e || rel.starts_with(&format!("{e}/")))
}

/// 排除清单里是否有位于 `rel` 之下的条目。
pub fn has_exclude_child(rel: &str, excludes: &[String]) -> bool {
    let prefix = format!("{rel}/");
    excludes.iter().any(|e| e.starts_with(&prefix))
}

/// 勾选状态（相对路径 → 是否下载；根通常为 true）→ 最上层未勾选排除清单。
pub fn checked_to_excludes<'a, I>(checked: I) -> Vec<String>
where
    I: IntoIterator<Item = (&'a str, bool)>,
{
    let unchecked: Vec<String> = checked
        .into_iter()
        .filter(|(rel, on)| !rel.is_empty() && !*on)
        .map(|(rel, _)| rel.to_owned())
        .collect();
    topmost_paths(unchecked)
}

fn is_hex(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

fn hex_value(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => 0,
    }
}

/// SVN 地址里的百分号编码 → 可读 UTF-8 文本；没有百分号编码或解码失败时原样返回。
pub fn decode_svn_url(url: &str) -> String {
    let bytes = url.as_bytes();
    if !bytes
        .windows(3)
        .any(|w| w[0] == b'%' && is_hex(w[1]) && is_hex(w[2]))
    {
        return url.to_owned();
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() && is_hex(bytes[i + 1]) && is_hex(bytes[i + 2]) {
            out.push(hex_value(bytes[i + 1]) * 16 + hex_value(bytes[i + 2]));
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    match String::from_utf8(out) {
        Ok(decoded) if !decoded.is_empty() => decoded,
        _ => url.to_owned(),
    }
}

/// 比较用 URL 归一化：解码百分号编码并去掉尾部斜杠。
pub fn normalize_svn_url(url: &str) -> String {
    decode_svn_url(url.trim_end_matches('/'))
}

/// 在浏览根 `root` 之内返回 `url` 的上一级地址；已位于根或不在根下时返回 `None`。
/// 保持内部 URL 的原始百分号编码，不跨越浏览根。
pub fn parent_url_within(url: &str, root: &str) -> Option<String> {
    let url = url.trim_end_matches('/');
    let root = root.trim_end_matches('/');
    if url.is_empty() || root.is_empty() || url == root {
        return None;
    }
    if url.len() <= root.len()
        || !url.starts_with(root)
        || url.as_bytes().get(root.len()) != Some(&b'/')
    {
        return None;
    }
    let (parent, _) = url.rsplit_once('/')?;
    (parent.len() >= root.len()).then(|| parent.to_owned())
}

/// 整理最近浏览地址：去空、解码百分号、去尾部斜杠、按地址去重、保持顺序、限制条数。
pub fn normalize_recent_urls(values: &[String], limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in values {
        let url = normalize_svn_url(raw);
        if url.is_empty() || !seen.insert(url.clone()) {
            continue;
        }
        out.push(url);
        if limit > 0 && out.len() >= limit {
            break;
        }
    }
    out
}

/// 把一次成功浏览的地址放到最前；重复地址只保留最新一条。
pub fn push_recent_url(values: &[String], url: &str, limit: usize) -> Vec<String> {
    let current = normalize_recent_urls(values, limit);
    let url = normalize_svn_url(url);
    if url.is_empty() {
        return current;
    }
    let mut next = Vec::with_capacity(current.len() + 1);
    next.push(url);
    next.extend(current);
    normalize_recent_urls(&next, limit)
}

fn percent_encode_segment(input: &str) -> String {
    let mut out = String::new();
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 在仓库/目录地址后拼接相对路径（逐段百分号编码，保留 `/`）。
pub fn join_url(url: &str, rel: &str) -> String {
    let base = url.trim_end_matches('/');
    let rel = rel.trim_matches('/');
    if rel.is_empty() {
        return base.to_owned();
    }
    let encoded: Vec<String> = rel
        .split('/')
        .filter(|seg| !seg.is_empty())
        .map(percent_encode_segment)
        .collect();
    format!("{base}/{}", encoded.join("/"))
}

/// 仓库根地址 + `svn log -v` 给出的仓库根相对路径 → 完整节点地址；参数不足返回空串。
pub fn repo_path_to_url(repo_root: &str, repo_path: &str) -> String {
    let root = decode_svn_url(repo_root).trim_end_matches('/').to_owned();
    let path = repo_path.trim().trim_start_matches('/');
    if root.is_empty() || path.is_empty() {
        return String::new();
    }
    format!("{root}/{path}")
}

/// `svn list` 对“仓库集合根”的典型报错文本。
pub fn looks_like_collection_error(text: &str) -> bool {
    let lower = text.to_lowercase();
    text.contains("E175009")
        || text.contains("E130003")
        || text.contains("190001")
        || lower.contains("does not contain the name of a repository")
}

/// 安全文件名（临时文件与导出名）：保留字母数字、中文、`_ . -`，其余折叠为 `_`。
pub fn safe_filename(name: &str) -> String {
    let mut out = String::new();
    let mut last_underscore = false;
    for ch in name.chars() {
        let keep = ch.is_alphanumeric() || matches!(ch, '_' | '.' | '-');
        if keep {
            out.push(ch);
            last_underscore = false;
        } else if !last_underscore {
            out.push('_');
            last_underscore = true;
        }
    }
    let trimmed = out.trim_matches('_').to_owned();
    if trimmed.is_empty() {
        "run".to_owned()
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn normalize_and_clean_excludes() {
        assert_eq!(normalize_exclude(" ./lib//Win/ "), "lib/Win");
        assert_eq!(normalize_exclude("\\a\\b\\"), "a/b");
        assert_eq!(
            clean_excludes(&s(&[" lib/Win ", "lib/Win/", "", "./lib/Win", "lib/Mips"])),
            s(&["lib/Win", "lib/Mips"])
        );
    }

    #[test]
    fn topmost_paths_keeps_shallowest_and_sorts() {
        let out = topmost_paths(["a/b/c", "a/b", "lib/Win", "lib/Win/x64", "docs", "lib/Mips"]);
        // 深度优先，同深度按字典序。
        assert_eq!(out, s(&["docs", "a/b", "lib/Mips", "lib/Win"]));
        assert!(topmost_paths(Vec::<String>::new()).is_empty());
    }

    #[test]
    fn exclude_helpers_match_trees() {
        let excludes = s(&["lib/Mips", "lib/Win", "readme.txt"]);
        assert!(is_excluded("lib/Mips", &excludes));
        assert!(is_excluded("lib/Mips/sub/a.c", &excludes));
        assert!(!is_excluded("lib/Mips2", &excludes));
        assert!(has_exclude_child("lib", &excludes));
        assert!(!has_exclude_child("lib/Mips", &excludes));
    }

    #[test]
    fn checked_to_excludes_drops_covered_children() {
        let checked = [
            ("", true),
            ("lib", true),
            ("lib/Win", false),
            ("lib/Win/x64", false),
            ("docs", false),
            ("src", true),
        ];
        assert_eq!(checked_to_excludes(checked), s(&["docs", "lib/Win"]));
    }

    #[test]
    fn parent_url_stays_within_browser_root() {
        assert_eq!(
            parent_url_within(
                "https://example.com/svn/repo/docs/guide.md",
                "https://example.com/svn/repo"
            )
            .as_deref(),
            Some("https://example.com/svn/repo/docs")
        );
        assert_eq!(
            parent_url_within(
                "https://example.com/svn/repo/%E4%B8%AD%E6%96%87",
                "https://example.com/svn/repo"
            )
            .as_deref(),
            Some("https://example.com/svn/repo")
        );
        assert_eq!(
            parent_url_within(
                "https://example.com/svn/repo",
                "https://example.com/svn/repo"
            ),
            None
        );
        assert_eq!(
            parent_url_within(
                "https://example.com/svn/repo2/docs",
                "https://example.com/svn/repo"
            ),
            None
        );
        assert_eq!(
            parent_url_within(
                "https://example.com/svn/other",
                "https://example.com/svn/repo"
            ),
            None
        );
    }

    #[test]
    fn decode_percent_encoded_urls() {
        assert_eq!(
            decode_svn_url("https://example.com/svn/%E5%9B%BD%E4%BA%A7%E5%8C%96/trunk"),
            "https://example.com/svn/国产化/trunk"
        );
        assert_eq!(
            decode_svn_url("https://example.com/a%20b"),
            "https://example.com/a b"
        );
        assert_eq!(
            decode_svn_url("https://example.com/%E4%B8"),
            "https://example.com/%E4%B8"
        );
        assert_eq!(
            decode_svn_url("https://example.com/plain"),
            "https://example.com/plain"
        );
        assert_eq!(
            normalize_svn_url("https://example.com/svn/%E4%B8%AD/"),
            "https://example.com/svn/中"
        );
    }

    #[test]
    fn recent_urls_dedupe_decode_and_cap() {
        let values = s(&[
            "https://x/svn/a/",
            "https://x/svn/%E4%B8%AD",
            "https://x/svn/a",
            "",
        ]);
        assert_eq!(
            normalize_recent_urls(&values, 10),
            s(&["https://x/svn/a", "https://x/svn/中"])
        );
        let pushed = push_recent_url(&s(&["https://x/a", "https://x/b"]), "https://x/b/", 10);
        assert_eq!(pushed, s(&["https://x/b", "https://x/a"]));
        let mut many = Vec::new();
        for i in 0..15 {
            many.push(format!("https://x/{i}"));
        }
        let capped = push_recent_url(&many, "https://x/new", RECENT_URL_LIMIT);
        assert_eq!(capped.len(), 10);
        assert_eq!(capped[0], "https://x/new");
        assert_eq!(push_recent_url(&many, "", 10)[0], "https://x/0");
    }

    #[test]
    fn join_url_and_repo_path_to_url() {
        assert_eq!(
            join_url("https://x/repo/trunk/", "src/a b.c"),
            "https://x/repo/trunk/src/a%20b.c"
        );
        assert_eq!(join_url("https://x/repo", ""), "https://x/repo");
        assert_eq!(
            repo_path_to_url("https://x/repo/", "/trunk/src/a.c"),
            "https://x/repo/trunk/src/a.c"
        );
        assert_eq!(repo_path_to_url("", "/trunk/a.c"), "");
        assert_eq!(repo_path_to_url("https://x/repo", ""), "");
    }

    #[test]
    fn collection_error_hints() {
        assert!(looks_like_collection_error(
            "svn: E175009: The URI does not contain the name of a repository"
        ));
        assert!(looks_like_collection_error("E130003 blah"));
        assert!(looks_like_collection_error("svn: E170013 ... 190001"));
        assert!(!looks_like_collection_error("svn: E155010 node not found"));
    }

    #[test]
    fn safe_filename_filters_bad_chars() {
        assert_eq!(safe_filename("my project/v1.2"), "my_project_v1.2");
        assert_eq!(safe_filename("中文 目录"), "中文_目录");
        assert_eq!(safe_filename("///"), "run");
        assert_eq!(safe_filename(""), "run");
        assert_eq!(safe_filename("a  b"), "a_b");
    }
}
