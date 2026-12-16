//! 文本编码识别、差异输出解码与大文件展示限制。
//!
//! 规则与原 SVNWorkBench 的 `decode_text` / `decode_diff_output` / `cat_display` 一致：
//! BOM → 无 BOM 的 UTF-16 → 二进制判定 → 严格 UTF-8 → GB18030 → Big5 → Shift-JIS →
//! EUC-KR → Latin-1。差异正文按文件段探测编码，文件头仍按 UTF-8。

use encoding_rs::{BIG5, EUC_KR, GB18030, SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE};

/// 自动识别时依次尝试的编码（Latin-1 兜底）。
pub const CAT_ENCODINGS: [(&str, &str); 6] = [
    ("utf-8", "UTF-8"),
    ("gb18030", "GB18030"),
    ("big5", "Big5"),
    ("shift_jis", "Shift-JIS"),
    ("euc_kr", "EUC-KR"),
    ("latin-1", "Latin-1"),
];

/// 内容窗口“编码”菜单可选的全部编码。
pub const CAT_ENCODING_CHOICES: [(&str, &str); 8] = [
    ("utf-8", "UTF-8"),
    ("gb18030", "GB18030"),
    ("big5", "Big5"),
    ("shift_jis", "Shift-JIS"),
    ("euc_kr", "EUC-KR"),
    ("utf-16-le", "UTF-16 LE"),
    ("utf-16-be", "UTF-16 BE"),
    ("latin-1", "Latin-1"),
];

/// 查看内容与内置差异窗口单次最多显示的行数。
pub const CAT_MAX_LINES: usize = 20_000;

/// 解码后的文本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedText {
    pub text: String,
    /// 编码键（如 `utf-8`、`gb18030`）。
    pub encoding: &'static str,
    /// 界面显示名（如 `UTF-8`、`GB18030`）。
    pub label: &'static str,
    pub binary: bool,
}

/// 差异统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiffStats {
    pub added: usize,
    pub removed: usize,
    pub hunks: usize,
}

/// 编码键 → 界面显示名。
pub fn encoding_label(encoding: &str) -> String {
    for (key, label) in CAT_ENCODING_CHOICES {
        if key == encoding {
            return label.to_owned();
        }
    }
    encoding.to_uppercase()
}

fn decode_utf32(bytes: &[u8], big_endian: bool) -> String {
    let mut out = String::new();
    for index in (0..bytes.len()).step_by(4) {
        let chunk = [
            bytes[index],
            bytes[index + 1],
            bytes[index + 2],
            bytes[index + 3],
        ];
        let code = if big_endian {
            u32::from_be_bytes(chunk)
        } else {
            u32::from_le_bytes(chunk)
        };
        out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
    }
    out
}

fn decode_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn encoding_by_key(encoding: &str) -> Option<&'static encoding_rs::Encoding> {
    match encoding {
        "utf-8" => Some(UTF_8),
        "gb18030" | "gbk" | "gb2312" => Some(GB18030),
        "big5" => Some(BIG5),
        "shift_jis" | "shift-jis" | "sjis" => Some(SHIFT_JIS),
        "euc_kr" | "euc-kr" => Some(EUC_KR),
        "utf-16-le" | "utf-16le" => Some(UTF_16LE),
        "utf-16-be" | "utf-16be" => Some(UTF_16BE),
        _ => None,
    }
}

fn strict_decode(bytes: &[u8], encoding: &str) -> Option<String> {
    match encoding {
        "latin-1" => Some(decode_latin1(bytes)),
        "utf-32-le" => {
            if bytes.len().is_multiple_of(4) {
                Some(decode_utf32(bytes, false))
            } else {
                None
            }
        }
        "utf-32-be" => {
            if bytes.len().is_multiple_of(4) {
                Some(decode_utf32(bytes, true))
            } else {
                None
            }
        }
        _ => encoding_by_key(encoding)
            .and_then(|enc| enc.decode_without_bom_handling_and_without_replacement(bytes))
            .map(|text| text.into_owned()),
    }
}

/// 无 BOM 的 UTF-16：NUL 字节集中在字节序的另一侧。
fn sniff_utf16(raw: &[u8]) -> Option<&'static str> {
    if raw.len() < 4 || !raw.len().is_multiple_of(2) {
        return None;
    }
    let head = &raw[..raw.len().min(4096)];
    let even: Vec<u8> = head.iter().step_by(2).copied().collect();
    let odd: Vec<u8> = head.iter().skip(1).step_by(2).copied().collect();
    if even.is_empty() || odd.is_empty() {
        return None;
    }
    let e = even.iter().filter(|&&b| b == 0).count() * 100 / even.len();
    let o = odd.iter().filter(|&&b| b == 0).count() * 100 / odd.len();
    if e >= 25 && o <= 5 {
        return Some("utf-16-be");
    }
    if o >= 25 && e <= 5 {
        return Some("utf-16-le");
    }
    None
}

