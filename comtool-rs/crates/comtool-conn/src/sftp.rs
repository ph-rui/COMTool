//! SFTP 子系统连接（对应 C# `COMTool.Connections/SshSftpFileSystem`）。
//!
//! 与 SSH 终端一样使用同一份凭据另开一条连接（终端通道不能与 sftp
//! 子系统共用）：独立 `sftp-io` 线程内跑 tokio current-thread runtime，
//! UI 经标准 `mpsc` 命令队列收发，冲突问答同样经通道。
//! 主机密钥策略与 SSH 终端一致（接受任意，M1 口径）。

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use comtool_core::{AppError, SshSession, resolve_session_password};
use comtool_sftp::conflict::{ConflictAction, ConflictContext, ConflictDecision};
use comtool_sftp::engine::{
    ConflictResolver, TransferEngine, TransferOptions, TransferOutcome, TransferProgress,
    TransferRequest,
};
use comtool_sftp::fs::{FileSystem, FsError, FsResult};
use comtool_sftp::local::LocalFileSystem;
use comtool_sftp::path::{combine, normalize};
use comtool_sftp::{Entry, Permission, parse_group, parse_passwd};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::FileAttributes;

use crate::ssh::connect_authenticated;

// ---------------------------------------------------------------------------
// 远端文件系统（russh-sftp 适配）
// ---------------------------------------------------------------------------

struct RemoteFs<'a> {
    session: &'a SftpSession,
    users: &'a HashMap<u32, String>,
    groups: &'a HashMap<u32, String>,
    home: String,
}

fn map_sftp_err(path: &str, error: russh_sftp::client::error::Error) -> FsError {
    let message = error.to_string();
    if message.to_lowercase().contains("no such file") {
        FsError::NotFound(format!("{path}: {message}"))
    } else {
        FsError::Other(format!("{path}: {message}"))
    }
}

/// 把服务端属性映射为列表条目；属主/属组优先用服务端给的名称，
/// 其次 `/etc/passwd`、`/etc/group` 表，再退回数字 id，最后空串。
fn map_attrs(
    parent: &str,
    name: &str,
    attrs: &FileAttributes,
    users: &HashMap<u32, String>,
    groups: &HashMap<u32, String>,
) -> Entry {
    let file_type = attrs.file_type();
    let is_dir = file_type.is_dir();
    let is_symlink = file_type.is_symlink();
    let owner = attrs
        .user
        .clone()
        .or_else(|| attrs.uid.and_then(|uid| users.get(&uid).cloned()))
        .unwrap_or_else(|| attrs.uid.map(|uid| uid.to_string()).unwrap_or_default());
    let group = attrs
        .group
        .clone()
        .or_else(|| attrs.gid.and_then(|gid| groups.get(&gid).cloned()))
        .unwrap_or_else(|| attrs.gid.map(|gid| gid.to_string()).unwrap_or_default());
    Entry {
        name: name.to_string(),
        path: combine(parent, name),
        is_dir,
        is_symlink,
        size: if is_dir { 0 } else { attrs.len() },
        modified: attrs.mtime.map(|m| m as i64),
        permission: Permission::from_octal(attrs.permissions.unwrap_or(0)),
        owner,
        group,
    }
}

#[async_trait::async_trait]
impl<'a> FileSystem for RemoteFs<'a> {
    fn home_directory(&self) -> String {
        self.home.clone()
    }

    async fn list(&self, path: &str) -> FsResult<Vec<Entry>> {
        let requested = normalize(path);
        let dir = self
            .session
            .read_dir(&requested)
            .await
            .map_err(|e| map_sftp_err(&requested, e))?;
        let mut entries = Vec::new();
        for item in dir {
            let name = item.file_name();
            let meta = item.metadata();
            entries.push(map_attrs(&requested, &name, &meta, self.users, self.groups));
        }
        Ok(entries)
    }

