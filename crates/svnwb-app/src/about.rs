//! 应用信息：项目链接、版本更新检查与开源许可文本。

use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;
use std::time::Duration;

/// GitHub 项目仓库。
pub const REPOSITORY_URL: &str = "https://github.com/JustForH/SVNWorkBench-Rust";
/// GitHub Releases 页面（版本更新、历史版本与安装包）。
pub const RELEASES_URL: &str = "https://github.com/JustForH/SVNWorkBench-Rust/releases";
/// GitHub Releases 最新正式版本页面（重定向到具体 tag 页面）。
///
/// 不使用 `api.github.com`：匿名 API 有严格的每小时配额，共享出口 IP 很容易被 403 限流；
/// 网页入口会 302 到 `/releases/tag/<tag>`，可稳定取得最新正式版本号。
pub const LATEST_RELEASE_URL: &str =
    "https://github.com/JustForH/SVNWorkBench-Rust/releases/latest";
/// Gitee 镜像仓库。
pub const GITEE_URL: &str = "https://gitee.com/JustFor_H/SVNWorkBench-Rust";
/// 问题反馈入口。
pub const ISSUES_URL: &str = "https://github.com/JustForH/SVNWorkBench-Rust/issues";
/// 项目许可证全文（随二进制内嵌，无需安装目录中保留 LICENSE 文件）。
pub const LICENSE_TEXT: &str = include_str!("../../../LICENSE");
/// 第三方组件与商标声明全文。
pub const NOTICE_TEXT: &str = include_str!("../../../NOTICE");

/// 当前本地日期（`YYYY-MM-DD`），用于“每天首次启动检查一次更新”。
pub fn local_today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// 最新版本信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub name: String,
    pub html_url: String,
    pub published_at: String,
}

/// 当前平台对应的安装包下载信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallerDownload {
    /// 安装包文件名。
    pub file_name: String,
    /// 完整下载地址。
    pub url: String,
}

/// Linux 上当前运行方式对应的更新包类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxInstallKind {
    /// 以 AppImage 运行。
    AppImage,
    /// 通过 Debian/Ubuntu 软件包（`.deb`）安装。
    Deb,
    /// 未检测到明确安装方式（例如源码构建 / 开发目录直接运行），回退下载 `.deb`。
    Unknown,
}

/// 检测 Linux 下当前进程是 AppImage 还是 `.deb` 安装，供选择对应更新包。
///
/// AppImage 运行时设置的 `APPIMAGE`/`APPDIR` 环境变量优先；否则检查当前可执行文件
/// 是否由 dpkg 的 `svnworkbench` 包拥有。无法判定时返回 [`LinuxInstallKind::Unknown`]，
/// 下载时回退为 `.deb`。
pub fn detect_linux_install_kind() -> LinuxInstallKind {
    let appimage = std::env::var_os("APPIMAGE");
    let appdir = std::env::var_os("APPDIR");
    let exe = std::env::current_exe().ok();
    detect_linux_install_kind_from(
        appimage.as_deref(),
        appdir.as_deref(),
        exe.as_deref(),
        Path::new("/var/lib/dpkg/info"),
    )
}

fn detect_linux_install_kind_from(
    appimage: Option<&OsStr>,
    appdir: Option<&OsStr>,
    exe: Option<&Path>,
    dpkg_info_dir: &Path,
) -> LinuxInstallKind {
    if appimage.is_some_and(|value| !value.is_empty())
        || appdir.is_some_and(|value| !value.is_empty())
    {
        return LinuxInstallKind::AppImage;
    }
    if let Some(exe) = exe
        && dpkg_package_owns_exe(dpkg_info_dir, exe)
    {
        return LinuxInstallKind::Deb;
    }
    LinuxInstallKind::Unknown
}

