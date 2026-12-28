//! 工作副本改动条目与状态语义（由 `svn status --xml --no-ignore` 映射而来）。

use crate::theme::{Palette, Rgb};

/// 改动状态。排序顺序与原 SVNWorkBench `STATUS_SORT_ORDER` 一致：
/// 异常状态在前，常规改动居中，忽略/未版本控制在最后。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemStatus {
    Conflicted,
    Missing,
    Obstructed,
    Incomplete,
    Modified,
    Replaced,
    Added,
    Deleted,
    External,
    Normal,
    None,
    Ignored,
    Unversioned,
    Unknown,
}

/// 状态所属的语义色组。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    Modified,
    Added,
    Deleted,
    Conflicted,
    Gray,
}

impl ItemStatus {
    /// 按排序优先级排列的全部状态。
    pub const SORTED: [Self; 14] = [
        Self::Conflicted,
        Self::Missing,
        Self::Obstructed,
        Self::Incomplete,
        Self::Modified,
        Self::Replaced,
        Self::Added,
        Self::Deleted,
        Self::External,
        Self::Normal,
        Self::None,
        Self::Ignored,
        Self::Unversioned,
        Self::Unknown,
    ];

    /// 从 `svn status --xml` 的 `wc-status@item` 文本映射。
    pub fn from_svn(value: &str) -> Self {
        match value.trim() {
            "conflicted" => Self::Conflicted,
            "missing" => Self::Missing,
            "obstructed" => Self::Obstructed,
            "incomplete" => Self::Incomplete,
            "modified" => Self::Modified,
            "replaced" => Self::Replaced,
            "added" => Self::Added,
            "deleted" => Self::Deleted,
            "external" => Self::External,
            "normal" => Self::Normal,
            "none" => Self::None,
            "ignored" => Self::Ignored,
            "unversioned" => Self::Unversioned,
            _ => Self::Unknown,
        }
    }

    /// 排序分组权重（越小越靠前）。
    pub fn sort_rank(self) -> usize {
        Self::SORTED
            .iter()
            .position(|status| *status == self)
            .unwrap_or(Self::SORTED.len())
    }

    /// 界面显示文本（与原 SVNWorkBench 中文文案一致）。
    pub fn label(self) -> &'static str {
        match self {
            Self::Modified => "M 修改",
            Self::Added => "A 新增",
            Self::Deleted => "D 删除",
            Self::Replaced => "R 替换",
            Self::Conflicted => "C 冲突",
            Self::Unversioned => "? 未版本控制",
            Self::Missing => "! 缺失",
            Self::Obstructed => "~ 阻碍",
            Self::Ignored => "I 忽略",
            Self::External => "X 外部",
            Self::Incomplete => "= 不完整",
            Self::None | Self::Normal => "无改动",
            Self::Unknown => "? 未知",
        }
    }

    /// 语义色组（修改蓝 / 新增绿 / 删除红 / 冲突橙 / 灰）。
    pub fn tone(self) -> StatusTone {
        match self {
            Self::Modified => StatusTone::Modified,
            Self::Replaced | Self::Added => StatusTone::Added,
            Self::Deleted => StatusTone::Deleted,
            Self::Conflicted | Self::Missing | Self::Obstructed | Self::Incomplete => {
                StatusTone::Conflicted
            }
            Self::Unversioned
            | Self::Ignored
            | Self::External
            | Self::Normal
            | Self::None
            | Self::Unknown => StatusTone::Gray,
        }
    }
}

/// 本地状态是否允许执行 `svn lock`（未版本控制/忽略/新增/删除/缺失等没有可锁定的仓库节点）。
pub fn is_lockable_status(status: ItemStatus) -> bool {
    matches!(
        status,
        ItemStatus::Normal | ItemStatus::Modified | ItemStatus::Conflicted
    )
}

/// SVN 文件锁信息（来自 `svn status --xml` 的 `<wc-status><lock>`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockInfo {
    pub token: String,
    pub owner: String,
    pub comment: String,
    pub created: String,
}

/// 一条本地改动。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeEntry {
    /// 相对工作副本的路径。
    pub path: String,
    /// 状态。
    pub status: ItemStatus,
    /// 工作副本修订号（`-` 表示空）。
    pub revision: String,
    /// 文件锁信息；未锁定时为 `None`。
    pub lock: Option<LockInfo>,
}

impl ChangeEntry {
    /// 构造一条改动。
    pub fn new(path: impl Into<String>, status: ItemStatus, revision: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            status,
            revision: revision.into(),
            lock: None,
        }
    }

    /// 设置锁信息（建造者风格，便于解析与测试）。
    pub fn with_lock(mut self, lock: Option<LockInfo>) -> Self {
        self.lock = lock;
        self
    }

    /// 是否已锁定。
    pub fn is_locked(&self) -> bool {
        self.lock.is_some()
    }

    /// 锁状态摘要（供界面 aria 描述/提示使用）。
    pub fn lock_summary(&self) -> Option<String> {
        let lock = self.lock.as_ref()?;
        let owner = lock.owner.trim();
        let comment = lock.comment.trim();
        Some(match (owner.is_empty(), comment.is_empty()) {
            (true, true) => "已锁定".to_owned(),
            (false, true) => format!("已锁定 · {owner}"),
            (true, false) => format!("已锁定 · {comment}"),
            (false, false) => format!("已锁定 · {owner}：{comment}"),
        })
    }

    /// 修订列显示文本（空修订显示 `-`）。
    pub fn revision_label(&self) -> &str {
        if self.revision.is_empty() {
            "-"
        } else {
            &self.revision
        }
    }
}

/// 某状态在当前色板下的状态文字色与行底色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusVisual {
    pub foreground: Rgb,
    pub background: Rgb,
}

