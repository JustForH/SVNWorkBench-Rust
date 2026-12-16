//! `~/.subversion/auth/svn.simple` 凭据缓存解析：列出、按同源匹配、删除。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::paths::{subversion_auth_dir, subversion_auth_dir_from};

/// 一条本地缓存的 SVN 登录凭据（文件名是散列值，不含明文）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credential {
    pub path: PathBuf,
    pub file: String,
    pub realm: String,
    pub username: String,
    /// 界面显示名：realm 为空时退回用户名/文件名。
    pub name: String,
}

/// 与某个 URL 同源的明文凭据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedCredential {
    pub username: String,
    pub password: String,
    pub realm: String,
}

/// 解析 svn 凭据文件（`K <长度>` / 值 / `V <长度>` / 值 的字段块）。
pub fn parse_auth_fields(text: &str) -> BTreeMap<String, String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = BTreeMap::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].starts_with("K ") && i + 1 < lines.len() {
            let key = lines[i + 1].to_owned();
            i += 2;
            if i + 1 < lines.len() && lines[i].starts_with("V ") {
                out.insert(key, lines[i + 1].to_owned());
                i += 2;
                continue;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn sorted_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    files
}

/// 列出缓存目录中的登录凭据；目录不存在返回空列表。
pub fn list_credentials(auth_dir: &Path) -> Vec<Credential> {
    let mut out = Vec::new();
    for path in sorted_files(auth_dir) {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let fields = parse_auth_fields(&text);
        let realm = fields
            .get("svn:realmstring")
            .map(|v| v.trim().to_owned())
            .unwrap_or_default();
        let username = fields
            .get("username")
            .map(|v| v.trim().to_owned())
            .unwrap_or_default();
        let file = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_owned();
        let name = if !realm.is_empty() {
            realm.clone()
        } else if !username.is_empty() {
            username.clone()
        } else {
            file.clone()
        };
        out.push(Credential {
            path,
            file,
            realm,
            username,
            name,
        });
    }
    out
}

/// 从 svn 认证域里取出第一个 http(s) URL（去掉尾部标点）。
pub fn realm_url(realm: &str) -> String {
    let mut best: Option<(usize, &'static str)> = None;
    for prefix in ["https://", "http://"] {
        if let Some(index) = realm.find(prefix)
            && best.is_none_or(|(current, _)| index < current)
        {
            best = Some((index, prefix));
        }
    }
    let Some((index, prefix)) = best else {
        return String::new();
    };
    let rest = &realm[index..];
    let tail = &rest[prefix.len()..];
    let end = tail
        .char_indices()
        .find(|(_, c)| c.is_whitespace() || *c == '<' || *c == '>')
        .map_or(tail.len(), |(idx, _)| idx);
    rest[..prefix.len() + end]
        .trim_end_matches(['.', ',', ';'])
        .to_owned()
}

fn parse_url_parts(url: &str) -> Option<(String, String, String, u16)> {
    let parsed = url::Url::parse(url).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    let host = parsed.host_str()?.to_ascii_lowercase();
    let port = parsed.port_or_known_default()?;
    Some((scheme, host, parsed.path().to_owned(), port))
}

/// 在缓存目录中查找与 `url` 同源（scheme + host + port）且带明文密码的凭据。
///
/// 只认 `svn.simple` 中真正有密码的条目；没有密码（交给系统密钥环）或不同源的一律不匹配，
/// 避免把 A 服务器的密码发给 B 服务器。
pub fn cached_credentials(url: &str, auth_dir: &Path) -> Option<CachedCredential> {
    let (target_scheme, target_host, _target_path, target_port) = parse_url_parts(url)?;
    for path in sorted_files(auth_dir) {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let fields = parse_auth_fields(&text);
        let realm = fields
            .get("svn:realmstring")
            .map(|v| v.trim().to_owned())
            .unwrap_or_default();
        let username = fields
            .get("username")
            .map(|v| v.trim().to_owned())
            .unwrap_or_default();
        let password = fields.get("password").cloned().unwrap_or_default();
        if username.is_empty() || password.is_empty() {
            continue;
        }
        let rurl = realm_url(&realm);
        if rurl.is_empty() {
            continue;
        }
        let Some((r_scheme, r_host, _r_path, r_port)) = parse_url_parts(&rurl) else {
            continue;
        };
        if r_host != target_host || r_scheme != target_scheme || r_port != target_port {
            continue;
        }
        return Some(CachedCredential {
            username,
            password,
            realm,
        });
    }
    None
}

/// 删除一条缓存凭据文件；svn 下次连接会重新询问用户名/密码。
pub fn delete_credential(path: &Path) -> std::io::Result<()> {
    fs::remove_file(path)
}

/// 默认缓存目录。
pub fn default_auth_dir() -> PathBuf {
    subversion_auth_dir()
}

/// 由环境值计算缓存目录（供测试/嵌入使用）。
pub fn auth_dir_from(
    override_root: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> PathBuf {
    subversion_auth_dir_from(override_root, home)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTH_ALICE: &str = "K 8\npasstype\nV 8\nsimple\nK 8\nusername\nV 5\nalice\nK 8\npassword\nV 6\nsecret\nK 15\nsvn:realmstring\nV 44\n<https://svn.example.com:8443> Example repo\nK 8\nsvnbitmap\nV 1\n1\nEND\n";
    const AUTH_NO_PASSWORD: &str = "K 8\nusername\nV 3\nbob\nK 15\nsvn:realmstring\nV 34\n<https://svn.example.com> repo\nEND\n";

    fn temp_auth_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "svnwb-auth-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_kv_fields() {
        let fields = parse_auth_fields(AUTH_ALICE);
        assert_eq!(fields.get("username").map(String::as_str), Some("alice"));
        assert_eq!(fields.get("password").map(String::as_str), Some("secret"));
        assert_eq!(
            fields.get("svn:realmstring").map(String::as_str),
            Some("<https://svn.example.com:8443> Example repo")
        );
        assert!(parse_auth_fields("garbage\nK 1\n").is_empty());
        assert!(parse_auth_fields("").is_empty());
    }

    #[test]
    fn lists_credentials_sorted_with_display_names() {
        let dir = temp_auth_dir("list");
        fs::write(dir.join("b-file"), AUTH_ALICE).unwrap();
        fs::write(dir.join("a-file"), AUTH_NO_PASSWORD).unwrap();
        fs::write(dir.join("c-file"), "not a credential").unwrap();
        let items = list_credentials(&dir);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].file, "a-file");
        assert_eq!(items[0].username, "bob");
        assert_eq!(items[0].name, "<https://svn.example.com> repo");
        assert_eq!(items[1].file, "b-file");
        assert_eq!(items[1].username, "alice");
        assert_eq!(items[1].name, "<https://svn.example.com:8443> Example repo");
        assert_eq!(items[2].name, "c-file");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn realm_url_extracts_first_http_url_and_trims_punctuation() {
        assert_eq!(
            realm_url("<https://svn.example.com:8443> Example repo"),
            "https://svn.example.com:8443"
        );
        assert_eq!(realm_url("http://host/svn, extra"), "http://host/svn");
        assert_eq!(realm_url("no url here"), "");
        assert_eq!(realm_url("x https://a/b. y http://c/d"), "https://a/b");
    }

    #[test]
    fn cached_credentials_match_same_origin_only() {
        let dir = temp_auth_dir("cached");
        fs::write(dir.join("a"), AUTH_NO_PASSWORD).unwrap();
        fs::write(dir.join("b"), AUTH_ALICE).unwrap();

        let hit = cached_credentials("https://svn.example.com:8443/svn/repo/trunk", &dir).unwrap();
        assert_eq!(hit.username, "alice");
        assert_eq!(hit.password, "secret");
        assert_eq!(hit.realm, "<https://svn.example.com:8443> Example repo");

        assert!(cached_credentials("https://svn.example.com/svn/repo", &dir).is_none());
        assert!(cached_credentials("http://svn.example.com:8443/svn/repo", &dir).is_none());
        assert!(cached_credentials("https://other.example.com:8443/svn/repo", &dir).is_none());
        assert!(cached_credentials("not a url", &dir).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_password_is_not_used_for_http_basic_auth() {
        let dir = temp_auth_dir("nopass");
        fs::write(dir.join("a"), AUTH_NO_PASSWORD).unwrap();
        assert!(cached_credentials("https://svn.example.com/svn/repo", &dir).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_credential_removes_file_and_missing_dir_is_empty() {
        let dir = temp_auth_dir("delete");
        let file = dir.join("a");
        fs::write(&file, AUTH_ALICE).unwrap();
        delete_credential(&file).unwrap();
        assert!(list_credentials(&dir).is_empty());
        assert!(list_credentials(Path::new("/nonexistent/svnwb/auth")).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn auth_dir_helper_uses_override() {
        let dir = auth_dir_from(Some("/tmp/fake-subversion".into()), None);
        assert_eq!(dir, PathBuf::from("/tmp/fake-subversion/auth/svn.simple"));
    }
}
