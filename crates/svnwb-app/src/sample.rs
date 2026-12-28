//! 阶段 1 界面预览用的示例改动数据。阶段 3 接入真实 `svn status` 后移除。

use svnwb_core::status::{ChangeEntry, ItemStatus, LockInfo};

/// 生成按状态分组排序的示例改动。
pub fn sample_changes() -> Vec<ChangeEntry> {
    let mut items = vec![
        ChangeEntry::new("src/merge.rs", ItemStatus::Conflicted, "128"),
        ChangeEntry::new("assets/logo.png", ItemStatus::Missing, "128"),
        ChangeEntry::new("crates/svnwb-app/src/app.rs", ItemStatus::Modified, "128"),
        ChangeEntry::new("docs/迁移说明.md", ItemStatus::Modified, "128"),
        ChangeEntry::new("vendor/libfoo.a", ItemStatus::Replaced, "127"),
        ChangeEntry::new("src/theme.rs", ItemStatus::Added, "128"),
        ChangeEntry::new("legacy/old.cpp", ItemStatus::Deleted, "128"),
        ChangeEntry::new("docs/release-plan.md", ItemStatus::Normal, "128").with_lock(Some(
            LockInfo {
                token: "opaquelocktoken:preview".into(),
                owner: "alice".into(),
                comment: "发布前冻结".into(),
                created: "2026-12-28T00:00:00Z".into(),
            },
        )),
        ChangeEntry::new("target/debug/libfoo.so", ItemStatus::Ignored, ""),
        ChangeEntry::new("notes.txt", ItemStatus::Unversioned, ""),
    ];
    items.sort_by(|a, b| {
        (a.status.sort_rank(), a.path.as_str()).cmp(&(b.status.sort_rank(), b.path.as_str()))
    });
    items
}