    async fn open_read(
        &self,
        path: &str,
    ) -> FsResult<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        let file = self
            .session
            .open(path)
            .await
            .map_err(|e| map_sftp_err(path, e))?;
        Ok(Box::new(file))
    }

    async fn open_write(
        &self,
        path: &str,
    ) -> FsResult<Box<dyn tokio::io::AsyncWrite + Unpin + Send>> {
        let file = self
            .session
            .create(path)
            .await
            .map_err(|e| map_sftp_err(path, e))?;
        Ok(Box::new(file))
    }

    async fn create_dir(&self, path: &str) -> FsResult<()> {
        self.session
            .create_dir(path)
            .await
            .map_err(|e| map_sftp_err(path, e))
    }

    async fn rename(&self, from: &str, to: &str) -> FsResult<()> {
        // SFTP 协议对符号链接的 RENAME 只换链接本身，与 C# 的
        // RequestRenameRaw 同语义。
        self.session
            .rename(from, to)
            .await
            .map_err(|e| map_sftp_err(from, e))
    }

    async fn delete_file(&self, path: &str) -> FsResult<()> {
        self.session
            .remove_file(path)
            .await
            .map_err(|e| map_sftp_err(path, e))
    }

    async fn delete_dir(&self, path: &str, recursive: bool) -> FsResult<()> {
        if recursive {
            self.empty_dir(path).await?;
        }
        self.session
            .remove_dir(path)
            .await
            .map_err(|e| map_sftp_err(path, e))
    }

    async fn set_permissions(&self, path: &str, mode: u32) -> FsResult<()> {
        let attrs = FileAttributes {
            permissions: Some(mode & 0o7777),
            ..Default::default()
        };
        self.session
            .set_metadata(path, attrs)
            .await
            .map_err(|e| map_sftp_err(path, e))
    }

    async fn exists(&self, path: &str) -> FsResult<bool> {
        self.session
            .try_exists(path)
            .await
            .map_err(|e| map_sftp_err(path, e))
    }
}

impl<'a> RemoteFs<'a> {
    /// 递归清空目录（服务端拒绝删非空目录，故先逐项删除）。
    fn empty_dir<'s>(
        &'s self,
        path: &'s str,
    ) -> Pin<Box<dyn std::future::Future<Output = FsResult<()>> + Send + 's>> {
        Box::pin(async move {
            let Ok(dir) = self.session.read_dir(path).await else {
                // 目录已不在（并发删除）时不视为错误。
                return Ok(());
            };
            for item in dir {
                let name = item.file_name();
                let child = combine(path, &name);
                let meta = item.metadata();
                if meta.file_type().is_dir() {
                    self.empty_dir(&child).await?;
                } else {
                    self.session
                        .remove_file(&child)
                        .await
                        .map_err(|e| map_sftp_err(&child, e))?;
                }
            }
            Ok(())
        })
    }
}

// ---------------------------------------------------------------------------
// 冲突问答：worker（引擎侧）与 UI 侧的一对通道
// ---------------------------------------------------------------------------

/// 引擎侧：把冲突上下文发往 UI，等待决定。
pub struct ConflictWorker {
    out: mpsc::Sender<ConflictContext>,
    in_decisions: Arc<Mutex<mpsc::Receiver<ConflictDecision>>>,
    cancel: Arc<AtomicBool>,
}

/// UI 侧：读取冲突请求并回传决定。
pub struct ConflictUi {
    pub requests: mpsc::Receiver<ConflictContext>,
    answers: mpsc::Sender<ConflictDecision>,
}

impl ConflictUi {
    /// 回传一个冲突决定。
    pub fn answer(&self, decision: ConflictDecision) {
        let _ = self.answers.send(decision);
    }
}

/// 建一对冲突通道：`(worker 侧, ui 侧)`。
pub fn conflict_pair() -> (ConflictWorker, ConflictUi) {
    let (out, in_ui) = mpsc::channel();
    let (answers, in_worker) = mpsc::channel();
    (
        ConflictWorker::new(out, in_worker),
        ConflictUi {
            requests: in_ui,
            answers,
        },
    )
}

