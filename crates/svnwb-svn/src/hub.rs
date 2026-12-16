//! 单任务调度 Hub：同一时刻只运行一个主任务，事件经 mpsc 推送给界面。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use svnwb_core::paths::log_dir;
use svnwb_core::urlutil::safe_filename;

use crate::command::SvnOp;
use crate::runner::{Runner, utc_stamp_compact};
use crate::types::{Event, Reply, StartError};

/// Hub 的运行配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubOptions {
    /// 是否默认信任服务器证书（来自配置 `trust_server_cert`）。
    pub trust_server_cert: bool,
    /// 运行日志目录（默认 `/tmp/SVNWorkBench-<user>/logs/` 或 `SVNWB_LOG_DIR`）。
    pub log_dir: PathBuf,
    /// svn 可执行文件（默认 `svn`；测试可注入假脚本）。
    pub svn_bin: String,
}

impl Default for HubOptions {
    fn default() -> Self {
        Self {
            trust_server_cert: false,
            log_dir: log_dir(),
            svn_bin: "svn".to_owned(),
        }
    }
}

impl HubOptions {
    pub fn with_log_dir(log_dir: impl Into<PathBuf>) -> Self {
        Self {
            log_dir: log_dir.into(),
            ..Self::default()
        }
    }
}

/// 任务调度器。事件通过 [`Hub::try_recv`] / [`Hub::recv_timeout`] 取出。
pub struct Hub {
    tx: Sender<Event>,
    rx: Receiver<Event>,
    reply_tx: Option<Sender<Reply>>,
    busy: Arc<AtomicBool>,
    cancel: Option<Arc<AtomicBool>>,
    handle: Option<JoinHandle<()>>,
    next_run_id: u64,
    options: HubOptions,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub")
            .field("busy", &self.busy.load(Ordering::SeqCst))
            .field("next_run_id", &self.next_run_id)
            .field("options", &self.options)
            .finish()
    }
}

impl Hub {
    pub fn new(options: HubOptions) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            reply_tx: None,
            busy: Arc::new(AtomicBool::new(false)),
            cancel: None,
            handle: None,
            next_run_id: 0,
            options,
        }
    }

    /// 当前配置。
    pub fn options(&self) -> &HubOptions {
        &self.options
    }

    /// 修改默认信任证书选项（供配置变更后调用）。
    pub fn set_trust_server_cert(&mut self, trust: bool) {
        self.options.trust_server_cert = trust;
    }

    /// 是否已有任务在运行。
    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    /// 启动一个任务；已有任务时返回 [`StartError::Busy`]，参数不合法返回 [`StartError::Invalid`]。
    pub fn start(&mut self, op: SvnOp) -> Result<u64, StartError> {
        if self.is_busy() {
            return Err(StartError::Busy(
                "已有任务在运行，请先等待完成或取消".to_owned(),
            ));
        }
        op.validate().map_err(StartError::Invalid)?;

        // 上一个任务已经发完 Done，join 不会阻塞。
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }

        self.next_run_id += 1;
        let run_id = self.next_run_id;
        let cancel = Arc::new(AtomicBool::new(false));
        let busy = Arc::clone(&self.busy);
        let target = safe_filename(&op.target_name());
        let mode = op.mode_key();
        let stamp = utc_stamp_compact();
        let base_log = self
            .options
            .log_dir
            .join(format!("{stamp}_{target}_{mode}.log"));
        let log_path = if base_log.exists() {
            self.options
                .log_dir
                .join(format!("{stamp}_{target}_{mode}_{run_id}.log"))
        } else {
            base_log
        };

        let (reply_tx, reply_rx) = mpsc::channel();
        self.reply_tx = Some(reply_tx);
        self.cancel = Some(Arc::clone(&cancel));
        let tx = self.tx.clone();
        let svn_bin = self.options.svn_bin.clone();
        let trust = self.options.trust_server_cert;

        busy.store(true, Ordering::SeqCst);
        let worker = thread::spawn(move || {
            let runner = Runner::new(
                run_id,
                svn_bin,
                cancel,
                tx.clone(),
                reply_rx,
                &log_path,
                &target,
                mode,
                trust,
            );
            let result = runner.run(&op);
            // 先清 busy 再发 Done：界面收到 Done 后可立刻启动下一个任务。
            busy.store(false, Ordering::SeqCst);
            let _ = tx.send(Event::Done {
                run_id,
                result,
                log_path,
            });
        });
        self.handle = Some(worker);
        Ok(run_id)
    }

    /// 请求取消当前任务（终止 svn 子进程）。
    pub fn cancel(&self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    /// 把认证/证书答复送给正在等待的任务；没有等待中的请求时返回 false。
    pub fn respond(&mut self, reply: Reply) -> bool {
        match &self.reply_tx {
            Some(tx) => tx.send(reply).is_ok(),
            None => false,
        }
    }

    /// 非阻塞取出一个事件。
    pub fn try_recv(&self) -> Option<Event> {
        self.rx.try_recv().ok()
    }

    /// 取出全部已到达的事件。
    pub fn drain(&self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            events.push(event);
        }
        events
    }

    /// 带超时等待一个事件（集成测试与阶段 3 的事件循环使用）。
    pub fn recv_timeout(&self, timeout: Duration) -> Result<Event, RecvTimeoutError> {
        self.rx.recv_timeout(timeout)
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_hub_is_idle_and_rejects_invalid_ops() {
        let mut hub = Hub::new(HubOptions::with_log_dir("/tmp/svnwb-hub-test-logs"));
        assert!(!hub.is_busy());
        assert!(!hub.respond(Reply::Cancel));
        let err = hub.start(SvnOp::Status { wc: PathBuf::new() }).unwrap_err();
        assert!(matches!(err, StartError::Invalid(_)));
        assert!(!hub.is_busy());
    }

    #[test]
    fn busy_error_message_matches_original() {
        let err = StartError::Busy("已有任务在运行，请先等待完成或取消".to_owned());
        assert_eq!(err.to_string(), "已有任务在运行，请先等待完成或取消");
    }
}
