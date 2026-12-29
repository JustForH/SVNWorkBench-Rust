//! 只读文本预览的搜索辅助：大小写不敏感匹配、上下跳转与高亮分段。
//!
//! 所有范围都是原字符串的字节偏移，可直接传给 CPUI 的 `highlight` 与 `select_text`。
//! ASCII 字母按大小写不敏感匹配，中文等非 ASCII 字符按原样精确匹配。

use std::collections::BTreeMap;
use std::ops::Range;

use svnwb_core::diff_view::{DiffDocument, DiffRowKind};

/// 搜索框文本与当前匹配下标。
#[derive(Debug, Clone, Default)]
pub struct SearchState {
    pub query: String,
    pub current: usize,
}

impl SearchState {
    /// 查询变化或结果数量变化后规范当前下标；`reset` 时回到第一个匹配。
    pub fn normalize(&mut self, total: usize, reset: bool) -> usize {
        if reset || total == 0 || self.current >= total {
            self.current = 0;
        }
        self.current
    }
}

/// 单行中的一处匹配：行下标与行内字节范围。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMatch {
    pub line: usize,
    pub range: Range<usize>,
}

/// 按行分组的匹配结果，供虚拟列表只查询可见行的高亮区间。
#[derive(Debug, Clone, Default)]
pub struct LineMatches {
    matches: Vec<LineMatch>,
    by_line: BTreeMap<usize, Vec<usize>>,
}

impl LineMatches {
    pub fn new(lines: &[String], query: &str) -> Self {
        if query.is_empty() {
            return Self::default();
        }
        let needle = ascii_lower(query);
        let mut matches = Vec::new();
        let mut by_line: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (line_index, line) in lines.iter().enumerate() {
            let lower = ascii_lower(line);
            for (start, found) in lower.match_indices(&needle) {
                let index = matches.len();
                matches.push(LineMatch {
                    line: line_index,
                    range: start..start + found.len(),
                });
                by_line.entry(line_index).or_default().push(index);
            }
        }
        Self { matches, by_line }
    }

    pub fn len(&self) -> usize {
        self.matches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.matches.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&LineMatch> {
        self.matches.get(index)
    }

    /// 某一行内的匹配（全局匹配下标 + 行内范围）。
    pub fn line_entries(&self, line: usize) -> Vec<(usize, Range<usize>)> {
        self.by_line
            .get(&line)
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&index| self.matches.get(index).map(|m| (index, m.range.clone())))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// 双栏差异搜索中的匹配位置：全宽行、左栏、右栏或左右同文（上下文行合并计数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffMatchCell {
    Full,
    Left,
    Right,
    Both,
}

/// 双栏差异中的一处匹配：差异行下标、所在单元格与行内字节范围。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffMatch {
    pub row: usize,
    pub cell: DiffMatchCell,
    pub range: Range<usize>,
}

/// 双栏差异的匹配结果，按行分组供虚拟列表只取可见行的高亮区间。
///
/// 上下文行左右文本相同，只计一个匹配（同时用于左右两栏高亮）；修改行的左右单元格
/// 独立匹配；全宽行按原文本匹配。这样双栏展示不会把同一上下文内容重复计数。
#[derive(Debug, Clone, Default)]
pub struct DiffMatches {
    matches: Vec<DiffMatch>,
    by_row: BTreeMap<usize, Vec<usize>>,
}

impl DiffMatches {
    pub fn new(doc: &DiffDocument, query: &str) -> Self {
        if query.is_empty() {
            return Self::default();
        }
        let needle = ascii_lower(query);
        let mut matches = Vec::new();
        let mut by_row: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

        let mut push_text = |row: usize, text: &str, cell: DiffMatchCell| {
            let lower = ascii_lower(text);
            for (start, found) in lower.match_indices(&needle) {
                let index = matches.len();
                matches.push(DiffMatch {
                    row,
                    cell,
                    range: start..start + found.len(),
                });
                by_row.entry(row).or_default().push(index);
            }
        };

        for (row_index, row) in doc.rows.iter().enumerate() {
            match row.kind {
                DiffRowKind::FileHeader | DiffRowKind::HunkHeader | DiffRowKind::Note => {
                    if let Some(note) = &row.note {
                        push_text(row_index, note, DiffMatchCell::Full);
                    }
                }
                DiffRowKind::Context => match (&row.left, &row.right) {
                    (Some(left), Some(right)) if left.text == right.text => {
                        push_text(row_index, &left.text, DiffMatchCell::Both);
                    }
                    (Some(left), _) => push_text(row_index, &left.text, DiffMatchCell::Left),
                    (None, Some(right)) => push_text(row_index, &right.text, DiffMatchCell::Right),
                    (None, None) => {}
                },
                DiffRowKind::Deleted => {
                    if let Some(left) = &row.left {
                        push_text(row_index, &left.text, DiffMatchCell::Left);
                    }
                }
                DiffRowKind::Added => {
                    if let Some(right) = &row.right {
                        push_text(row_index, &right.text, DiffMatchCell::Right);
                    }
                }
                DiffRowKind::Modified => {
                    if let Some(left) = &row.left {
                        push_text(row_index, &left.text, DiffMatchCell::Left);
                    }
                    if let Some(right) = &row.right {
                        push_text(row_index, &right.text, DiffMatchCell::Right);
                    }
                }
            }
        }
        Self { matches, by_row }
    }

