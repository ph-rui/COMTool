//! SSH 连接（T7 / M1.4）：russh 0.65 客户端，后台线程 + tokio current-thread runtime。
//!
//! 架构与串口（T5）同构：
//! - 独立线程持有 tokio runtime：connect → 认证（密码优先，失败试私钥）
//!   → channel_open_session → request_pty(xterm-256color) → request_shell；
//! - 读循环：`select!` 同时等命令队列与 `channel.wait()` → `ChannelMsg::Data`
//!   → mpsc → UI（数据落队列后唤醒 UI 重绘）；
//! - 写：`tx()` 经命令队列 → `channel.data_bytes`；
//! - 尺寸：`resize()` 经命令队列 → `channel.window_change`；
//! - 断连：`Eof`/`Close`/`wait()=None` 或写失败 → status=Closed("ssh: …")，
//!   mpsc sender drop → UI 侧 rx Disconnected（与串口同语义）。
//!
//! 认证：config 中 passwd_enc 为 DPAPI 加密（T2），open_ssh 内解密；
//! 私钥走 `keys::load_secret_key`（ssh_key 0.7，OpenSSH PEM）。
//! check_server_key 接受任意主机密钥（M1 不做主机指纹持久化，T11 前无 known_hosts）。

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use tokio::sync::mpsc as async_mpsc;

use comtool_core::{AppError, SshSession, resolve_session_password};
use russh::keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate, load_secret_key};
use russh::{ChannelMsg, Sig, client};

use crate::conn::{Conn, ConnStatus, Waker};

const ST_CONNECTING: u8 = 0;
const ST_OPEN: u8 = 1;
const ST_CLOSED: u8 = 2;

/// 初始 pty 尺寸（与 comtool-app 的 DEFAULT_COLS/ROWS 一致，UI 首帧会按窗口 resize）。
const DEFAULT_COLS: u32 = 119;
const DEFAULT_ROWS: u32 = 37;
const TERM: &str = "xterm-256color";

enum Cmd {
    Data(Vec<u8>),
    Resize(u16, u16),
    /// RFC 4254 §6.9 信号请求（信号名原样写入）。
    Signal(String),
    /// 一次性 exec：在独立 channel 执行脚本，结果经 `reply` 返回。
    Exec {
        script: String,
        reply: mpsc::Sender<Result<String, String>>,
    },
    Stop,
}

pub struct SshConn {
    cmd_tx: Option<async_mpsc::UnboundedSender<Cmd>>,
    status: Arc<AtomicU8>,
    close_msg: Arc<Mutex<String>>,
    rx: mpsc::Receiver<Vec<u8>>,
    wake: Waker,
}

impl SshConn {
    /// 幂等：发 Stop 命令并置 Closed（close 重复调用安全）。
    fn stop(&mut self) {
        if let Some(tx) = self.cmd_tx.as_ref() {
            let _ = tx.send(Cmd::Stop);
        }
        self.cmd_tx = None;
        if self.status.load(Ordering::SeqCst) == ST_OPEN {
            *self.close_msg.lock().unwrap() = "closed".to_string();
            self.status.store(ST_CLOSED, Ordering::SeqCst);
        }
    }
}

impl Conn for SshConn {
    fn kind(&self) -> &'static str {
        "ssh"
    }

    fn rx(&self) -> &mpsc::Receiver<Vec<u8>> {
        &self.rx
    }

    fn waker(&self) -> Option<&Waker> {
        Some(&self.wake)
    }

    fn tx(&self, bytes: &[u8]) {
        if self.status.load(Ordering::SeqCst) != ST_OPEN {
            return; // 非 Open 静默丢弃，与串口同语义
        }
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(Cmd::Data(bytes.to_vec()));
        }
    }

    fn resize(&self, cols: u16, rows: u16) {
        if self.status.load(Ordering::SeqCst) != ST_OPEN {
            return;
        }
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(Cmd::Resize(cols, rows));
        }
    }

    /// 经命令队列发送 RFC 4254 信号请求。信号名原样交给远端（`Sig::Custom`），
    /// 因此 C# 表中的 CONT/STOP/TSTP 等 OpenSSH 扩展信号也能送达。
    fn send_signal(&self, name: &str) -> Result<(), String> {
        if self.status.load(Ordering::SeqCst) != ST_OPEN {
            return Err("ssh: not connected".to_string());
        }
        let tx = self
            .cmd_tx
            .as_ref()
            .ok_or_else(|| "ssh: command channel closed".to_string())?;
        tx.send(Cmd::Signal(name.to_string()))
            .map_err(|_| "ssh: command channel closed".to_string())
    }

    /// russh 0.65 未提供 RFC 4335 `break` 通道请求，SSH Break 无法对等实现。
    fn send_break(&self) -> Result<(), String> {
        Err("ssh: break unsupported (russh 0.65)".to_string())
    }

    fn status(&self) -> ConnStatus {
        match self.status.load(Ordering::SeqCst) {
            ST_OPEN => ConnStatus::Open,
            ST_CLOSED => ConnStatus::Closed(self.close_msg.lock().unwrap().clone()),
            _ => ConnStatus::Connecting,
        }
    }

    fn exec_source(&self) -> Option<crate::conn::ExecSource> {
        let tx = self.cmd_tx.clone()?;
        Some(exec_source_with_timeout(
            tx,
            Arc::clone(&self.status),
            Duration::from_secs(5),
        ))
    }

    fn close(&mut self) {
        self.stop();
    }
}