impl ConflictWorker {
    fn new(
        out: mpsc::Sender<ConflictContext>,
        in_decisions: mpsc::Receiver<ConflictDecision>,
    ) -> Self {
        Self {
            out,
            in_decisions: Arc::new(Mutex::new(in_decisions)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    fn set_cancel(self, cancel: Arc<AtomicBool>) -> Self {
        ConflictWorker { cancel, ..self }
    }
}

#[async_trait::async_trait]
impl ConflictResolver for ConflictWorker {
    async fn resolve(&self, context: &ConflictContext) -> ConflictDecision {
        if self.out.send(context.clone()).is_err() {
            // UI 已销毁：按跳过处理，避免整次传输卡死。
            return ConflictDecision::new(ConflictAction::Skip);
        }
        loop {
            match self
                .in_decisions
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_millis(150))
            {
                Ok(decision) => return decision,
                Err(RecvTimeoutError::Timeout) => {
                    if self.cancel.load(Ordering::Relaxed) {
                        return ConflictDecision::new(ConflictAction::Cancel);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return ConflictDecision::new(ConflictAction::Cancel);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 命令面：UI → worker
// ---------------------------------------------------------------------------

type Reply<T> = mpsc::Sender<Result<T, String>>;

enum Cmd {
    List {
        path: String,
        reply: Reply<Vec<Entry>>,
    },
    ReadFile {
        path: String,
        max_bytes: u64,
        reply: Reply<Vec<u8>>,
    },
    CreateDir {
        path: String,
        reply: Reply<()>,
    },
    CreateFile {
        path: String,
        reply: Reply<()>,
    },
    Rename {
        from: String,
        to: String,
        reply: Reply<()>,
    },
    Delete {
        entry: Entry,
        reply: Reply<()>,
    },
    Chmod {
        path: String,
        mode: u32,
        reply: Reply<()>,
    },
    Exists {
        path: String,
        reply: Reply<bool>,
    },
    Transfer {
        request: TransferRequest,
        options: TransferOptions,
        progress: mpsc::Sender<TransferProgress>,
        worker: ConflictWorker,
        cancel: Arc<AtomicBool>,
        reply: Reply<TransferOutcome>,
    },
    Shutdown,
}

/// SFTP 句柄：drop 时发送 Shutdown 并断开连接。
#[derive(Clone)]
pub struct SftpHandle {
    cmd: mpsc::Sender<Cmd>,
}

impl SftpHandle {
    pub fn list(&self, path: &str) -> mpsc::Receiver<Result<Vec<Entry>, String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.cmd.send(Cmd::List {
            path: path.to_string(),
            reply: tx,
        });
        rx
    }

    pub fn read_file(&self, path: &str, max_bytes: u64) -> mpsc::Receiver<Result<Vec<u8>, String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.cmd.send(Cmd::ReadFile {
            path: path.to_string(),
            max_bytes,
            reply: tx,
        });
        rx
    }

    pub fn create_dir(&self, path: &str) -> mpsc::Receiver<Result<(), String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.cmd.send(Cmd::CreateDir {
            path: path.to_string(),
            reply: tx,
        });
        rx
    }

    pub fn create_file(&self, path: &str) -> mpsc::Receiver<Result<(), String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.cmd.send(Cmd::CreateFile {
            path: path.to_string(),
            reply: tx,
        });
        rx
    }

    pub fn rename(&self, from: &str, to: &str) -> mpsc::Receiver<Result<(), String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.cmd.send(Cmd::Rename {
            from: from.to_string(),
            to: to.to_string(),
            reply: tx,
        });
        rx
    }

    pub fn delete(&self, entry: &Entry) -> mpsc::Receiver<Result<(), String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.cmd.send(Cmd::Delete {
            entry: entry.clone(),
            reply: tx,
        });
        rx
    }

    pub fn chmod(&self, path: &str, mode: u32) -> mpsc::Receiver<Result<(), String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.cmd.send(Cmd::Chmod {
            path: path.to_string(),
            mode,
            reply: tx,
        });
        rx
    }

    pub fn exists(&self, path: &str) -> mpsc::Receiver<Result<bool, String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.cmd.send(Cmd::Exists {
            path: path.to_string(),
            reply: tx,
        });
        rx
    }

    pub fn transfer(
        &self,
        request: TransferRequest,
        options: TransferOptions,
        progress: mpsc::Sender<TransferProgress>,
        worker: ConflictWorker,
        cancel: Arc<AtomicBool>,
    ) -> mpsc::Receiver<Result<TransferOutcome, String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.cmd.send(Cmd::Transfer {
            request,
            options,
            progress,
            worker,
            cancel,
            reply: tx,
        });
        rx
    }
}

impl Drop for SftpHandle {
    fn drop(&mut self) {
        let _ = self.cmd.send(Cmd::Shutdown);
    }
}

// ---------------------------------------------------------------------------
// 工作线程
// ---------------------------------------------------------------------------

/// 连接结果：Ok 为远端 home 目录。
pub struct SftpOpen {
    pub handle: SftpHandle,
    pub status: mpsc::Receiver<Result<String, String>>,
}

