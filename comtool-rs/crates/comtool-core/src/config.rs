//! config.json 模型：与 C# 版 `ComtoolConfig` schema 双向兼容。
//!
//! 已知字段显式建模（M1 只用到 serial/ssh 会话），其余顶层字段经
//! `#[serde(flatten)] extra` 原样保留并回写 → C# 版（JsonExtensionData）
//! 与 Rust 版可共用同一份文件，互不丢字段。

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("config IO failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("config JSON parse failed: {0}")]
    Json(#[from] serde_json::Error),
}

// ---- 默认值（与 C# ComtoolConfig 属性初始值一致） ----

fn def_version() -> u32 {
    3
}
fn def_skin() -> String {
    "light".into()
}
fn def_locale() -> String {
    "en".into()
}
fn def_encoding() -> String {
    "UTF-8".into()
}
fn def_conn_id() -> String {
    "serial".into()
}
fn def_syntax_highlight() -> String {
    "default".into()
}
/// C# `TerminalConfig.DefaultFontSize`（r42 起 13.5 → 14.5）。
fn def_terminal_font_size() -> f64 {
    14.5
}
fn def_terminal_font_family() -> String {
    "Consolas".into()
}
/// C# `TerminalConfig.FontSizeRevision` 默认 1（<2 触发一次性迁移）。
fn def_terminal_font_size_revision() -> u32 {
    1
}
fn def_baudrate() -> u32 {
    115200
}
fn def_bytesize() -> u8 {
    8
}
fn def_parity() -> String {
    "None".into()
}
fn def_stopbits() -> String {
    "1".into()
}
fn def_flowcontrol() -> String {
    "None".into()
}
fn def_ssh_port() -> u16 {
    22
}
fn def_http_port() -> u16 {
    80
}
fn def_tftp_port() -> u16 {
    69
}
fn def_ftp_port() -> u16 {
    21
}
fn def_telnet_server_port() -> u16 {
    23
}
fn def_nfs_port() -> u16 {
    2049
}
fn def_vnc_port() -> u16 {
    5900
}
fn def_vnc_http_port() -> u16 {
    5800
}
fn def_iperf_port() -> u16 {
    5201
}
fn def_cron_expression() -> String {
    "*/5 * * * *".into()
}
fn def_true() -> bool {
    true
}
/// C# `SessionSidebarConfig.Width` 默认 260，夹取区间 260–360。
fn def_sidebar_width() -> u32 {
    260
}
fn def_runtime_seconds() -> u32 {
    3600
}

fn def_scan_o1() -> String {
    "192".into()
}
fn def_scan_o2() -> String {
    "168".into()
}
fn def_scan_o3() -> String {
    "1".into()
}
fn def_scan_from() -> String {
    "1".into()
}
fn def_scan_to() -> String {
    "254".into()
}
fn def_scan_ip() -> String {
    "127.0.0.1".into()
}
fn def_port_from() -> String {
    "1".into()
}
fn def_port_to() -> String {
    "65535".into()
}
fn def_telnet_transport() -> String {
    "telnet".into()
}
fn def_telnet_port() -> i32 {
    23
}
fn def_tcp_protocol() -> String {
    "tcp".into()
}
fn def_tcp_mode() -> String {
    "client".into()
}
fn def_tcp_port() -> i32 {
    2345
}
fn def_reconnect_interval() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SerialParams {
    #[serde(default)]
    pub port: String,
    #[serde(default = "def_baudrate")]
    pub baudrate: u32,
    #[serde(default = "def_bytesize")]
    pub bytesize: u8,
    #[serde(default = "def_parity")]
    pub parity: String,
    #[serde(default = "def_stopbits")]
    pub stopbits: String,
    #[serde(default = "def_flowcontrol")]
    pub flowcontrol: String,
    #[serde(default)]
    pub rts: bool,
    #[serde(default)]
    pub dtr: bool,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for SerialParams {
    fn default() -> Self {
        Self {
            port: String::new(),
            baudrate: def_baudrate(),
            bytesize: def_bytesize(),
            parity: def_parity(),
            stopbits: def_stopbits(),
            flowcontrol: def_flowcontrol(),
            rts: false,
            dtr: false,
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SerialSession {
    #[serde(default)]
    pub port: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub serial: SerialParams,
    #[serde(default)]
    pub updated: i64,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

/// 远程监控状态栏字段（C# `RemoteMonitorConfig`），七项默认开启。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteMonitorConfig {
    #[serde(rename = "show_host", default = "def_true")]
    pub show_host: bool,
    #[serde(rename = "show_cpu", default = "def_true")]
    pub show_cpu: bool,
    #[serde(rename = "show_ram", default = "def_true")]
    pub show_ram: bool,
    #[serde(rename = "show_net_up", default = "def_true")]
    pub show_net_up: bool,
    #[serde(rename = "show_net_down", default = "def_true")]
    pub show_net_down: bool,
    #[serde(rename = "show_uptime", default = "def_true")]
    pub show_uptime: bool,
    #[serde(rename = "show_partitions", default = "def_true")]
    pub show_partitions: bool,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for RemoteMonitorConfig {
    fn default() -> Self {
        Self {
            show_host: true,
            show_cpu: true,
            show_ram: true,
            show_net_up: true,
            show_net_down: true,
            show_uptime: true,
            show_partitions: true,
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerminalConfig {
    #[serde(rename = "syntaxHighlight", default = "def_syntax_highlight")]
    pub syntax_highlight: String,
    /// C# `terminal.fontSize`（px）；r42 默认 14.5。
    #[serde(rename = "fontSize", default = "def_terminal_font_size")]
    pub font_size: f64,
    /// C# `terminal.fontFamily`；Ctrl+滚轮不改此值（C# 同）。
    #[serde(rename = "fontFamily", default = "def_terminal_font_family")]
    pub font_family: String,
    /// C# `terminal.implicitCrInLf`：收到裸 LF 时先补 CR（默认关）。
    #[serde(rename = "implicitCrInLf", default)]
    pub implicit_cr_in_lf: bool,
    /// C# `terminal.implicitLfInCr`：收到裸 CR 时补 LF（默认关）。
    #[serde(rename = "implicitLfInCr", default)]
    pub implicit_lf_in_cr: bool,
    /// C# `terminal.fontSizeRevision`；<2 时 load 触发一次性迁移并落盘。
    #[serde(
        rename = "fontSizeRevision",
        default = "def_terminal_font_size_revision"
    )]
    pub font_size_revision: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            syntax_highlight: def_syntax_highlight(),
            font_size: def_terminal_font_size(),
            font_family: def_terminal_font_family(),
            implicit_cr_in_lf: false,
            implicit_lf_in_cr: false,
            font_size_revision: def_terminal_font_size_revision(),
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SshSession {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub host: String,
    #[serde(default = "def_ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub alias: String,
    /// 私钥文件路径（PEM）。空 = 仅密码认证。
    #[serde(rename = "ssh_key", default)]
    pub ssh_key: String,
    /// DPAPI 加密后的密码（base64）；空 = 无密码。
    #[serde(rename = "passwd_enc", default)]
    pub passwd_enc: String,
    #[serde(default)]
    pub monitor: bool,
    #[serde(default)]
    pub updated: i64,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

/// Telnet 会话（C# `TelnetSession`）：`port` 用 `i32` 保留 C# `int` 的
/// 0/负值语义，归一（0/负/>65535 → 23）在 `session::clean_telnet_session`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelnetSession {
    #[serde(default = "def_telnet_transport")]
    pub transport: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub host: String,
    #[serde(default = "def_telnet_port")]
    pub port: i32,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub alias: String,
    /// DPAPI 加密后的密码（base64）；空 = 无密码。
    #[serde(rename = "passwd_enc", default)]
    pub passwd_enc: String,
    #[serde(default)]
    pub updated: i64,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for TelnetSession {
    fn default() -> Self {
        Self {
            transport: def_telnet_transport(),
            key: String::new(),
            host: String::new(),
            port: def_telnet_port(),
            user: String::new(),
            alias: String::new(),
            passwd_enc: String::new(),
            updated: 0,
            extra: HashMap::new(),
        }
    }
}

/// TCP/UDP 会话（C# `TcpSession`）。`protocol` 保留 UDP 行以便与 C# 双向兼容
/// （本轮不实现 UDP 连接，见 WP3 计划已知偏离）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TcpSession {
    #[serde(default = "def_tcp_protocol")]
    pub protocol: String,
    #[serde(default)]
    pub key: String,
    #[serde(default = "def_tcp_mode")]
    pub mode: String,
    #[serde(default)]
    pub target: String,
    #[serde(default = "def_tcp_port")]
    pub port: i32,
    #[serde(default)]
    pub auto_reconnect: bool,
    #[serde(rename = "auto_reconnect_interval", default = "def_reconnect_interval")]
    pub auto_reconnect_interval: f64,
    #[serde(default)]
    pub updated: i64,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for TcpSession {
    fn default() -> Self {
        Self {
            protocol: def_tcp_protocol(),
            key: String::new(),
            mode: def_tcp_mode(),
            target: String::new(),
            port: def_tcp_port(),
            auto_reconnect: false,
            auto_reconnect_interval: def_reconnect_interval(),
            updated: 0,
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpServerSettings {
    #[serde(default = "def_http_port")]
    pub port: u16,
    #[serde(default)]
    pub root_directory: String,
    #[serde(default = "def_true")]
    pub allow_directory_listing: bool,
    #[serde(default = "def_true")]
    pub enable_runtime_limit: bool,
    #[serde(default = "def_runtime_seconds")]
    pub runtime_seconds: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for HttpServerSettings {
    fn default() -> Self {
        Self {
            port: def_http_port(),
            root_directory: String::new(),
            allow_directory_listing: true,
            enable_runtime_limit: true,
            runtime_seconds: def_runtime_seconds(),
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TftpServerSettings {
    #[serde(default = "def_tftp_port")]
    pub port: u16,
    #[serde(default)]
    pub root_directory: String,
    #[serde(default = "def_true")]
    pub show_download_info: bool,
    #[serde(default = "def_true")]
    pub show_upload_info: bool,
    #[serde(default = "def_true")]
    pub enable_runtime_limit: bool,
    #[serde(default = "def_runtime_seconds")]
    pub runtime_seconds: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for TftpServerSettings {
    fn default() -> Self {
        Self {
            port: def_tftp_port(),
            root_directory: String::new(),
            show_download_info: true,
            show_upload_info: true,
            enable_runtime_limit: true,
            runtime_seconds: def_runtime_seconds(),
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FtpServerSettings {
    #[serde(default = "def_ftp_port")]
    pub port: u16,
    #[serde(default)]
    pub root_directory: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "def_true")]
    pub allow_anonymous: bool,
    #[serde(default)]
    pub use_utf8: bool,
    #[serde(default = "def_true")]
    pub prompt_on_connect: bool,
    #[serde(default = "def_true")]
    pub enable_runtime_limit: bool,
    #[serde(default = "def_runtime_seconds")]
    pub runtime_seconds: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for FtpServerSettings {
    fn default() -> Self {
        Self {
            port: def_ftp_port(),
            root_directory: String::new(),
            username: String::new(),
            password: String::new(),
            allow_anonymous: true,
            use_utf8: false,
            prompt_on_connect: true,
            enable_runtime_limit: true,
            runtime_seconds: def_runtime_seconds(),
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshServerSettings {
    #[serde(default = "def_ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub root_directory: String,
    #[serde(default = "def_true")]
    pub enable_runtime_limit: bool,
    #[serde(default = "def_runtime_seconds")]
    pub runtime_seconds: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for SshServerSettings {
    fn default() -> Self {
        Self {
            port: def_ssh_port(),
            root_directory: String::new(),
            enable_runtime_limit: true,
            runtime_seconds: def_runtime_seconds(),
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelnetServerSettings {
    #[serde(default = "def_telnet_server_port")]
    pub port: u16,
    #[serde(default)]
    pub password: String,
    #[serde(default = "def_true")]
    pub prompt_on_connect: bool,
    #[serde(default = "def_true")]
    pub enable_runtime_limit: bool,
    #[serde(default = "def_runtime_seconds")]
    pub runtime_seconds: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for TelnetServerSettings {
    fn default() -> Self {
        Self {
            port: def_telnet_server_port(),
            password: String::new(),
            prompt_on_connect: true,
            enable_runtime_limit: true,
            runtime_seconds: def_runtime_seconds(),
            extra: HashMap::new(),
        }
    }
}

/// NFS 行（占位）：真实 NFS 服务需要系统级组件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NfsServerSettings {
    #[serde(default = "def_nfs_port")]
    pub port: u16,
    #[serde(default)]
    pub root_directory: String,
    #[serde(default = "def_true")]
    pub enable_runtime_limit: bool,
    #[serde(default = "def_runtime_seconds")]
    pub runtime_seconds: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for NfsServerSettings {
    fn default() -> Self {
        Self {
            port: def_nfs_port(),
            root_directory: String::new(),
            enable_runtime_limit: true,
            runtime_seconds: def_runtime_seconds(),
            extra: HashMap::new(),
        }
    }
}

/// VNC 行（占位）：面板只保存密码与端口，不打开画面。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VncServerSettings {
    #[serde(default = "def_vnc_port")]
    pub port: u16,
    #[serde(default)]
    pub password: String,
    #[serde(default = "def_vnc_http_port")]
    pub http_port: u16,
    #[serde(default = "def_true")]
    pub enable_runtime_limit: bool,
    #[serde(default = "def_runtime_seconds")]
    pub runtime_seconds: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for VncServerSettings {
    fn default() -> Self {
        Self {
            port: def_vnc_port(),
            password: String::new(),
            http_port: def_vnc_http_port(),
            enable_runtime_limit: true,
            runtime_seconds: def_runtime_seconds(),
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronServerSettings {
    #[serde(default = "def_cron_expression")]
    pub cron_expression: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub start_with_app: bool,
    #[serde(default = "def_true")]
    pub enable_runtime_limit: bool,
    #[serde(default = "def_runtime_seconds")]
    pub runtime_seconds: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for CronServerSettings {
    fn default() -> Self {
        Self {
            cron_expression: def_cron_expression(),
            command: String::new(),
            start_with_app: false,
            enable_runtime_limit: true,
            runtime_seconds: def_runtime_seconds(),
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IperfServerSettings {
    #[serde(default = "def_iperf_port")]
    pub port: u16,
    #[serde(default = "def_true")]
    pub enable_runtime_limit: bool,
    #[serde(default = "def_runtime_seconds")]
    pub runtime_seconds: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for IperfServerSettings {
    fn default() -> Self {
        Self {
            port: def_iperf_port(),
            enable_runtime_limit: true,
            runtime_seconds: def_runtime_seconds(),
            extra: HashMap::new(),
        }
    }
}

/// `servers` 配置段：九类服务器显式建模，未来新增段经 `extra` 原样保留。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ServerSettings {
    #[serde(default)]
    pub http: HttpServerSettings,
    #[serde(default)]
    pub tftp: TftpServerSettings,
    #[serde(default)]
    pub ftp: FtpServerSettings,
    #[serde(default)]
    pub ssh: SshServerSettings,
    #[serde(default)]
    pub telnet: TelnetServerSettings,
    #[serde(default)]
    pub nfs: NfsServerSettings,
    #[serde(default)]
    pub vnc: VncServerSettings,
    #[serde(default)]
    pub cron: CronServerSettings,
    #[serde(default)]
    pub iperf: IperfServerSettings,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

/// 「网络扫描仪」上次输入的 IP 段（C# `ComtoolConfig.networkScan`）。
/// 字段是字符串原值，与 C# 一致（`"001"` 往返不变）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkScanSettings {
    #[serde(default = "def_scan_o1")]
    pub octet1: String,
    #[serde(default = "def_scan_o2")]
    pub octet2: String,
    #[serde(default = "def_scan_o3")]
    pub octet3: String,
    #[serde(default = "def_scan_from")]
    pub from: String,
    #[serde(default = "def_scan_to")]
    pub to: String,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for NetworkScanSettings {
    fn default() -> Self {
        Self {
            octet1: def_scan_o1(),
            octet2: def_scan_o2(),
            octet3: def_scan_o3(),
            from: def_scan_from(),
            to: def_scan_to(),
            extra: HashMap::new(),
        }
    }
}

/// 「端口扫描仪」上次输入的目标与端口范围（C# `ComtoolConfig.portScan`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortScanSettings {
    #[serde(default = "def_scan_ip")]
    pub ip: String,
    #[serde(default = "def_port_from")]
    pub from: String,
    #[serde(default = "def_port_to")]
    pub to: String,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for PortScanSettings {
    fn default() -> Self {
        Self {
            ip: def_scan_ip(),
            from: def_port_from(),
            to: def_port_to(),
            extra: HashMap::new(),
        }
    }
}

/// C# `WindowConfig`：窗口尺寸与最大化状态（`config.json` 的 `window`）。
/// C# 在关闭窗口和切换最大化状态时写回（`MainWindow.PersistWindowSize`），
/// 启动时按保存值恢复（`ApplyWindowSizeConfig`）；Rust 与之对齐。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowConfig {
    #[serde(rename = "width", default = "def_window_width")]
    pub width: u32,
    #[serde(rename = "height", default = "def_window_height")]
    pub height: u32,
    #[serde(rename = "maximized", default)]
    pub maximized: bool,
    /// 未知字段原样保留，保证与 C# 双向兼容。
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            width: def_window_width(),
            height: def_window_height(),
            maximized: false,
            extra: HashMap::new(),
        }
    }
}

/// C# `MainWindow.DefaultWindowWidth/Height`。
fn def_window_width() -> u32 {
    850
}
fn def_window_height() -> u32 {
    500
}

/// C# `SessionSidebarConfig`：侧栏可见性与宽度（`config.json` 的
/// `sessionSidebar`）。Rust 当前只使用宽度做分隔条拖拽；`visible` 与未知
/// 字段原样保留，保证与 C# 双向兼容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSidebarConfig {
    #[serde(rename = "visible", default = "def_true")]
    pub visible: bool,
    #[serde(rename = "width", default = "def_sidebar_width")]
    pub width: u32,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for SessionSidebarConfig {
    fn default() -> Self {
        Self {
            visible: true,
            width: def_sidebar_width(),
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(rename = "version", default = "def_version")]
    pub version: u32,
    #[serde(rename = "skin", default = "def_skin")]
    pub skin: String,
    #[serde(rename = "locale", default = "def_locale")]
    pub locale: String,
    #[serde(rename = "encoding", default = "def_encoding")]
    pub encoding: String,
    #[serde(rename = "connId", default = "def_conn_id")]
    pub conn_id: String,
    #[serde(rename = "serialSessions", default)]
    pub serial_sessions: Vec<SerialSession>,
    #[serde(rename = "sshSessions", default)]
    pub ssh_sessions: Vec<SshSession>,
    #[serde(rename = "telnetSessions", default)]
    pub telnet_sessions: Vec<TelnetSession>,
    #[serde(rename = "tcpSessions", default)]
    pub tcp_sessions: Vec<TcpSession>,
    #[serde(rename = "networkScan", default)]
    pub network_scan: NetworkScanSettings,
    #[serde(rename = "remoteMonitor", default)]
    pub remote_monitor: RemoteMonitorConfig,
    #[serde(rename = "terminal", default)]
    pub terminal: TerminalConfig,
    /// 宏列表（C# `macros`）；旧版 `text` 宏在 load 时内存迁移。
    #[serde(rename = "macros", default)]
    pub macros: Vec<crate::macros::MacroConfig>,
    #[serde(rename = "portScan", default)]
    pub port_scan: PortScanSettings,
    #[serde(rename = "sessionSidebar", default)]
    pub session_sidebar: SessionSidebarConfig,
    #[serde(rename = "window", default)]
    pub window: WindowConfig,
    #[serde(default)]
    pub servers: ServerSettings,
    /// 其余未知顶层字段原样保留（C# JsonExtensionData 对等语义）。
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: def_version(),
            skin: def_skin(),
            locale: def_locale(),
            encoding: def_encoding(),
            conn_id: def_conn_id(),
            serial_sessions: Vec::new(),
            ssh_sessions: Vec::new(),
            telnet_sessions: Vec::new(),
            tcp_sessions: Vec::new(),
            network_scan: NetworkScanSettings::default(),
            remote_monitor: RemoteMonitorConfig::default(),
            terminal: TerminalConfig::default(),
            macros: Vec::new(),
            port_scan: PortScanSettings::default(),
            session_sidebar: SessionSidebarConfig::default(),
            window: WindowConfig::default(),
            servers: ServerSettings::default(),
            extra: HashMap::new(),
        }
    }
}

impl AppConfig {
    /// 从磁盘读取；文件不存在返回空配置（与 C# 版"首次启动"行为一致）。
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        let mut cfg: Self = serde_json::from_str(&raw)?;
        // 装载归一（C# 在 *SessionStore.Load 里做）：丢弃无效项、按 key 去重。
        crate::session::normalize_telnet_sessions(&mut cfg);
        crate::session::normalize_tcp_sessions(&mut cfg);
        // 旧版宏（text + appendEnter）迁移为 steps，仅内存生效。
        crate::macros::migrate_legacy_macros(&mut cfg);
        // C# r42 一次性迁移（ComtoolConfig.cs:126-137）：revision<2 时必然置
        // revision=2 并落盘；若 fontSize==13.5 旧默认，则升到 14.5。
        if cfg.terminal.font_size_revision < 2 {
            if (cfg.terminal.font_size - 13.5).abs() < 1e-9 {
                cfg.terminal.font_size = 14.5;
            }
            cfg.terminal.font_size_revision = 2;
            // 落盘失败不阻断启动（只读文件系统），内存态已迁移。
            if let Err(e) = cfg.save(path) {
                eprintln!("config migration save: {e}");
            }
        }
        Ok(cfg)
    }

    /// 写回磁盘；未知字段经 `extra` 原样保留。
    /// 缩进为 2 空格（serde pretty）；JSON 语义与 C# 版 4 空格输出等价，
    /// C# 端 System.Text.Json 读回不受空白影响。
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json + "\n")?;
        Ok(())
    }
}

/// 配置目录：`COMTOOL_AVALONIA_CONFIG_DIR` 覆盖 →
/// Windows `%APPDATA%\COMTool-Avalonia` / 其他 `~/.config/comtool-avalonia`
/// （与 C# `ConfigPaths.AvaloniaConfigDirectory` 一致）。
pub fn config_dir() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("COMTOOL_AVALONIA_CONFIG_DIR")
        && !p.is_empty()
    {
        return std::path::PathBuf::from(p);
    }
    #[cfg(windows)]
    {
        let appdata = std::env::var("APPDATA").unwrap_or_default();
        std::path::PathBuf::from(appdata).join("COMTool-Avalonia")
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        std::path::Path::new(&home).join(".config/comtool-avalonia")
    }
}

pub fn config_file() -> std::path::PathBuf {
    config_dir().join("config.json")
}

#[cfg(test)]
mod terminal_config_tests {
    use super::*;

    #[test]
    fn terminal_config_defaults_from_empty_json() {
        // 空 JSON 触发 serde default 函数
        let cfg = serde_json::from_str::<AppConfig>("{}").unwrap();
        assert!((cfg.terminal.font_size - 14.5).abs() < 1e-9);
        assert_eq!(cfg.terminal.font_family, "Consolas");
        assert!(!cfg.terminal.implicit_cr_in_lf);
        assert!(!cfg.terminal.implicit_lf_in_cr);
        assert_eq!(cfg.terminal.font_size_revision, 1);
    }

    #[test]
    fn terminal_font_size_migration_matches_csharp() {
        // C# 规则（ComtoolConfig.cs:126-137）：
        // revision<2 时必然 revision=2 并落盘；若 fontSize==13.5，则升到 14.5。
        let dir = std::env::temp_dir().join(format!(
            "comtool-cfg-mig-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");

        // 13.5 + revision 1 → 14.5 + revision 2，load 后直接落盘
        std::fs::write(
            &p,
            r#"{"terminal":{"fontSize":13.5,"fontFamily":"Consolas","fontSizeRevision":1,"implicitCrInLf":true}}"#,
        )
        .unwrap();
        let cfg = AppConfig::load(&p).unwrap();
        assert!((cfg.terminal.font_size - 14.5).abs() < 1e-9);
        assert_eq!(cfg.terminal.font_size_revision, 2);
        let raw = std::fs::read_to_string(&p).unwrap();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v["terminal"]["fontSize"], 14.5);
        assert_eq!(v["terminal"]["fontSizeRevision"], 2);
        assert_eq!(v["terminal"]["fontFamily"], "Consolas");
        assert_eq!(v["terminal"]["implicitCrInLf"], true);

        // 已迁移的 13.5 不再改（revision=2）
        std::fs::write(&p, r#"{"terminal":{"fontSize":13.5,"fontSizeRevision":2}}"#)
            .unwrap();
        let cfg2 = AppConfig::load(&p).unwrap();
        assert!((cfg2.terminal.font_size - 13.5).abs() < 1e-9);
        assert_eq!(cfg2.terminal.font_size_revision, 2);

        // revision<2 但字号不是 13.5：字号不变，revision 仍要升到 2 并落盘
        std::fs::write(&p, r#"{"terminal":{"fontSize":16.0,"fontSizeRevision":1}}"#)
            .unwrap();
        let cfg3 = AppConfig::load(&p).unwrap();
        assert!((cfg3.terminal.font_size - 16.0).abs() < 1e-9);
        assert_eq!(cfg3.terminal.font_size_revision, 2);
        let raw3 = std::fs::read_to_string(&p).unwrap();
        let v3: serde_json::Value = serde_json::from_str(&raw3).unwrap();
        assert_eq!(v3["terminal"]["fontSize"], 16.0);
        assert_eq!(v3["terminal"]["fontSizeRevision"], 2);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod window_config_tests {
    use super::*;

    #[test]
    fn window_config_defaults_match_csharp() {
        // C# `WindowConfig`：850×500、非最大化。
        let cfg = serde_json::from_str::<AppConfig>("{}").unwrap();
        assert_eq!(cfg.window.width, 850);
        assert_eq!(cfg.window.height, 500);
        assert!(!cfg.window.maximized);
    }

    #[test]
    fn window_config_loads_csharp_values_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("comtool-window-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        std::fs::write(
            &p,
            r#"{"version":7,"window":{"width":1052,"height":742,"maximized":true,"futureField":3}}"#,
        )
        .unwrap();

        let cfg = AppConfig::load(&p).unwrap();
        assert_eq!(cfg.window.width, 1052);
        assert_eq!(cfg.window.height, 742);
        assert!(cfg.window.maximized);

        cfg.save(&p).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["window"]["width"], 1052);
        assert_eq!(v["window"]["height"], 742);
        assert_eq!(v["window"]["maximized"], true);
        // C# `WindowConfig.Extra` 语义：未知子字段原样保留。
        assert_eq!(v["window"]["futureField"], 3);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
