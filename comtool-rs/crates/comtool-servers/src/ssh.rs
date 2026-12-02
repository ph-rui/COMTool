//! SSH/SFTP 服务端宿主，对齐 C# `SshServerHost.cs`。
//!
//! 只接受 password 认证：用户名必须等于当前系统用户（忽略大小写），密码任意。
//! 仅接受 `subsystem sftp`；shell/exec/pty 请求一律拒绝并关闭通道。
//! 主机密钥每次启动新生成 Ed25519，启动日志输出 SHA-256 指纹。

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{
    self, Auth, ChannelOpenHandle, Msg, RunningServerHandle, Server as _, Session,
};
use russh::{Channel, ChannelId, MethodKind, MethodSet, Pty};
use sha2::{Digest, Sha256};

use crate::{LogQueue, ServerError, ServerHost};

const START_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
pub struct SshConfig {
    pub port: u16,
    /// SFTP 根目录；必须已存在（由 UI 层检查）。
    pub root: PathBuf,
}

/// 当前系统用户名（C# `Environment.UserName`）。
pub fn current_username() -> String {
    for key in ["USERNAME", "USER"] {
        if let Ok(value) = std::env::var(key)
            && !value.trim().is_empty()
        {
            return value.trim().to_string();
        }
    }
    String::new()
}

/// 用户名比较：忽略 ASCII 大小写；任一方为空视为不匹配。
pub fn user_matches(expected: &str, supplied: &str) -> bool {
    let expected = expected.trim();
    let supplied = supplied.trim();
    !expected.is_empty() && !supplied.is_empty() && expected.eq_ignore_ascii_case(supplied)
}

/// 公钥 blob 的 SHA-256，Base64 编码（与 C# `Convert.ToBase64String(SHA256(...))` 一致）。
pub fn fingerprint_base64(key: &PrivateKey) -> Result<String, ServerError> {
    let blob = key
        .public_key()
        .to_bytes()
        .map_err(|e| ServerError::Other(format!("ssh public key: {e}")))?;
    Ok(STANDARD.encode(Sha256::digest(&blob)))
}

pub struct SshServer {
    cfg: SshConfig,
    logs: LogQueue,
    port: u16,
    running: bool,
    thread: Option<JoinHandle<()>>,
    handle: Option<RunningServerHandle>,
}

impl SshServer {
    pub fn new(cfg: SshConfig, logs: LogQueue) -> Self {
        let port = cfg.port;
        Self {
            cfg,
            logs,
            port,
            running: false,
            thread: None,
            handle: None,
        }
    }
}

impl ServerHost for SshServer {
    fn name(&self) -> &'static str {
        "SSH server"
    }

    fn port(&self) -> u16 {
        self.port
    }

    fn is_running(&self) -> bool {
        self.running
    }

    fn start(&mut self) -> Result<(), ServerError> {
        if self.running {
            return Ok(());
        }

        // 先同步绑定，端口被占用时立即报错（russh 的 async bind 会推迟）。
        let listener = TcpListener::bind(("0.0.0.0", self.cfg.port))?;
        listener.set_nonblocking(true)?;
        self.port = listener.local_addr()?.port();

        let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)
            .map_err(|e| ServerError::Other(format!("ssh host key: {e}")))?;
        let fingerprint = fingerprint_base64(&host_key)?;

        let user = current_username();
        self.logs
            .push(format!("SSH/SFTP server started on port {}", self.port));
        self.logs.push(format!("host key SHA256:{fingerprint}"));
        self.logs.push(format!(
            "connect e.g.: sftp -o StrictHostKeyChecking=no {user}@<ip> (any password)"
        ));

        let config = Arc::new(server::Config {
            keys: vec![host_key],
            methods: MethodSet::from(&[MethodKind::Password][..]),
            ..Default::default()
        });

        let root = self.cfg.root.clone();
        let logs = self.logs.clone();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<RunningServerHandle, String>>();
        let thread = thread::Builder::new()
            .name("ssh-server".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                let rt = match rt {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("ssh runtime init failed: {e}")));
                        return;
                    }
                };

                let factory_logs = logs.clone();
                let result: io::Result<()> = rt.block_on(async move {
                    let listener = tokio::net::TcpListener::from_std(listener)?;
                    let mut factory = SshFactory {
                        root,
                        user,
                        logs: factory_logs,
                    };
                    let running = factory.run_on_socket(config, &listener);
                    let _ = ready_tx.send(Ok(running.handle()));
                    running.await
                });

                if let Err(e) = result {
                    logs.push(format!("SSH/SFTP server error: {e}"));
                }
            })?;

        match ready_rx.recv_timeout(START_TIMEOUT) {
            Ok(Ok(handle)) => {
                self.handle = Some(handle);
                self.running = true;
                self.thread = Some(thread);
                Ok(())
            }
            Ok(Err(message)) => {
                let _ = thread.join();
                Err(ServerError::Other(message))
            }
            Err(_) => Err(ServerError::Other("ssh runtime init timeout".into())),
        }
    }

    fn stop(&mut self) {
        if !self.running && self.thread.is_none() {
            return;
        }
        self.running = false;
        if let Some(handle) = self.handle.take() {
            handle.shutdown("server stopping".into());
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.logs.push("SSH/SFTP server stopped");
    }
}