/// 用会话凭据打开 SFTP 连接（非阻塞，后台线程建立连接）。
pub fn open_sftp(session: &SshSession) -> Result<SftpOpen, AppError> {
    if session.host.trim().is_empty() {
        return Err(AppError::Other("sftp: empty host".into()));
    }
    if session.user.trim().is_empty() {
        return Err(AppError::Other("sftp: empty user".into()));
    }
    let passwd = match resolve_session_password(session) {
        Ok(p) => p,
        Err(e) => {
            return Err(AppError::Other(format!(
                "sftp: 密码解密失败（非 DPAPI 加密或跨机器？）: {e:?}"
            )));
        }
    };

    let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();
    let (status_tx, status_rx) = mpsc::channel();

    let host = session.host.clone();
    let port = session.port;
    let user = session.user.clone();
    let key_path = session.ssh_key.clone();

    thread::Builder::new()
        .name("sftp-io".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match rt {
                Ok(rt) => {
                    rt.block_on(run_sftp(
                        host, port, user, passwd, key_path, status_tx, cmd_rx,
                    ));
                }
                Err(e) => {
                    let _ = status_tx.send(Err(format!("sftp runtime init failed: {e}")));
                }
            }
        })
        .map_err(|e| AppError::Other(format!("spawn sftp-io thread failed: {e}")))?;

    Ok(SftpOpen {
        handle: SftpHandle { cmd: cmd_tx },
        status: status_rx,
    })
}

async fn run_sftp(
    host: String,
    port: u16,
    user: String,
    passwd: String,
    key_path: String,
    status_tx: mpsc::Sender<Result<String, String>>,
    cmd_rx: mpsc::Receiver<Cmd>,
) {
    let handle = match connect_authenticated(&host, port, &user, &passwd, &key_path).await {
        Ok(h) => h,
        Err(e) => {
            let _ = status_tx.send(Err(format!("sftp: {e}")));
            return;
        }
    };

    let channel = match handle.channel_open_session().await {
        Ok(c) => c,
        Err(e) => {
            let _ = status_tx.send(Err(format!("sftp: open session failed: {e}")));
            return;
        }
    };

    if let Err(e) = channel.request_subsystem(true, "sftp").await {
        let _ = status_tx.send(Err(format!("sftp: subsystem failed: {e}")));
        return;
    }

    let session = match SftpSession::new(channel.into_stream()).await {
        Ok(s) => s,
        Err(e) => {
            let _ = status_tx.send(Err(format!("sftp: init failed: {e}")));
            return;
        }
    };

    let home = session
        .canonicalize(".")
        .await
        .unwrap_or_else(|_| "/".to_string());

    // /etc/passwd、/etc/group 各读一次；读不到则属主/属组保留数字 id。
    let users = Arc::new(match session.read("/etc/passwd").await {
        Ok(bytes) => parse_passwd(&String::from_utf8_lossy(&bytes)),
        Err(_) => HashMap::new(),
    });
    let groups = Arc::new(match session.read("/etc/group").await {
        Ok(bytes) => parse_group(&String::from_utf8_lossy(&bytes)),
        Err(_) => HashMap::new(),
    });

    let _ = status_tx.send(Ok(home.clone()));

    let users_ref: &HashMap<u32, String> = &users;
    let groups_ref: &HashMap<u32, String> = &groups;
    let fs = RemoteFs {
        session: &session,
        users: users_ref,
        groups: groups_ref,
        home,
    };
    let local = LocalFileSystem::new();

    loop {
        let cmd = match cmd_rx.recv() {
            Ok(cmd) => cmd,
            Err(_) => break, // UI 侧句柄已 drop
        };
        match cmd {
            Cmd::List { path, reply } => {
                let _ = reply.send(fs.list(&path).await.map_err(|e| e.to_string()));
            }
            Cmd::ReadFile {
                path,
                max_bytes,
                reply,
            } => {
                let result = read_capped(&fs, &path, max_bytes).await;
                let _ = reply.send(result);
            }
            Cmd::CreateDir { path, reply } => {
                let _ = reply.send(fs.create_dir(&path).await.map_err(|e| e.to_string()));
            }
            Cmd::CreateFile { path, reply } => {
                let result = match fs.open_write(&path).await {
                    Ok(file) => {
                        drop(file); // Drop 发送 CLOSE
                        Ok(())
                    }
                    Err(e) => Err(e.to_string()),
                };
                let _ = reply.send(result);
            }
            Cmd::Rename { from, to, reply } => {
                let _ = reply.send(fs.rename(&from, &to).await.map_err(|e| e.to_string()));
            }
            Cmd::Delete { entry, reply } => {
                let result = if entry.is_dir {
                    fs.delete_dir(&entry.path, true).await
                } else {
                    fs.delete_file(&entry.path).await
                };
                let _ = reply.send(result.map_err(|e| e.to_string()));
            }
            Cmd::Chmod { path, mode, reply } => {
                let _ = reply.send(
                    fs.set_permissions(&path, mode)
                        .await
                        .map_err(|e| e.to_string()),
                );
            }
            Cmd::Exists { path, reply } => {
                let _ = reply.send(fs.exists(&path).await.map_err(|e| e.to_string()));
            }
            Cmd::Transfer {
                request,
                options,
                progress,
                worker,
                cancel,
                reply,
            } => {
                let worker = worker.set_cancel(Arc::clone(&cancel));
                let sink = move |p: TransferProgress| {
                    let _ = progress.send(p);
                };
                let outcome = TransferEngine::new(&fs, &local)
                    .run(&request, &options, &worker, &sink, &cancel)
                    .await;
                let _ = reply.send(Ok(outcome));
            }
            Cmd::Shutdown => break,
        }
    }

    let _ = session.close().await;
}

