//! comtool-conn：连接层（串口 / SSH），统一 `Conn` trait + mpsc 数据面。
//! 数据面与 C# 版 live 路径同构：读线程 → mpsc → UI 单线程消费。

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
