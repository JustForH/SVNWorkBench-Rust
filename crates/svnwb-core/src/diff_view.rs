//! 统一差异文本的结构化双栏模型。
//!
//! 解析 `svn diff --internal-diff`（以及合成的新增文件差异）输出，生成左右对齐的
//! 行、行号、行内差异字节范围与修改点（连续变化块）索引，供只读双栏差异窗口使用。

use std::ops::Range;

/// 行内比较允许的单行最大字符数；超过时不做行内高亮，退回整行着色。
pub const INLINE_MAX_LINE_CHARS: usize = 1024;

/// 单行行内词级 LCS 的规模上限（旧/新待比较词数乘积）。
pub const INLINE_LCS_MAX_CELLS: usize = 16_384;

/// 单个差异文档行内比较累计可用的 LCS 单元上限；超出后其余修改行退回整行着色。
pub const INLINE_TOTAL_LCS_BUDGET: usize = 2_000_000;

/// 差异行的展示类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffRowKind {
    /// 文件头/元信息（`Index:`、`---`、`+++` 等）。
    FileHeader,
    /// 变更块头（`@@ ... @@`）。
    HunkHeader,
    /// 未变化上下文行。
    Context,
    /// 仅左侧存在的删除行。
    Deleted,
    /// 仅右侧存在的新增行。
    Added,
    /// 左右配对、带行内差异的修改行。
    Modified,
    /// 全宽提示/元信息（二进制提示、属性变更、无换行标记等）。
    Note,
}

/// 双栏中的单个单元格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffCell {
    /// 所在侧的行号（新增/删除缺失侧为 `None`）。
    pub line_no: Option<usize>,
    /// 不含差异前缀的源文本。
    pub text: String,
    /// 行内发生变化的字节范围（左对比右时，两侧各自的差异段）。
    pub inline: Vec<Range<usize>>,
}

impl DiffCell {
    fn new(line_no: usize, text: String, inline: Vec<Range<usize>>) -> Self {
        Self {
            line_no: Some(line_no),
            text,
            inline,
        }
    }

    fn plain(line_no: usize, text: String) -> Self {
        Self {
            line_no: Some(line_no),
            text,
            inline: Vec::new(),
        }
    }
}

/// 双栏差异中的一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRow {
    pub kind: DiffRowKind,
    /// 左栏单元格（纯新增/全宽提示行为 `None`）。
    pub left: Option<DiffCell>,
    /// 右栏单元格（纯删除/全宽提示行为 `None`）。
    pub right: Option<DiffCell>,
    /// 全宽元信息/提示文本（仅文件头、hunk 头、提示行有值）。
    pub note: Option<String>,
    /// 所属修改点下标；同一段连续变化共享下标，上下文/元信息行为 `None`。
    pub change: Option<usize>,
}

impl DiffRow {
    fn full(kind: DiffRowKind, text: String) -> Self {
        Self {
            kind,
            left: None,
            right: None,
            note: Some(text),
            change: None,
        }
    }

    /// 全宽行（文件头 / hunk 头 / 提示行）的文本。
    pub fn full_text(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// 是否为横跨左右两栏的全宽行。
    pub fn is_full_width(&self) -> bool {
        self.left.is_none() && self.right.is_none() && self.note.is_some()
    }
}

/// 结构化差异文档。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffDocument {
    pub rows: Vec<DiffRow>,
    /// 修改点下标 → 该修改点第一行的行下标。
    pub change_rows: Vec<usize>,
}

impl DiffDocument {
    /// 解析统一 diff 文本行。
    pub fn parse(lines: &[String]) -> Self {
        Self::parse_with_budget(lines, INLINE_TOTAL_LCS_BUDGET)
    }

