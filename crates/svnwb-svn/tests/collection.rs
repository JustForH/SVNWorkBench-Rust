//! 仓库集合根 HTTP 索引读取测试（本地临时 HTTP 服务 + 系统 curl）。

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use svnwb_svn::collection::{CollectionError, fetch_collection_index};

const INDEX_XML: &str = r#"<?xml version="1.0"?>
<svn><index>
  <dir name="repo-a" href="repo-a/"/>
  <dir name="repo b" href="repo%20b/"/>
</index></svn>"#;

fn start_server() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_bg = Arc::clone(&hits);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 8192];
            let Ok(n) = stream.read(&mut buf) else {
                continue;
            };
            let request = String::from_utf8_lossy(&buf[..n]).to_lowercase();
            let first = request.lines().next().unwrap_or("");
            let path = first.split_whitespace().nth(1).unwrap_or("/");
            hits_bg.fetch_add(1, Ordering::SeqCst);
            let (status, extra, body) = if path == "/private" {
                if request.contains("authorization: basic ywxpy2u6c2vjcmv0") {
                    ("200 OK", "", INDEX_XML)
                } else {
                    (
                        "401 Unauthorized",
                        "WWW-Authenticate: Basic realm=\"test\"\r\n",
                        "auth required",
                    )
                }
            } else if path == "/html" {
                ("200 OK", "", "<html><body>not svn</body></html>")
            } else if path == "/missing" {
                ("404 Not Found", "", "missing")
            } else {
                ("200 OK", "", INDEX_XML)
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (format!("http://{addr}"), hits)
}

fn empty_auth_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "svnwb-collection-auth-{tag}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_auth(dir: &std::path::Path, realm_url: &str) {
    let text = format!(
        "K 8\nusername\nV 5\nalice\nK 8\npassword\nV 6\nsecret\nK 15\nsvn:realmstring\nV {} \n<{realm_url}> test repo\nEND\n",
        6 + realm_url.len()
    );
    // 长度字段只是格式占位；解析器按 K/V 行读取。
    fs::write(dir.join("cred"), text).unwrap();
}

#[test]
fn fetches_public_collection_index() {
    if !std::process::Command::new("curl")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("skipping: curl not installed");
        return;
    }
    let (base, hits) = start_server();
    let auth_dir = empty_auth_dir("public");
    let entries = fetch_collection_index(&format!("{base}/svn"), false, &auth_dir).expect("index");
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["repo-a", "repo b"]);
    assert_eq!(entries[0].url, format!("{base}/svn/repo-a"));
    assert_eq!(entries[1].url, format!("{base}/svn/repo%20b"));
    assert!(hits.load(Ordering::SeqCst) >= 1);
    let _ = fs::remove_dir_all(&auth_dir);
}

#[test]
fn reuses_cached_same_origin_credentials_on_401() {
    if !std::process::Command::new("curl")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("skipping: curl not installed");
        return;
    }
    let (base, _) = start_server();
    let auth_dir = empty_auth_dir("private");
    let url = format!("{base}/private");

    // 无缓存凭据 → NeedAuth
    let err = fetch_collection_index(&url, false, &auth_dir).unwrap_err();
    assert!(matches!(err, CollectionError::NeedAuth(_)), "{err:?}");

    // 同源缓存凭据 → 复用并成功
    write_auth(&auth_dir, &base);
    let entries = fetch_collection_index(&url, false, &auth_dir).expect("authorized index");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name, "repo-a");

    // 不同源的缓存凭据不能用于该地址
    let other_dir = empty_auth_dir("private-other");
    write_auth(&other_dir, "http://other.example.com:9999");
    let err = fetch_collection_index(&url, false, &other_dir).unwrap_err();
    assert!(matches!(err, CollectionError::NeedAuth(_)), "{err:?}");
    let _ = fs::remove_dir_all(&auth_dir);
    let _ = fs::remove_dir_all(&other_dir);
}

#[test]
fn html_and_missing_pages_fail_cleanly() {
    if !std::process::Command::new("curl")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("skipping: curl not installed");
        return;
    }
    let (base, _) = start_server();
    let auth_dir = empty_auth_dir("fail");
    let html = fetch_collection_index(&format!("{base}/html"), false, &auth_dir).unwrap_err();
    assert!(matches!(html, CollectionError::Failed(_)), "{html:?}");
    assert!(html.to_string().contains("不是仓库集合根索引"), "{html}");

    let missing = fetch_collection_index(&format!("{base}/missing"), false, &auth_dir).unwrap_err();
    assert!(matches!(missing, CollectionError::Failed(_)), "{missing:?}");
    assert!(missing.to_string().contains("404"), "{missing}");
    let _ = fs::remove_dir_all(&auth_dir);
}
