//! `svn --xml` 输出解析、日期/大小/后缀格式化与提交版本号解析。

use std::fmt;

use roxmltree::{Document, Node, ParsingOptions};

use crate::status::{ChangeEntry, ItemStatus, LockInfo};
use crate::urlutil::decode_svn_url;

/// XML 解析失败（仅用于调用方需要报错的 `status` / `list`；`log` / `info` 按原版返回空）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

/// `svn info --xml` 的关键字段。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    pub url: String,
    pub root: String,
    pub revision: String,
    pub kind: String,
}

/// 一次提交里的改动路径（仓库根相对）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogPath {
    pub action: String,
    pub kind: String,
    pub path: String,
}

/// `svn log --xml -v` 的一条提交。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub revision: String,
    pub author: String,
    pub date: String,
    pub message: String,
    pub paths: Vec<LogPath>,
}

/// `svn list --xml` 的条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEntry {
    pub kind: String,
    pub name: String,
    pub revision: String,
    pub author: String,
    pub date: String,
    pub size: String,
}

/// 仓库集合根索引里的一个仓库。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoIndexEntry {
    pub kind: String,
    pub name: String,
    pub url: String,
    pub revision: String,
    pub author: String,
    pub date: String,
    pub size: String,
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

fn child_text(node: Node<'_, '_>, name: &str) -> String {
    child(node, name)
        .and_then(|c| c.text())
        .unwrap_or("")
        .trim()
        .to_owned()
}

/// 解析 `svn status --xml --no-ignore`，并按原版状态分组排序（未版本控制/忽略在最后）。
pub fn parse_status_xml(text: &str) -> Result<Vec<ChangeEntry>, ParseError> {
    let trimmed = text.trim();
    let source = if trimmed.is_empty() {
        "<status/>"
    } else {
        trimmed
    };
    let doc = Document::parse(source)
        .map_err(|_| ParseError("svn status 输出解析失败（可能不是工作副本目录）".to_owned()))?;
    let mut items = Vec::new();
    for entry in doc
        .root()
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "entry")
    {
        let Some(wc) = child(entry, "wc-status") else {
            continue;
        };
        let revision = wc.attribute("revision").unwrap_or("");
        let status = ItemStatus::from_svn(wc.attribute("item").unwrap_or("none"));
        let lock = child(wc, "lock").map(|lock| LockInfo {
            token: child_text(lock, "token"),
            owner: child_text(lock, "owner"),
            comment: child_text(lock, "comment"),
            created: child_text(lock, "created"),
        });
        // 未锁定的 normal/none 条目（例如 svn status -v 的干净文件）不进入改动列表；
        // 干净但已锁定的文件会以 normal + <lock> 出现，需要保留以便展示和解锁。
        if matches!(status, ItemStatus::Normal | ItemStatus::None) && lock.is_none() {
            continue;
        }
        items.push(ChangeEntry {
            path: entry.attribute("path").unwrap_or("").to_owned(),
            status,
            // 未版本控制/忽略条目 svn 给 revision="-1"；界面统一显示为 "-"。
            revision: if revision == "-1" {
                String::new()
            } else {
                revision.to_owned()
            },
            lock,
        });
    }
    items.sort_by(|a, b| {
        (a.status.sort_rank(), a.path.as_str()).cmp(&(b.status.sort_rank(), b.path.as_str()))
    });
    Ok(items)
}

/// 解析 `svn info --xml` 的条目、仓库根、修订与类型。
pub fn parse_info(text: &str) -> Option<Info> {
    let trimmed = text.trim();
    let source = if trimmed.is_empty() {
        "<info/>"
    } else {
        trimmed
    };
    let doc = Document::parse(source).ok()?;
    let entry = doc
        .root_element()
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "entry")?;
    let url = child_text(entry, "url");
    let root = child(entry, "repository").map_or_else(String::new, |repo| child_text(repo, "root"));
    Some(Info {
        url,
        root,
        revision: entry.attribute("revision").unwrap_or("").to_owned(),
        kind: entry.attribute("kind").unwrap_or("").to_owned(),
    })
}