impl Drop for SshServer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct SshFactory {
    root: PathBuf,
    user: String,
    logs: LogQueue,
}

impl server::Server for SshFactory {
    type Handler = SshHandler;

    fn new_client(&mut self, _: Option<SocketAddr>) -> SshHandler {
        SshHandler {
            root: self.root.clone(),
            user: self.user.clone(),
            logs: self.logs.clone(),
            channels: HashMap::new(),
            sftp_channels: HashSet::new(),
        }
    }
}

struct SshHandler {
    root: PathBuf,
    user: String,
    logs: LogQueue,
    channels: HashMap<ChannelId, Channel<Msg>>,
    sftp_channels: HashSet<ChannelId>,
}

impl server::Handler for SshHandler {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, _password: &str) -> Result<Auth, Self::Error> {
        if user_matches(&self.user, user) {
            self.logs.push(format!("client authenticated as '{user}'"));
            Ok(Auth::Accept)
        } else {
            Ok(Auth::Reject {
                proceed_with_methods: Some(MethodSet::from(&[MethodKind::Password][..])),
                partial_success: false,
            })
        }
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.remove(&channel);
        if self.sftp_channels.remove(&channel) {
            self.logs.push("sftp session ended");
        }
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if name == "sftp" {
            if let Some(channel) = self.channels.remove(&channel) {
                session.channel_success(channel.id())?;
                self.sftp_channels.insert(channel.id());
                self.logs.push("sftp session started");
                russh_sftp::server::run(
                    channel.into_stream(),
                    crate::sftp_fs::SftpFsServer::new(self.root.clone()),
                )
                .await;
            } else {
                session.channel_failure(channel)?;
            }
        } else {
            session.channel_failure(channel)?;
        }
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _col_width: u32,
        _row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        refuse_channel(session, channel)?;
        self.logs.push("session ended: unsupported request");
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        refuse_channel(session, channel)?;
        self.logs.push("session ended: unsupported request");
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        _data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        refuse_channel(session, channel)?;
        self.logs.push("session ended: unsupported request");
        Ok(())
    }
}

fn refuse_channel(session: &mut Session, channel: ChannelId) -> Result<(), russh::Error> {
    session.channel_failure(channel)?;
    session.close(channel)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{SshConfig, SshServer, fingerprint_base64, user_matches};
    use crate::{LogQueue, ServerHost};
    use russh::keys::{Algorithm, PrivateKey};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir() -> std::path::PathBuf {
        let n = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("comtool-ssh-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn user_match_is_ascii_case_insensitive() {
        assert!(user_matches("ZhangRui", "zhangrui"));
        assert!(!user_matches("zhangrui", "root"));
        assert!(!user_matches("", ""));
    }

    #[test]
    fn fingerprint_is_sha256_base64() {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let fp = fingerprint_base64(&key).unwrap();
        assert_eq!(fp.len(), 44, "SHA-256 的 Base64 固定 44 字符");
        assert!(fp.ends_with('='));
    }

    #[test]
    fn server_starts_and_stops() {
        let dir = temp_dir();
        let logs = LogQueue::new();
        let mut server = SshServer::new(
            SshConfig {
                port: 0,
                root: dir.clone(),
            },
            logs.clone(),
        );

        server.start().unwrap();
        assert!(server.is_running());
        assert!(server.port() > 0);
        server.stop();
        assert!(!server.is_running());

        let lines = logs.drain();
        assert!(
            lines
                .iter()
                .any(|l| l.contains("SSH/SFTP server started on port")),
            "{lines:?}"
        );
        assert!(lines.iter().any(|l| l.contains("host key SHA256:")), "{lines:?}");
        assert!(lines.iter().any(|l| l == "SSH/SFTP server stopped"), "{lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