    fn parse_with_budget(lines: &[String], mut inline_budget: usize) -> Self {
        let mut doc = Self::default();
        let multi_file = lines
            .iter()
            .filter(|line| line.starts_with("Index: "))
            .count()
            > 1;
        let mut index = 0;
        while let Some(line) = lines.get(index) {
            if let Some(header) = parse_hunk_header(line) {
                index += 1;
                parse_hunk_body(lines, &mut index, header, &mut doc, &mut inline_budget);
                continue;
            }
            if let Some(path) = line.strip_prefix("Index: ") {
                // 多文件差异（如整版本对比）保留文件名作为分隔，避免不同文件内容混在一起；
                // 单文件差异的文件名已在标题中，不再显示文件头信息。
                if multi_file && !path.trim().is_empty() {
                    doc.rows
                        .push(DiffRow::full(DiffRowKind::Note, path.trim().to_owned()));
                }
                index += 1;
                continue;
            }
            if is_file_header(line) {
                // 文件头（`===`/`---`/`+++` 等）与 hunk 头不进入双栏正文，
                // 版本信息由列标题展示，hunk 头在全量内容下没有额外意义。
                index += 1;
                continue;
            }
            doc.rows
                .push(DiffRow::full(DiffRowKind::Note, line.clone()));
            index += 1;
        }
        doc
    }

    /// 修改点数量。
    pub fn change_count(&self) -> usize {
        self.change_rows.len()
    }

    /// 第 `index` 个修改点的首行行下标。
    pub fn change_row(&self, index: usize) -> Option<usize> {
        self.change_rows.get(index).copied()
    }

    /// 初始选中的修改点（有修改点时总是第一个，无修改点时为 `None`）。
    pub fn initial_change(&self) -> Option<usize> {
        (!self.change_rows.is_empty()).then_some(0)
    }

    /// 从 `current` 前进/后退一个修改点；到达首尾时返回 `None`，不循环。
    pub fn step_change(&self, current: Option<usize>, forward: bool) -> Option<usize> {
        let count = self.change_rows.len();
        if count == 0 {
            return None;
        }
        match current {
            Some(index) if index < count => {
                if forward {
                    (index + 1 < count).then_some(index + 1)
                } else {
                    index.checked_sub(1)
                }
            }
            Some(_) => None,
            None => forward.then_some(0),
        }
    }
}

struct HunkHeader {
    old_start: usize,
    old_count: usize,
    new_start: usize,
    new_count: usize,
}

struct BodyLine {
    line_no: usize,
    text: String,
}

fn parse_hunk_header(line: &str) -> Option<HunkHeader> {
    let rest = line.strip_prefix("@@")?;
    let end = rest.find("@@")?;
    let mut parts = rest[..end].split_whitespace();
    let old = parts.next()?.strip_prefix('-')?;
    let new = parts.next()?.strip_prefix('+')?;
    let (old_start, old_count) = parse_range(old)?;
    let (new_start, new_count) = parse_range(new)?;
    Some(HunkHeader {
        old_start,
        old_count,
        new_start,
        new_count,
    })
}

fn parse_range(text: &str) -> Option<(usize, usize)> {
    if let Some((start, count)) = text.split_once(',') {
        Some((start.parse().ok()?, count.parse().ok()?))
    } else {
        Some((text.parse().ok()?, 1))
    }
}

fn parse_hunk_body(
    lines: &[String],
    index: &mut usize,
    header: HunkHeader,
    doc: &mut DiffDocument,
    inline_budget: &mut usize,
) {
    let mut old_remaining = header.old_count;
    let mut new_remaining = header.new_count;
    let mut old_line = header.old_start;
    let mut new_line = header.new_start;
    let mut deleted: Vec<BodyLine> = Vec::new();
    let mut added: Vec<BodyLine> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    while old_remaining > 0 || new_remaining > 0 {
        let Some(line) = lines.get(*index) else {
            break;
        };
        if line.starts_with('\\') {
            notes.push(line.clone());
            *index += 1;
            continue;
        }
        let Some(prefix) = line.chars().next() else {
            break;
        };
        match prefix {
            ' ' => {
                if old_remaining == 0 || new_remaining == 0 {
                    break;
                }
                flush_change(doc, &mut deleted, &mut added, &mut notes, inline_budget);
                let text = line[1..].to_owned();
                doc.rows.push(DiffRow {
                    kind: DiffRowKind::Context,
                    left: Some(DiffCell::plain(old_line, text.clone())),
                    right: Some(DiffCell::plain(new_line, text)),
                    note: None,
                    change: None,
                });
                old_line += 1;
                new_line += 1;
                old_remaining -= 1;
                new_remaining -= 1;
                *index += 1;
            }
            '-' => {
                if old_remaining == 0 {
                    break;
                }
                deleted.push(BodyLine {
                    line_no: old_line,
                    text: line[1..].to_owned(),
                });
                old_line += 1;
                old_remaining -= 1;
                *index += 1;
            }
            '+' => {
                if new_remaining == 0 {
                    break;
                }
                added.push(BodyLine {
                    line_no: new_line,
                    text: line[1..].to_owned(),
                });
                new_line += 1;
                new_remaining -= 1;
                *index += 1;
            }
            _ => break,
        }
    }
    flush_change(doc, &mut deleted, &mut added, &mut notes, inline_budget);
}

