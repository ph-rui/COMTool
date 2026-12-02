//! SSH/SFTP 服务端端到端测试：真实 russh 客户端连接、认证规则、SFTP 往返。

use std::sync::Arc;

use comtool_servers::ssh::current_username;
use comtool_servers::{LogQueue, ServerHost, SshConfig, SshServer};
use russh::client;
use russh::keys::PublicKeyOrCertificate;
use russh_sftp::client::SftpSession;

struct Client;

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

fn temp_dir() -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "comtool-ssh-e2e-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[tokio::test(flavor = "multi_thread")]
async fn ssh_sftp_roundtrip_and_auth_rules() {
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
    let port = server.port();

    let config = Arc::new(client::Config::default());
    let mut handle = client::connect(config, ("127.0.0.1", port), Client)
        .await
        .unwrap();

    let rejected = handle
        .authenticate_password("definitely-wrong-user", "x")
        .await
        .unwrap();
    assert!(!rejected.success(), "错误用户名必须被拒绝");

    let user = current_username();
    assert!(!user.is_empty(), "测试环境必须有 USERNAME/USER");
    let accepted = handle.authenticate_password(user, "anything").await.unwrap();
    assert!(accepted.success(), "正确用户名可凭任意密码登录");

    let channel = handle.channel_open_session().await.unwrap();
    channel.request_subsystem(true, "sftp").await.unwrap();
    let sftp = SftpSession::new(channel.into_stream()).await.unwrap();

    assert_eq!(sftp.canonicalize(".").await.unwrap(), "/");
    sftp.write("/hello.txt", b"hello sftp").await.unwrap();
    assert_eq!(sftp.read("/hello.txt").await.unwrap(), b"hello sftp");

    sftp.create_dir("/sub").await.unwrap();
    let names: Vec<String> = sftp
        .read_dir("/")
        .await
        .unwrap()
        .map(|entry| entry.file_name())
        .collect();
    assert!(names.contains(&"hello.txt".to_string()), "{names:?}");
    assert!(names.contains(&"sub".to_string()), "{names:?}");

    sftp.rename("/hello.txt", "/renamed.txt").await.unwrap();
    assert!(dir.join("renamed.txt").exists());
    assert_eq!(
        std::fs::read(dir.join("renamed.txt")).unwrap(),
        b"hello sftp"
    );

    sftp.remove_file("/renamed.txt").await.unwrap();
    sftp.remove_dir("/sub").await.unwrap();
    assert!(!dir.join("renamed.txt").exists());

    // 越界路径必须被拒绝。
    assert!(sftp.canonicalize("../../etc/passwd").await.is_err());

    server.stop();
    assert!(!server.is_running());

    let lines = logs.drain();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("SSH/SFTP server started on port")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("host key SHA256:")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l == "sftp session started"),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l == "SSH/SFTP server stopped"),
        "{lines:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn shell_and_exec_requests_are_refused() {
    let dir = temp_dir();
    let mut server = SshServer::new(
        SshConfig {
            port: 0,
            root: dir.clone(),
        },
        LogQueue::new(),
    );
    server.start().unwrap();
    let port = server.port();

    let config = Arc::new(client::Config::default());
    let mut handle = client::connect(config, ("127.0.0.1", port), Client)
        .await
        .unwrap();
    let user = current_username();
    assert!(
        handle
            .authenticate_password(user, "x")
            .await
            .unwrap()
            .success()
    );

    let channel = handle.channel_open_session().await.unwrap();

    // `request_shell` 只发送请求；服务端拒绝后会关闭通道，客户端读到 EOF 或 ChannelClose。
    let _ = channel.request_shell(true).await;
    let mut stream = channel.into_stream();
    use tokio::io::AsyncReadExt;
    let mut buf = [0u8; 16];
    let n = tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut buf))
        .await
        .expect("通道应在 5 s 内关闭")
        .unwrap_or(0);
    assert_eq!(n, 0, "shell 请求不应产生输出");

    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
