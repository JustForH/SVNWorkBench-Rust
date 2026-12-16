//! 应用目录约定（配置、主题、日志等）。
//!
//! 环境变量覆盖名与原 SVNWorkBench 保持一致，便于复用测试方式与迁移配置。

use std::ffi::OsString;
use std::path::PathBuf;

/// 应用名（同时用于配置目录、desktop 标识）。
pub const APP_NAME: &str = "SVNWorkBench";

fn non_empty(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// 由环境变量计算配置目录：`SVNWB_CONFIG_DIR` 优先；否则 `$XDG_CONFIG_HOME/SVNWorkBench`；
/// 再否则 `$HOME/.config/SVNWorkBench`。
pub fn config_dir_from(
    override_dir: Option<OsString>,
    xdg_config_home: Option<OsString>,
    home: Option<OsString>,
) -> PathBuf {
    if let Some(dir) = non_empty(override_dir) {
        return dir;
    }
    if let Some(xdg) = non_empty(xdg_config_home) {
        return xdg.join(APP_NAME);
    }
    if let Some(home) = non_empty(home) {
        return home.join(".config").join(APP_NAME);
    }
    PathBuf::from(".config").join(APP_NAME)
}

/// 当前用户的配置目录。
pub fn config_dir() -> PathBuf {
    config_dir_from(
        std::env::var_os("SVNWB_CONFIG_DIR"),
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

/// 自定义主题目录：`<配置目录>/themes`。
pub fn themes_dir() -> PathBuf {
    config_dir().join("themes")
}

/// 当前用户名（`USER` / `LOGNAME`，缺省 `user`）。
pub fn current_user() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "user".to_owned())
}

/// 由环境值计算运行日志目录：`SVNWB_LOG_DIR` 优先；否则 `<临时目录>/SVNWorkBench-<user>/logs`。
pub fn log_dir_from(override_dir: Option<OsString>, temp_root: PathBuf, user: &str) -> PathBuf {
    if let Some(dir) = non_empty(override_dir) {
        return dir;
    }
    let safe_user: String = user
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe_user = if safe_user.is_empty() {
        "user".to_owned()
    } else {
        safe_user
    };
    temp_root
        .join(format!("{APP_NAME}-{safe_user}"))
        .join("logs")
}

/// 当前用户的运行日志目录。
pub fn log_dir() -> PathBuf {
    log_dir_from(
        std::env::var_os("SVNWB_LOG_DIR"),
        std::env::temp_dir(),
        &current_user(),
    )
}

/// 由环境值计算 SVN 凭据缓存目录：`SVNWB_SUBVERSION_DIR` 覆盖 `.subversion` 根目录。
pub fn subversion_auth_dir_from(
    override_root: Option<OsString>,
    home: Option<OsString>,
) -> PathBuf {
    let root = non_empty(override_root)
        .or_else(|| non_empty(home).map(|home| home.join(".subversion")))
        .unwrap_or_else(|| PathBuf::from(".subversion"));
    root.join("auth").join("svn.simple")
}

/// 当前用户的 `~/.subversion/auth/svn.simple` 目录。
pub fn subversion_auth_dir() -> PathBuf {
    subversion_auth_dir_from(
        std::env::var_os("SVNWB_SUBVERSION_DIR"),
        std::env::var_os("HOME"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_wins_over_xdg_and_home() {
        let dir = config_dir_from(
            Some("/tmp/custom".into()),
            Some("/tmp/xdg".into()),
            Some("/home/u".into()),
        );
        assert_eq!(dir, PathBuf::from("/tmp/custom"));
    }

    #[test]
    fn xdg_is_respected() {
        let dir = config_dir_from(None, Some("/tmp/xdg".into()), Some("/home/u".into()));
        assert_eq!(dir, PathBuf::from("/tmp/xdg/SVNWorkBench"));
    }

    #[test]
    fn falls_back_to_home_dot_config() {
        let dir = config_dir_from(None, None, Some("/home/u".into()));
        assert_eq!(dir, PathBuf::from("/home/u/.config/SVNWorkBench"));
    }

    #[test]
    fn empty_override_is_ignored() {
        let dir = config_dir_from(Some("".into()), None, Some("/home/u".into()));
        assert_eq!(dir, PathBuf::from("/home/u/.config/SVNWorkBench"));
    }

    #[test]
    fn log_dir_uses_override_or_user_scoped_tmp() {
        let dir = log_dir_from(Some("/tmp/custom-logs".into()), "/tmp".into(), "alice");
        assert_eq!(dir, PathBuf::from("/tmp/custom-logs"));
        let dir = log_dir_from(None, "/tmp".into(), "alice");
        assert_eq!(dir, PathBuf::from("/tmp/SVNWorkBench-alice/logs"));
        let dir = log_dir_from(None, "/tmp".into(), "a/b c");
        assert_eq!(dir, PathBuf::from("/tmp/SVNWorkBench-a_b_c/logs"));
    }

    #[test]
    fn subversion_auth_dir_respects_override_and_home() {
        let dir = subversion_auth_dir_from(Some("/tmp/svn-home".into()), Some("/home/u".into()));
        assert_eq!(dir, PathBuf::from("/tmp/svn-home/auth/svn.simple"));
        let dir = subversion_auth_dir_from(None, Some("/home/u".into()));
        assert_eq!(dir, PathBuf::from("/home/u/.subversion/auth/svn.simple"));
    }
}
