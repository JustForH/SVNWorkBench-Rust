//! 改动列表的交互状态机：**行高亮选择与勾选完全分离**。
//!
//! 规则与原 SVNWorkBench 一致：
//! - 单击正文只改高亮选区；点击勾选框命中区只改勾选，不改选区；
//! - 多行高亮时点击其中任一勾选框，整个选区同步为同一勾选状态；
//! - 被点行不在选区内时只切换它自己的勾选，不扩选；
//! - Ctrl/Shift 只影响高亮；空格在有多行高亮时批量勾选（全已勾则全取消），
//!   没有选区时切换当前行；
//! - 刷新列表（[`ChangeListState::reset`]）后默认一条都不勾选。

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use crate::status::{ChangeEntry, ItemStatus};

/// 点击时的修饰键。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
}

/// 改动列表的全部交互状态。索引指向 [`ChangeListState::items`]。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeListState {
    items: Vec<ChangeEntry>,
    checked: BTreeSet<usize>,
    selection: BTreeSet<usize>,
    current: Option<usize>,
    anchor: Option<usize>,
    hover: Option<usize>,
}

impl ChangeListState {
    /// 空列表。
    pub fn new() -> Self {
        Self::default()
    }

    /// 用新条目替换列表：清空勾选、选区、当前行、锚点与悬停。
    pub fn reset(&mut self, items: Vec<ChangeEntry>) {
        self.items = items;
        self.checked.clear();
        self.selection.clear();
        self.current = None;
        self.anchor = None;
        self.hover = None;
    }

    /// 当前条目。
    pub fn items(&self) -> &[ChangeEntry] {
        &self.items
    }

    /// 条目数量。
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// 列表是否为空。
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 已勾选的行索引。
    pub fn checked(&self) -> &BTreeSet<usize> {
        &self.checked
    }

    /// 高亮选区的行索引。
    pub fn selection(&self) -> &BTreeSet<usize> {
        &self.selection
    }

    /// 当前行（键盘焦点/双击目标）。
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    /// Shift 连选锚点。
    pub fn anchor(&self) -> Option<usize> {
        self.anchor
    }

    /// 鼠标悬停行。
    pub fn hover(&self) -> Option<usize> {
        self.hover
    }

    /// 设置鼠标悬停行（`None` 表示离开列表）。
    pub fn set_hover(&mut self, row: Option<usize>) {
        self.hover = row.filter(|&row| row < self.items.len());
    }

    /// 某行是否已勾选。
    pub fn is_checked(&self, row: usize) -> bool {
        self.checked.contains(&row)
    }

    /// 已勾选数量。
    pub fn checked_count(&self) -> usize {
        self.checked.len()
    }

    /// 已勾选条目的路径（按列表顺序）。
    pub fn checked_paths(&self) -> Vec<&str> {
        self.checked
            .iter()
            .filter_map(|&row| self.items.get(row).map(|item| item.path.as_str()))
            .collect()
    }

    /// 高亮选中的条目路径（按列表顺序）。
    pub fn selected_paths(&self) -> Vec<&str> {
        self.selection
            .iter()
            .filter_map(|&row| self.items.get(row).map(|item| item.path.as_str()))
            .collect()
    }

    fn valid(&self, row: usize) -> bool {
        row < self.items.len()
    }

    fn range(&self, a: usize, b: usize) -> RangeInclusive<usize> {
        if a <= b { a..=b } else { b..=a }
    }

    /// 单击正文。普通：单选并更新锚点；Ctrl：增/减单行；Shift：锚点到该行整段
    /// （清空段外）；Ctrl+Shift：把整段并入现有选区。全部只改高亮，不改勾选。
    pub fn click_body(&mut self, row: usize, modifiers: Modifiers) {
        if !self.valid(row) {
            return;
        }
        if modifiers.shift {
            let anchor = self
                .anchor
                .filter(|&a| self.valid(a))
                .unwrap_or_else(|| self.current.filter(|&a| self.valid(a)).unwrap_or(row));
            let range = self.range(anchor, row);
            if modifiers.ctrl {
                self.selection.extend(range);
            } else {
                self.selection = range.collect();
            }
            self.current = Some(row);
            return;
        }
        if modifiers.ctrl {
            if !self.selection.remove(&row) {
                self.selection.insert(row);
            }
            self.current = Some(row);
            self.anchor = Some(row);
            return;
        }
        self.selection.clear();
        self.selection.insert(row);
        self.current = Some(row);
        self.anchor = Some(row);
    }

