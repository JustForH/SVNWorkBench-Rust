//! 仓库集合根（mod_dav_svn 网页索引）的 HTTP(S) 读取：优先复用 svn 缓存凭据，
//! 支持信任自签名证书（`-k`）。通过系统 `curl` 发起请求，避免引入额外 TLS 依赖。

use std::fmt;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;

use svnwb_core::auth::cached_credentials;
use svnwb_core::xml::{RepoIndexEntry, parse_repo_index};

use crate::process;

/// 集合根读取错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionError {
    /// 需要登录凭据（401/403，且缓存凭据不可用或无效）。
    NeedAuth(String),
    /// HTTPS 证书校验失败（未信任自签名证书）。
    CertError(String),
    Failed(String),
}

impl fmt::Display for CollectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeedAuth(msg) => write!(f, "集合根索引需要登录: {msg}"),
            Self::CertError(msg) => write!(f, "集合根 HTTPS 证书校验失败: {msg}"),
            Self::Failed(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for CollectionError {}

fn curl_config_user(username: &str, password: &str) -> String {
    let escaped_user = username.replace('\\', "\\\\").replace('"', "\\\"");
    let escaped_pass = password.replace('\\', "\\\\").replace('"', "\\\"");
    format!("user = \"{escaped_user}:{escaped_pass}\"\n")
}

fn curl_get(
    url: &str,
    insecure: bool,
    creds: Option<(&str, &str)>,
) -> Result<(u16, Vec<u8>, String), CollectionError> {
    let mut cmd = process::command("curl");
    cmd.args([
        "-sS",
        "-L",
        "--max-time",
        "30",
        "--max-filesize",
        "2097152",
        "--write-out",
        "\n%{http_code}",
    ]);
    if insecure {
        cmd.arg("-k");
    }
    if creds.is_some() {
        cmd.args(["-K", "-"]);
    }
    cmd.arg(url);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|err| CollectionError::Failed(format!("无法启动 curl 读取集合根索引: {err}")))?;
    if let Some((username, password)) = creds
        && let Some(mut stdin) = child.stdin.take()
    {
        let _ = stdin.write_all(curl_config_user(username, password).as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|err| CollectionError::Failed(format!("等待 curl 失败: {err}")))?;
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if !output.status.success() {
        let lower = stderr.to_lowercase();
        if lower.contains("certificate") || lower.contains("ssl") || lower.contains("ca ") {
            return Err(CollectionError::CertError(stderr));
        }
        if lower.contains("timed out") || lower.contains("could not resolve") {
            return Err(CollectionError::Failed(format!(
                "无法连接集合根地址: {stderr}"
            )));
        }
        return Err(CollectionError::Failed(format!(
            "读取集合根索引失败（curl 退出码 {:?}）: {stderr}",
            output.status.code()
        )));
    }
    let stdout = output.stdout;
    let Some(pos) = stdout.iter().rposition(|&b| b == b'\n') else {
        return Err(CollectionError::Failed(
            "curl 输出缺少 HTTP 状态码".to_owned(),
        ));
    };
    let body = stdout[..pos].to_vec();
    let code_text = String::from_utf8_lossy(&stdout[pos + 1..])
        .trim()
        .to_owned();
    let code = code_text
        .parse::<u16>()
        .map_err(|_| CollectionError::Failed(format!("无法解析 HTTP 状态码: {code_text}")))?;
    Ok((code, body, stderr))
}

/// 读取并解析仓库集合根索引。`auth_dir` 用于在同源匹配时复用 `svn.simple` 明文凭据。
pub fn fetch_collection_index(
    url: &str,
    trust_cert: bool,
    auth_dir: &Path,
) -> Result<Vec<RepoIndexEntry>, CollectionError> {
    fetch_collection_index_with_credentials(url, trust_cert, auth_dir, None)
}

/// 同 [`fetch_collection_index`]，但优先使用调用方提供的凭据（如登录弹窗输入），
/// 其次才回退到 `svn.simple` 明文缓存。
pub fn fetch_collection_index_with_credentials(
    url: &str,
    trust_cert: bool,
    auth_dir: &Path,
    credentials: Option<(&str, &str)>,
) -> Result<Vec<RepoIndexEntry>, CollectionError> {
    let (mut code, mut body, _) = curl_get(url, trust_cert, credentials)?;
    if code == 401 || code == 403 {
        if credentials.is_none()
            && let Some(cred) = cached_credentials(url, auth_dir)
        {
            let (retry_code, retry_body, _) =
                curl_get(url, trust_cert, Some((&cred.username, &cred.password)))?;
            code = retry_code;
            body = retry_body;
            if code == 200 {
                return parse_repo_index(&body, url).ok_or_else(|| {
                    CollectionError::Failed("服务器返回的不是仓库集合根索引".to_owned())
                });
            }
        }
        return Err(CollectionError::NeedAuth(format!("HTTP {code}")));
    }
    if code != 200 {
        return Err(CollectionError::Failed(format!(
            "读取集合根索引失败：HTTP {code}"
        )));
    }
    parse_repo_index(&body, url)
        .ok_or_else(|| CollectionError::Failed("服务器返回的不是仓库集合根索引".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curl_config_escapes_quotes() {
        let cfg = curl_config_user("alice", "p\"a\\ss");
        assert_eq!(cfg, "user = \"alice:p\\\"a\\\\ss\"\n");
    }
}
