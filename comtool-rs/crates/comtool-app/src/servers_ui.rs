//! 服务器管理窗口的宿主状态机（headless 可测）。
//!
//! 对应 C# `ServersManagementViewModel`：9 行固定条目、根目录解析、
//! 启动/停止、运行时限倒计时、日志 500 行截断。UI 绘制在 `servers_view.rs`。

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use comtool_core::config::AppConfig;
pub use comtool_servers::ssh::current_username;
use comtool_servers::{
    CronConfig, CronServer, FtpConfig, FtpServer, HttpConfig, HttpFileServer, IperfConfig,
    IperfServer, LogQueue, ServerHost, SshConfig, SshServer, TelnetConfig, TelnetServer,
    TftpConfig, TftpServer,
};

/// 日志保留上限（C# `MaxLogLines`）。
const MAX_LOG_LINES: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ServerKind {
    Tftp,
    Ftp,
    Http,
    Ssh,
    Telnet,
    Nfs,
    Vnc,
    Cron,
    Iperf,
}

impl ServerKind {
    pub const ALL: [ServerKind; 9] = [
        ServerKind::Tftp,
        ServerKind::Ftp,
        ServerKind::Http,
        ServerKind::Ssh,
        ServerKind::Telnet,
        ServerKind::Nfs,
        ServerKind::Vnc,
        ServerKind::Cron,
        ServerKind::Iperf,
    ];

    /// 左侧行名（C# 原文）。
    pub fn label(self) -> &'static str {
        match self {
            ServerKind::Tftp => "TFTP 服务器",
            ServerKind::Ftp => "FTP 服务器",
            ServerKind::Http => "HTTP 服务器",
            ServerKind::Ssh => "SSH/SFTP 服务器",
            ServerKind::Telnet => "Telnet 服务器",
            ServerKind::Nfs => "NFS 服务器",
            ServerKind::Vnc => "VNC 服务器",
            ServerKind::Cron => "Cron 服务器",
            ServerKind::Iperf => "Iperf 服务器",
        }
    }

    /// 右侧面板标题（C# 原文）。
    pub fn panel_title(self) -> &'static str {
        match self {
            ServerKind::Tftp => "TFTP 服务器设置",
            ServerKind::Ftp => "FTP 服务器设置",
            ServerKind::Http => "HTTP 服务器设置",
            ServerKind::Ssh => "SSH/SFTP 服务器设置",
            ServerKind::Telnet => "Telnet 服务器设置",
            ServerKind::Nfs => "NFS 服务器设置 (实验性)",
            ServerKind::Vnc => "VNC 服务器设置",
            ServerKind::Cron => "Cron 服务器设置",
            ServerKind::Iperf => "IPERF 服务器设置",
        }
    }

    /// 已实现除 NFS/VNC 外的七行；NFS/VNC 仅预留界面。
    pub fn is_implemented(self) -> bool {
        !matches!(self, ServerKind::Nfs | ServerKind::Vnc)
    }

    /// 与 C# `IServerHost.Name` 对齐。
    pub fn engine_name(self) -> &'static str {
        match self {
            ServerKind::Tftp => "TFTP server",
            ServerKind::Ftp => "FTP server",
            ServerKind::Http => "HTTP server",
            ServerKind::Ssh => "SSH server",
            ServerKind::Telnet => "Telnet server",
            ServerKind::Nfs => "NFS 服务器",
            ServerKind::Vnc => "VNC 服务器",
            ServerKind::Cron => "Cron server",
            ServerKind::Iperf => "IPERF server",
        }
    }

    /// 启动未实现行时写入日志的文案；已实现返回 `None`。
    pub fn placeholder_message(self) -> Option<&'static str> {
        match self {
            ServerKind::Nfs => Some(
                "NFS 服务器暂未实现：真实 NFS 服务需要系统级组件（portmapper/mountd/NFSd），本版本仅预留界面",
            ),
            ServerKind::Vnc => {
                Some("VNC 服务器暂未实现：需要 RFB 协议与虚拟画面，本版本仅预留界面")
            }
            _ => None,
        }
    }
}

