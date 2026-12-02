//! comtool-net：网络扫描仪与端口扫描仪的纯逻辑。
//!
//! 设计约束：
//! - 解析、服务表、NetBIOS 报文不依赖网络，可单测；
//! - 扫描探测函数（ping / DNS / NetBIOS）以闭包注入，测试不依赖 ICMP 权限；
//! - 扫描在后台线程的 tokio 运行时内执行，结果经标准 `mpsc` 回 UI。

pub mod netbios;
pub mod portscan;
pub mod scanner;
pub mod services;
pub mod targets;
