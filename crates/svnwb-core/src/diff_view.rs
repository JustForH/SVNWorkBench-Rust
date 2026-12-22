//! 统一差异文本的结构化双栏模型。
//!
//! 解析 `svn diff --internal-diff`（以及合成的新增文件差异）输出，生成左右对齐的
//! 行、行号、行内差异字节范围与修改点（连续变化块）索引，供只读双栏差异窗口使用。

use std::ops::Range;

/// 行内字符级 LCS 的规模上限（旧/新待比较字符数乘积）。
pub const INLINE_LCS_MAX_CELLS: usize = 16_384;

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
        let mut doc = Self::default();
        let mut index = 0;
        while let Some(line) = lines.get(index) {
            if let Some(header) = parse_hunk_header(line) {
                doc.rows
                    .push(DiffRow::full(DiffRowKind::HunkHeader, line.clone()));
                index += 1;
                parse_hunk_body(lines, &mut index, header, &mut doc);
                continue;
            }
            let kind = if is_file_header(line) {
                DiffRowKind::FileHeader
            } else {
                DiffRowKind::Note
            };
            doc.rows.push(DiffRow::full(kind, line.clone()));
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
                flush_change(doc, &mut deleted, &mut added, &mut notes);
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
    flush_change(doc, &mut deleted, &mut added, &mut notes);
}

