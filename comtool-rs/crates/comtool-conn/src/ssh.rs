//! SSH 连接接口占位（T7 实现）。
//!
//! M1.2 先保留与 `open_serial` 对称的入口，让 app 壳的 SSH 会话按钮
//! 走统一数据面；T7 用 russh 实现（tokio 任务 → mpsc → Conn）。

use comtool_core::{AppError, SshSession};

use crate::conn::Conn;

pub fn open_ssh(_s: &SshSession) -> Result<Box<dyn Conn>, AppError> {
    Err(AppError::Other("SSH 连接将在 T7 实现（russh）".into()))
}