fn has_bom(raw: &[u8]) -> bool {
    raw.starts_with(&[0xFF, 0xFE, 0x00, 0x00])
        || raw.starts_with(&[0x00, 0x00, 0xFE, 0xFF])
        || raw.starts_with(&[0xEF, 0xBB, 0xBF])
        || raw.starts_with(&[0xFF, 0xFE])
        || raw.starts_with(&[0xFE, 0xFF])
}

/// 二进制判定：NUL（已识别的 BOM 除外）或控制字符占比 ≥ 10%。
pub fn is_binary_bytes(raw: &[u8]) -> bool {
    if raw.is_empty() {
        return false;
    }
    if has_bom(raw) {
        return false;
    }
    if raw.contains(&0) {
        return true;
    }
    let sample = &raw[..raw.len().min(8192)];
    let ctrl = sample
        .iter()
        .filter(|&&b| b < 9 || (13 < b && b < 32) || b == 127)
        .count();
    ctrl * 10 >= sample.len()
}

/// 原始字节 → 解码文本、编码键、显示名、是否二进制。
pub fn decode_text(raw: &[u8]) -> DecodedText {
    if raw.is_empty() {
        return DecodedText {
            text: String::new(),
            encoding: "utf-8",
            label: "UTF-8",
            binary: false,
        };
    }

    // BOM（顺序很重要：UTF-32 LE 以 FF FE 开头，必须先于 UTF-16 LE 判断）。
    if raw.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
        return DecodedText {
            text: decode_utf32(&raw[4..], false),
            encoding: "utf-32-le",
            label: "UTF-32 LE",
            binary: false,
        };
    }
    if raw.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
        return DecodedText {
            text: decode_utf32(&raw[4..], true),
            encoding: "utf-32-be",
            label: "UTF-32 BE",
            binary: false,
        };
    }
    if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return DecodedText {
            text: String::from_utf8_lossy(&raw[3..]).into_owned(),
            encoding: "utf-8",
            label: "UTF-8",
            binary: false,
        };
    }
    if raw.starts_with(&[0xFF, 0xFE]) {
        return DecodedText {
            text: UTF_16LE
                .decode_without_bom_handling(&raw[2..])
                .0
                .into_owned(),
            encoding: "utf-16-le",
            label: "UTF-16 LE",
            binary: false,
        };
    }
    if raw.starts_with(&[0xFE, 0xFF]) {
        return DecodedText {
            text: UTF_16BE
                .decode_without_bom_handling(&raw[2..])
                .0
                .into_owned(),
            encoding: "utf-16-be",
            label: "UTF-16 BE",
            binary: false,
        };
    }

    if let Some(guess) = sniff_utf16(raw)
        && let Some(text) = strict_decode(raw, guess)
    {
        return DecodedText {
            text,
            encoding: guess,
            label: if guess == "utf-16-le" {
                "UTF-16 LE"
            } else {
                "UTF-16 BE"
            },
            binary: false,
        };
    }

    if is_binary_bytes(raw) {
        return DecodedText {
            text: String::new(),
            encoding: "",
            label: "",
            binary: true,
        };
    }

    for (encoding, label) in CAT_ENCODINGS {
        if let Some(text) = strict_decode(raw, encoding) {
            return DecodedText {
                text,
                encoding,
                label,
                binary: false,
            };
        }
    }
    DecodedText {
        text: String::from_utf8_lossy(raw).into_owned(),
        encoding: "utf-8",
        label: "UTF-8",
        binary: false,
    }
}

