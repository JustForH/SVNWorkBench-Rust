//! 还原计划：区分单节点恢复与整棵子树恢复。
//!
//! 普通修改（含目录属性改动）用 `--depth=empty`，只恢复勾选节点本身，不碰未勾选的
//! 子条目修改；新增/替换/删除/缺失/阻碍/不完整这类“整棵树形状变化”的目录节点必须
//! `--depth=infinity` 连同子条目一起恢复，否则 svn 会报 E155038 并整批回滚。

use crate::status::{ChangeEntry, ItemStatus};
use crate::urlutil::topmost_paths;

/// 需要按整棵子树还原（`--depth=infinity`）的状态。
pub const REVERT_TREE_ITEMS: [ItemStatus; 6] = [
    ItemStatus::Added,
    ItemStatus::Replaced,
    ItemStatus::Deleted,
    ItemStatus::Missing,
    ItemStatus::Obstructed,
    ItemStatus::Incomplete,
];

/// 某状态的条目是否必须连同子条目一起还原。
pub fn needs_deep_revert(status: ItemStatus) -> bool {
    REVERT_TREE_ITEMS.contains(&status)
}

/// 一次还原的两批命令参数。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevertPlan {
    /// 用 `--depth=empty` 逐项恢复的路径。
    pub shallow: Vec<String>,
    /// 用 `--depth=infinity` 整棵恢复的顶层路径。
    pub deep_roots: Vec<String>,
}

/// 由已勾选的改动条目计算还原计划（保持输入顺序；深恢复顶层化）。
pub fn plan_revert<'a, I>(checked: I) -> RevertPlan
where
    I: IntoIterator<Item = &'a ChangeEntry>,
{
    let mut shallow = Vec::new();
    let mut deep = Vec::new();
    for entry in checked {
        if needs_deep_revert(entry.status) {
            deep.push(entry.path.clone());
        } else {
            shallow.push(entry.path.clone());
        }
    }
    RevertPlan {
        shallow,
        deep_roots: topmost_paths(deep),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, status: ItemStatus) -> ChangeEntry {
        ChangeEntry::new(path, status, "")
    }

    #[test]
    fn tree_shaping_statuses_need_deep_revert() {
        for status in REVERT_TREE_ITEMS {
            assert!(needs_deep_revert(status), "{status:?}");
        }
        for status in [
            ItemStatus::Modified,
            ItemStatus::Conflicted,
            ItemStatus::Unversioned,
            ItemStatus::Ignored,
            ItemStatus::Normal,
        ] {
            assert!(!needs_deep_revert(status), "{status:?}");
        }
    }

    #[test]
    fn modified_directory_stays_shallow_to_protect_children() {
        let checked = [entry("src", ItemStatus::Modified)];
        let plan = plan_revert(checked.iter());
        assert_eq!(plan.shallow, vec!["src"]);
        assert!(plan.deep_roots.is_empty());
    }

    #[test]
    fn added_parent_and_child_collapse_to_deep_root() {
        let checked = [
            entry("docs", ItemStatus::Added),
            entry("docs/guide.md", ItemStatus::Added),
            entry("notes.txt", ItemStatus::Modified),
        ];
        let plan = plan_revert(checked.iter());
        assert_eq!(plan.shallow, vec!["notes.txt"]);
        assert_eq!(plan.deep_roots, vec!["docs"]);
    }

    #[test]
    fn deleted_directory_subtree_restores_as_root() {
        let checked = [
            entry("sub/deep", ItemStatus::Deleted),
            entry("sub/deep/d.txt", ItemStatus::Deleted),
            entry("sub/other", ItemStatus::Missing),
        ];
        let plan = plan_revert(checked.iter());
        assert_eq!(plan.deep_roots, vec!["sub/deep", "sub/other"]);
        assert!(plan.shallow.is_empty());
    }

    #[test]
    fn mixed_statuses_split_and_topmost_is_sorted() {
        let checked = [
            entry("z", ItemStatus::Replaced),
            entry("a/b", ItemStatus::Obstructed),
            entry("a/b/c", ItemStatus::Incomplete),
            entry("m.txt", ItemStatus::Conflicted),
        ];
        let plan = plan_revert(checked.iter());
        assert_eq!(plan.shallow, vec!["m.txt"]);
        assert_eq!(plan.deep_roots, vec!["z", "a/b"]);
    }
}