    /// 点击某行的勾选框。
    ///
    /// - 被点行在高亮选区内：整个选区同步成同一状态（选区本身不变）；
    /// - 被点行不在选区内：只切换它自己的勾选，不把它并入选区；
    /// - 当前行与锚点移到被点行，方便随后用键盘操作。
    pub fn click_checkbox(&mut self, row: usize) {
        if !self.valid(row) {
            return;
        }
        let new_state = !self.checked.contains(&row);
        let targets: Vec<usize> = if self.selection.contains(&row) {
            self.selection.iter().copied().collect()
        } else {
            vec![row]
        };
        self.set_checked(&targets, new_state);
        self.current = Some(row);
        self.anchor = Some(row);
    }

    /// 单击空白处：只清空高亮选区/当前行/锚点，勾选保留。
    pub fn click_blank(&mut self) {
        self.selection.clear();
        self.current = None;
        self.anchor = None;
    }

    /// 右键点击某行：在选区内保留多选并只移动当前行；在选区外则单选该行。
    pub fn right_click_row(&mut self, row: usize) {
        if !self.valid(row) {
            return;
        }
        self.current = Some(row);
        if !self.selection.contains(&row) {
            self.selection.clear();
            self.selection.insert(row);
            self.anchor = Some(row);
        }
    }

    /// 右键菜单“勾选所选条目 / 取消勾选所选条目”：作用于整个选区；无选区时作用于当前行。
    pub fn set_selection_checked(&mut self, checked: bool) {
        let mut targets: Vec<usize> = self.selection.iter().copied().collect();
        if targets.is_empty() {
            targets.extend(self.current);
        }
        self.set_checked(&targets, checked);
    }

    /// 把指定行设为勾选/未勾选；越界索引忽略。
    pub fn set_checked(&mut self, rows: &[usize], checked: bool) {
        for &row in rows {
            if !self.valid(row) {
                continue;
            }
            if checked {
                self.checked.insert(row);
            } else {
                self.checked.remove(&row);
            }
        }
    }

    /// 空格键：有高亮选区时批量切换（全部已勾选 -> 全部取消；否则全部勾选）；
    /// 没有选区时切换当前行。
    pub fn toggle_space(&mut self) {
        let mut targets: Vec<usize> = self.selection.iter().copied().collect();
        if targets.is_empty() {
            targets.extend(self.current);
        }
        targets.retain(|&row| self.valid(row));
        if targets.is_empty() {
            return;
        }
        let all_on = targets.iter().all(|row| self.checked.contains(row));
        self.set_checked(&targets, !all_on);
    }

    /// 快速勾选：全部勾选（只改勾选，不改高亮选区）。
    pub fn check_all(&mut self) {
        self.checked = (0..self.items.len()).collect();
    }

    /// 快速勾选：取消全部勾选。
    pub fn uncheck_all(&mut self) {
        self.checked.clear();
    }

    /// 快速勾选：反选（未勾选的勾上，已勾选的取消）。
    pub fn invert_checked(&mut self) {
        self.checked = (0..self.items.len())
            .filter(|row| !self.checked.contains(row))
            .collect();
    }

