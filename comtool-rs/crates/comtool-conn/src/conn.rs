//! 连接抽象：串口（T5）与 SSH（T7）共用同一数据面。
//!
//! 与 C# 版 live 路径同构：读线程（或 SSH 任务）→ `mpsc::Sender<Vec<u8>>` →
//! UI 单线程 `rx.try_recv()` 消费 → `Term::write`。无帧快照、无中间队列。

use std::sync::mpsc;

pub use crate::remote_monitor::ExecSource;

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

    /// 发送 SSH 信号（RFC 4254 §6.9）。不支持信号通道的连接返回 `Err`。
    fn send_signal(&self, _name: &str) -> Result<(), String> {
        Err("signal unsupported".to_string())
    }

    /// 发送一次硬件断流（串口 Break）。不支持的连接返回 `Err`。
    fn send_break(&self) -> Result<(), String> {
        Err("break unsupported".to_string())
    }

    fn status(&self) -> ConnStatus;

    /// 远程监控用的一次性 exec 通道；不支持的命令通道返回 `None`。
    fn exec_source(&self) -> Option<ExecSource> {
        None
    }

    /// 状态栏专用文案（TCP 客户端显示对端、服务端显示监听/客户端数）。
    /// 默认 None → UI 用通用 `status_text(&ConnStatus)`。
    fn status_line(&self) -> Option<String> {
        None
    }

    /// 是否 TCP 服务端（多客户端管理）。串口/SSH/TCP 客户端为 false。
    fn is_server(&self) -> bool {
        false
    }

    /// 服务端当前客户端端点列表（按端点序数升序）；非服务端为空。
    fn clients(&self) -> Vec<String> {
        Vec::new()
    }

    /// 服务端当前选中的客户端端点；未选中为 None。
    fn selected_client(&self) -> Option<String> {
        None
    }

    /// 选择客户端：`None` 清除；`Some(未知端点)` → Err（C# 原文）。
    fn select_client(&self, _endpoint: Option<&str>) -> Result<(), String> {
        Ok(())
    }

    /// 断开客户端：`Some(端点)` 只断该客户端；`None` 断开全部。
    fn disconnect_client(&self, _endpoint: Option<&str>) {}

    /// 幂等：置 stop、取走端口句柄（关闭）、status=Closed。
    fn close(&mut self);
}