/// `svn info --xml` → 工作副本/目标来源地址（解析不出返回空串）。
pub fn parse_info_url(text: &str) -> String {
    parse_info(text).map(|info| info.url).unwrap_or_default()
}

/// `svn info --xml` → （来源地址、仓库根地址）。
pub fn parse_info_repo(text: &str) -> (String, String) {
    parse_info(text)
        .map(|info| (info.url, info.root))
        .unwrap_or_default()
}

/// `svn log --xml -v` → 提交列表（解析失败返回空列表）。路径按仓库路径排序。
pub fn parse_log_xml(text: &str) -> Vec<LogEntry> {
    let trimmed = text.trim();
    let source = if trimmed.is_empty() {
        "<log/>"
    } else {
        trimmed
    };
    let Ok(doc) = Document::parse(source) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in doc
        .root_element()
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "logentry")
    {
        let mut paths = Vec::new();
        if let Some(paths_node) = child(entry, "paths") {
            for p in paths_node
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "path")
            {
                paths.push(LogPath {
                    action: p.attribute("action").unwrap_or("").to_owned(),
                    kind: p.attribute("kind").unwrap_or("").to_owned(),
                    path: p.text().unwrap_or("").to_owned(),
                });
            }
        }
        paths.sort_by(|a, b| a.path.cmp(&b.path));
        out.push(LogEntry {
            revision: entry.attribute("revision").unwrap_or("").to_owned(),
            author: child_text(entry, "author"),
            date: child_text(entry, "date"),
            message: child_text(entry, "msg"),
            paths,
        });
    }
    out
}

/// `svn list --xml` → 条目列表（目录在前、文件在后，同类按名称升序）。
pub fn parse_list_xml(text: &str) -> Result<Vec<ListEntry>, ParseError> {
    let trimmed = text.trim();
    let source = if trimmed.is_empty() {
        "<lists/>"
    } else {
        trimmed
    };
    let doc = Document::parse(source)
        .map_err(|_| ParseError("svn list 输出解析失败（不是有效的 XML）".to_owned()))?;
    let mut items = Vec::new();
    for entry in doc
        .root()
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "entry")
    {
        let name = child_text(entry, "name");
        let name = name.trim_end_matches('/').to_owned();
        if name.is_empty() {
            continue;
        }
        let kind = entry.attribute("kind").unwrap_or("file").to_owned();
        let mut revision = entry.attribute("revision").unwrap_or("").to_owned();
        let mut author = String::new();
        let mut date = String::new();
        if let Some(commit) = child(entry, "commit") {
            if revision.is_empty() {
                revision = commit.attribute("revision").unwrap_or("").to_owned();
            }
            author = child_text(commit, "author");
            date = fmt_date(&child_text(commit, "date"));
        }
        let size = child_text(entry, "size");
        items.push(ListEntry {
            kind,
            name,
            revision,
            author,
            date,
            size,
        });
    }
    items.sort_by(|a, b| {
        let dir_a = u8::from(a.kind != "dir");
        let dir_b = u8::from(b.kind != "dir");
        (dir_a, a.name.as_str()).cmp(&(dir_b, b.name.as_str()))
    });
    Ok(items)
}

