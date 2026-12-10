//! comtool-conn：连接层（串口 / SSH），统一 `Conn` trait + mpsc 数据面。
//! 数据面与 C# 版 live 路径同构：读线程 → mpsc → UI 单线程消费。

pub mod conn;
pub mod line_ending;
pub mod local;
pub mod remote_monitor;
pub mod serial;
pub mod sftp;
pub mod ssh;
pub mod tcp;
pub mod telnet;
pub mod telnet_auto_login;
pub mod telnet_codec;

pub use conn::{Conn, ConnError, ConnStatus, WakeFn, Waker};
pub use line_ending::{LineEndingFilter, LineEndingOptions};
pub use local::{LocalConn, open_local, open_local_command};
pub use serial::{list_serial_ports, open_serial, try_list_serial_ports};
pub use sftp::{
    ConflictUi, SftpHandle, SftpOpen, conflict_pair, format_local, format_local_seconds, open_sftp,
};
pub use ssh::open_ssh;
pub use tcp::{TcpClientConn, TcpClientOptions, TcpServerConn, open_tcp_client, open_tcp_server};
pub use telnet::{TelnetConn, TelnetOpenOptions, open_telnet};
pub use telnet_codec::{Decoded, TelnetCodec};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
