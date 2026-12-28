//! 应用目录约定（配置、主题、凭据等）。
//!
//! 环境变量覆盖名与原 SVNWorkBench 保持一致，便于复用测试方式与迁移配置。

use std::ffi::OsString;
use std::path::PathBuf;

/// 应用名（同时用于配置目录、desktop 标识）。
pub const APP_NAME: &str = "SVNWorkBench";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    Linux,
    MacOs,
    Windows,
}

impl Platform {
    const CURRENT: Self = if cfg!(target_os = "macos") {
        Self::MacOs
    } else if cfg!(windows) {
        Self::Windows
    } else {
        Self::Linux
    };
}

fn non_empty(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn home_env() -> Option<OsString> {
    if cfg!(windows) {
        std::env::var_os("USERPROFILE")
            .filter(|v| !v.is_empty())
            .or_else(|| std::env::var_os("HOME"))
    } else {
        std::env::var_os("HOME")
    }
}

fn config_dir_for(
    platform: Platform,
    override_dir: Option<OsString>,
    xdg_config_home: Option<OsString>,
    home: Option<OsString>,
    appdata: Option<OsString>,
) -> PathBuf {
    if let Some(dir) = non_empty(override_dir) {
        return dir;
    }
    match platform {
        Platform::Linux => {
            if let Some(xdg) = non_empty(xdg_config_home) {
                return xdg.join(APP_NAME);
            }
            if let Some(home) = non_empty(home) {
                return home.join(".config").join(APP_NAME);
            }
            PathBuf::from(".config").join(APP_NAME)
        }
        Platform::MacOs => {
            let base = non_empty(home)
                .map(|home| home.join("Library").join("Application Support"))
                .unwrap_or_else(|| PathBuf::from("Library").join("Application Support"));
            base.join(APP_NAME)
        }
        Platform::Windows => {
            if let Some(appdata) = non_empty(appdata) {
                return appdata.join(APP_NAME);
            }
            let base = non_empty(home)
                .map(|home| home.join("AppData").join("Roaming"))
                .unwrap_or_else(|| PathBuf::from("AppData").join("Roaming"));
            base.join(APP_NAME)
        }
    }
}

/// 按 Linux/XDG 规则计算配置目录：`SVNWB_CONFIG_DIR` 优先；否则
/// `$XDG_CONFIG_HOME/SVNWorkBench`；再否则 `$HOME/.config/SVNWorkBench`。
pub fn config_dir_from(
    override_dir: Option<OsString>,
    xdg_config_home: Option<OsString>,
    home: Option<OsString>,
) -> PathBuf {
    config_dir_for(Platform::Linux, override_dir, xdg_config_home, home, None)
}

/// 当前用户的配置目录。
///
/// - Linux：`SVNWB_CONFIG_DIR` → `$XDG_CONFIG_HOME` → `$HOME/.config`
/// - macOS：`SVNWB_CONFIG_DIR` → `~/Library/Application Support/SVNWorkBench`
/// - Windows：`SVNWB_CONFIG_DIR` → `%APPDATA%\SVNWorkBench` → `%USERPROFILE%\AppData\Roaming\SVNWorkBench`
pub fn config_dir() -> PathBuf {
    config_dir_for(
        Platform::CURRENT,
        std::env::var_os("SVNWB_CONFIG_DIR"),
        std::env::var_os("XDG_CONFIG_HOME"),
        home_env(),
        std::env::var_os("APPDATA"),
    )
}

/// 自定义主题目录：`<配置目录>/themes`。
pub fn themes_dir() -> PathBuf {
    config_dir().join("themes")
}

fn current_user_from(
    platform: Platform,
    user: Option<String>,
    logname: Option<String>,
    username: Option<String>,
) -> String {
    let candidates = match platform {
        Platform::Windows => [username, user, logname],
        Platform::Linux | Platform::MacOs => [user, logname, username],
    };
    candidates
        .into_iter()
        .flatten()
        .find(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "user".to_owned())
}

/// 当前用户名（Unix 读 `USER` / `LOGNAME`，Windows 优先 `USERNAME`，缺省 `user`）。
pub fn current_user() -> String {
    current_user_from(
        Platform::CURRENT,
        std::env::var("USER").ok(),
        std::env::var("LOGNAME").ok(),
        std::env::var("USERNAME").ok(),
    )
}

fn subversion_auth_dir_for(
    platform: Platform,
    override_root: Option<OsString>,
    home: Option<OsString>,
    appdata: Option<OsString>,
) -> PathBuf {
    let root = non_empty(override_root).unwrap_or_else(|| match platform {
        Platform::Linux | Platform::MacOs => non_empty(home)
            .map(|home| home.join(".subversion"))
            .unwrap_or_else(|| PathBuf::from(".subversion")),
        Platform::Windows => non_empty(appdata)
            .map(|appdata| appdata.join("Subversion"))
            .or_else(|| {
                non_empty(home).map(|home| home.join("AppData").join("Roaming").join("Subversion"))
            })
            .unwrap_or_else(|| PathBuf::from("Subversion")),
    });
    root.join("auth").join("svn.simple")
}

/// 按 Unix 规则计算 SVN 凭据缓存目录：`SVNWB_SUBVERSION_DIR` 覆盖根目录，否则
/// `$HOME/.subversion`。
pub fn subversion_auth_dir_from(
    override_root: Option<OsString>,
    home: Option<OsString>,
) -> PathBuf {
    subversion_auth_dir_for(Platform::Linux, override_root, home, None)
}

/// 当前用户的 SVN 凭据缓存目录：Unix 为 `~/.subversion/auth/svn.simple`，Windows 为
/// `%APPDATA%\Subversion\auth\svn.simple`。
pub fn subversion_auth_dir() -> PathBuf {
    subversion_auth_dir_for(
        Platform::CURRENT,
        std::env::var_os("SVNWB_SUBVERSION_DIR"),
        home_env(),
        std::env::var_os("APPDATA"),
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
    fn macos_uses_application_support_and_ignores_xdg() {
        let dir = config_dir_for(
            Platform::MacOs,
            None,
            Some("/tmp/xdg".into()),
            Some("/Users/u".into()),
            Some("/tmp/appdata".into()),
        );
        assert_eq!(
            dir,
            PathBuf::from("/Users/u/Library/Application Support/SVNWorkBench")
        );
        let override_dir = config_dir_for(
            Platform::MacOs,
            Some("/tmp/custom".into()),
            None,
            Some("/Users/u".into()),
            None,
        );
        assert_eq!(override_dir, PathBuf::from("/tmp/custom"));
    }

    #[test]
    fn windows_uses_appdata_with_home_fallback() {
        let dir = config_dir_for(
            Platform::Windows,
            None,
            Some("/tmp/xdg".into()),
            Some(r"C:\Users\u".into()),
            Some(r"C:\Users\u\AppData\Roaming".into()),
        );
        assert_eq!(
            dir,
            PathBuf::from(r"C:\Users\u\AppData\Roaming").join(APP_NAME)
        );
        let fallback = config_dir_for(
            Platform::Windows,
            None,
            Some("/tmp/xdg".into()),
            Some(r"C:\Users\u".into()),
            None,
        );
        assert_eq!(
            fallback,
            PathBuf::from(r"C:\Users\u")
                .join("AppData")
                .join("Roaming")
                .join(APP_NAME)
        );
        let home_linux = config_dir_for(
            Platform::Linux,
            None,
            None,
            Some("/home/u".into()),
            Some("/ignored".into()),
        );
        assert_eq!(home_linux, PathBuf::from("/home/u/.config/SVNWorkBench"));
    }

    #[test]
    fn subversion_auth_dir_respects_override_and_home() {
        let dir = subversion_auth_dir_from(Some("/tmp/svn-home".into()), Some("/home/u".into()));
        assert_eq!(dir, PathBuf::from("/tmp/svn-home/auth/svn.simple"));
        let dir = subversion_auth_dir_from(None, Some("/home/u".into()));
        assert_eq!(dir, PathBuf::from("/home/u/.subversion/auth/svn.simple"));
    }

    #[test]
    fn subversion_auth_dir_follows_platform_convention() {
        let mac = subversion_auth_dir_for(
            Platform::MacOs,
            None,
            Some("/Users/u".into()),
            Some("/ignored".into()),
        );
        assert_eq!(mac, PathBuf::from("/Users/u/.subversion/auth/svn.simple"));

        let windows = subversion_auth_dir_for(
            Platform::Windows,
            None,
            Some(r"C:\Users\u".into()),
            Some(r"C:\Users\u\AppData\Roaming".into()),
        );
        assert_eq!(
            windows,
            PathBuf::from(r"C:\Users\u\AppData\Roaming")
                .join("Subversion")
                .join("auth")
                .join("svn.simple")
        );

        let fallback =
            subversion_auth_dir_for(Platform::Windows, None, Some(r"C:\Users\u".into()), None);
        assert_eq!(
            fallback,
            PathBuf::from(r"C:\Users\u")
                .join("AppData")
                .join("Roaming")
                .join("Subversion")
                .join("auth")
                .join("svn.simple")
        );

        let overridden = subversion_auth_dir_for(
            Platform::Windows,
            Some(r"D:\svn-auth".into()),
            Some(r"C:\Users\u".into()),
            Some(r"C:\Users\u\AppData\Roaming".into()),
        );
        assert_eq!(
            overridden,
            PathBuf::from(r"D:\svn-auth")
                .join("auth")
                .join("svn.simple")
        );
    }

    #[test]
    fn current_user_prefers_platform_variable() {
        assert_eq!(
            current_user_from(
                Platform::Linux,
                Some("alice".into()),
                Some("ignored".into()),
                Some("win-user".into())
            ),
            "alice"
        );
        assert_eq!(
            current_user_from(
                Platform::Linux,
                None,
                Some("fallback".into()),
                Some("win-user".into())
            ),
            "fallback"
        );
        assert_eq!(
            current_user_from(
                Platform::Windows,
                Some("ignored".into()),
                None,
                Some("win-user".into())
            ),
            "win-user"
        );
        assert_eq!(
            current_user_from(
                Platform::Windows,
                Some("fallback".into()),
                None,
                Some("  ".into())
            ),
            "fallback"
        );
    }
}
