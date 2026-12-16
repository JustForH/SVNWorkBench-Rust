//! 检出/更新（逐层 set-depth）相关的纯决策逻辑。

use crate::urlutil::{
    clean_excludes, has_exclude_child, is_excluded, normalize_svn_url, topmost_paths,
};

/// `svn update --set-depth=<depth>` 的三种深度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    Exclude,
    Immediates,
    Infinity,
}

impl Depth {
    pub fn arg(self) -> &'static str {
        match self {
            Self::Exclude => "exclude",
            Self::Immediates => "immediates",
            Self::Infinity => "infinity",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Exclude => "排除",
            Self::Immediates => "仅目录本身",
            Self::Infinity => "全部",
        }
    }
}

/// 逐层下载时对某个相对目录的处理方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeDecision {
    /// 该目录（或其祖先）在排除清单中：`--set-depth=exclude`。
    Exclude,
    /// 该目录自身保留、但其下有排除项：先 `--set-depth=immediates` 再递归本地子目录。
    Expand,
    /// 整棵子树无排除项：`--set-depth=infinity`。
    Recursive,
}

/// 相对路径 `rel` 在排除清单下的逐层决策（不处理单个文件，文件由最后的 exclude 收尾）。
pub fn tree_decision(rel: &str, excludes: &[String]) -> TreeDecision {
    if is_excluded(rel, excludes) {
        TreeDecision::Exclude
    } else if has_exclude_child(rel, excludes) {
        TreeDecision::Expand
    } else {
        TreeDecision::Recursive
    }
}

/// 首次检出后的目录遍历清单参数（顶层化的恢复/排除清单）。
pub fn restore_roots(restore: &[String]) -> Vec<String> {
    topmost_paths(restore)
}

/// 收尾排除清单（去重、规范化、保留顺序）。
pub fn exclude_paths(excludes: &[String]) -> Vec<String> {
    clean_excludes(excludes)
}

/// 本地目标目录与远端 URL 的关系（对应原版 `read_local_kind` 的 six kinds）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalKind {
    /// 不存在，可直接检出。
    None,
    /// 存在且为空目录，可直接检出。
    Fresh,
    /// 同源工作副本，可增量更新。
    Same,
    /// 异源工作副本，必须拒绝。
    Other,
    /// 非空且不是工作副本，或读取失败。
    Unknown,
    /// 路径被普通文件占用。
    File,
}

impl LocalKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Fresh => "fresh",
            Self::Same => "same",
            Self::Other => "other",
            Self::Unknown => "unknown",
            Self::File => "file",
        }
    }

    /// 是否允许继续检出/更新。
    pub fn can_proceed(self) -> bool {
        matches!(self, Self::None | Self::Fresh | Self::Same)
    }

    pub fn is_update(self) -> bool {
        self == Self::Same
    }
}

/// 纯分类函数：`local_url` 来自 `svn info --xml`（非工作副本为 `None`）。
pub fn classify_local_kind(
    remote_url: &str,
    local_url: Option<&str>,
    exists: bool,
    is_dir: bool,
    is_empty: bool,
) -> LocalKind {
    if !exists {
        return LocalKind::None;
    }
    if !is_dir {
        return LocalKind::File;
    }
    match local_url {
        Some(local) => {
            if normalize_svn_url(local) == normalize_svn_url(remote_url) {
                LocalKind::Same
            } else {
                LocalKind::Other
            }
        }
        None => {
            if is_empty {
                LocalKind::Fresh
            } else {
                LocalKind::Unknown
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn depth_arguments_and_labels() {
        assert_eq!(Depth::Exclude.arg(), "exclude");
        assert_eq!(Depth::Immediates.arg(), "immediates");
        assert_eq!(Depth::Infinity.arg(), "infinity");
        assert_eq!(Depth::Exclude.label(), "排除");
    }

    #[test]
    fn tree_decisions_cover_exclude_expand_and_recursive() {
        let excludes = s(&["lib/Win", "lib/Mips", "docs/guide.md"]);
        assert_eq!(tree_decision("lib", &excludes), TreeDecision::Expand);
        assert_eq!(tree_decision("lib/Win", &excludes), TreeDecision::Exclude);
        assert_eq!(
            tree_decision("lib/Win/x64", &excludes),
            TreeDecision::Exclude
        );
        assert_eq!(tree_decision("docs", &excludes), TreeDecision::Expand);
        assert_eq!(tree_decision("src", &excludes), TreeDecision::Recursive);
        assert_eq!(
            tree_decision("docs/guide.md", &excludes),
            TreeDecision::Exclude
        );
        assert_eq!(
            tree_decision("readme.txt", &s(&[])),
            TreeDecision::Recursive
        );
    }

    #[test]
    fn restore_roots_and_exclude_paths_are_normalized() {
        assert_eq!(
            restore_roots(&s(&["lib/Win/x64", "lib/Win", "docs/guide.md", "docs"])),
            s(&["docs", "lib/Win"])
        );
        assert_eq!(
            exclude_paths(&s(&[" lib/Win/ ", "lib/Win", "./src//a.c", ""])),
            s(&["lib/Win", "src/a.c"])
        );
    }

    #[test]
    fn local_kind_classification_matrix() {
        assert_eq!(
            classify_local_kind("https://x/repo", None, false, false, false),
            LocalKind::None
        );
        assert_eq!(
            classify_local_kind("https://x/repo", None, true, false, false),
            LocalKind::File
        );
        assert_eq!(
            classify_local_kind("https://x/repo", None, true, true, true),
            LocalKind::Fresh
        );
        assert_eq!(
            classify_local_kind("https://x/repo", None, true, true, false),
            LocalKind::Unknown
        );
        assert_eq!(
            classify_local_kind("https://x/repo", Some("https://x/repo/"), true, true, false),
            LocalKind::Same
        );
        assert_eq!(
            classify_local_kind("https://x/repo", Some("https://x/other"), true, true, false),
            LocalKind::Other
        );
        assert!(LocalKind::Same.can_proceed() && LocalKind::Same.is_update());
        assert!(!LocalKind::Other.can_proceed());
        assert!(!LocalKind::Unknown.can_proceed());
        assert!(!LocalKind::File.can_proceed());
        assert_eq!(LocalKind::None.key(), "none");
    }
}
