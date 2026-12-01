//! comtool-conn：连接层（串口 / SSH），统一 `Conn` trait + mpsc 数据面。
//! 数据面与 C# 版 live 路径同构：读线程 → mpsc → UI 单线程消费。

pub mod conn;
pub mod local;
pub mod serial;
pub mod ssh;
pub mod tcp;
pub mod telnet;
pub mod telnet_auto_login;
pub mod telnet_codec;

pub use conn::{Conn, ConnError, ConnStatus};
pub use local::{open_local, open_local_command, LocalConn};
pub use serial::{list_serial_ports, open_serial};
pub use ssh::open_ssh;
pub use tcp::{open_tcp_client, open_tcp_server, TcpClientConn, TcpClientOptions, TcpServerConn};
pub use telnet::{open_telnet, TelnetConn, TelnetOpenOptions};
pub use telnet_codec::{Decoded, TelnetCodec};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