/// russh 客户端 handler：接受任意主机密钥（M1 范围，T11 验收前不持久化指纹）。
#[derive(Default)]
pub(crate) struct SshHandler;

impl client::Handler for SshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

/// 连接并完成认证（密码优先，失败试私钥）。SSH 终端与 SFTP 共用同一口径。
pub(crate) async fn connect_authenticated(
    host: &str,
    port: u16,
    user: &str,
    passwd: &str,
    key_path: &str,
) -> Result<client::Handle<SshHandler>, String> {
    // keepalive：C# 版 `SshConnection.KeepAliveInterval = 15s`。russh 默认
    // `keepalive_interval: None`，网络静默中断（掉线、NAT 超时、对端断电）时
    // 读循环收不到 EOF，标签会一直停在「已连接」且按键被静默丢弃。
    // 每 15 s 无任何数据发一次 keepalive；连续 4 次（`> keepalive_max`）无应答
    // 关闭连接，即静默断网最迟约 60 s 被检测到。
    let config = client::Config {
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        ..client::Config::default()
    };
    let config = Arc::new(config);

    let mut handle = client::connect(config, (host, port), SshHandler)
        .await
        .map_err(|e| format!("connect failed: {e}"))?;

    // 认证：密码优先；空密码先试 `none`（无认证，T35）；仍未成功再试私钥。
    let mut ok = false;
    if !passwd.is_empty() {
        match handle.authenticate_password(user, passwd).await {
            Ok(r) => ok = r.success(),
            Err(e) => eprintln!("ssh password auth error: {e}"),
        }
    } else {
        match handle.authenticate_none(user).await {
            Ok(r) => ok = r.success(),
            Err(e) => eprintln!("ssh none auth error: {e}"),
        }
    }
    if !ok && !key_path.is_empty() {
        match load_secret_key(key_path, None) {
            Ok(pk) => {
                // RSA 才需要签名 hash；ed25519 时 PrivateKeyWithHashAlg 内部置 None
                let hash = handle
                    .best_supported_rsa_hash()
                    .await
                    .ok()
                    .flatten()
                    .flatten();
                match handle
                    .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(pk), hash))
                    .await
                {
                    Ok(r) => ok = r.success(),
                    Err(e) => eprintln!("ssh key auth error: {e}"),
                }
            }
            Err(e) => return Err(format!("load key failed: {e}")),
        }
    }
    if !ok {
        return Err("authentication failed".to_string());
    }
    Ok(handle)
}

fn close_if_open(status: &Arc<AtomicU8>, msg: &Arc<Mutex<String>>, m: &str) {
    if status.load(Ordering::SeqCst) == ST_OPEN {
        *msg.lock().unwrap() = m.to_string();
        status.store(ST_CLOSED, Ordering::SeqCst);
    }
}