async fn read_capped(fs: &RemoteFs<'_>, path: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    use tokio::io::AsyncReadExt;
    let mut file = fs.open_read(path).await.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buffer[..n]);
        if out.len() as u64 > max_bytes {
            return Err(format!(
                "file exceeds {max_bytes} bytes (got {}+), aborting",
                out.len()
            ));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 时间格式化：远端 UTC 秒 → 本地 `yyyy-MM-dd HH:mm[:ss]`（无第三方日期库）
// ---------------------------------------------------------------------------

/// Windows 走 `FileTimeToSystemTime`，Unix 走 `localtime_r`；该换算只在
/// Unix 回退路径与单测中使用，Windows 非测试构建不编译，避免死代码告警。
#[cfg(any(unix, test))]
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Unix 秒（UTC）转本地时间 (年, 月, 日, 时, 分, 秒)。
#[cfg(unix)]
pub fn local_datetime(unix_secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    #[repr(C)]
    struct Tm {
        tm_sec: i32,
        tm_min: i32,
        tm_hour: i32,
        tm_mday: i32,
        tm_mon: i32,
        tm_year: i32, // 注意：本机 libc 为 musl 布局（year 在 mon 之后）
        tm_wday: i32,
        tm_yday: i32,
        tm_isdst: i32,
    }
    unsafe extern "C" {
        fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
    }
    unsafe {
        let mut tm = std::mem::zeroed::<Tm>();
        let res = localtime_r(&unix_secs, &mut tm);
        if !res.is_null() {
            return (
                tm.tm_year as i64 + 1900,
                tm.tm_mon as u32 + 1,
                tm.tm_mday as u32,
                tm.tm_hour as u32,
                tm.tm_min as u32,
                tm.tm_sec as u32,
            );
        }
    }
    // 兜底（不应发生）：按 UTC 的 civil 换算。
    let (y, m, d) = civil_from_days(unix_secs.div_euclid(86_400));
    let rem = unix_secs.rem_euclid(86_400);
    (
        y,
        m,
        d,
        (rem / 3600) as u32,
        ((rem % 3600) / 60) as u32,
        (rem % 60) as u32,
    )
}

/// Unix 秒（UTC）转本地时间。
#[cfg(windows)]
pub fn local_datetime(unix_secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    const FILETIME_OFFSET: i64 = 116_444_736_000_000_000; // 1601-01-01 → 1970-01-01
    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[repr(C)]
    struct SystemTime {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }
    unsafe extern "system" {
        fn FileTimeToLocalFileTime(input: *const FileTime, local: *mut FileTime);
        fn FileTimeToSystemTime(input: *const FileTime, system: *mut SystemTime);
    }
    let utc_100ns = unix_secs.saturating_mul(10_000_000) + FILETIME_OFFSET;
    let mut local = FileTime { low: 0, high: 0 };
    let mut sys = unsafe { std::mem::zeroed::<SystemTime>() };
    unsafe {
        let ft = FileTime {
            low: utc_100ns as u32,
            high: (utc_100ns >> 32) as u32,
        };
        FileTimeToLocalFileTime(&ft, &mut local);
        FileTimeToSystemTime(&local, &mut sys);
    }
    (
        sys.w_year as i64,
        sys.w_month as u32,
        sys.w_day as u32,
        sys.w_hour as u32,
        sys.w_minute as u32,
        sys.w_second as u32,
    )
}

/// `yyyy-MM-dd HH:mm`（本地时间）。
pub fn format_local(unix_secs: i64) -> String {
    let (y, mo, d, h, mi, _s) = local_datetime(unix_secs);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}")
}