fn dpkg_package_owns_exe(dpkg_info_dir: &Path, exe: &Path) -> bool {
    let exe_text = exe.to_string_lossy();
    let canonical_text = exe
        .canonicalize()
        .ok()
        .map(|path| path.to_string_lossy().into_owned());
    let owned = |path: &str| {
        path == exe_text.as_ref()
            || canonical_text
                .as_deref()
                .is_some_and(|canonical| path == canonical)
    };
    fn list_contains(path: &Path, owned: &impl Fn(&str) -> bool) -> bool {
        fs::read_to_string(path).is_ok_and(|text| text.lines().any(|line| owned(line.trim())))
    }
    let mut candidates = vec![dpkg_info_dir.join("svnworkbench.list")];
    if let Ok(entries) = fs::read_dir(dpkg_info_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name.starts_with("svnworkbench:") && name.ends_with(".list") {
                candidates.push(entry.path());
            }
        }
    }
    candidates.iter().any(|path| list_contains(path, &owned))
}

impl ReleaseInfo {
    /// 根据发布页面地址、当前平台及 Linux 安装方式推导安装包下载地址。
    pub fn installer_download(&self, linux_kind: LinuxInstallKind) -> Option<InstallerDownload> {
        installer_download_for(
            &self.tag_name,
            &self.html_url,
            std::env::consts::OS,
            std::env::consts::ARCH,
            linux_kind,
        )
    }
}

fn installer_download_for(
    tag: &str,
    html_url: &str,
    os: &str,
    arch: &str,
    linux_kind: LinuxInstallKind,
) -> Option<InstallerDownload> {
    let file_name = installer_asset_name_for(tag, os, arch, linux_kind)?;
    let clean = html_url.split(['?', '#']).next()?.trim_end_matches('/');
    let base = clean.rsplit_once("/releases/tag/")?.0;
    let tag = clean.rsplit_once("/releases/tag/")?.1;
    let url = format!("{base}/releases/download/{tag}/{file_name}");
    is_safe_url(&url).then_some(InstallerDownload { file_name, url })
}

/// 按发布标签、操作系统、CPU 架构与 Linux 安装方式推导安装包文件名。
///
/// 文件名与 `.github/workflows/release.yml` 的产物保持一致；未知平台返回 `None`。
/// Linux 的 `Deb` 与无法判定的 `Unknown` 对应 `.deb`，`AppImage` 对应 AppImage。
pub fn installer_asset_name_for(
    tag: &str,
    os: &str,
    arch: &str,
    linux_kind: LinuxInstallKind,
) -> Option<String> {
    let tag = tag.trim();
    let version = tag
        .strip_prefix('v')
        .or_else(|| tag.strip_prefix('V'))
        .unwrap_or(tag);
    if version.is_empty() || version.contains(['/', '\\']) {
        return None;
    }
    let arch = match arch {
        "arm64" => "aarch64",
        other => other,
    };
    let name = match (os, arch) {
        ("linux", "x86_64") => match linux_kind {
            LinuxInstallKind::AppImage => {
                format!("SVNWorkBench-{version}-linux-x86_64.AppImage")
            }
            LinuxInstallKind::Deb | LinuxInstallKind::Unknown => {
                format!("svnworkbench-linux_{version}-1_amd64.deb")
            }
        },
        ("linux", "aarch64") => match linux_kind {
            LinuxInstallKind::AppImage => {
                format!("SVNWorkBench-{version}-linux-aarch64.AppImage")
            }
            LinuxInstallKind::Deb | LinuxInstallKind::Unknown => {
                format!("svnworkbench-linux_{version}-1_arm64.deb")
            }
        },
        ("macos", "aarch64") => {
            format!("SVNWorkBench-{version}-macos-aarch64.zip")
        }
        ("macos", "x86_64") => {
            format!("SVNWorkBench-{version}-macos-x86_64.zip")
        }
        ("windows", "x86_64") => {
            format!("SVNWorkBench-{version}-windows-x86_64.zip")
        }
        _ => return None,
    };
    Some(name)
}

