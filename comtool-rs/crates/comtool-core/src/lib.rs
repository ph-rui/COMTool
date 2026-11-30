//! comtool-core：配置/凭据/公共错误类型（与 C# 版 config.json 双向兼容）。

pub mod config;
pub mod cred;
pub mod error;
pub mod session;

pub use config::{
    AppConfig, FtpServerSettings, HttpServerSettings, SerialParams, SerialSession, ServerSettings,
    SshSession, TftpServerSettings,
};
pub use session::{
    natural_cmp, normalize_port_name, normalize_ssh_port, remove_serial_session, remove_ssh_session,
    serial_connection_summary, serial_detail, serial_row_title, ssh_detail, ssh_display_name,
    ssh_key, ssh_row_title, upsert_serial_session, upsert_ssh_session,
};
pub use cred::{decrypt_password, encrypt_password, resolve_session_password, store_session_password, CredError};
pub use error::{AppError, Result};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_smoke() {
        assert!(!crate::VERSION.is_empty());
    }
}