    /// 快速勾选：只勾选指定状态的全部条目，替换当前勾选集合；返回命中数量。
    pub fn check_status(&mut self, status: ItemStatus) -> usize {
        self.checked = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.status == status)
            .map(|(row, _)| row)
            .collect();
        self.checked.len()
    }

    /// Ctrl+A：全选高亮行（只改选区，不动勾选）。当前行与锚点归到首行。
    pub fn select_all(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.selection = (0..self.items.len()).collect();
        self.current = Some(0);
        self.anchor = Some(0);
    }

    /// 键盘移动当前行。
    ///
    /// `first`/`last` 跳到首/末行；没有当前行时按 `delta` 方向从首行/末行开始；越界停在两端。
    /// `extend` 为真时从锚点扩展到目标行（锚点保持不变），否则单选目标行并更新锚点。
    /// 返回新的当前行。
    pub fn move_cursor(
        &mut self,
        delta: isize,
        first: bool,
        last: bool,
        extend: bool,
    ) -> Option<usize> {
        let len = self.items.len();
        if len == 0 {
            return None;
        }
        let line = if first {
            0
        } else if last {
            len - 1
        } else if let Some(current) = self.current.filter(|&c| c < len) {
            let target = current as isize + delta;
            target.clamp(0, len as isize - 1) as usize
        } else if delta > 0 {
            0
        } else {
            len - 1
        };

        if extend {
            let anchor = self
                .anchor
                .filter(|&a| a < len)
                .or_else(|| self.current.filter(|&c| c < len))
                .unwrap_or(line);
            self.selection = self.range(anchor, line).collect();
            self.current = Some(line);
        } else {
            self.selection.clear();
            self.selection.insert(line);
            self.current = Some(line);
            self.anchor = Some(line);
        }
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::ItemStatus;

    fn sample() -> ChangeListState {
        let mut state = ChangeListState::new();
        state.reset(vec![
            ChangeEntry::new("a.txt", ItemStatus::Modified, "12"),
            ChangeEntry::new("b.txt", ItemStatus::Added, "12"),
            ChangeEntry::new("c.txt", ItemStatus::Deleted, "12"),
            ChangeEntry::new("d.txt", ItemStatus::Unversioned, ""),
        ]);
        state
    }

    #[test]
    fn reset_starts_with_nothing_checked_or_selected() {
        let state = sample();
        assert_eq!(state.len(), 4);
        assert_eq!(state.checked_count(), 0);
        assert!(state.selection().is_empty());
        assert_eq!(state.current(), None);
        assert_eq!(state.anchor(), None);
    }

    #[test]
    fn plain_click_changes_selection_only() {
        let mut state = sample();
        state.click_body(1, Modifiers::default());
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![1]
        );
        assert_eq!(state.current(), Some(1));
        assert_eq!(state.anchor(), Some(1));
        assert_eq!(state.checked_count(), 0);
    }

    #[test]
    fn ctrl_click_toggles_selection_without_touching_checked() {
        let mut state = sample();
        state.click_body(0, Modifiers::default());
        state.click_body(
            2,
            Modifiers {
                ctrl: true,
                shift: false,
            },
        );
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![0, 2]
        );
        assert_eq!(state.anchor(), Some(2));
        state.click_body(
            0,
            Modifiers {
                ctrl: true,
                shift: false,
            },
        );
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![2]
        );
        assert_eq!(state.checked_count(), 0);
    }

    #[test]
    fn shift_click_replaces_range_and_ctrl_shift_appends() {
        let mut state = sample();
        state.click_body(1, Modifiers::default());
        state.click_body(
            3,
            Modifiers {
                ctrl: false,
                shift: true,
            },
        );
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(state.current(), Some(3));
        assert_eq!(state.anchor(), Some(1));

        state.click_body(0, Modifiers::default());
        state.click_body(
            2,
            Modifiers {
                ctrl: false,
                shift: true,
            },
        );
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        state.click_body(
            3,
            Modifiers {
                ctrl: true,
                shift: true,
            },
        );
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![0, 1, 2, 3]
        );
    }

    #[test]
    fn shift_click_without_anchor_starts_from_clicked_row() {
        let mut state = sample();
        state.click_body(
            2,
            Modifiers {
                ctrl: false,
                shift: true,
            },
        );
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![2]
        );
        assert_eq!(state.current(), Some(2));
    }

    #[test]
    fn checkbox_click_outside_selection_only_toggles_itself() {
        let mut state = sample();
        state.click_body(0, Modifiers::default());
        state.click_checkbox(2);
        assert!(state.is_checked(2));
        assert!(!state.is_checked(0));
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![0]
        );
        assert_eq!(state.current(), Some(2));
    }

    #[test]
    fn checkbox_click_inside_selection_syncs_whole_selection() {
        let mut state = sample();
        state.click_body(0, Modifiers::default());
        state.click_body(
            2,
            Modifiers {
                ctrl: false,
                shift: true,
            },
        );
        state.click_checkbox(1);
        assert_eq!(state.checked_paths(), vec!["a.txt", "b.txt", "c.txt"]);
        assert_eq!(state.selection().len(), 3);

        state.click_checkbox(0);
        assert_eq!(state.checked_count(), 0);
        assert_eq!(state.selection().len(), 3);
        assert_eq!(state.current(), Some(0));
        assert_eq!(state.anchor(), Some(0));
    }

    #[test]
    fn checkbox_click_with_modifiers_is_still_only_a_checkbox_toggle() {
        let mut state = sample();
        state.click_body(0, Modifiers::default());
        // 即使带 Shift/Ctrl，界面层也把勾选框点击交给 click_checkbox。
        state.click_checkbox(3);
        assert!(state.is_checked(3));
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![0]
        );
    }

    #[test]
    fn space_toggles_selection_batch_or_current_row() {
        let mut state = sample();
        state.toggle_space();
        assert_eq!(state.checked_count(), 0);

        state.click_body(1, Modifiers::default());
        state.toggle_space();
        assert!(state.is_checked(1));
        state.toggle_space();
        assert!(!state.is_checked(1));

        state.click_body(0, Modifiers::default());
        state.click_body(
            2,
            Modifiers {
                ctrl: false,
                shift: true,
            },
        );
        state.click_checkbox(0);
        assert!(state.checked_paths() == vec!["a.txt", "b.txt", "c.txt"]);
        state.toggle_space();
        assert_eq!(state.checked_count(), 0);
        assert_eq!(state.selection().len(), 3);
    }

    #[test]
    fn hover_ignores_out_of_range() {
        let mut state = sample();
        state.set_hover(Some(2));
        assert_eq!(state.hover(), Some(2));
        state.set_hover(Some(99));
        assert_eq!(state.hover(), None);
    }

    #[test]
    fn blank_click_clears_selection_but_keeps_checked() {
        let mut state = sample();
        state.click_body(1, Modifiers::default());
        state.click_checkbox(1);
        state.click_blank();
        assert!(state.selection().is_empty());
        assert_eq!(state.current(), None);
        assert_eq!(state.anchor(), None);
        assert_eq!(state.checked_paths(), vec!["b.txt"]);
    }

    #[test]
    fn right_click_preserves_selection_only_inside_selection() {
        let mut state = sample();
        state.click_body(0, Modifiers::default());
        state.click_body(
            1,
            Modifiers {
                ctrl: false,
                shift: true,
            },
        );
        state.right_click_row(0);
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![0, 1]
        );
        assert_eq!(state.current(), Some(0));
        state.right_click_row(3);
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![3]
        );
        assert_eq!(state.current(), Some(3));
    }

    #[test]
    fn context_menu_checked_actions_apply_to_selection_or_current() {
        let mut state = sample();
        state.click_body(0, Modifiers::default());
        state.click_body(
            2,
            Modifiers {
                ctrl: false,
                shift: true,
            },
        );
        state.set_selection_checked(true);
        assert_eq!(state.checked_count(), 3);
        state.set_selection_checked(false);
        assert_eq!(state.checked_count(), 0);

        state.click_blank();
        state.click_body(2, Modifiers::default());
        state.set_selection_checked(true);
        assert_eq!(state.checked_paths(), vec!["c.txt"]);
    }

    #[test]
    fn keyboard_navigation_and_shift_extension() {
        let mut state = sample();
        assert_eq!(state.move_cursor(1, false, false, false), Some(0));
        assert_eq!(state.current(), Some(0));
        assert_eq!(state.move_cursor(1, false, false, false), Some(1));
        assert_eq!(state.move_cursor(1, false, false, true), Some(2));
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert_eq!(state.anchor(), Some(1));
        assert_eq!(state.move_cursor(-1, false, false, true), Some(1));
        assert_eq!(
            state.selection().iter().copied().collect::<Vec<_>>(),
            vec![1]
        );
        assert_eq!(state.move_cursor(0, false, true, false), Some(3));
        assert_eq!(state.move_cursor(0, true, false, false), Some(0));
    }

    #[test]
    fn select_all_changes_selection_not_checked() {
        let mut state = sample();
        state.click_checkbox(1);
        state.select_all();
        assert_eq!(state.selection().len(), 4);
        assert_eq!(state.current(), Some(0));
        assert_eq!(state.anchor(), Some(0));
        assert_eq!(state.checked_paths(), vec!["b.txt"]);
    }

    #[test]
    fn quick_check_all_uncheck_invert_and_by_status() {
        let mut state = sample();
        state.check_all();
        assert_eq!(state.checked_count(), 4);
        assert!(state.selection().is_empty());
        state.uncheck_all();
        assert_eq!(state.checked_count(), 0);

        state.click_checkbox(1);
        state.invert_checked();
        assert_eq!(state.checked_paths(), vec!["a.txt", "c.txt", "d.txt"]);
        state.invert_checked();
        assert_eq!(state.checked_paths(), vec!["b.txt"]);

        assert_eq!(state.check_status(ItemStatus::Modified), 1);
        assert_eq!(state.checked_paths(), vec!["a.txt"]);
        assert_eq!(state.check_status(ItemStatus::Unversioned), 1);
        assert_eq!(state.checked_paths(), vec!["d.txt"]);
        assert_eq!(state.check_status(ItemStatus::Conflicted), 0);
        assert_eq!(state.checked_count(), 0);
        // 高亮选区不受快速勾选影响
        assert!(state.selection().is_empty());
    }

    #[test]
    fn empty_list_is_inert() {
        let mut state = ChangeListState::new();
        state.click_body(0, Modifiers::default());
        state.click_checkbox(0);
        state.toggle_space();
        state.select_all();
        assert_eq!(state.move_cursor(1, false, false, false), None);
        state.click_blank();
        state.set_selection_checked(true);
        assert_eq!(state.checked_count(), 0);
    }
}