fn flush_change(
    doc: &mut DiffDocument,
    deleted: &mut Vec<BodyLine>,
    added: &mut Vec<BodyLine>,
    notes: &mut Vec<String>,
    inline_budget: &mut usize,
) {
    if !deleted.is_empty() || !added.is_empty() {
        let change_index = doc.change_rows.len();
        let first_row = doc.rows.len();
        let paired = deleted.len().max(added.len());
        for index in 0..paired {
            match (deleted.get(index), added.get(index)) {
                (Some(left), Some(right)) => {
                    let (left_inline, right_inline) =
                        inline_diff_ranges_with_budget(&left.text, &right.text, inline_budget);
                    doc.rows.push(DiffRow {
                        kind: DiffRowKind::Modified,
                        left: Some(DiffCell::new(left.line_no, left.text.clone(), left_inline)),
                        right: Some(DiffCell::new(
                            right.line_no,
                            right.text.clone(),
                            right_inline,
                        )),
                        note: None,
                        change: Some(change_index),
                    });
                }
                (Some(left), None) => {
                    doc.rows.push(DiffRow {
                        kind: DiffRowKind::Deleted,
                        left: Some(DiffCell::new(left.line_no, left.text.clone(), Vec::new())),
                        right: None,
                        note: None,
                        change: Some(change_index),
                    });
                }
                (None, Some(right)) => {
                    doc.rows.push(DiffRow {
                        kind: DiffRowKind::Added,
                        left: None,
                        right: Some(DiffCell::new(right.line_no, right.text.clone(), Vec::new())),
                        note: None,
                        change: Some(change_index),
                    });
                }
                (None, None) => {}
            }
        }
        if doc.rows.len() > first_row {
            doc.change_rows.push(first_row);
        }
    }
    for note in notes.drain(..) {
        doc.rows.push(DiffRow::full(DiffRowKind::Note, note));
    }
    deleted.clear();
    added.clear();
    notes.clear();
}

fn is_file_header(line: &str) -> bool {
    line.starts_with("Index:")
        || line.starts_with("===")
        || line.starts_with("___")
        || line.starts_with("---")
        || line.starts_with("+++")
        || line.starts_with("Property changes on:")
}

/// 计算左右两行的行内差异字节范围。
///
/// 中文按字、英文按词切分，先裁掉两侧相同的词，剩余词数乘积不超过
/// [`INLINE_LCS_MAX_CELLS`] 时用词级 LCS 找出匹配词，只标出各侧真正不同的连续片段。
/// 单行过长、规模超限或文档总计算预算耗尽时返回空范围，由调用方退回整行着色。
pub fn inline_diff_ranges(left: &str, right: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let mut budget = INLINE_LCS_MAX_CELLS;
    inline_diff_ranges_with_budget(left, right, &mut budget)
}