/// `yyyy-MM-dd HH:mm:ss`（本地时间）。
pub fn format_local_seconds(unix_secs: i64) -> String {
    let (y, mo, d, h, mi, s) = local_datetime(unix_secs);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

// 供单元测试复用；避免未使用告警。

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_attrs_with_uid_fallbacks() {
        let users: HashMap<u32, String> = [(1000, "zlgmcu".to_string())].into();
        let groups: HashMap<u32, String> = [(1000, "zlgmcu".to_string())].into();
        let attrs = FileAttributes {
            size: Some(42),
            uid: Some(1000),
            gid: Some(1000),
            permissions: Some(0o100_644),
            mtime: Some(1_700_000_000),
            ..Default::default()
        };
        let entry = map_attrs("/home/u", "a.txt", &attrs, &users, &groups);
        assert_eq!(entry.name, "a.txt");
        assert_eq!(entry.path, "/home/u/a.txt");
        assert!(!entry.is_dir);
        assert!(!entry.is_symlink);
        assert_eq!(entry.size, 42);
        assert_eq!(entry.modified, Some(1_700_000_000));
        assert_eq!(entry.permission.to_octal_text(), "644");
        assert_eq!(entry.owner, "zlgmcu");
        assert_eq!(entry.group, "zlgmcu");
    }

    #[test]
    fn maps_attrs_without_uid_keeps_empty_owner() {
        let attrs = FileAttributes {
            size: Some(1),
            permissions: Some(0o100_755),
            ..Default::default()
        };
        let entry = map_attrs("/", "d", &attrs, &HashMap::new(), &HashMap::new());
        assert_eq!(entry.owner, "");
        assert_eq!(entry.group, "");
    }

    #[test]
    fn maps_symlink_type_and_server_user_name() {
        let users: HashMap<u32, String> = HashMap::new();
        let groups: HashMap<u32, String> = HashMap::new();
        let attrs = FileAttributes {
            size: Some(0),
            uid: Some(0),
            user: Some("root".to_string()),
            gid: Some(0),
            group: Some("wheel".to_string()),
            permissions: Some(0o120_777),
            ..Default::default()
        };
        let entry = map_attrs("/a", "link", &attrs, &users, &groups);
        assert!(entry.is_symlink);
        assert_eq!(entry.owner, "root");
        assert_eq!(entry.group, "wheel");
    }

    #[test]
    fn maps_unknown_gid_to_number() {
        let attrs = FileAttributes {
            size: Some(1),
            gid: Some(4242),
            permissions: Some(0o100_644),
            ..Default::default()
        };
        let entry = map_attrs("/", "f", &attrs, &HashMap::new(), &HashMap::new());
        assert_eq!(entry.group, "4242");
    }

    #[test]
    fn maps_directory_size_to_zero() {
        let attrs = FileAttributes {
            size: Some(4096),
            permissions: Some(0o040_755),
            ..Default::default()
        };
        let entry = map_attrs("/", "d", &attrs, &HashMap::new(), &HashMap::new());
        assert!(entry.is_dir);
        assert_eq!(entry.size, 0);
    }

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 1969-12-31（负天数）
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        // 1_700_000_000 UTC = 2023-11-14 22:13:20
        assert_eq!(civil_from_days(1_700_000_000 / 86_400), (2023, 11, 14));
    }

    #[test]
    fn local_datetime_offset_plausible() {
        // 1_700_000_000 = 2023-11-14 22:13:20 UTC；真实时区偏移（-12h ~ +14h）下
        // 本地日期只可能是 11-14 或 11-15，分秒不变。
        let (y, mo, d, _h, mi, s) = local_datetime(1_700_000_000);
        assert_eq!(y, 2023);
        assert_eq!(mo, 11);
        assert!(d == 14 || d == 15, "d={d}");
        assert_eq!(mi, 13);
        assert_eq!(s, 20);
    }

    #[test]
    fn format_local_shapes() {
        let text = format_local(1_700_000_000);
        assert_eq!(text.len(), 16);
        assert_eq!(&text[4..5], "-");
        assert_eq!(&text[7..8], "-");
        assert_eq!(&text[10..11], " ");
        assert_eq!(&text[13..14], ":");
        let text = format_local_seconds(1_700_000_000);
        assert_eq!(text.len(), 19);
        assert_eq!(&text[16..17], ":");
    }
}