fn user_agent() -> String {
    format!("JustForH/SVNWorkBench-Rust/{}", env!("CARGO_PKG_VERSION"))
}

/// 后台下载安装包到 `dest`；先写入同目录 `.part` 临时文件，完成后原子替换。
///
/// `progress` 会在下载过程中收到已写入的字节数，可能被反复调用。应在后台线程调用。
pub fn download_installer(url: &str, dest: &Path, progress: impl Fn(u64)) -> Result<(), String> {
    if !is_safe_url(url) {
        return Err("安装包地址必须使用 http(s)".to_owned());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("无法创建下载目录：{err}"))?;
    }
    let mut part_os = dest.as_os_str().to_os_string();
    part_os.push(".part");
    let part = PathBuf::from(part_os);
    let _ = fs::remove_file(&part);

    let mut cmd = svnwb_svn::process::command("curl");
    cmd.args([
        "-fL",
        "--silent",
        "--show-error",
        "--connect-timeout",
        "10",
        "--max-time",
        "1800",
        "--retry",
        "2",
        "--retry-delay",
        "2",
    ]);
    cmd.arg("-H").arg(format!("User-Agent: {}", user_agent()));
    cmd.arg("-o").arg(&part).arg(url);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|err| format!("无法启动 curl 下载安装包：{err}"))?;

    let mut last_report = 0u64;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                let bytes = fs::metadata(&part).map(|meta| meta.len()).unwrap_or(0);
                if bytes != last_report {
                    last_report = bytes;
                    progress(bytes);
                }
                thread::sleep(Duration::from_millis(120));
            }
            Err(err) => break Err(format!("等待安装包下载失败：{err}")),
        }
    };
    let status = match status {
        Ok(status) => status,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&part);
            return Err(err);
        }
    };
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    if !status.success() {
        let _ = fs::remove_file(&part);
        let stderr = stderr.trim();
        return Err(match status.code() {
            Some(code) if !stderr.is_empty() => {
                format!("下载安装包失败（curl 退出码 {code}）：{stderr}")
            }
            Some(code) => format!("下载安装包失败（curl 退出码 {code}）"),
            None => "下载安装包失败：curl 被信号终止".to_owned(),
        });
    }
    let bytes = fs::metadata(&part).map(|meta| meta.len()).unwrap_or(0);
    if bytes == 0 {
        let _ = fs::remove_file(&part);
        return Err("下载安装包失败：服务器返回空文件".to_owned());
    }
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&part, dest).map_err(|err| {
        let _ = fs::remove_file(&part);
        format!("保存安装包失败：{err}")
    })?;
    #[cfg(unix)]
    if dest
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("AppImage"))
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dest, fs::Permissions::from_mode(0o755));
    }
    progress(bytes);
    Ok(())
}

/// 链接是否允许交给系统默认浏览器打开。
///
/// 仅接受 http/https，避免把 `file:`、`javascript:` 等危险地址交给 Shell。
pub fn is_safe_url(url: &str) -> bool {
    let url = url.trim();
    !url.is_empty()
        && !url.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        && (url.starts_with("https://") || url.starts_with("http://"))
}

/// 从最终跳转地址解析最新正式版本，要求地址包含 `/releases/tag/<tag>`。
pub fn parse_latest_release_url(effective_url: &str) -> Result<ReleaseInfo, String> {
    let url = effective_url.trim();
    if !is_safe_url(url) {
        return Err("最新版本跳转地址无效".to_owned());
    }
    let Some((_, tail)) = url.split_once("/releases/tag/") else {
        return Err("未找到最新正式版本，请确认仓库已发布 Release".to_owned());
    };
    let tag_name = tail
        .split(['?', '#'])
        .next()
        .unwrap_or(tail)
        .trim_end_matches('/')
        .trim();
    if tag_name.is_empty() {
        return Err("版本发布信息缺少版本号".to_owned());
    }
    Ok(ReleaseInfo {
        tag_name: tag_name.to_owned(),
        name: String::new(),
        html_url: url.to_owned(),
        published_at: String::new(),
    })
}