fn inline_diff_ranges_with_budget(
    left: &str,
    right: &str,
    budget: &mut usize,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if exceeds_inline_line_limit(left) || exceeds_inline_line_limit(right) {
        return (Vec::new(), Vec::new());
    }
    let left_tokens = inline_tokens(left);
    let right_tokens = inline_tokens(right);

    let mut prefix = 0;
    while prefix < left_tokens.len()
        && prefix < right_tokens.len()
        && left_tokens[prefix].text == right_tokens[prefix].text
    {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < left_tokens.len() - prefix
        && suffix < right_tokens.len() - prefix
        && left_tokens[left_tokens.len() - 1 - suffix].text
            == right_tokens[right_tokens.len() - 1 - suffix].text
    {
        suffix += 1;
    }

    let a = &left_tokens[prefix..left_tokens.len() - suffix];
    let b = &right_tokens[prefix..right_tokens.len() - suffix];
    if a.is_empty() && b.is_empty() {
        return (Vec::new(), Vec::new());
    }
    if a.is_empty() {
        return (Vec::new(), slice_spans(right, b));
    }
    if b.is_empty() {
        return (slice_spans(left, a), Vec::new());
    }

    let Some(cells) = a.len().checked_mul(b.len()) else {
        return (Vec::new(), Vec::new());
    };
    if cells > INLINE_LCS_MAX_CELLS || cells > *budget {
        return (Vec::new(), Vec::new());
    }
    *budget -= cells;

    let (n, m) = (a.len(), b.len());
    let width = m + 1;
    let mut dp = vec![0u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * width + j] = if a[i].text == b[j].text {
                dp[(i + 1) * width + j + 1] + 1
            } else {
                dp[(i + 1) * width + j].max(dp[i * width + j + 1])
            };
        }
    }

    let mut left_runs: Vec<Range<usize>> = Vec::new();
    let mut right_runs: Vec<Range<usize>> = Vec::new();
    let mut left_run: Option<usize> = None;
    let mut right_run: Option<usize> = None;
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i].text == b[j].text {
            close_run(&mut left_runs, &mut left_run, i);
            close_run(&mut right_runs, &mut right_run, j);
            i += 1;
            j += 1;
        } else if i < n && (j == m || dp[(i + 1) * width + j] > dp[i * width + j + 1]) {
            left_run.get_or_insert(i);
            i += 1;
        } else {
            right_run.get_or_insert(j);
            j += 1;
        }
    }
    close_run(&mut left_runs, &mut left_run, n);
    close_run(&mut right_runs, &mut right_run, m);

    (
        token_spans(left, runs_to_ranges(a, &left_runs)),
        token_spans(right, runs_to_ranges(b, &right_runs)),
    )
}

fn close_run(runs: &mut Vec<Range<usize>>, run: &mut Option<usize>, end: usize) {
    if let Some(start) = run.take()
        && start < end
    {
        runs.push(start..end);
    }
}

fn runs_to_ranges(tokens: &[InlineToken<'_>], runs: &[Range<usize>]) -> Vec<Range<usize>> {
    runs.iter()
        .filter_map(|run| {
            let first = tokens.get(run.start)?;
            let last = tokens.get(run.end.checked_sub(1)?)?;
            (first.start < last.end).then_some(first.start..last.end)
        })
        .collect()
}

fn slice_spans(text: &str, tokens: &[InlineToken<'_>]) -> Vec<Range<usize>> {
    let (Some(first), Some(last)) = (tokens.first(), tokens.last()) else {
        return Vec::new();
    };
    trimmed_span(text, first.start..last.end)
        .into_iter()
        .collect()
}

/// 把连续改动范围裁到文字本身，避免高亮拖到相邻空白；纯空白改动保持原样。
fn token_spans(text: &str, ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges
        .into_iter()
        .filter_map(|range| trimmed_span(text, range))
        .collect()
}

fn trimmed_span(text: &str, range: Range<usize>) -> Option<Range<usize>> {
    let slice = text.get(range.clone())?;
    let trimmed_start = slice.trim_start();
    let trimmed = trimmed_start.trim_end();
    if trimmed.is_empty() {
        return (!range.is_empty()).then_some(range);
    }
    let start = range.start + (slice.len() - trimmed_start.len());
    let end = start + trimmed.len();
    (start < end).then_some(start..end)
}

#[derive(Debug, Clone, Copy)]
struct InlineToken<'a> {
    text: &'a str,
    start: usize,
    end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InlineTokenClass {
    Cjk,
    Word,
    Space,
    Other,
}

fn inline_token_class(c: char) -> InlineTokenClass {
    if is_cjk(c) {
        InlineTokenClass::Cjk
    } else if c.is_alphanumeric() || c == '_' {
        InlineTokenClass::Word
    } else if c.is_whitespace() {
        InlineTokenClass::Space
    } else {
        InlineTokenClass::Other
    }
}

/// 中文（及汉字文化圈表意文字/假名）按单字切分，其余字母数字按连续单词切分。
fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x2E80..=0x2FFF
            | 0x3040..=0x30FF
            | 0x3100..=0x312F
            | 0x31A0..=0x31BF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2EBEF
            | 0x30000..=0x323AF
    )
}