/// 取状态在当前色板下的视觉颜色。
pub fn status_visual(status: ItemStatus, palette: &Palette) -> StatusVisual {
    match status.tone() {
        StatusTone::Modified => StatusVisual {
            foreground: palette.tree.modified,
            background: palette.tree_bg.modified,
        },
        StatusTone::Added => StatusVisual {
            foreground: palette.tree.added,
            background: palette.tree_bg.added,
        },
        StatusTone::Deleted => StatusVisual {
            foreground: palette.tree.deleted,
            background: palette.tree_bg.deleted,
        },
        StatusTone::Conflicted => StatusVisual {
            foreground: palette.tree.conflicted,
            background: palette.tree_bg.conflicted,
        },
        StatusTone::Gray => StatusVisual {
            foreground: palette.tree.gray,
            background: palette.tree_bg.gray,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::palette_for;

    #[test]
    fn sort_order_matches_original() {
        let names: Vec<&str> = ItemStatus::SORTED.iter().map(|s| s.label()).collect();
        assert_eq!(names.first(), Some(&"C 冲突"));
        assert_eq!(names[4], "M 修改");
        assert_eq!(names[12], "? 未版本控制");
    }

    #[test]
    fn status_labels_and_tones() {
        assert_eq!(ItemStatus::from_svn("modified").label(), "M 修改");
        assert_eq!(ItemStatus::from_svn("added").label(), "A 新增");
        assert_eq!(ItemStatus::from_svn("deleted").label(), "D 删除");
        assert_eq!(ItemStatus::from_svn("conflicted").label(), "C 冲突");
        assert_eq!(ItemStatus::from_svn("missing").label(), "! 缺失");
        assert_eq!(ItemStatus::from_svn("unversioned").label(), "? 未版本控制");
        assert_eq!(ItemStatus::from_svn("ignored").label(), "I 忽略");
        assert_eq!(ItemStatus::from_svn("weird"), ItemStatus::Unknown);
        assert_eq!(ItemStatus::Replaced.tone(), StatusTone::Added);
        assert_eq!(ItemStatus::Incomplete.tone(), StatusTone::Conflicted);
        assert_eq!(ItemStatus::Normal.tone(), StatusTone::Gray);
    }

    #[test]
    fn sorting_puts_unversioned_and_ignored_last() {
        let mut entries = [
            ChangeEntry::new("z.txt", ItemStatus::Unversioned, ""),
            ChangeEntry::new("a.txt", ItemStatus::Ignored, ""),
            ChangeEntry::new("b.txt", ItemStatus::Modified, "12"),
            ChangeEntry::new("c.txt", ItemStatus::Conflicted, "12"),
        ];
        entries.sort_by(|a, b| {
            (a.status.sort_rank(), a.path.as_str()).cmp(&(b.status.sort_rank(), b.path.as_str()))
        });
        let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["c.txt", "b.txt", "a.txt", "z.txt"]);
    }

    #[test]
    fn status_visual_uses_semantic_colors() {
        let p = palette_for("晴昼");
        let modified = status_visual(ItemStatus::Modified, &p);
        assert_eq!(modified.foreground.to_hex(), "#2b66d2");
        assert_eq!(modified.background, p.tree_bg.modified);
        let deleted = status_visual(ItemStatus::Deleted, &p);
        assert_eq!(deleted.foreground.to_hex(), "#c4432f");
        let conflicted = status_visual(ItemStatus::Conflicted, &p);
        assert_eq!(conflicted.foreground.to_hex(), "#a43f98");
        let unversioned = status_visual(ItemStatus::Unversioned, &p);
        assert_eq!(unversioned.foreground.to_hex(), "#5c6370");
    }

    #[test]
    fn revision_label_defaults_to_dash() {
        let entry = ChangeEntry::new("a", ItemStatus::Normal, "");
        assert_eq!(entry.revision_label(), "-");
        let entry = ChangeEntry::new("a", ItemStatus::Modified, "128");
        assert_eq!(entry.revision_label(), "128");
    }

    #[test]
    fn lock_state_and_summary() {
        let unlocked = ChangeEntry::new("a.txt", ItemStatus::Modified, "1");
        assert!(!unlocked.is_locked());
        assert_eq!(unlocked.lock_summary(), None);

        let locked = unlocked.clone().with_lock(Some(LockInfo {
            token: "opaquelocktoken:abc".into(),
            owner: "alice".into(),
            comment: "重构中".into(),
            created: "2026-12-28T00:00:00Z".into(),
        }));
        assert!(locked.is_locked());
        assert_eq!(
            locked.lock_summary().as_deref(),
            Some("已锁定 · alice：重构中")
        );

        let owner_only = unlocked.clone().with_lock(Some(LockInfo {
            owner: "bob".into(),
            ..LockInfo::default()
        }));
        assert_eq!(owner_only.lock_summary().as_deref(), Some("已锁定 · bob"));
        let empty = unlocked.with_lock(Some(LockInfo::default()));
        assert_eq!(empty.lock_summary().as_deref(), Some("已锁定"));
    }

    #[test]
    fn lockable_statuses_require_versioned_working_node() {
        assert!(is_lockable_status(ItemStatus::Normal));
        assert!(is_lockable_status(ItemStatus::Modified));
        assert!(is_lockable_status(ItemStatus::Conflicted));
        for status in [
            ItemStatus::Added,
            ItemStatus::Deleted,
            ItemStatus::Replaced,
            ItemStatus::Missing,
            ItemStatus::Unversioned,
            ItemStatus::Ignored,
            ItemStatus::External,
            ItemStatus::None,
            ItemStatus::Unknown,
        ] {
            assert!(!is_lockable_status(status), "{status:?}");
        }
    }
}
