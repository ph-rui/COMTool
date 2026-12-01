//! comtool-zmodem：Zmodem 协议引擎（检测 / 编解码 / 收发 / CRC）。
//!
//! 对应 C# 程序集 `COMTool.Zmodem`。本 crate 只处理字节流与事件，
//! 不依赖 UI 或具体连接实现；调用方把收到的字节喂给检测器/会话，
//! 并把会话的出站字节写回对端。

pub mod crc;

pub use crc::{crc16, crc32, pack_crc16, pack_crc32, unpack_crc16, unpack_crc32};
