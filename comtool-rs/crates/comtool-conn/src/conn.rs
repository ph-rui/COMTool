//! 连接抽象：串口（T5）与 SSH（T7）共用同一数据面。
//!
//! 与 C# 版 live 路径同构：读线程（或 SSH 任务）→ `mpsc::Sender<Vec<u8>>` →
//! UI 单线程 `rx.try_recv()` 消费 → `Term::write`。无帧快照、无中间队列。

use std::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnStatus {
    Connecting,
    Open,
    Closed(String),
}

/// 连接错误（复用 comtool-core 的 AppError::Other 通道）。
pub type ConnError = comtool_core::AppError;

pub trait Conn: Send {
    /// "serial" / "ssh"
    fn kind(&self) -> &'static str;

    /// 接收数据接收端（try_recv 非阻塞消费）
    fn rx(&self) -> &mpsc::Receiver<Vec<u8>>;

    /// 发送数据（串口：write；SSH：channel write）。连接非 Open 时静默丢弃。
    fn tx(&self, bytes: &[u8]);

    /// 窗口尺寸变更（串口：no-op；SSH：window-change）
    fn resize(&self, _cols: u16, _rows: u16) {}

    fn status(&self) -> ConnStatus;

    /// 状态栏专用文案（TCP 客户端显示对端、服务端显示监听/客户端数）。
    /// 默认 None → UI 用通用 `status_text(&ConnStatus)`。
    fn status_line(&self) -> Option<String> {
        None
    }

    /// 幂等：置 stop、取走端口句柄（关闭）、status=Closed。
    fn close(&mut self);
}