/// 按手动指定编码解码（内容查看窗口的编码菜单）；二进制仍不渲染。
pub fn decode_with_encoding(raw: &[u8], encoding: &str) -> DecodedText {
    if raw.is_empty() {
        return DecodedText {
            text: String::new(),
            encoding: "utf-8",
            label: "UTF-8",
            binary: false,
        };
    }
    if is_binary_bytes(raw) {
        return DecodedText {
            text: String::new(),
            encoding: "",
            label: "",
            binary: true,
        };
    }
    let normalized = encoding.to_ascii_lowercase();
    let text = strict_decode(raw, &normalized).unwrap_or_else(|| {
        encoding_by_key(&normalized)
            .map(|enc| enc.decode_without_bom_handling(raw).0.into_owned())
            .unwrap_or_else(|| String::from_utf8_lossy(raw).into_owned())
    });
    let static_key = CAT_ENCODING_CHOICES
        .iter()
        .find(|(key, _)| *key == normalized)
        .map_or("utf-8", |(key, _)| *key);
    let static_label = CAT_ENCODING_CHOICES
        .iter()
        .find(|(key, _)| *key == normalized)
        .map_or("UTF-8", |(_, label)| *label);
    DecodedText {
        text,
        encoding: static_key,
        label: static_label,
        binary: false,
    }
}

fn split_diff_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
        .collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// 单行原始字节 → 文本；UTF-8 优先，失败按候选编码依次尝试（Latin-1 兜底）。
fn decode_diff_line(raw: &[u8]) -> String {
    for (encoding, _) in CAT_ENCODINGS {
        if let Some(text) = strict_decode(raw, encoding) {
            return text;
        }
    }
    String::from_utf8_lossy(raw).into_owned()
}

/// 差异正文原始字节 → 编码键；Latin-1 不参与整段探测。
fn detect_diff_encoding(chunks: &[&[u8]]) -> Option<&'static str> {
    let raw = chunks.join(&b'\n');
    for (encoding, _) in CAT_ENCODINGS {
        if encoding == "latin-1" {
            break;
        }
        if strict_decode(&raw, encoding).is_some() {
            return Some(encoding);
        }
    }
    None
}

fn decode_diff_section(lines: &[&[u8]]) -> Vec<String> {
    let mut body_idx = std::collections::BTreeSet::new();
    let mut in_hunk = false;
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with(b"@@") || line.starts_with(b"##") {
            in_hunk = true;
            continue;
        }
        if line.starts_with(b"Index: ") || line.starts_with(b"Property changes on: ") {
            in_hunk = false;
            continue;
        }
        if in_hunk && matches!(line.first(), Some(b' ' | b'+' | b'-')) {
            body_idx.insert(i);
        }
    }
    let body: Vec<&[u8]> = body_idx
        .iter()
        .filter_map(|&i| lines.get(i).copied())
        .collect();
    let encoding = detect_diff_encoding(&body);

    let mut out = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        if body_idx.contains(&i)
            && let Some(enc) = encoding
            && let Some(text) = strict_decode(line, enc)
        {
            out.push(text);
            continue;
        }
        out.push(decode_diff_line(line));
    }
    out
}

/// `svn diff` 原始输出 → 文本行；hunk 正文按文件实际编码解码，文件头按 UTF-8。
pub fn decode_diff_output(raw: &[u8]) -> Vec<String> {
    if raw.is_empty() {
        return Vec::new();
    }
    if let Ok(text) = std::str::from_utf8(raw) {
        return split_diff_lines(text);
    }

    let mut lines: Vec<&[u8]> = raw.split(|&b| b == b'\n').collect();
    if lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    for line in &mut lines {
        if line.last() == Some(&b'\r') {
            *line = &line[..line.len() - 1];
        }
    }
    let mut sections: Vec<Vec<&[u8]>> = Vec::new();
    let mut current: Vec<&[u8]> = Vec::new();
    for line in lines {
        if line.starts_with(b"Index: ") && !current.is_empty() {
            sections.push(std::mem::take(&mut current));
        }
        current.push(line);
    }
    if !current.is_empty() {
        sections.push(current);
    }

    let mut out = Vec::new();
    for section in &sections {
        out.extend(decode_diff_section(section));
    }
    out
}

/// 差异统计：新增行、删除行、变更块数（排除 `+++`/`---` 文件头）。
pub fn diff_stats(lines: &[String]) -> DiffStats {
    let mut stats = DiffStats::default();
    for line in lines {
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        if line.starts_with('+') {
            stats.added += 1;
        } else if line.starts_with('-') {
            stats.removed += 1;
        } else if line.starts_with("@@") {
            stats.hunks += 1;
        }
    }
    stats
}

/// 截断到内置差异/内容窗口的行数上限，返回（保留的行, 原总行数）。
pub fn truncate_lines(lines: &[String], max: usize) -> (&[String], usize) {
    if lines.len() > max {
        (&lines[..max], lines.len())
    } else {
        (lines, lines.len())
    }
}