fn flush_change(
    doc: &mut DiffDocument,
    deleted: &mut Vec<BodyLine>,
    added: &mut Vec<BodyLine>,
    notes: &mut Vec<String>,
) {
    if !deleted.is_empty() || !added.is_empty() {
        let change_index = doc.change_rows.len();
        let first_row = doc.rows.len();
        let paired = deleted.len().max(added.len());
        for index in 0..paired {
            match (deleted.get(index), added.get(index)) {
                (Some(left), Some(right)) => {
                    let (left_inline, right_inline) = inline_diff_ranges(&left.text, &right.text);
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
        || line.starts_with("---")
        || line.starts_with("+++")
        || line.starts_with("Property changes on:")
}

/// 计算左右两行（已裁剪公共前后缀）的行内差异字节范围。
///
/// 公共前后缀不参与高亮；剩余中段规模不超过 [`INLINE_LCS_MAX_CELLS`] 时使用字符级
/// LCS 找出匹配字符，只标出各侧真正不同的连续段；超限时回退为高亮整个中段。
pub fn inline_diff_ranges(left: &str, right: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let left_chars: Vec<char> = left.chars().collect();
    let right_chars: Vec<char> = right.chars().collect();

    let mut prefix = 0;
    while prefix < left_chars.len()
        && prefix < right_chars.len()
        && left_chars[prefix] == right_chars[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < left_chars.len() - prefix
        && suffix < right_chars.len() - prefix
        && left_chars[left_chars.len() - 1 - suffix] == right_chars[right_chars.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let left_end = left_chars.len() - suffix;
    let right_end = right_chars.len() - suffix;
    let left_len = left_end - prefix;
    let right_len = right_end - prefix;
    let left_offsets = char_offsets(left);
    let right_offsets = char_offsets(right);

    if left_len == 0 && right_len == 0 {
        return (Vec::new(), Vec::new());
    }
    if left_len == 0 {
        return (
            Vec::new(),
            std::iter::once(right_offsets[prefix]..right_offsets[right_end]).collect(),
        );
    }
    if right_len == 0 {
        return (
            std::iter::once(left_offsets[prefix]..left_offsets[left_end]).collect(),
            Vec::new(),
        );
    }

    if left_len
        .checked_mul(right_len)
        .is_none_or(|cells| cells > INLINE_LCS_MAX_CELLS)
    {
        return (
            std::iter::once(left_offsets[prefix]..left_offsets[left_end]).collect(),
            std::iter::once(right_offsets[prefix]..right_offsets[right_end]).collect(),
        );
    }

    let a = &left_chars[prefix..left_end];
    let b = &right_chars[prefix..right_end];
    let (n, m) = (a.len(), b.len());
    let width = m + 1;
    let mut dp = vec![0u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * width + j] = if a[i] == b[j] {
                dp[(i + 1) * width + j + 1] + 1
            } else {
                dp[(i + 1) * width + j].max(dp[i * width + j + 1])
            };
        }
    }

    let mut left_ranges: Vec<Range<usize>> = Vec::new();
    let mut right_ranges: Vec<Range<usize>> = Vec::new();
    let mut left_run: Option<usize> = None;
    let mut right_run: Option<usize> = None;
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            if let Some(start) = left_run.take() {
                left_ranges.push(start..i);
            }
            if let Some(start) = right_run.take() {
                right_ranges.push(start..j);
            }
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
    if let Some(start) = left_run {
        left_ranges.push(start..n);
    }
    if let Some(start) = right_run {
        right_ranges.push(start..m);
    }

    let map = |ranges: Vec<Range<usize>>, offsets: &[usize]| -> Vec<Range<usize>> {
        ranges
            .into_iter()
            .map(|range| offsets[prefix + range.start]..offsets[prefix + range.end])
            .collect()
    };
    (
        map(left_ranges, &left_offsets),
        map(right_ranges, &right_offsets),
    )
}

fn char_offsets(text: &str) -> Vec<usize> {
    let mut offsets: Vec<usize> = text.char_indices().map(|(index, _)| index).collect();
    offsets.push(text.len());
    offsets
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
        assert_eq!(doc.change_row(0), Some(6));

        assert_eq!(doc.rows[0].kind, DiffRowKind::FileHeader);
        assert_eq!(doc.rows[0].full_text(), Some("Index: a.txt"));
        assert_eq!(doc.rows[3].kind, DiffRowKind::FileHeader);
        assert_eq!(doc.rows[4].kind, DiffRowKind::HunkHeader);
        assert_eq!(
            doc.rows[5].left.as_ref().unwrap().line_no,
            Some(1),
            "context left line number"
        );
        assert_eq!(doc.rows[5].right.as_ref().unwrap().line_no, Some(1));

        let modified = &doc.rows[6];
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

        let added = &doc.rows[7];
        assert_eq!(added.kind, DiffRowKind::Added);
        assert_eq!(added.change, Some(0));
        assert!(added.left.is_none());
        let right = added.right.as_ref().unwrap();
        assert_eq!((right.line_no, right.text.as_str()), (Some(3), "extra"));

        let context = &doc.rows[8];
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
            5,
            "header rows are not interpreted as new files"
        );
        let modified = &doc.rows[3];
        assert_eq!(modified.kind, DiffRowKind::Modified);
        let left = modified.left.as_ref().unwrap();
        let right = modified.right.as_ref().unwrap();
        assert_eq!((left.line_no, left.text.as_str()), (Some(1), "--foo"));
        assert_eq!((right.line_no, right.text.as_str()), (Some(1), "++bar"));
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
        let changed: Vec<&DiffRow> = doc.rows.iter().skip(1).collect();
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

    #[test]
    fn inline_ranges_cover_utf8_insert_delete_and_lcs_matches() {
        let (left, right) = inline_diff_ranges("a中文b", "a文字b");
        assert_eq!(left, vec![1..4]);
        assert_eq!(right, vec![4..7]);

        let (left, right) = inline_diff_ranges("abc", "abc");
        assert!(left.is_empty());
        assert!(right.is_empty());

        let (left, right) = inline_diff_ranges("", "added");
        assert!(left.is_empty());
        assert_eq!(right, vec![0..5]);

        let (left, right) = inline_diff_ranges("removed", "");
        assert_eq!(left, vec![0..7]);
        assert!(right.is_empty());

        // 公共前缀/后缀裁剪后，中段利用 LCS 只标出真正不同的字符。
        let (left, right) = inline_diff_ranges("abcXdef", "abcYdef");
        assert_eq!(left, vec![3..4]);
        assert_eq!(right, vec![3..4]);
        assert_eq!(&left_text("abcXdef", &left), "X");
        assert_eq!(&left_text("abcYdef", &right), "Y");

        // 移动字符：中间匹配的 b 不标出，只标出 c。
        let (left, right) = inline_diff_ranges("abc", "acb");
        assert_eq!(&left_text("abc", &left), "c");
        assert_eq!(&left_text("acb", &right), "c");
    }

    fn left_text(text: &str, ranges: &[Range<usize>]) -> String {
        ranges
            .iter()
            .map(|range| &text[range.clone()])
            .collect::<Vec<_>>()
            .join("|")
    }

    #[test]
    fn inline_falls_back_to_whole_middle_when_lcs_limit_exceeded() {
        let left = "a".repeat(INLINE_LCS_MAX_CELLS + 1);
        let right = "b".repeat(INLINE_LCS_MAX_CELLS + 1);
        let (left_ranges, right_ranges) = inline_diff_ranges(&left, &right);
        assert_eq!(left_ranges.len(), 1);
        assert_eq!(left_ranges[0], 0..left.len());
        assert_eq!(right_ranges.len(), 1);
        assert_eq!(right_ranges[0], 0..right.len());
    }
}