/// 通过系统 `curl` 跟随最新版本页面的 302 跳转读取 tag；应在后台线程调用。
pub fn fetch_latest_release(url: &str) -> Result<ReleaseInfo, String> {
    if !is_safe_url(url) {
        return Err("更新地址必须使用 http(s)".to_owned());
    }
    let mut cmd = svnwb_svn::process::command("curl");
    cmd.args(["-sS", "-L", "--connect-timeout", "5", "--max-time", "15"]);
    cmd.arg("-H").arg("Accept: text/html,application/xhtml+xml");
    cmd.arg("-H").arg(format!("User-Agent: {}", user_agent()));
    cmd.arg("-o")
        .arg(if cfg!(windows) { "NUL" } else { "/dev/null" });
    cmd.args(["--write-out", "\n%{http_code}\n%{url_effective}"]);
    cmd.arg(url);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = cmd
        .output()
        .map_err(|err| format!("无法启动 curl 检查更新：{err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(match output.status.code() {
            Some(code) if !stderr.is_empty() => {
                format!("检查更新失败（curl 退出码 {code}）：{stderr}")
            }
            Some(code) => format!("检查更新失败（curl 退出码 {code}）"),
            None => "检查更新失败：curl 被信号终止".to_owned(),
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stdout.lines().rev();
    let Some(effective_url) = lines.next().map(str::trim).filter(|line| !line.is_empty()) else {
        return Err("检查更新失败：curl 输出缺少跳转地址".to_owned());
    };
    let Some(status_text) = lines.next().map(str::trim).filter(|line| !line.is_empty()) else {
        return Err("检查更新失败：curl 输出缺少 HTTP 状态码".to_owned());
    };
    let status = status_text
        .parse::<u16>()
        .map_err(|_| format!("检查更新失败：无法解析 HTTP 状态码 {status_text}"))?;
    if status != 200 {
        return Err(format!("GitHub 返回 HTTP {status}"));
    }
    parse_latest_release_url(effective_url)
}

/// `latest` 是否比 `current` 更新。无法解析版本号时返回 `false`。
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some(current), Some(latest)) => {
            compare_versions(&latest, &current) == std::cmp::Ordering::Greater
        }
        _ => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Version {
    numbers: Vec<u64>,
    prerelease: Option<String>,
}

fn parse_version(raw: &str) -> Option<Version> {
    let raw = raw.trim();
    let raw = raw
        .strip_prefix('v')
        .or_else(|| raw.strip_prefix('V'))
        .unwrap_or(raw);
    let (core, rest) = match raw.split_once('-') {
        Some((core, prerelease)) => (core, Some(prerelease)),
        None => (raw, None),
    };
    let core = core.split('+').next().unwrap_or(core);
    let numbers = core
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    if numbers.is_empty() || core.is_empty() {
        return None;
    }
    let prerelease = rest
        .map(|pre| pre.split('+').next().unwrap_or(pre).trim().to_owned())
        .filter(|pre| !pre.is_empty());
    Some(Version {
        numbers,
        prerelease,
    })
}

fn compare_versions(a: &Version, b: &Version) -> std::cmp::Ordering {
    let len = a.numbers.len().max(b.numbers.len());
    for i in 0..len {
        let left = a.numbers.get(i).copied().unwrap_or(0);
        let right = b.numbers.get(i).copied().unwrap_or(0);
        match left.cmp(&right) {
            std::cmp::Ordering::Equal => {}
            other => return other,
        }
    }
    match (&a.prerelease, &b.prerelease) {
        (None, None) => std::cmp::Ordering::Equal,
        // 正式版高于同版本号的预发布版。
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(left), Some(right)) => left.cmp(right),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_prefixes_and_prereleases() {
        assert!(is_newer_version("0.11.0", "v0.12.0"));
        assert!(is_newer_version("v0.11.0", "0.11.1"));
        assert!(is_newer_version("0.11.0", "v0.12.0-beta.1"));
        assert!(!is_newer_version("0.11.0", "v0.11.0"));
        assert!(!is_newer_version("0.11.0", "v0.11"));
        assert!(!is_newer_version("0.11.0", "v0.10.9"));
        assert!(!is_newer_version("0.11.0", "v0.11.0-beta.1"));
        assert!(!is_newer_version("0.11.0", "nightly"));
    }

    #[test]
    fn parse_latest_release_url_extracts_tag_and_rejects_non_release_urls() {
        let info = parse_latest_release_url(
            "https://github.com/JustForH/SVNWorkBench-Rust/releases/tag/v0.12.0",
        )
        .unwrap();
        assert_eq!(info.tag_name, "v0.12.0");
        assert!(info.html_url.ends_with("/releases/tag/v0.12.0"));

        let info = parse_latest_release_url(
            "http://127.0.0.1:8080/JustForH/SVNWorkBench-Rust/releases/tag/v9.9.9?foo=1",
        )
        .unwrap();
        assert_eq!(info.tag_name, "v9.9.9");

        assert!(
            parse_latest_release_url("https://github.com/JustForH/SVNWorkBench-Rust/releases")
                .unwrap_err()
                .contains("Release")
        );
        assert!(parse_latest_release_url("file:///etc/passwd").is_err());
        assert!(
            parse_latest_release_url("https://github.com/JustForH/SVNWorkBench-Rust/releases/tag/")
                .is_err()
        );
    }

    #[test]
    fn installer_asset_names_match_release_artifacts() {
        assert_eq!(
            installer_asset_name_for("v0.12.0", "linux", "x86_64", LinuxInstallKind::AppImage)
                .as_deref(),
            Some("SVNWorkBench-0.12.0-linux-x86_64.AppImage")
        );
        assert_eq!(
            installer_asset_name_for("v0.12.0", "linux", "x86_64", LinuxInstallKind::Deb)
                .as_deref(),
            Some("svnworkbench-linux_0.12.0-1_amd64.deb")
        );
        assert_eq!(
            installer_asset_name_for("0.12.0", "linux", "aarch64", LinuxInstallKind::Deb)
                .as_deref(),
            Some("svnworkbench-linux_0.12.0-1_arm64.deb")
        );
        assert_eq!(
            installer_asset_name_for("0.12.0", "linux", "aarch64", LinuxInstallKind::AppImage)
                .as_deref(),
            Some("SVNWorkBench-0.12.0-linux-aarch64.AppImage")
        );
        assert_eq!(
            installer_asset_name_for("v0.12.0", "linux", "arm64", LinuxInstallKind::Unknown)
                .as_deref(),
            Some("svnworkbench-linux_0.12.0-1_arm64.deb")
        );
        assert_eq!(
            installer_asset_name_for("v0.12.0", "macos", "aarch64", LinuxInstallKind::Deb)
                .as_deref(),
            Some("SVNWorkBench-0.12.0-macos-aarch64.zip")
        );
        assert_eq!(
            installer_asset_name_for("v0.12.0", "macos", "x86_64", LinuxInstallKind::Unknown)
                .as_deref(),
            Some("SVNWorkBench-0.12.0-macos-x86_64.zip")
        );
        assert_eq!(
            installer_asset_name_for("v0.12.0", "windows", "x86_64", LinuxInstallKind::Unknown)
                .as_deref(),
            Some("SVNWorkBench-0.12.0-windows-x86_64.zip")
        );
        assert!(
            installer_asset_name_for("v0.12.0", "linux", "riscv64", LinuxInstallKind::AppImage)
                .is_none()
        );
        assert!(installer_asset_name_for("", "linux", "x86_64", LinuxInstallKind::Deb).is_none());
    }

    #[test]
    fn installer_download_url_uses_matching_release_tag() {
        let asset = installer_download_for(
            "v0.12.0",
            "https://github.com/JustForH/SVNWorkBench-Rust/releases/tag/v0.12.0",
            "linux",
            "x86_64",
            LinuxInstallKind::Deb,
        )
        .unwrap();
        assert_eq!(asset.file_name, "svnworkbench-linux_0.12.0-1_amd64.deb");
        assert_eq!(
            asset.url,
            "https://github.com/JustForH/SVNWorkBench-Rust/releases/download/v0.12.0/svnworkbench-linux_0.12.0-1_amd64.deb"
        );
        let local = installer_download_for(
            "v9.9.9",
            "http://127.0.0.1:8080/JustForH/SVNWorkBench-Rust/releases/tag/v9.9.9?x=1",
            "windows",
            "x86_64",
            LinuxInstallKind::Unknown,
        )
        .unwrap();
        assert_eq!(
            local.url,
            "http://127.0.0.1:8080/JustForH/SVNWorkBench-Rust/releases/download/v9.9.9/SVNWorkBench-9.9.9-windows-x86_64.zip"
        );
    }

    #[test]
    fn linux_install_kind_detects_appimage_and_dpkg_package() {
        let tmp = std::env::temp_dir().join(format!(
            "svnwb-dpkg-info-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&tmp).unwrap();
        let exe = tmp.join("usr-bin-svnworkbench");
        fs::write(&exe, b"fake").unwrap();

        // APPIMAGE / APPDIR 环境变量优先判定为 AppImage。
        assert_eq!(
            detect_linux_install_kind_from(
                Some(OsStr::new("/opt/SVNWorkBench.AppImage")),
                None,
                Some(&exe),
                &tmp
            ),
            LinuxInstallKind::AppImage
        );
        assert_eq!(
            detect_linux_install_kind_from(
                None,
                Some(OsStr::new("/tmp/.mount_SVN")),
                Some(&exe),
                &tmp
            ),
            LinuxInstallKind::AppImage
        );
        // 未被 dpkg 列表拥有时为未知。
        assert_eq!(
            detect_linux_install_kind_from(None, None, Some(&exe), &tmp),
            LinuxInstallKind::Unknown
        );
        // 当前可执行文件出现在 svnworkbench.list 中则判定为 deb 安装。
        fs::write(
            tmp.join("svnworkbench.list"),
            format!("/usr/bin/svnworkbench\n{}\n", exe.display()),
        )
        .unwrap();
        assert_eq!(
            detect_linux_install_kind_from(None, None, Some(&exe), &tmp),
            LinuxInstallKind::Deb
        );
        // 也支持多架构包名 svnworkbench:amd64.list。
        fs::remove_file(tmp.join("svnworkbench.list")).unwrap();
        fs::write(
            tmp.join("svnworkbench:amd64.list"),
            format!("{}\n", exe.display()),
        )
        .unwrap();
        assert_eq!(
            detect_linux_install_kind_from(None, None, Some(&exe), &tmp),
            LinuxInstallKind::Deb
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn download_installer_rejects_non_http_url() {
        let dir = std::env::temp_dir().join(format!("svnwb-download-test-{}", std::process::id()));
        let err = download_installer("file:///etc/passwd", &dir.join("x"), |_| {}).unwrap_err();
        assert!(err.contains("http"));
    }

    #[test]
    fn safe_url_only_allows_http_and_https() {
        assert!(is_safe_url("https://github.com/JustForH/SVNWorkBench-Rust"));
        assert!(is_safe_url("http://127.0.0.1:8080/releases/latest"));
        assert!(!is_safe_url(""));
        assert!(!is_safe_url("file:///etc/passwd"));
        assert!(!is_safe_url("javascript:alert(1)"));
        assert!(!is_safe_url("https://example.com/a b"));
        assert!(!is_safe_url("https://example.com/\nnext"));
    }
}