/// 查看内容窗口：`svn cat` 原始字节 → （展示文本、编码键、状态说明、是否二进制）。
///
/// 自动识别编码（`encoding = None`）或按手动指定编码解码；二进制只提示不渲染；
/// 超过 [`CAT_MAX_LINES`] 行截断显示。
pub fn cat_display(raw: &[u8], encoding: Option<&str>) -> (String, &'static str, String, bool) {
    if raw.is_empty() {
        return (String::new(), "utf-8", "共 0 行".to_owned(), false);
    }
    let decoded = match encoding {
        Some(enc) => decode_with_encoding(raw, enc),
        None => decode_text(raw),
    };
    if decoded.binary {
        return (
            String::new(),
            "",
            format!("二进制文件（{} 字节），不显示内容", raw.len()),
            true,
        );
    }
    let mut normalized = decoded.text.replace("\r\n", "\n").replace('\r', "\n");
    if normalized.ends_with('\n') {
        normalized.pop();
    }
    let lines: Vec<&str> = if normalized.is_empty() {
        Vec::new()
    } else {
        normalized.split('\n').collect()
    };
    let total = lines.len();
    let shown: String = if total > CAT_MAX_LINES {
        lines[..CAT_MAX_LINES].join("\n")
    } else {
        lines.join("\n")
    };
    let mut note = if total > CAT_MAX_LINES {
        format!("文件较大，仅显示前 {CAT_MAX_LINES} 行（共 {total} 行）")
    } else {
        format!("共 {total} 行")
    };
    if encoding.is_some() || decoded.label != "UTF-8" {
        note.push_str(" · 编码 ");
        note.push_str(decoded.label);
    }
    (shown, decoded.encoding, note, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8_and_strips_utf8_bom() {
        let decoded = decode_text("中文内容\n".as_bytes());
        assert_eq!(decoded.text, "中文内容\n");
        assert_eq!(decoded.encoding, "utf-8");
        assert_eq!(decoded.label, "UTF-8");
        let mut raw = vec![0xEF, 0xBB, 0xBF];
        raw.extend_from_slice("你好".as_bytes());
        let decoded = decode_text(&raw);
        assert_eq!(decoded.text, "你好");
        assert_eq!(decoded.label, "UTF-8");
    }

    #[test]
    fn decodes_gbk_and_gb18030_before_big5() {
        // “中文测试” 的 GBK 字节
        let gbk = [0xD6, 0xD0, 0xCE, 0xC4, 0xB2, 0xE2, 0xCA, 0xD4];
        let decoded = decode_text(&gbk);
        assert_eq!(decoded.text, "中文测试");
        assert_eq!(decoded.encoding, "gb18030");
        assert_eq!(decoded.label, "GB18030");
    }

    #[test]
    fn decodes_utf16_with_and_without_bom() {
        let text = "你好，SVN";
        let mut le = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            le.extend_from_slice(&unit.to_le_bytes());
        }
        let decoded = decode_text(&le);
        assert_eq!(decoded.text, text);
        assert_eq!(decoded.encoding, "utf-16-le");
        assert_eq!(decoded.label, "UTF-16 LE");

        let mut be_no_bom = Vec::new();
        for unit in text.encode_utf16() {
            be_no_bom.extend_from_slice(&unit.to_be_bytes());
        }
        let decoded = decode_text(&be_no_bom);
        assert_eq!(decoded.text, text);
        assert_eq!(decoded.encoding, "utf-16-be");
    }

    #[test]
    fn decodes_utf32_bom_and_latin1_fallback() {
        let mut raw = vec![0xFF, 0xFE, 0x00, 0x00];
        for ch in "A中".chars() {
            raw.extend_from_slice(&(ch as u32).to_le_bytes());
        }
        let decoded = decode_text(&raw);
        assert_eq!(decoded.text, "A中");
        assert_eq!(decoded.label, "UTF-32 LE");

        let latin = [0x63, 0x61, 0x66, 0xE9];
        let decoded = decode_text(&latin);
        assert_eq!(decoded.text, "café");
        assert_eq!(decoded.label, "Latin-1");
    }

    #[test]
    fn binary_detection_and_no_render() {
        assert!(is_binary_bytes(&[0x50, 0x4B, 0x03, 0x04, 0x00, 0x00]));
        // 使用奇数长度，避免 NUL 分布恰好被当作无 BOM 的 UTF-16。
        let decoded = decode_text(b"\x00\x01\x02\x03\x04");
        assert!(decoded.binary);
        assert_eq!(decoded.text, "");
        let (text, _, note, binary) = cat_display(b"\x7fELF\x00\x01\x02", None);
        assert!(binary);
        assert!(text.is_empty());
        assert!(note.contains("二进制文件（7 字节）"));
    }

    #[test]
    fn cat_display_counts_lines_and_notes_encoding() {
        let (text, enc, note, binary) = cat_display("第一行\r\n第二行\r\n".as_bytes(), None);
        assert!(!binary);
        assert_eq!(text, "第一行\n第二行");
        assert_eq!(enc, "utf-8");
        assert_eq!(note, "共 2 行");

        let gbk = [0xD6, 0xD0, 0xCE, 0xC4]; // 中文
        let (text, enc, note, _) = cat_display(&gbk, None);
        assert_eq!(text, "中文");
        assert_eq!(enc, "gb18030");
        assert_eq!(note, "共 1 行 · 编码 GB18030");

        let (text, enc, note, _) = cat_display(&gbk, Some("gb18030"));
        assert_eq!(text, "中文");
        assert_eq!(enc, "gb18030");
        assert!(note.contains("编码 GB18030"));
    }

    #[test]
    fn cat_display_truncates_long_files() {
        let mut raw = Vec::new();
        for i in 0..(CAT_MAX_LINES + 5) {
            raw.extend_from_slice(format!("line {i}\n").as_bytes());
        }
        let (text, _, note, binary) = cat_display(&raw, None);
        assert!(!binary);
        assert_eq!(text.lines().count(), CAT_MAX_LINES);
        assert!(note.contains("仅显示前 20000 行"));
        assert!(note.contains("共 20005 行"));
    }

    #[test]
    fn diff_output_decodes_plain_utf8_and_crlf() {
        let raw = "Index: a.txt\r\n===\r\n--- a.txt\t(revision 1)\r\n+++ a.txt\t(working copy)\r\n@@ -1 +1 @@\r\n-old\r\n+new\r\n";
        let lines = decode_diff_output(raw.as_bytes());
        assert_eq!(lines.len(), 7);
        assert_eq!(lines[0], "Index: a.txt");
        assert_eq!(lines[6], "+new");
        assert_eq!(
            diff_stats(&lines),
            DiffStats {
                added: 1,
                removed: 1,
                hunks: 1
            }
        );
    }

    #[test]
    fn diff_output_decodes_gbk_body_but_keeps_utf8_headers() {
        // 构造：UTF-8 文件头 + GBK 正文（“旧内容” / “新内容”）
        let mut raw = Vec::new();
        raw.extend_from_slice("Index: readme.txt\n===\n--- readme.txt\t(revision 1)\n+++ readme.txt\t(working copy)\n@@ -1 +1 @@\n-".as_bytes());
        raw.extend_from_slice(&[0xBE, 0xC9, 0xC4, 0xDA, 0xC8, 0xDD]); // 旧内容
        raw.extend_from_slice(b"\n+");
        raw.extend_from_slice(&[0xD0, 0xC2, 0xC4, 0xDA, 0xC8, 0xDD]); // 新内容
        raw.push(b'\n');
        let lines = decode_diff_output(&raw);
        assert_eq!(lines[0], "Index: readme.txt");
        assert_eq!(lines[5], "-旧内容");
        assert_eq!(lines[6], "+新内容");
        assert_eq!(
            diff_stats(&lines),
            DiffStats {
                added: 1,
                removed: 1,
                hunks: 1
            }
        );
    }

    #[test]
    fn diff_stats_ignores_file_headers() {
        let lines = vec![
            "--- a".to_owned(),
            "+++ b".to_owned(),
            "@@ -1 +1 @@".to_owned(),
            "-old".to_owned(),
            "+new".to_owned(),
            " context".to_owned(),
        ];
        let stats = diff_stats(&lines);
        assert_eq!(stats.added, 1);
        assert_eq!(stats.removed, 1);
        assert_eq!(stats.hunks, 1);
    }

    #[test]
    fn manual_utf16_encoding_switches_decoding() {
        let mut raw = Vec::new();
        for unit in "视图".encode_utf16() {
            raw.extend_from_slice(&unit.to_le_bytes());
        }
        let decoded = decode_with_encoding(&raw, "utf-16-le");
        assert_eq!(decoded.text, "视图");
        assert_eq!(decoded.label, "UTF-16 LE");
        assert_eq!(encoding_label("shift_jis"), "Shift-JIS");
        assert_eq!(encoding_label("weird"), "WEIRD");
    }
}
