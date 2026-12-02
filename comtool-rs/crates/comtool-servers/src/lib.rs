//! comtool-servers：TFTP / FTP / HTTP 文件服务器，行为对齐 C# 版同名引擎。
//!
//! 设计约束：
//! - 只用 `std`（`UdpSocket` / `TcpListener` / 线程），与 C# 一样不依赖第三方协议库；
//! - `start()` 同步绑定端口，绑定失败立即返回错误；`stop()` 置停止标志，
//!   工作线程在 250 ms 内退出；
//! - 日志行不含时间戳，由 UI 统一加 `[HH:mm:ss] ` 前缀。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub mod cron;
pub mod ftp;
pub mod http;
pub mod iperf;
pub mod pathguard;
mod process;
mod sftp_fs;
pub mod ssh;
pub mod telnet;
pub mod tftp;

pub use cron::{CronConfig, CronNow, CronPattern, CronServer};
pub use ftp::{FtpConfig, FtpServer};
pub use http::{HttpConfig, HttpFileServer};
pub use iperf::{IperfConfig, IperfServer};
pub use pathguard::{JoinMode, has_parent_segment, join_under_root};
pub use ssh::{SshConfig, SshServer};
pub use telnet::{TelnetConfig, TelnetServer};
pub use tftp::{TftpConfig, TftpServer};

/// 引擎写给 UI 的待处理日志。多线程 push，UI 每帧 drain。
#[derive(Clone, Default)]
pub struct LogQueue(Arc<Mutex<VecDeque<String>>>);

impl LogQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, line: impl Into<String>) {
        if let Ok(mut q) = self.0.lock() {
            q.push_back(line.into());
        }
    }

    /// 取走当前全部待处理行（先进先出）。
    pub fn drain(&self) -> Vec<String> {
        match self.0.lock() {
            Ok(mut q) => q.drain(..).collect(),
            Err(poisoned) => poisoned.into_inner().drain(..).collect(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("bind failed: {0}")]
    Bind(#[from] std::io::Error),
    #[error("invalid root: {0}")]
    Root(String),
    #[error("{0}")]
    Other(String),
}

/// 服务器统一接口（对应 C# `IServerHost`）。
pub trait ServerHost: Send {
    fn name(&self) -> &'static str;
    /// start 之后的实际端口（`port = 0` 时为系统分配值）。
    fn port(&self) -> u16;
    fn is_running(&self) -> bool;
    fn start(&mut self) -> Result<(), ServerError>;
    fn stop(&mut self);
}
