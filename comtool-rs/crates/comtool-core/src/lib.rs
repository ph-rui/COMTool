//! comtool-core：配置/凭据/公共错误类型（与 C# 版 config.json 双向兼容）。

pub mod config;
pub mod cred;
pub mod error;
pub mod macros;
pub mod session;

pub use config::{
    AppConfig, FtpServerSettings, HttpServerSettings, RemoteMonitorConfig, SerialParams,
    SerialSession, ServerSettings, SshSession, TcpSession, TelnetSession, TerminalConfig,
    TftpServerSettings,
};
pub use cred::{
    CredError, decrypt_password, encrypt_password, resolve_passwd_enc, resolve_session_password,
    store_passwd_enc, store_session_password,
};
pub use error::{AppError, Result};
pub use macros::{
    DEFAULT_MACRO_FILE_NAME, Macro, MacroConfig, MacroFileResult, MacroKeys, MacroRecorder,
    MacroRun, MacroRunState, MacroSink, MacroStep, MacroStepDto, WAIT_POLL_MS, export_macros,
    migrate_legacy_macros, output_matches, parse_macros,
};
pub use session::{
    TCP_DEFAULT_PORT, TCP_TARGET_DEFAULT_PORT, TcpTarget, clean_tcp_session, clean_telnet_session,
    is_udp_session, natural_cmp, normalize_port_name, normalize_reconnect_interval,
    normalize_ssh_port, normalize_tcp_mode, normalize_tcp_protocol, normalize_tcp_sessions,
    normalize_telnet_host, normalize_telnet_port, normalize_telnet_sessions, remove_serial_session,
    remove_ssh_session, remove_tcp_session, remove_telnet_session, serial_connection_summary,
    serial_detail, serial_row_title, ssh_detail, ssh_display_name, ssh_key, ssh_row_title,
    tcp_detail, tcp_display_name, tcp_key, tcp_row_title, telnet_detail, telnet_display_name,
    telnet_key, telnet_row_title, upsert_serial_session, upsert_ssh_session, upsert_tcp_session,
    upsert_telnet_session, valid_tcp_port,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_smoke() {
        assert!(!crate::VERSION.is_empty());
    }
}