/// 本机首个非环回 IPv4（VNC 面板展示）；无法判定时回落 `127.0.0.1`。
pub fn local_ip() -> String {
    if let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0")
        && socket.connect("8.8.8.8:80").is_ok()
        && let Ok(addr) = socket.local_addr()
        && let std::net::IpAddr::V4(v4) = addr.ip()
        && !v4.is_loopback()
    {
        return v4.to_string();
    }
    "127.0.0.1".into()
}

/// 根目录解析（C# `ServersManagementViewModel.RootFor`）：
/// 配置值 trim 后非空则用它（相对路径按当前目录展开）；
/// SSH 默认用户主目录；其余默认文档目录。
pub fn resolve_root(kind: ServerKind, configured: &str) -> PathBuf {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        let path = PathBuf::from(trimmed);
        return if path.is_absolute() {
            path
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(&path))
                .unwrap_or(path)
        };
    }

    let home = home_dir();
    if kind == ServerKind::Ssh {
        return home;
    }
    home.join("Documents")
}

fn home_dir() -> PathBuf {
    for key in ["USERPROFILE", "HOME"] {
        if let Ok(value) = std::env::var(key)
            && !value.trim().is_empty()
        {
            return PathBuf::from(value);
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// 配置里 FTP 用户名为空时的默认值（C# `Environment.UserName`）。
pub fn ftp_default_username() -> String {
    for key in ["USERNAME", "USER"] {
        if let Ok(value) = std::env::var(key)
            && !value.trim().is_empty()
        {
            return value;
        }
    }
    String::new()
}

pub struct ServerRowState {
    pub kind: ServerKind,
    /// 已加 `[HH:mm:ss] ` 前缀的日志，最多 500 行。
    pub lines: VecDeque<String>,
    pub deadline: Option<Instant>,
    pub last_error: Option<String>,
    pub running: bool,
    host: Option<Box<dyn ServerHost>>,
    logs: LogQueue,
}

impl ServerRowState {
    fn new(kind: ServerKind) -> Self {
        Self {
            kind,
            lines: VecDeque::new(),
            deadline: None,
            last_error: None,
            running: false,
            host: None,
            logs: LogQueue::new(),
        }
    }

    /// 已带时间戳的行（引擎日志经 `pump_logs` 加前缀后写入）。
    fn push_line(&mut self, line: impl Into<String>) {
        self.lines.push_back(line.into());
        while self.lines.len() > MAX_LOG_LINES {
            self.lines.pop_front();
        }
    }

    /// UI 侧消息：与 C# `AddLine` 一样由 UI 加时间戳。
    fn push_message(&mut self, message: impl AsRef<str>) {
        let line = format_log_line(SystemTime::now(), message.as_ref());
        self.push_line(line);
    }
}

pub struct ServerManager {
    pub rows: Vec<ServerRowState>,
}

impl Default for ServerManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerManager {
    pub fn new() -> Self {
        Self {
            rows: ServerKind::ALL
                .iter()
                .map(|kind| ServerRowState::new(*kind))
                .collect(),
        }
    }

    pub fn row(&self, kind: ServerKind) -> &ServerRowState {
        self.rows
            .iter()
            .find(|row| row.kind == kind)
            .expect("ServerKind::ALL 覆盖全部 9 行")
    }

    fn row_mut(&mut self, kind: ServerKind) -> &mut ServerRowState {
        self.rows
            .iter_mut()
            .find(|row| row.kind == kind)
            .expect("ServerKind::ALL 覆盖全部 9 行")
    }

    /// 启动一行；失败时已写入日志并返回 false。
    pub fn start(&mut self, kind: ServerKind, cfg: &AppConfig) -> bool {
        if self.row(kind).running {
            return true;
        }
        if let Some(message) = kind.placeholder_message() {
            self.row_mut(kind).push_message(message);
            return false;
        }

        let (configured_root, runtime_enabled, runtime_seconds) = match kind {
            ServerKind::Tftp => (
                cfg.servers.tftp.root_directory.as_str(),
                cfg.servers.tftp.enable_runtime_limit,
                cfg.servers.tftp.runtime_seconds,
            ),
            ServerKind::Ftp => (
                cfg.servers.ftp.root_directory.as_str(),
                cfg.servers.ftp.enable_runtime_limit,
                cfg.servers.ftp.runtime_seconds,
            ),
            ServerKind::Http => (
                cfg.servers.http.root_directory.as_str(),
                cfg.servers.http.enable_runtime_limit,
                cfg.servers.http.runtime_seconds,
            ),
            ServerKind::Ssh => (
                cfg.servers.ssh.root_directory.as_str(),
                cfg.servers.ssh.enable_runtime_limit,
                cfg.servers.ssh.runtime_seconds,
            ),
            ServerKind::Telnet => (
                "",
                cfg.servers.telnet.enable_runtime_limit,
                cfg.servers.telnet.runtime_seconds,
            ),
            ServerKind::Cron => (
                "",
                cfg.servers.cron.enable_runtime_limit,
                cfg.servers.cron.runtime_seconds,
            ),
            ServerKind::Iperf => (
                "",
                cfg.servers.iperf.enable_runtime_limit,
                cfg.servers.iperf.runtime_seconds,
            ),
            ServerKind::Nfs | ServerKind::Vnc => unreachable!("占位行已在上面返回"),
        };

        let root = resolve_root(kind, configured_root);
        let needs_root = matches!(
            kind,
            ServerKind::Tftp | ServerKind::Ftp | ServerKind::Http | ServerKind::Ssh
        );
        if needs_root && !root.is_dir() {
            self.row_mut(kind)
                .push_message(format!("根目录不存在：{}", root.display()));
            return false;
        }

        let logs = self.row(kind).logs.clone();
        let host: Box<dyn ServerHost> = match kind {
            ServerKind::Tftp => Box::new(TftpServer::new(
                TftpConfig {
                    port: cfg.servers.tftp.port,
                    root,
                    show_download: cfg.servers.tftp.show_download_info,
                    show_upload: cfg.servers.tftp.show_upload_info,
                },
                logs,
            )),
            ServerKind::Ftp => Box::new(FtpServer::new(
                FtpConfig {
                    port: cfg.servers.ftp.port,
                    root,
                    username: cfg.servers.ftp.username.clone(),
                    password: cfg.servers.ftp.password.clone(),
                    allow_anonymous: cfg.servers.ftp.allow_anonymous,
                },
                logs,
            )),
            ServerKind::Http => Box::new(HttpFileServer::new(
                HttpConfig {
                    port: cfg.servers.http.port,
                    root,
                    allow_directory_listing: cfg.servers.http.allow_directory_listing,
                },
                logs,
            )),
            ServerKind::Ssh => Box::new(SshServer::new(
                SshConfig {
                    port: cfg.servers.ssh.port,
                    root,
                },
                logs,
            )),
            ServerKind::Telnet => Box::new(TelnetServer::new(
                TelnetConfig {
                    port: cfg.servers.telnet.port,
                },
                logs,
            )),
            ServerKind::Cron => Box::new(CronServer::new(
                CronConfig {
                    expression: cfg.servers.cron.cron_expression.clone(),
                    command: cfg.servers.cron.command.clone(),
                },
                logs,
            )),
            ServerKind::Iperf => Box::new(IperfServer::new(
                IperfConfig {
                    port: cfg.servers.iperf.port,
                    binary: crate::iperf_binary::locate(),
                },
                logs,
            )),
            ServerKind::Nfs | ServerKind::Vnc => unreachable!("占位行已在上面返回"),
        };

        let row = self.row_mut(kind);
        let mut host = host;
        if let Err(err) = host.start() {
            let text = err.to_string();
            row.last_error = Some(text.clone());
            row.push_message(text);
            return false;
        }

        // 占位引擎与缺失 iperf 二进制只写日志，行保持未运行（C# 同）。
        if !host.is_running() {
            row.running = false;
            row.last_error = None;
            row.deadline = None;
            return false;
        }

        row.running = true;
        row.last_error = None;
        row.deadline = if runtime_enabled {
            Some(Instant::now() + Duration::from_secs(u64::from(runtime_seconds)))
        } else {
            None
        };
        row.host = Some(host);
        true
    }

    pub fn stop(&mut self, kind: ServerKind) {
        let row = self.row_mut(kind);
        row.deadline = None;
        if let Some(mut host) = row.host.take() {
            host.stop();
        }
        row.running = false;
    }

    pub fn stop_all(&mut self) {
        for kind in ServerKind::ALL {
            self.stop(kind);
        }
    }

    /// 运行时限到点停止（C# `OnTimerTick`：先写文案再停）。
    pub fn tick(&mut self, now: Instant) {
        for kind in ServerKind::ALL {
            let expired = self
                .row(kind)
                .deadline
                .map(|deadline| deadline <= now)
                .unwrap_or(false);
            if !expired {
                continue;
            }
            self.row_mut(kind)
                .push_message("服务器运行时间到，服务器已停止");
            self.stop(kind);
        }
    }

    /// 把引擎待处理日志加时间戳入行。
    pub fn pump_logs(&mut self) {
        for row in &mut self.rows {
            let pending = row.logs.drain();
            for line in pending {
                row.push_line(format_log_line(SystemTime::now(), &line));
            }
        }
    }

    /// 剩余秒数（向上取整，最小 0）；无运行时限返回 `None`。
    pub fn countdown(&self, kind: ServerKind, now: Instant) -> Option<u64> {
        let deadline = self.row(kind).deadline?;
        let remaining = deadline.saturating_duration_since(now);
        Some(remaining.as_secs_f64().ceil() as u64)
    }

    pub fn clear_log(&mut self, kind: ServerKind) {
        self.row_mut(kind).lines.clear();
    }

    /// UI 侧提示行（带时间戳），例如配置保存失败。
    pub fn log_notice(&mut self, kind: ServerKind, message: &str) {
        self.row_mut(kind).push_message(message);
    }

    pub fn any_running(&self) -> bool {
        self.rows.iter().any(|row| row.running)
    }
}

impl Drop for ServerManager {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// `[HH:mm:ss] line`；Windows 本地时间，其他平台 UTC。
pub fn format_log_line(now: SystemTime, line: &str) -> String {
    let (hour, minute, second) = local_hms(now);
    format!("[{hour:02}:{minute:02}:{second:02}] {line}")
}

#[cfg(windows)]
fn local_hms(_now: SystemTime) -> (u16, u16, u16) {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTimeFields {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    unsafe extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTimeFields);
    }

    let mut time = SystemTimeFields::default();
    // SAFETY: GetLocalTime 只写入调用方提供的 SYSTEMTIME 结构。
    unsafe { GetLocalTime(&mut time) };
    (time.hour, time.minute, time.second)
}

#[cfg(not(windows))]
fn local_hms(now: SystemTime) -> (u16, u16, u16) {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() % 86_400)
        .unwrap_or(0);
    (
        (seconds / 3600) as u16,
        (seconds % 3600 / 60) as u16,
        (seconds % 60) as u16,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let n = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
            let path =
                std::env::temp_dir().join(format!("comtool-servers-ui-{}-{n}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn http_config(root: &std::path::Path) -> AppConfig {
        let mut cfg = AppConfig::default();
        cfg.servers.http.port = 0;
        cfg.servers.http.root_directory = root.to_string_lossy().into_owned();
        cfg
    }

    #[test]
    fn log_cap_is_500() {
        let mut manager = ServerManager::new();
        let row = manager.row_mut(ServerKind::Http);
        for i in 0..600 {
            row.push_line(format!("line {i}"));
        }
        assert_eq!(row.lines.len(), 500);
        assert_eq!(row.lines.front().unwrap().as_str(), "line 100");
        assert_eq!(row.lines.back().unwrap().as_str(), "line 599");
    }

    #[test]
    fn runtime_limit_stops_server() {
        let dir = TempDir::new();
        let cfg = http_config(&dir.0);
        let mut manager = ServerManager::new();
        assert!(manager.start(ServerKind::Http, &cfg));

        let now = Instant::now();
        manager.row_mut(ServerKind::Http).deadline = Some(now);
        manager.tick(now + Duration::from_secs(1));

        assert!(!manager.row(ServerKind::Http).running);
        manager.pump_logs();
        assert!(
            manager
                .row(ServerKind::Http)
                .lines
                .iter()
                .any(|line| line.ends_with("服务器运行时间到，服务器已停止")),
            "{:?}",
            manager.row(ServerKind::Http).lines
        );
    }

    #[test]
    fn countdown_formats_ceil_seconds() {
        let dir = TempDir::new();
        let cfg = http_config(&dir.0);
        let mut manager = ServerManager::new();
        assert!(manager.start(ServerKind::Http, &cfg));

        let now = Instant::now();
        manager.row_mut(ServerKind::Http).deadline = Some(now + Duration::from_millis(1200));
        assert_eq!(manager.countdown(ServerKind::Http, now), Some(2));

        manager.row_mut(ServerKind::Http).deadline = None;
        assert_eq!(manager.countdown(ServerKind::Http, now), None);
        manager.stop(ServerKind::Http);
    }

    #[test]
    fn nfs_and_vnc_log_placeholder_and_stay_stopped() {
        let cfg = AppConfig::default();
        let mut manager = ServerManager::new();

        for kind in [ServerKind::Nfs, ServerKind::Vnc] {
            assert!(!manager.start(kind, &cfg));
            assert!(!manager.row(kind).running);
            assert!(
                manager
                    .row(kind)
                    .lines
                    .front()
                    .unwrap()
                    .contains("暂未实现")
            );
        }
        assert!(!manager.any_running());
    }

    #[test]
    fn cron_starts_and_stops() {
        let mut cfg = AppConfig::default();
        cfg.servers.cron.cron_expression = "* * * * *".into();
        cfg.servers.cron.command = "echo wp8-ui".into();
        cfg.servers.cron.enable_runtime_limit = false;

        let mut manager = ServerManager::new();
        assert!(
            manager.start(ServerKind::Cron, &cfg),
            "{:?}",
            manager.row(ServerKind::Cron).lines
        );
        assert!(manager.row(ServerKind::Cron).running);
        manager.pump_logs();
        assert!(
            manager
                .row(ServerKind::Cron)
                .lines
                .iter()
                .any(|line| line.contains("Cron server started"))
        );

        manager.stop(ServerKind::Cron);
        manager.pump_logs();
        assert!(!manager.row(ServerKind::Cron).running);
        assert!(
            manager
                .row(ServerKind::Cron)
                .lines
                .iter()
                .any(|line| line.contains("Cron server stopped"))
        );
    }

    #[test]
    fn cron_invalid_expression_stays_stopped() {
        let mut cfg = AppConfig::default();
        cfg.servers.cron.cron_expression = "* * * *".into();
        cfg.servers.cron.command = "echo x".into();

        let mut manager = ServerManager::new();
        assert!(!manager.start(ServerKind::Cron, &cfg));
        assert!(!manager.row(ServerKind::Cron).running);
        manager.pump_logs();
        assert!(
            manager
                .row(ServerKind::Cron)
                .lines
                .iter()
                .any(|line| line.contains("Cron 表达式无效"))
        );
    }

    #[test]
    fn local_ip_is_non_empty() {
        assert!(!local_ip().is_empty());
    }

    #[test]
    fn ssh_and_telnet_start_on_ephemeral_port() {
        let mut cfg = AppConfig::default();
        cfg.servers.ssh.port = 0;
        cfg.servers.telnet.port = 0;
        let mut manager = ServerManager::new();

        assert!(
            manager.start(ServerKind::Ssh, &cfg),
            "{:?}",
            manager.row(ServerKind::Ssh).lines
        );
        assert!(manager.row(ServerKind::Ssh).running);
        manager.stop(ServerKind::Ssh);
        assert!(!manager.row(ServerKind::Ssh).running);

        assert!(
            manager.start(ServerKind::Telnet, &cfg),
            "{:?}",
            manager.row(ServerKind::Telnet).lines
        );
        assert!(manager.row(ServerKind::Telnet).running);
        manager.pump_logs();
        assert!(
            manager
                .row(ServerKind::Telnet)
                .lines
                .iter()
                .any(|l| l.contains("Telnet server started"))
        );
        manager.stop(ServerKind::Telnet);
    }
}