    pub fn len(&self) -> usize {
        self.matches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.matches.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&DiffMatch> {
        self.matches.get(index)
    }

    /// 某行某一单元格的匹配（全局匹配下标 + 行内范围）。
    ///
    /// `requested` 传 `Full` / `Left` / `Right`；上下文行的 `Both` 匹配会同时出现在左右栏。
    pub fn cell_entries(&self, row: usize, requested: DiffMatchCell) -> Vec<(usize, Range<usize>)> {
        self.by_row
            .get(&row)
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&index| {
                        let m = self.matches.get(index)?;
                        let applies = match requested {
                            DiffMatchCell::Full => m.cell == DiffMatchCell::Full,
                            DiffMatchCell::Left => {
                                matches!(m.cell, DiffMatchCell::Left | DiffMatchCell::Both)
                            }
                            DiffMatchCell::Right => {
                                matches!(m.cell, DiffMatchCell::Right | DiffMatchCell::Both)
                            }
                            DiffMatchCell::Both => m.cell == DiffMatchCell::Both,
                        };
                        applies.then(|| (index, m.range.clone()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// 行内高亮分段：`highlight` 为 `None` 表示普通文本，`Some(true)` 为当前匹配，
/// `Some(false)` 为其它匹配。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineSegment {
    pub range: Range<usize>,
    pub highlight: Option<bool>,
}

/// 在 `text` 中查找所有不重叠匹配（字节范围）。
/// `query` 为空时返回空列表；ASCII 字母忽略大小写，非 ASCII 按原样精确匹配。
pub fn find_matches(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    let lower = ascii_lower(text);
    let needle = ascii_lower(query);
    lower
        .match_indices(&needle)
        .map(|(start, found)| start..start + found.len())
        .collect()
}

/// 按匹配顺序前进或后退一位，首尾循环；没有匹配时返回 `None`。
pub fn step_match(total: usize, current: usize, forward: bool) -> Option<usize> {
    if total == 0 {
        return None;
    }
    let current = current % total;
    Some(if forward {
        (current + 1) % total
    } else {
        (current + total - 1) % total
    })
}

/// 搜索状态说明：空查询不显示，无匹配显示“无匹配”，否则显示“第 X/N 处”。
pub fn match_counter_label(query: &str, total: usize, current: usize) -> String {
    if query.is_empty() {
        return String::new();
    }
    if total == 0 {
        return "无匹配".to_owned();
    }
    let current = current.min(total - 1);
    format!("第 {}/{} 处", current + 1, total)
}

/// 将一行拆成覆盖整行的普通/匹配片段，供 `rich_text` 分段高亮。
pub fn line_segments(
    line: &str,
    entries: &[(usize, Range<usize>)],
    current: usize,
) -> Vec<LineSegment> {
    let mut segments = Vec::new();
    let mut pos = 0usize;
    for (index, range) in entries {
        let start = range.start.min(line.len());
        let end = range.end.min(line.len());
        if start < pos
            || end <= start
            || !line.is_char_boundary(start)
            || !line.is_char_boundary(end)
        {
            continue;
        }
        if start > pos {
            segments.push(LineSegment {
                range: pos..start,
                highlight: None,
            });
        }
        segments.push(LineSegment {
            range: start..end,
            highlight: Some(*index == current),
        });
        pos = end;
    }
    if pos < line.len() {
        segments.push(LineSegment {
            range: pos..line.len(),
            highlight: None,
        });
    }
    segments
}

/// ASCII 小写化，不改变 UTF-8 字节长度，便于把匹配偏移映射回原文。
fn ascii_lower(text: &str) -> String {
    let mut lower = text.to_owned();
    lower.make_ascii_lowercase();
    lower
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_ascii_case_insensitive_and_unicode_exact_matches() {
        let text = "中文abc中AbC";
        let found = find_matches(text, "abc");
        assert_eq!(found, vec![6..9, 12..15]);
        assert_eq!(&text[found[0].clone()], "abc");
        assert_eq!(&text[found[1].clone()], "AbC");

        let chinese = find_matches(text, "中");
        assert_eq!(chinese, vec![0..3, 9..12]);
        assert!(find_matches(text, "ABC").len() == 2);
        assert!(find_matches(text, "").is_empty());
        assert!(find_matches(text, "missing").is_empty());
    }

    #[test]
    fn matches_are_non_overlapping() {
        let ranges = find_matches("aaaa", "aa");
        assert_eq!(ranges, vec![0..2, 2..4]);
    }

    #[test]
    fn groups_matches_by_line_with_global_indices() {
        let lines = vec!["+Line2".to_owned(), "line1".to_owned(), "-none".to_owned()];
        let matches = LineMatches::new(&lines, "line");
        assert_eq!(matches.len(), 2);
        assert!(!matches.is_empty());
        assert_eq!(
            matches.get(0),
            Some(&LineMatch {
                line: 0,
                range: 1..5
            })
        );
        assert_eq!(matches.line_entries(0), vec![(0, 1..5)]);
        assert_eq!(matches.line_entries(1), vec![(1, 0..4)]);
        assert!(matches.line_entries(2).is_empty());
        assert!(LineMatches::new(&lines, "").is_empty());
    }

    #[test]
    fn steps_and_wraps_through_matches() {
        assert_eq!(step_match(0, 0, true), None);
        assert_eq!(step_match(0, 0, false), None);
        assert_eq!(step_match(3, 0, true), Some(1));
        assert_eq!(step_match(3, 2, true), Some(0));
        assert_eq!(step_match(3, 0, false), Some(2));
        assert_eq!(step_match(1, 0, true), Some(0));
        assert_eq!(step_match(1, 0, false), Some(0));
    }

    #[test]
    fn normalizes_and_labels_search_state() {
        let mut state = SearchState {
            query: "x".to_owned(),
            current: 4,
        };
        assert_eq!(state.normalize(3, false), 0);
        state.current = 2;
        assert_eq!(state.normalize(3, false), 2);
        assert_eq!(state.normalize(3, true), 0);
        assert_eq!(state.normalize(0, false), 0);

        assert_eq!(match_counter_label("", 0, 0), "");
        assert_eq!(match_counter_label("x", 0, 0), "无匹配");
        assert_eq!(match_counter_label("x", 3, 1), "第 2/3 处");
        assert_eq!(match_counter_label("x", 3, 9), "第 3/3 处");
    }

    #[test]
    fn splits_line_into_plain_and_highlight_segments() {
        let line = "中文abc中AbC";
        let entries = vec![(0, 6..9), (1, 12..15)];
        let segments = line_segments(line, &entries, 1);
        assert_eq!(
            segments,
            vec![
                LineSegment {
                    range: 0..6,
                    highlight: None
                },
                LineSegment {
                    range: 6..9,
                    highlight: Some(false)
                },
                LineSegment {
                    range: 9..12,
                    highlight: None
                },
                LineSegment {
                    range: 12..15,
                    highlight: Some(true)
                },
            ]
        );
        let rebuilt: String = segments.iter().map(|s| &line[s.range.clone()]).collect();
        assert_eq!(rebuilt, line);

        let adjacent = line_segments("aaaa", &[(0, 0..2), (1, 2..4)], 0);
        assert_eq!(
            adjacent,
            vec![
                LineSegment {
                    range: 0..2,
                    highlight: Some(true)
                },
                LineSegment {
                    range: 2..4,
                    highlight: Some(false)
                },
            ]
        );
    }
    #[test]
    fn diff_search_dedupes_context_but_not_modified_or_full_rows() {
        let doc = DiffDocument::parse(
            &[
                "Index: a.txt",
                "===================================================================",
                "@@ -1,3 +1,4 @@",
                " line1",
                "-line2",
                "+changed line2",
                "+line3",
                " tail",
            ]
            .map(str::to_owned),
        );
        let matches = DiffMatches::new(&doc, "LINE");
        // 上下文 line1 合并计 1；修改行左右各 1；新增行 1；tail 无匹配。
        assert_eq!(matches.len(), 4);
        // 文件头与 hunk 头已隐藏：行 0 上下文 line1；行 1 修改行；行 2 新增行；行 3 tail。
        let context_left = matches.cell_entries(0, DiffMatchCell::Left);
        let context_right = matches.cell_entries(0, DiffMatchCell::Right);
        assert_eq!(context_left.len(), 1);
        assert_eq!(context_left, context_right, "上下文左右栏共用同一匹配");
        assert!(matches.cell_entries(0, DiffMatchCell::Full).is_empty());

        let modified_left = matches.cell_entries(1, DiffMatchCell::Left);
        let modified_right = matches.cell_entries(1, DiffMatchCell::Right);
        assert_eq!(modified_left.len(), 1);
        assert_eq!(modified_right.len(), 1);
        assert_ne!(modified_left[0].0, modified_right[0].0);
        assert_eq!(&"line2"[modified_left[0].1.clone()], "line");
        assert_eq!(&"changed line2"[modified_right[0].1.clone()], "line");

        // 全宽提示行（如二进制提示）同样可搜索，且不会匹配左右栏。
        let note_doc = DiffDocument::parse(&["（二进制文件，不显示差异）".to_owned()]);
        let full_matches = DiffMatches::new(&note_doc, "二进制");
        let full = full_matches.cell_entries(0, DiffMatchCell::Full);
        assert_eq!(full.len(), 1);
        assert_eq!(&"（二进制文件，不显示差异）"[full[0].1.clone()], "二进制");
        assert!(full_matches.cell_entries(0, DiffMatchCell::Left).is_empty());
        assert!(DiffMatches::new(&doc, "").is_empty());
    }
}