/// 解析 mod_dav_svn 的仓库集合根索引 `<svn><index>`。
///
/// 不是集合根（具体仓库页面、HTML、坏 XML）或 `index` 带 `base` 属性时返回 `None`。
pub fn parse_repo_index(data: &[u8], base_url: &str) -> Option<Vec<RepoIndexEntry>> {
    if base_url.is_empty() {
        return None;
    }
    let text = std::str::from_utf8(data)
        .ok()?
        .trim_start_matches('\u{FEFF}');
    // mod_dav_svn 的索引页自带 `<!DOCTYPE svn [...]>` 内部子集（VisualSVN 等也一样），
    // roxmltree 默认拒绝 DTD，这里显式放开。
    let doc = Document::parse_with_options(
        text,
        ParsingOptions {
            allow_dtd: true,
            ..ParsingOptions::default()
        },
    )
    .ok()?;
    let root = doc.root().children().find(|n| n.is_element())?;
    if root.tag_name().name() != "svn" {
        return None;
    }
    let index = child(root, "index")?;
    if index
        .attribute("base")
        .is_some_and(|base| !base.trim().is_empty())
    {
        return None;
    }
    let base = format!("{}/", base_url.trim_end_matches('/'));
    let base_parsed = url::Url::parse(&base).ok()?;
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for dir in index
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "dir")
    {
        let name = dir.attribute("name").unwrap_or("").trim();
        let href = dir.attribute("href").unwrap_or("").trim();
        if name.is_empty() || href.is_empty() {
            continue;
        }
        let Ok(joined) = base_parsed.join(href) else {
            continue;
        };
        let url = joined.as_str().trim_end_matches('/').to_owned();
        if url.is_empty() || !seen.insert(url.clone()) {
            continue;
        }
        out.push(RepoIndexEntry {
            kind: "dir".to_owned(),
            name: name.to_owned(),
            url,
            revision: String::new(),
            author: String::new(),
            date: String::new(),
            size: String::new(),
        });
    }
    Some(out)
}

/// SVN ISO 时间 → “YYYY-MM-DD HH:MM”；无法识别时退回 `YYYY-MM-DD HH:MM` 截断或原文。
pub fn fmt_date(value: &str) -> String {
    let s = value.trim();
    if s.is_empty() {
        return String::new();
    }
    let bytes = s.as_bytes();
    let iso_ok = bytes.len() >= 19
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && (bytes[10] == b'T' || bytes[10] == b' ')
        && bytes[13] == b':'
        && bytes[16] == b':'
        && [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18]
            .iter()
            .all(|&i| bytes[i].is_ascii_digit());
    if iso_ok {
        let num = |range: std::ops::Range<usize>| s[range].parse::<u32>().unwrap_or(0);
        let (month, day, hour, minute, second) =
            (num(5..7), num(8..10), num(11..13), num(14..16), num(17..19));
        if (1..=12).contains(&month)
            && (1..=31).contains(&day)
            && hour < 24
            && minute < 60
            && second <= 60
        {
            return s[..16].replace('T', " ");
        }
    }
    if s.chars().count() >= 16 {
        s.chars().take(16).collect::<String>().replace('T', " ")
    } else {
        s.to_owned()
    }
}

/// 字节数文本 → 人类可读大小（1024 进制，保留 1 位小数）；空/非法/负数返回空串。
pub fn fmt_size(value: Option<&str>) -> String {
    let Some(raw) = value else {
        return String::new();
    };
    let raw = raw.trim();
    if raw.is_empty() {
        return String::new();
    }
    let Ok(bytes) = raw.parse::<i64>() else {
        return String::new();
    };
    if bytes < 0 {
        return String::new();
    }
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64;
    for unit in ["KB", "MB", "GB", "TB"] {
        v /= 1024.0;
        if v < 1024.0 || unit == "TB" {
            return format!("{v:.1} {unit}");
        }
    }
    String::new()
}

/// 文件名后缀（不含点）；目录、无后缀、`.bashrc` 这类隐藏文件返回空串。
pub fn file_suffix(name: &str) -> String {
    let normalized = name.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("");
    if !base.contains('.') || base.ends_with('.') {
        return String::new();
    }
    if base.starts_with('.') && base.matches('.').count() == 1 {
        return String::new();
    }
    base.rsplit('.').next().unwrap_or("").to_owned()
}