/// 构造一个经命令队列转发的一次性 exec 源；连接非 Open 或超时返回错误。
fn exec_source_with_timeout(
    tx: async_mpsc::UnboundedSender<Cmd>,
    status: Arc<AtomicU8>,
    timeout: Duration,
) -> crate::conn::ExecSource {
    Arc::new(move |script: &str| {
        if status.load(Ordering::SeqCst) != ST_OPEN {
            return Err("ssh: not connected".to_string());
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        tx.send(Cmd::Exec {
            script: script.to_string(),
            reply: reply_tx,
        })
        .map_err(|_| "ssh: command channel closed".to_string())?;
        reply_rx
            .recv_timeout(timeout)
            .map_err(|_| "ssh: exec timeout".to_string())?
    })
}

/// 在独立 channel 执行脚本并收集 stdout；单次等待上限 5 s。
async fn exec_once(
    handle: &client::Handle<SshHandler>,
    script: String,
) -> Result<String, String> {
    let mut channel = handle
        .channel_open_session()
        .await
        .map_err(|e| format!("ssh: exec open failed: {e}"))?;
    channel
        .exec(true, script)
        .await
        .map_err(|e| format!("ssh: exec request failed: {e}"))?;
    let mut out: Vec<u8> = Vec::new();
    loop {
        match tokio::time::timeout(Duration::from_secs(5), channel.wait()).await {
            Err(_) => return Err("ssh: exec timeout".to_string()),
            Ok(None) => break,
            Ok(Some(ChannelMsg::Data { data })) => out.extend_from_slice(&data),
            Ok(Some(ChannelMsg::Eof)) | Ok(Some(ChannelMsg::Close)) => break,
            Ok(Some(_)) => {}
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// 连接 + 认证 + session/pty/shell + 读循环。全程在独立线程的 tokio runtime 内。
/// 参数即一次会话的全部上下文；拆结构体只会增加转手，故保持平铺。
#[allow(clippy::too_many_arguments)]
async fn run_session(
    host: String,
    port: u16,
    user: String,
    passwd: String,
    key_path: String,
    mut channel_cmd: async_mpsc::UnboundedReceiver<Cmd>,
    out_tx: mpsc::Sender<Vec<u8>>,
    wake: &Waker,
    status: &Arc<AtomicU8>,
    msg: &Arc<Mutex<String>>,
) {
    let handle = match connect_authenticated(&host, port, &user, &passwd, &key_path).await {
        Ok(handle) => Arc::new(handle),
        Err(e) => {
            close_if_open(status, msg, &format!("ssh: {e}"));
            return;
        }
    };

    let mut channel = match handle.channel_open_session().await {
        Ok(c) => c,
        Err(e) => {
            close_if_open(status, msg, &format!("ssh: open session failed: {e}"));
            return;
        }
    };

    if let Err(e) = channel
        .request_pty(true, TERM, DEFAULT_COLS, DEFAULT_ROWS, 0, 0, &[])
        .await
    {
        close_if_open(status, msg, &format!("ssh: pty request failed: {e}"));
        return;
    }
    if let Err(e) = channel.request_shell(true).await {
        close_if_open(status, msg, &format!("ssh: shell request failed: {e}"));
        return;
    }

    status.store(ST_OPEN, Ordering::SeqCst);

    /// 读循环本轮的结果：命令或通道消息。
    enum Step {
        Cmd(Option<Cmd>),
        Msg(Option<ChannelMsg>),
    }

    // 读循环：命令（发送/resize/停止）与通道数据同时等待。
    // 不用固定超时轮询：按键写入由 `Cmd` 唤醒，通道数据由 russh 推送唤醒，
    // 两者都不会多等一个轮询周期（原 20 ms 轮询会给每次按键叠加延迟）。
    loop {
        let step = tokio::select! {
            cmd = channel_cmd.recv() => Step::Cmd(cmd),
            msg = channel.wait() => Step::Msg(msg),
        };
        match step {
            Step::Cmd(None) | Step::Msg(None) => {
                // 命令端全部断开（UI 已关闭）或连接被对端关闭。
                close_if_open(status, msg, "ssh: connection closed");
                break;
            }
            Step::Cmd(Some(Cmd::Stop)) => break,
            Step::Cmd(Some(Cmd::Data(b))) => {
                if channel.data_bytes(b).await.is_err() {
                    close_if_open(status, msg, "ssh: write failed (channel closed)");
                    break;
                }
            }
            Step::Cmd(Some(Cmd::Resize(cols, rows))) => {
                if let Err(e) = channel
                    .window_change(cols as u32, rows as u32, 0, 0)
                    .await
                {
                    eprintln!("ssh window_change failed: {e}");
                }
            }
            Step::Cmd(Some(Cmd::Signal(name))) => {
                if let Err(e) = channel.signal(Sig::Custom(name.clone())).await {
                    eprintln!("ssh signal {name} failed: {e}");
                }
            }
            Step::Cmd(Some(Cmd::Exec { script, reply })) => {
                // 独立 channel 执行，交给 runtime 并发驱动，读循环继续。
                let handle = Arc::clone(&handle);
                tokio::spawn(async move {
                    let result = exec_once(&handle, script).await;
                    let _ = reply.send(result);
                });
            }
            Step::Msg(Some(ChannelMsg::Data { data })) => {
                if out_tx.send(data.to_vec()).is_err() {
                    break; // UI 已关闭
                }
                wake.notify();
            }
            Step::Msg(Some(ChannelMsg::Eof)) => {
                close_if_open(status, msg, "ssh: EOF from remote");
                break;
            }
            Step::Msg(Some(ChannelMsg::Close)) => {
                close_if_open(status, msg, "ssh: channel closed");
                break;
            }
            Step::Msg(Some(_)) => {}
        }
    }
    // 连接状态已变化（断线/关闭）：唤醒 UI 立即刷新状态栏；
    // 随后 out_tx 随作用域 drop → UI 侧 rx Disconnected。
    wake.notify();
}

/// 打开 SSH 连接（非阻塞）。返回后立即可用；Open/Closed 状态经 `status()` 轮询。
pub fn open_ssh(s: &SshSession) -> Result<Box<dyn Conn>, AppError> {
    if s.host.trim().is_empty() {
        return Err(AppError::Other("ssh: empty host".into()));
    }
    if s.user.trim().is_empty() {
        return Err(AppError::Other("ssh: empty user".into()));
    }

    let passwd = match resolve_session_password(s) {
        Ok(p) => p,
        Err(e) => {
            return Err(AppError::Other(format!(
                "ssh: 密码解密失败（非 DPAPI 加密或跨机器？）: {e:?}"
            )));
        }
    };

    let (out_tx, out_rx) = mpsc::channel::<Vec<u8>>();
    let (cmd_tx, cmd_rx) = async_mpsc::unbounded_channel::<Cmd>();
    let wake = Waker::new();
    let wake_thread = wake.clone();
    let status = Arc::new(AtomicU8::new(ST_CONNECTING));
    let msg = Arc::new(Mutex::new(String::new()));

    let host = s.host.clone();
    let port = s.port;
    let user = s.user.clone();
    let key_path = s.ssh_key.clone();
    let p2 = passwd.clone();
    let st = Arc::clone(&status);
    let msg2 = Arc::clone(&msg);

    thread::Builder::new()
        .name("ssh-io".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match rt {
                Ok(rt) => {
                    rt.block_on(run_session(
                        host, port, user, p2, key_path, cmd_rx, out_tx, &wake_thread, &st, &msg2,
                    ));
                }
                Err(e) => {
                    *msg2.lock().unwrap() = format!("ssh runtime init failed: {e}");
                    st.store(ST_CLOSED, Ordering::SeqCst);
                }
            }
            // runtime 随作用域 drop → 连接关闭
        })
        .map_err(|e| AppError::Other(format!("spawn ssh-io thread failed: {e}")))?;

    Ok(Box::new(SshConn {
        cmd_tx: Some(cmd_tx),
        status,
        close_msg: msg,
        rx: out_rx,
        wake,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conn::Conn;

    #[test]
    fn local_conn_has_no_exec_source() {
        let conn = crate::local::open_local_command("true", &[], 80, 24).unwrap();
        assert!(conn.exec_source().is_none());
    }

    #[test]
    fn exec_source_returns_reply_and_times_out() {
        let (tx, mut rx) = async_mpsc::unbounded_channel();
        let status = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(ST_OPEN));

        let source = super::exec_source_with_timeout(
            tx.clone(),
            status.clone(),
            std::time::Duration::from_millis(50),
        );
        std::thread::spawn(move || {
            if let Some(Cmd::Exec { reply, .. }) = rx.blocking_recv() {
                let _ = reply.send(Ok("out".into()));
            }
        });
        assert_eq!(source("echo hi").unwrap(), "out");

        let (tx2, _rx2) = async_mpsc::unbounded_channel();
        let source2 = super::exec_source_with_timeout(
            tx2,
            status,
            std::time::Duration::from_millis(20),
        );
        assert!(source2("sleep 99").is_err());
    }
}
