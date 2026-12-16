//! 仓库浏览后台服务：独立于主任务 Hub 的 `svn list` / `svn cat` / 集合根 HTTP 索引读取。

use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use svnwb_core::auth::cached_credentials;
use svnwb_core::paths::subversion_auth_dir;
use svnwb_core::urlutil::{join_url, looks_like_collection_error};
use svnwb_core::xml::{ListEntry, parse_list_xml};
use svnwb_svn::collection::fetch_collection_index;

/// 仓库浏览条目（目录/文件，含完整地址）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserItem {
    pub kind: String,
    pub name: String,
    pub revision: String,
    pub author: String,
    pub date: String,
    pub size: String,
    pub url: String,
}

impl BrowserItem {
    pub fn is_dir(&self) -> bool {
        self.kind == "dir"
    }

    fn from_list(url: &str, entry: ListEntry) -> Self {
        let item_url = join_url(url, &entry.name);
        Self {
            kind: entry.kind,
            name: entry.name,
            revision: entry.revision,
            author: entry.author,
            date: entry.date,
            size: entry.size,
            url: item_url,
        }
    }
}

/// 一次列表读取的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub items: Vec<BrowserItem>,
    pub collection: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserReply {
    Listed {
        url: String,
        result: Result<Listing, String>,
    },
    Cat {
        url: String,
        result: Result<Vec<u8>, String>,
    },
}

enum BrowserRequest {
    List { url: String, trust_cert: bool },
    Cat { url: String, trust_cert: bool },
}

/// 后台浏览服务；与主 Hub 相互独立，不会触发 BusyError。
pub struct BrowserService {
    tx: Sender<BrowserRequest>,
    rx: Receiver<BrowserReply>,
    inflight: usize,
}

impl Default for BrowserService {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserService {
    pub fn new() -> Self {
        let (req_tx, req_rx) = mpsc::channel::<BrowserRequest>();
        let (rep_tx, rep_rx) = mpsc::channel::<BrowserReply>();
        thread::spawn(move || {
            while let Ok(request) = req_rx.recv() {
                let reply = match request {
                    BrowserRequest::List { url, trust_cert } => {
                        let result = list_url(&url, trust_cert);
                        BrowserReply::Listed { url, result }
                    }
                    BrowserRequest::Cat { url, trust_cert } => {
                        let result = cat_url(&url, trust_cert);
                        BrowserReply::Cat { url, result }
                    }
                };
                if rep_tx.send(reply).is_err() {
                    break;
                }
            }
        });
        Self {
            tx: req_tx,
            rx: rep_rx,
            inflight: 0,
        }
    }

    pub fn list(&mut self, url: &str, trust_cert: bool) {
        if self
            .tx
            .send(BrowserRequest::List {
                url: url.to_owned(),
                trust_cert,
            })
            .is_ok()
        {
            self.inflight += 1;
        }
    }

    pub fn cat(&mut self, url: &str, trust_cert: bool) {
        if self
            .tx
            .send(BrowserRequest::Cat {
                url: url.to_owned(),
                trust_cert,
            })
            .is_ok()
        {
            self.inflight += 1;
        }
    }

    pub fn try_recv(&mut self) -> Option<BrowserReply> {
        match self.rx.try_recv() {
            Ok(reply) => {
                self.inflight = self.inflight.saturating_sub(1);
                Some(reply)
            }
            Err(_) => None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.inflight > 0
    }
}

fn trust_flags(trust_cert: bool) -> Vec<String> {
    if !trust_cert {
        return Vec::new();
    }
    let new_flag = Command::new("svn")
        .args(["help", "checkout"])
        .stdin(Stdio::null())
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).contains("--trust-server-cert-failures"))
        .unwrap_or(false);
    if new_flag {
        vec![
            "--trust-server-cert-failures=unknown-ca,cn-mismatch,expired,not-yet-valid,other"
                .into(),
        ]
    } else {
        vec!["--trust-server-cert".into()]
    }
}

fn svn_base(url: &str, trust_cert: bool) -> Command {
    let mut cmd = Command::new("svn");
    cmd.arg("--non-interactive");
    for flag in trust_flags(trust_cert) {
        cmd.arg(flag);
    }
    if let Some(cred) = cached_credentials(url, &subversion_auth_dir()) {
        cmd.args(["--username", &cred.username]);
        if !cred.password.is_empty() {
            cmd.args(["--password", &cred.password]);
        }
        cmd.arg("--no-auth-cache");
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn stderr_tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() <= 3 {
        lines.join("\n")
    } else {
        lines[lines.len() - 3..].join("\n")
    }
}

fn list_url(url: &str, trust_cert: bool) -> Result<Listing, String> {
    let output = svn_base(url, trust_cert)
        .args(["list", "--xml", url])
        .output()
        .map_err(|err| format!("无法运行 svn list: {err}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if output.status.success() {
        let entries = parse_list_xml(&stdout).map_err(|err| err.0)?;
        return Ok(Listing {
            items: entries
                .into_iter()
                .map(|entry| BrowserItem::from_list(url, entry))
                .collect(),
            collection: false,
        });
    }
    let combined = format!("{stderr}\n{stdout}");
    if looks_like_collection_error(&combined) {
        // 仓库集合根：回退到 mod_dav_svn 网页索引。
        let entries = fetch_collection_index(url, trust_cert, &subversion_auth_dir())
            .map_err(|err| format!("{err}"))?;
        return Ok(Listing {
            items: entries
                .into_iter()
                .map(|entry| BrowserItem {
                    kind: entry.kind,
                    name: entry.name,
                    revision: entry.revision,
                    author: entry.author,
                    date: entry.date,
                    size: entry.size,
                    url: entry.url,
                })
                .collect(),
            collection: true,
        });
    }
    Err(format!(
        "读取目录失败：\n{}",
        stderr_tail(stderr.as_bytes())
    ))
}

fn cat_url(url: &str, trust_cert: bool) -> Result<Vec<u8>, String> {
    let output = svn_base(url, trust_cert)
        .args(["cat", "--non-interactive", url])
        .output()
        .map_err(|err| format!("无法运行 svn cat: {err}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "读取文件内容失败：\n{}",
            stderr_tail(&output.stderr)
        ))
    }
}