/// 从 `svn commit` 输出里提取新版本号：同时匹配英文与中文语言环境。
pub fn find_commit_revision(lines: &[String]) -> Option<String> {
    for line in lines {
        if let Some(pos) = line.find("Committed revision ") {
            let rest = &line[pos + "Committed revision ".len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if !digits.is_empty() {
                return Some(digits);
            }
        }
        if let Some(pos) = line.find("提交后的版本为") {
            let rest = line[pos + "提交后的版本为".len()..].trim_start();
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if !digits.is_empty() {
                return Some(digits);
            }
        }
    }
    None
}

/// 去掉工作副本本地路径前缀、转成相对路径文本（供 `parse_status_have` 等使用）。
pub fn relative_wc_path(base: &std::path::Path, entry_path: &std::path::Path) -> Option<String> {
    let rel = entry_path.strip_prefix(base).ok()?;
    if rel.as_os_str().is_empty() {
        return Some(String::new());
    }
    let mut out = String::new();
    for (i, comp) in rel.components().enumerate() {
        if i > 0 {
            out.push('/');
        }
        out.push_str(&comp.as_os_str().to_string_lossy());
    }
    Some(out)
}

/// 解析 `svn status -v --xml`：返回已下载条目相对 `dst` 的路径集合；XML 非法返回 `None`。
pub fn parse_status_have(
    text: &str,
    dst: &std::path::Path,
) -> Option<std::collections::BTreeSet<String>> {
    let trimmed = text.trim();
    let source = if trimmed.is_empty() {
        "<status/>"
    } else {
        trimmed
    };
    let doc = Document::parse(source).ok()?;
    let base = std::fs::canonicalize(dst).unwrap_or_else(|_| dst.to_path_buf());
    let mut have = std::collections::BTreeSet::new();
    for entry in doc
        .root()
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "entry")
    {
        let raw = entry.attribute("path").unwrap_or("");
        if raw.is_empty() {
            continue;
        }
        let path = std::path::Path::new(raw);
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            base.join(path)
        };
        let abs = std::fs::canonicalize(&joined).unwrap_or(joined);
        if let Some(rel) = relative_wc_path(&base, &abs) {
            have.insert(rel);
        }
    }
    Some(have)
}