fn inline_tokens(text: &str) -> Vec<InlineToken<'_>> {
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let class = inline_token_class(c);
        let mut end = start + c.len_utf8();
        if matches!(class, InlineTokenClass::Word | InlineTokenClass::Space) {
            while let Some(&(next_start, next)) = chars.peek() {
                if inline_token_class(next) != class {
                    break;
                }
                end = next_start + next.len_utf8();
                chars.next();
            }
        }
        tokens.push(InlineToken {
            text: &text[start..end],
            start,
            end,
        });
    }
    tokens
}

fn exceeds_inline_line_limit(text: &str) -> bool {
    // 找到第 `INLINE_MAX_LINE_CHARS + 1` 个字符即可判定超长，避免对超长行完整扫描字符数。
    text.chars().nth(INLINE_MAX_LINE_CHARS).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(input: &[&str]) -> Vec<String> {
        input.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn parses_paired_changes_line_numbers_and_inline_ranges() {
        let doc = DiffDocument::parse(&lines(&[
            "Index: a.txt",
            "===================================================================",
            "--- a.txt (revision 1)",
            "+++ a.txt (working copy)",
            "@@ -1,3 +1,4 @@",
            " line1",
            "-old",
            "+new",
            "+extra",
            " line3",
        ]));
        assert_eq!(doc.change_count(), 1);
        assert_eq!(doc.initial_change(), Some(0));
        assert_eq!(doc.change_row(0), Some(1));
        assert_eq!(doc.rows.len(), 4, "文件头与 hunk 头不进入双栏正文");

        assert_eq!(
            doc.rows[0].left.as_ref().unwrap().line_no,
            Some(1),
            "context left line number"
        );
        assert_eq!(doc.rows[0].right.as_ref().unwrap().line_no, Some(1));

        let modified = &doc.rows[1];
        assert_eq!(modified.kind, DiffRowKind::Modified);
        assert_eq!(modified.change, Some(0));
        let left = modified.left.as_ref().unwrap();
        let right = modified.right.as_ref().unwrap();
        assert_eq!((left.line_no, left.text.as_str()), (Some(2), "old"));
        assert_eq!((right.line_no, right.text.as_str()), (Some(2), "new"));
        assert_eq!(left.inline.len(), 1);
        assert_eq!(right.inline.len(), 1);
        assert_eq!(&left.text[left.inline[0].clone()], "old");
        assert_eq!(&right.text[right.inline[0].clone()], "new");

        let added = &doc.rows[2];
        assert_eq!(added.kind, DiffRowKind::Added);
        assert_eq!(added.change, Some(0));
        assert!(added.left.is_none());
        let right = added.right.as_ref().unwrap();
        assert_eq!((right.line_no, right.text.as_str()), (Some(3), "extra"));

        let context = &doc.rows[3];
        assert_eq!(context.kind, DiffRowKind::Context);
        assert_eq!(context.change, None);
        assert_eq!(context.left.as_ref().unwrap().line_no, Some(3));
        assert_eq!(context.right.as_ref().unwrap().line_no, Some(4));
    }

    #[test]
    fn consumes_body_by_hunk_counts_and_keeps_header_like_content() {
        let doc = DiffDocument::parse(&lines(&[
            "--- a.txt (revision 1)",
            "+++ a.txt (working copy)",
            "@@ -1,2 +1,2 @@",
            "---foo",
            "+++bar",
            " ---not-a-header",
        ]));
        assert_eq!(
            doc.rows.len(),
            2,
            "文件头与 hunk 头不渲染，正文里的头样式内容按 hunk 行数解析"
        );
        let modified = &doc.rows[0];
        assert_eq!(modified.kind, DiffRowKind::Modified);
        let left = modified.left.as_ref().unwrap();
        let right = modified.right.as_ref().unwrap();
        assert_eq!((left.line_no, left.text.as_str()), (Some(1), "--foo"));
        assert_eq!((right.line_no, right.text.as_str()), (Some(1), "++bar"));
        let context = &doc.rows[1];
        assert_eq!(context.kind, DiffRowKind::Context);
        assert_eq!(
            context.left.as_ref().unwrap().text,
            "---not-a-header",
            "正文里以 --- 开头的上下文行不应被当成文件头丢弃"
        );
        assert_eq!(context.right.as_ref().unwrap().text, "---not-a-header");
    }

    #[test]
    fn handles_new_file_diff_and_binary_note() {
        let doc = DiffDocument::parse(&lines(&[
            "Index: fresh.txt",
            "===================================================================",
            "--- (revision 0)",
            "+++ (working copy)",
            "@@ -0,0 +1,2 @@",
            "+first",
            "+second",
        ]));
        assert_eq!(doc.change_count(), 1);
        let rows: Vec<&DiffRow> = doc
            .rows
            .iter()
            .filter(|row| row.change == Some(0))
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].kind, DiffRowKind::Added);
        assert!(rows[0].left.is_none());
        assert_eq!(rows[0].right.as_ref().unwrap().line_no, Some(1));
        assert_eq!(rows[0].right.as_ref().unwrap().text, "first");
        assert_eq!(rows[1].right.as_ref().unwrap().line_no, Some(2));

        let binary = DiffDocument::parse(&lines(&["（二进制文件，不显示差异）"]));
        assert_eq!(binary.rows.len(), 1);
        assert_eq!(binary.rows[0].kind, DiffRowKind::Note);
        assert!(binary.rows[0].is_full_width());
        assert_eq!(binary.change_count(), 0);
        assert_eq!(binary.initial_change(), None);
    }

    #[test]
    fn property_and_no_newline_lines_become_notes_without_changes() {
        let doc = DiffDocument::parse(&lines(&[
            "Index: a.txt",
            "===================================================================",
            "--- a.txt (revision 1)",
            "+++ a.txt (working copy)",
            "Property changes on: a.txt",
            "___________________________________________________________________",
            "Added: svn:executable",
            "## -0,0 +1 ##",
            "@@ -1,1 +1,1 @@",
            "-a",
            "\\ No newline at end of file",
            "+b",
        ]));
        assert_eq!(doc.change_count(), 1);
        assert!(
            doc.rows.iter().any(|row| row.kind == DiffRowKind::Note
                && row.full_text() == Some("Added: svn:executable"))
        );
        let modified = doc
            .rows
            .iter()
            .find(|row| row.kind == DiffRowKind::Modified)
            .expect("modified row");
        assert_eq!(modified.left.as_ref().unwrap().text, "a");
        assert_eq!(modified.right.as_ref().unwrap().text, "b");
        assert!(
            doc.rows
                .iter()
                .any(|row| row.full_text() == Some("\\ No newline at end of file"))
        );
    }

    #[test]
    fn file_headers_are_hidden_and_multi_file_diffs_keep_path_separators() {
        let single = DiffDocument::parse(&lines(&[
            "Index: a.txt",
            "===================================================================",
            "--- a.txt (revision 1)",
            "+++ a.txt (working copy)",
            "@@ -1,2 +1,2 @@",
            " keep",
            "-old",
            "+new",
        ]));
        assert!(
            single
                .rows
                .iter()
                .all(
                    |row| !row.full_text().is_some_and(|text| text.starts_with("---")
                        || text.starts_with("+++")
                        || text.starts_with("Index:")
                        || text.starts_with("==")
                        || text.starts_with("@@"))
                )
        );
        assert_eq!(single.rows.len(), 2);

        let multi = DiffDocument::parse(&lines(&[
            "Index: a.txt",
            "===================================================================",
            "--- a.txt (revision 1)",
            "+++ a.txt (revision 2)",
            "@@ -1,1 +1,1 @@",
            "-old-a",
            "+new-a",
            "Index: b.txt",
            "===================================================================",
            "--- b.txt (revision 1)",
            "+++ b.txt (revision 2)",
            "@@ -1,1 +1,1 @@",
            "-old-b",
            "+new-b",
        ]));
        let notes: Vec<&str> = multi
            .rows
            .iter()
            .filter_map(|row| row.full_text())
            .collect();
        assert_eq!(notes, vec!["a.txt", "b.txt"]);
        assert_eq!(multi.change_count(), 2);
    }

    #[test]
    fn step_change_stops_at_both_ends_without_wrapping() {
        let doc = DiffDocument::parse(&lines(&[
            "@@ -1,3 +1,3 @@",
            "-a",
            "+b",
            " keep",
            "-c",
            "+d",
            " tail",
            "@@ -7,1 +7,1 @@",
            "-e",
            "+f",
        ]));
        assert_eq!(doc.change_count(), 3);
        assert_eq!(doc.change_rows.len(), 3);
        assert_eq!(doc.initial_change(), Some(0));
        assert_eq!(doc.step_change(Some(0), false), None);
        assert_eq!(doc.step_change(Some(0), true), Some(1));
        assert_eq!(doc.step_change(Some(1), true), Some(2));
        assert_eq!(doc.step_change(Some(1), false), Some(0));
        assert_eq!(doc.step_change(Some(2), true), None);
        assert_eq!(doc.step_change(Some(2), false), Some(1));
        assert_eq!(doc.step_change(None, false), None);
        assert_eq!(doc.step_change(None, true), Some(0));
        let empty = DiffDocument::default();
        assert_eq!(empty.step_change(Some(0), true), None);
        assert_eq!(empty.initial_change(), None);
    }

    #[test]
    fn pairs_uneven_delete_and_add_runs_by_position() {
        let doc = DiffDocument::parse(&lines(&[
            "@@ -1,3 +1,1 @@",
            "-one",
            "-two",
            "-three",
            "+uno",
        ]));
        assert_eq!(doc.change_count(), 1);
        let changed: Vec<&DiffRow> = doc.rows.iter().collect();
        assert_eq!(changed[0].kind, DiffRowKind::Modified);
        assert_eq!(
            changed[0].left.as_ref().unwrap().text,
            "one",
            "first deletion pairs with first addition"
        );
        assert_eq!(changed[0].right.as_ref().unwrap().text, "uno");
        assert_eq!(changed[1].kind, DiffRowKind::Deleted);
        assert_eq!(changed[1].left.as_ref().unwrap().line_no, Some(2));
        assert!(changed[1].right.is_none());
        assert_eq!(changed[2].kind, DiffRowKind::Deleted);
        assert_eq!(changed[2].left.as_ref().unwrap().line_no, Some(3));
        assert!(changed.iter().all(|row| row.change == Some(0)));
    }

    fn left_text(text: &str, ranges: &[Range<usize>]) -> String {
        ranges
            .iter()
            .map(|range| &text[range.clone()])
            .collect::<Vec<_>>()
            .join("|")
    }

    #[test]
    fn inline_ranges_cover_utf8_insert_delete_and_cjk_chars() {
        let (left, right) = inline_diff_ranges("a中文b", "a文字b");
        assert_eq!(left, vec![1..4]);
        assert_eq!(right, vec![4..7]);

        // 中文按单字切分：只标出不同的一个字，不把整段中文都标红/绿。
        let (left, right) = inline_diff_ranges("今天晴天", "今天雨天");
        assert_eq!(left, vec![6..9]);
        assert_eq!(right, vec![6..9]);
        assert_eq!(left_text("今天晴天", &left), "晴");
        assert_eq!(left_text("今天雨天", &right), "雨");

        let (left, right) = inline_diff_ranges("abc", "abc");
        assert!(left.is_empty());
        assert!(right.is_empty());

        let (left, right) = inline_diff_ranges("", "added");
        assert!(left.is_empty());
        assert_eq!(right, vec![0..5]);

        let (left, right) = inline_diff_ranges("removed", "");
        assert_eq!(left, vec![0..7]);
        assert!(right.is_empty());
    }

    #[test]
    fn inline_ranges_keep_english_words_whole() {
        // 英文按词切分：不拆分 old_name / new_name 这类单词。
        let (left, right) = inline_diff_ranges("let value = old_name;", "let value = new_name;");
        assert_eq!(left_text("let value = old_name;", &left), "old_name");
        assert_eq!(left_text("let value = new_name;", &right), "new_name");

        let (left, right) = inline_diff_ranges("abcXdef", "abcYdef");
        assert_eq!(left_text("abcXdef", &left), "abcXdef");
        assert_eq!(left_text("abcYdef", &right), "abcYdef");

        let (left, right) = inline_diff_ranges("abc", "acb");
        assert_eq!(left_text("abc", &left), "abc");
        assert_eq!(left_text("acb", &right), "acb");

        let (left, right) = inline_diff_ranges("alpha beta gamma", "alpha gamma");
        assert_eq!(left_text("alpha beta gamma", &left), "beta");
        assert!(right.is_empty());

        let (left, right) = inline_diff_ranges("hello world", "hello brave world");
        assert!(left.is_empty());
        assert_eq!(left_text("hello brave world", &right), "brave");
    }

    #[test]
    fn inline_ranges_mix_cjk_words_and_repeated_tokens() {
        // 中文按单字、英文按整词：只高亮变化的中文单字和英文单词。
        let left = "提交 old_name 版本，今天晴天";
        let right = "提交 new_name 版本，今天雨天";
        let (left_ranges, right_ranges) = inline_diff_ranges(left, right);
        assert_eq!(left_text(left, &left_ranges), "old_name|晴");
        assert_eq!(left_text(right, &right_ranges), "new_name|雨");

        // 中文中间插入内容时只高亮插入的字。
        let (left, right) = inline_diff_ranges("今天晴", "今天天气晴");
        assert!(left.is_empty());
        assert_eq!(left_text("今天天气晴", &right), "天气");

        // 重复词场景下 LCS 仍只标出真正变化的那一处。
        let (left, right) = inline_diff_ranges("foo bar foo", "foo baz foo");
        assert_eq!(left_text("foo bar foo", &left), "bar");
        assert_eq!(left_text("foo baz foo", &right), "baz");
    }

    #[test]
    fn inline_falls_back_when_token_or_line_limits_exceeded() {
        // 词数乘积超过 LCS 上限时退回整行着色。
        let left = "中".repeat(129);
        let right = "文".repeat(129);
        let (left_ranges, right_ranges) = inline_diff_ranges(&left, &right);
        assert!(left_ranges.is_empty());
        assert!(right_ranges.is_empty());

        // 恰好达到单行长度上限仍可计算；超过一个字符即退回整行着色。
        let prefix = "x ".repeat(510);
        let at_limit_left = format!("{prefix}old ");
        let at_limit_right = format!("{prefix}new ");
        assert_eq!(at_limit_left.chars().count(), INLINE_MAX_LINE_CHARS);
        let (left_ranges, right_ranges) = inline_diff_ranges(&at_limit_left, &at_limit_right);
        assert_eq!(left_text(&at_limit_left, &left_ranges), "old");
        assert_eq!(left_text(&at_limit_right, &right_ranges), "new");

        let left = "a".repeat(INLINE_MAX_LINE_CHARS + 1);
        let right = "b".repeat(INLINE_MAX_LINE_CHARS + 1);
        let (left_ranges, right_ranges) = inline_diff_ranges(&left, &right);
        assert!(left_ranges.is_empty());
        assert!(right_ranges.is_empty());

        // 预算不足时不消耗预算，直接退回整行着色。
        let mut budget = 0;
        let (left_ranges, right_ranges) =
            inline_diff_ranges_with_budget("alpha", "beta", &mut budget);
        assert!(left_ranges.is_empty());
        assert!(right_ranges.is_empty());
        assert_eq!(budget, 0);
    }

    #[test]
    fn document_budget_falls_back_for_later_rows() {
        let doc = DiffDocument::parse_with_budget(
            &lines(&[
                "@@ -1,2 +1,2 @@",
                "-old_name",
                "+new_name",
                "-old_key",
                "+new_key",
            ]),
            1,
        );
        let modified: Vec<&DiffRow> = doc
            .rows
            .iter()
            .filter(|row| row.kind == DiffRowKind::Modified)
            .collect();
        assert_eq!(modified.len(), 2);
        assert!(
            !modified[0].left.as_ref().unwrap().inline.is_empty(),
            "预算内的第一行应计算行内高亮"
        );
        assert!(
            modified[1].left.as_ref().unwrap().inline.is_empty()
                && modified[1].right.as_ref().unwrap().inline.is_empty(),
            "预算耗尽后后续行应退回整行着色"
        );
    }
}