/// 解析 URL 百分号编码后的可读地址（依赖 `decode_svn_url`，保持 re-export 方便调用）。
pub fn readable_url(url: &str) -> String {
    decode_svn_url(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<status>
  <target path=".">
    <entry path="notes.txt">
      <wc-status item="unversioned" props="none" revision="-1"></wc-status>
    </entry>
    <entry path="src/a.c">
      <wc-status item="modified" props="none" revision="12"></wc-status>
    </entry>
    <entry path="lib/libfoo.so">
      <wc-status item="ignored" props="none" revision="-1"></wc-status>
    </entry>
    <entry path="src/conflict.c">
      <wc-status item="conflicted" props="none" revision="12"></wc-status>
    </entry>
    <entry path="src/new.c">
      <wc-status item="added" props="none" revision="-1"></wc-status>
    </entry>
    <entry path="src/gone.c">
      <wc-status item="missing" props="none" revision="12"></wc-status>
    </entry>
  </target>
</status>"#;

    #[test]
    fn parses_status_xml_and_sorts_unversioned_ignored_last() {
        let items = parse_status_xml(STATUS_XML).unwrap();
        let paths: Vec<(&str, ItemStatus, &str)> = items
            .iter()
            .map(|i| (i.path.as_str(), i.status, i.revision.as_str()))
            .collect();
        assert_eq!(
            paths,
            vec![
                ("src/conflict.c", ItemStatus::Conflicted, "12"),
                ("src/gone.c", ItemStatus::Missing, "12"),
                ("src/a.c", ItemStatus::Modified, "12"),
                ("src/new.c", ItemStatus::Added, ""),
                ("lib/libfoo.so", ItemStatus::Ignored, ""),
                ("notes.txt", ItemStatus::Unversioned, ""),
            ]
        );
    }

    #[test]
    fn empty_status_is_ok_but_malformed_is_error() {
        assert!(parse_status_xml("").unwrap().is_empty());
        let err = parse_status_xml("<status><entry>").unwrap_err();
        assert!(err.0.contains("svn status 输出解析失败"));
    }

    #[test]
    fn status_xml_parses_locks_and_keeps_locked_clean_entries() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<status>
  <target path=".">
    <entry path="/repo/a.txt">
      <wc-status item="modified" props="none" revision="7">
        <lock>
          <token>opaquelocktoken:aaa</token>
          <owner> alice </owner>
          <comment>正在重构</comment>
          <created>2026-12-28T01:02:03Z</created>
        </lock>
      </wc-status>
    </entry>
    <entry path="/repo/clean-locked.txt">
      <wc-status item="normal" props="none" revision="7">
        <lock>
          <token>opaquelocktoken:bbb</token>
          <owner>bob</owner>
          <comment></comment>
          <created>2026-12-28T01:02:03Z</created>
        </lock>
      </wc-status>
    </entry>
    <entry path="/repo/clean.txt">
      <wc-status item="normal" props="none" revision="7"></wc-status>
    </entry>
  </target>
</status>"#;
        let items = parse_status_xml(xml).unwrap();
        let paths: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(paths, vec!["/repo/a.txt", "/repo/clean-locked.txt"]);
        let a = &items[0];
        assert_eq!(a.status, ItemStatus::Modified);
        let a_lock = a.lock.as_ref().expect("a.txt 应带锁信息");
        assert_eq!(a_lock.token, "opaquelocktoken:aaa");
        assert_eq!(a_lock.owner, "alice");
        assert_eq!(a_lock.comment, "正在重构");
        assert_eq!(a_lock.created, "2026-12-28T01:02:03Z");

        let clean = &items[1];
        assert_eq!(clean.status, ItemStatus::Normal);
        assert_eq!(clean.revision, "7");
        assert!(clean.is_locked());
        assert_eq!(clean.lock.as_ref().unwrap().owner, "bob");
        assert!(clean.lock.as_ref().unwrap().comment.is_empty());
    }

    #[test]
    fn info_parsing_handles_urls_and_broken_xml() {
        let xml = r#"<?xml version="1.0"?>
<info>
  <entry kind="dir" path="." revision="128">
    <url>https://example.com/svn/%E4%B8%AD/trunk</url>
    <repository>
      <root>https://example.com/svn/%E4%B8%AD</root>
      <uuid>u</uuid>
    </repository>
  </entry>
</info>"#;
        let info = parse_info(xml).unwrap();
        assert_eq!(info.url, "https://example.com/svn/%E4%B8%AD/trunk");
        assert_eq!(info.root, "https://example.com/svn/%E4%B8%AD");
        assert_eq!(info.revision, "128");
        assert_eq!(info.kind, "dir");
        assert_eq!(
            parse_info_url(xml),
            "https://example.com/svn/%E4%B8%AD/trunk"
        );
        assert_eq!(
            parse_info_repo(xml),
            (
                "https://example.com/svn/%E4%B8%AD/trunk".to_owned(),
                "https://example.com/svn/%E4%B8%AD".to_owned()
            )
        );
        assert_eq!(parse_info_url("not xml"), "");
        assert_eq!(parse_info_repo(""), (String::new(), String::new()));
    }

    #[test]
    fn log_parsing_includes_paths_sorted_and_trimmed_fields() {
        let xml = r#"<?xml version="1.0"?>
<log>
  <logentry revision="130">
    <author> alice </author>
    <date>2026-12-16T08:09:10.123456Z</date>
    <paths>
      <path kind="file" action="M">/trunk/src/z.c</path>
      <path kind="file" action="A">/trunk/src/a.c</path>
      <path kind="dir" action="D">/trunk/old</path>
    </paths>
    <msg>  修复问题
第二行  </msg>
  </logentry>
  <logentry revision="129">
    <author>bob</author>
    <date>2026-12-15T01:02:03.000000Z</date>
    <msg>init</msg>
  </logentry>
</log>"#;
        let entries = parse_log_xml(xml);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].revision, "130");
        assert_eq!(entries[0].author, "alice");
        assert_eq!(entries[0].message, "修复问题\n第二行");
        let paths: Vec<&str> = entries[0].paths.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["/trunk/old", "/trunk/src/a.c", "/trunk/src/z.c"]
        );
        assert_eq!(entries[0].paths[1].action, "A");
        assert!(entries[1].paths.is_empty());
        assert!(parse_log_xml("<log><broken").is_empty());
        assert!(parse_log_xml("").is_empty());
    }

    #[test]
    fn date_formatting_matches_original() {
        assert_eq!(fmt_date("2026-12-16T08:09:10.123456Z"), "2026-12-16 08:09");
        assert_eq!(fmt_date("2026-12-16 08:09:10"), "2026-12-16 08:09");
        assert_eq!(fmt_date(""), "");
        assert_eq!(fmt_date("2026-12-16T08"), "2026-12-16T08");
        assert_eq!(fmt_date("not-a-date"), "not-a-date");
    }

    #[test]
    fn list_parsing_sorts_dirs_then_files_and_formats_meta() {
        let xml = r#"<?xml version="1.0"?>
<lists>
  <list path="https://x/repo/trunk">
    <entry kind="file">
      <name>src/</name>
      <size>0</size>
      <commit revision="7"><author>bob</author><date>2026-12-01T10:20:30.000000Z</date></commit>
    </entry>
    <entry kind="file">
      <name>a b.txt</name>
      <size>2048</size>
      <commit revision="8"><author>alice</author><date>2026-12-02T11:22:33.000000Z</date></commit>
    </entry>
    <entry kind="dir">
      <name>docs</name>
      <commit revision="9"><author>carol</author><date>2026-12-03T12:00:00.000000Z</date></commit>
    </entry>
    <entry kind="dir">
      <name>src</name>
      <commit revision="10"><author>dave</author><date>2026-12-04T13:00:00.000000Z</date></commit>
    </entry>
  </list>
</lists>"#;
        let items = parse_list_xml(xml).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["docs", "src", "a b.txt", "src/".trim_end_matches('/')]
        );
        let docs = &items[0];
        assert_eq!(docs.kind, "dir");
        assert_eq!(docs.revision, "9");
        assert_eq!(docs.author, "carol");
        assert_eq!(docs.date, "2026-12-03 12:00");
        assert_eq!(docs.size, "");
        let file = &items[2];
        assert_eq!(file.size, "2048");
        assert_eq!(file.date, "2026-12-02 11:22");
        assert!(parse_list_xml("<lists>").is_err());
        assert!(parse_list_xml("").unwrap().is_empty());
    }

    #[test]
    fn fmt_size_and_suffix() {
        assert_eq!(fmt_size(None), "");
        assert_eq!(fmt_size(Some("")), "");
        assert_eq!(fmt_size(Some("abc")), "");
        assert_eq!(fmt_size(Some("-1")), "");
        assert_eq!(fmt_size(Some("0")), "0 B");
        assert_eq!(fmt_size(Some("1023")), "1023 B");
        assert_eq!(fmt_size(Some("1024")), "1.0 KB");
        assert_eq!(fmt_size(Some("1536")), "1.5 KB");
        assert_eq!(fmt_size(Some("1048576")), "1.0 MB");
        assert_eq!(fmt_size(Some("1099511627776")), "1.0 TB");

        assert_eq!(file_suffix("a/b/readme.MD"), "MD");
        assert_eq!(file_suffix("archive.tar.gz"), "gz");
        assert_eq!(file_suffix("dir/"), "");
        assert_eq!(file_suffix(".bashrc"), "");
        assert_eq!(file_suffix("noext"), "");
        assert_eq!(file_suffix("trailing."), "");
    }

    #[test]
    fn repo_index_parsing_rules() {
        let xml = br#"<?xml version="1.0"?>
<svn>
  <index>
    <dir name="repo-a" href="repo-a/"/>
    <dir name="repo b" href="repo%20b/"/>
    <dir name="repo-a-dup" href="repo-a"/>
    <file name="ignored" href="ignored"/>
    <dir name="" href="empty"/>
  </index>
</svn>"#;
        let entries = parse_repo_index(xml, "https://example.com/svn").unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["repo-a", "repo b"]);
        assert_eq!(entries[0].url, "https://example.com/svn/repo-a");
        assert_eq!(entries[1].url, "https://example.com/svn/repo%20b");
        assert_eq!(entries[0].kind, "dir");

        // index 带 base 属性 = 具体仓库页面，不是集合根
        let concrete = br#"<svn><index base="https://example.com/svn/repo"><dir name="a" href="a/"/></index></svn>"#;
        assert!(parse_repo_index(concrete, "https://example.com/svn").is_none());
        assert!(parse_repo_index(b"<html></html>", "https://example.com/svn").is_none());
        assert!(parse_repo_index(b"<svn><index>", "https://example.com/svn").is_none());
        assert!(parse_repo_index(xml, "").is_none());
    }

    #[test]
    fn repo_index_accepts_mod_dav_svn_doctype() {
        // 真实 mod_dav_svn / VisualSVN 集合根索引带 DOCTYPE 内部子集与样式表 PI。
        let xml = br#"<?xml version="1.0"?>
<?xml-stylesheet type="text/xsl" href="/svnindex.xsl"?>
<!DOCTYPE svn [
  <!ELEMENT svn   (index)>
  <!ATTLIST svn   version CDATA #REQUIRED
                  href    CDATA #REQUIRED>
  <!ELEMENT index (updir?, (file | dir)*)>
  <!ATTLIST index name    CDATA #IMPLIED
                  path    CDATA #IMPLIED
                  rev     CDATA #IMPLIED
                  base    CDATA #IMPLIED>
  <!ELEMENT updir EMPTY>
  <!ATTLIST updir href    CDATA #REQUIRED>
  <!ELEMENT file  EMPTY>
  <!ATTLIST file  name    CDATA #REQUIRED
                  href    CDATA #REQUIRED>
  <!ELEMENT dir   EMPTY>
  <!ATTLIST dir   name    CDATA #REQUIRED
                  href    CDATA #REQUIRED>
]>
<svn version="1.8.8 (r1568071)" href="http://subversion.apache.org/">
  <index rev="0" path="Collection of Repositories">
    <dir name="DesignChange" href="DesignChange/" />
    <dir name="ProjectShare" href="ProjectShare/" />
  </index>
</svn>"#;
        let entries = parse_repo_index(xml, "https://192.168.30.21/svn").unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["DesignChange", "ProjectShare"]);
        assert_eq!(entries[1].url, "https://192.168.30.21/svn/ProjectShare");
    }

    #[test]
    fn commit_revision_parses_english_and_chinese() {
        let en = vec![
            "Sending src/a.c".to_owned(),
            "Committed revision 42.".to_owned(),
        ];
        assert_eq!(find_commit_revision(&en).as_deref(), Some("42"));
        let zh = vec![
            "正在发送 src/a.c".to_owned(),
            "提交后的版本为 43。".to_owned(),
        ];
        assert_eq!(find_commit_revision(&zh).as_deref(), Some("43"));
        let none = vec!["Nothing to commit".to_owned()];
        assert_eq!(find_commit_revision(&none), None);
    }

    #[test]
    fn status_have_returns_relative_paths() {
        let dir = std::env::temp_dir().join(format!("svnwb-have-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let xml = format!(
            r#"<status><target path=".">
            <entry path="{}"><wc-status item="normal" revision="1"/></entry>
            <entry path="{}"><wc-status item="normal" revision="1"/></entry>
            </target></status>"#,
            dir.display(),
            dir.join("sub").display()
        );
        let have = parse_status_have(&xml, &dir).unwrap();
        assert!(have.contains(""));
        assert!(have.contains("sub"));
        assert!(!have.contains("sub/deep"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
