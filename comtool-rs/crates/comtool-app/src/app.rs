//! COMTool (Rust) 主应用：tab 管理 + 新建连接对话框 + 连接编排。
//!
//! 数据面（单一）：各 Tab 的 Conn 读线程 → mpsc → 每帧 pump_rx → Term →
//! 每帧直接读 grid 渲染。无帧快照、无双数据源（对齐 plan M1 架构）。
//!
//! 与 plan 接口的偏差：
//! - `fonts: FontSet` 上移到 ComtoolApp 共享（字体字节按 'static 泄漏，
//!   每 tab 一份会重复泄漏 17MB CJK 字体）；
//! - `conn_tx: Vec<mpsc::Sender>` 不需要：每个 Conn 自持读线程→mpsc，
//!   Tab::pump_rx 直接消费 conn.rx()。

use comtool_conn::{
    Conn, ConnStatus, TcpClientOptions, TelnetOpenOptions, list_serial_ports, open_local,
    open_serial, open_ssh, open_tcp_client, open_tcp_server, open_telnet,
};
use comtool_core::{
    AppConfig, SerialSession, SshSession, TcpSession, TcpTarget, TelnetSession, resolve_passwd_enc,
    resolve_session_password, store_passwd_enc, store_session_password,
};
use comtool_term::FontSet;

use crate::servers_ui::{ServerKind, ServerManager};
use crate::sidebar::{ConnState, SessionKind, SidebarTab};
use crate::tabs::{Tab, status_text};
use crate::zmodem_dialog::ZmodemSendDialog;
use crate::zmodem_tab::PendingSend;

const SCROLLBACK: u32 = 10000;
/// 对话框输入框统一宽度（C# ConnectionSettingsWindow 字段列 155px，取 200 便于读长主机名）。
const FIELD_W: f32 = 200.0;
const DEFAULT_COLS: u16 = 119;
const DEFAULT_ROWS: u16 = 37;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum DialogMode {
    #[default]
    Serial,
    Ssh,
    Telnet,
    Tcp,
}

/// SSH 密码重输状态：输入仅用于本次连接，不写入 config（T8）。
pub struct SshPrompt {
    pub session: SshSession,
    pub password: String,
    pub title: String,
}

/// 移除会话确认框状态（M2-WP1 T4；C# ConfirmDialog 对齐，问句英文）。
pub struct RemoveConfirm {
    pub kind: crate::sidebar::SessionKind,
    pub id: String,
    pub question: String,
    pub detail: String,
}

pub struct NewTabDialog {
    pub mode: DialogMode,
    // ── serial（C# SerialPanel 全字段）──
    pub port: String,
    pub port_index: usize,
    pub baud: u32,
    pub bytesize: u8,
    pub parity: String,
    pub stopbits: String,
    pub flowcontrol: String,
    pub rts: bool,
    pub dtr: bool,
    // ── ssh（C# SshPanel 全字段）──
    pub host: String,
    pub ssh_port: String,
    pub user: String,
    pub alias: String,
    pub keyfile: String,
    pub password: String,
    /// Remember password（C# 默认勾选）。false → 密码不写盘，仅本次连接用。
    pub remember_password: bool,
    // ── telnet（复用 host/user/alias/password/remember_password，仅端口独立）──
    pub telnet_port: String,
    // ── tcp（独立字段：串口的 `port` 是端口名，不复用）──
    pub tcp_mode: String,
    pub tcp_target: String,
    pub tcp_port: String,
    pub tcp_auto_reconnect: bool,
    pub tcp_interval: String,
    /// 校验失败消息（非空时对话框保留并红字显示）。
    pub error: Option<String>,
}

impl Default for NewTabDialog {
    fn default() -> Self {
        NewTabDialog {
            mode: DialogMode::Serial,
            port: String::new(),
            port_index: 0,
            baud: 115200,
            bytesize: 8,
            parity: "None".into(),
            stopbits: "1".into(),
            flowcontrol: "None".into(),
            rts: false,
            dtr: false,
            host: String::new(),
            ssh_port: "22".into(),
            user: String::new(),
            alias: String::new(),
            keyfile: String::new(),
            password: String::new(),
            remember_password: true,
            telnet_port: "23".into(),
            tcp_mode: "client".into(),
            tcp_target: "127.0.0.1:2345".into(),
            tcp_port: "2345".into(),
            tcp_auto_reconnect: false,
            tcp_interval: "1.0".into(),
            error: None,
        }
    }
}

/// 串口表单校验（C# OpenSerialAsync 报错文案原文）。
pub fn validate_serial(port: &str, baud: u32) -> Option<String> {
    if port.trim().is_empty() {
        return Some("Port must not be empty.".into());
    }
    if baud == 0 {
        return Some("Baudrate must be a positive integer.".into());
    }
    None
}

/// SSH 表单校验（C# OpenSshAsync 报错文案原文）。port 解析失败不在此报错，
/// 连接时回落 22（C# NormalizePort 语义）。
pub fn validate_ssh(host: &str, _port: &str, user: &str) -> Option<String> {
    if host.trim().is_empty() {
        return Some("Host must not be empty.".into());
    }
    if user.trim().is_empty() {
        return Some("User must not be empty.".into());
    }
    None
}

/// Telnet 表单校验（C# `OpenTelnetAsync` 报错文案原文）。
pub fn validate_telnet(host: &str, port: &str) -> Option<String> {
    if host.trim().is_empty() {
        return Some("Host must not be empty.".into());
    }
    match port.trim().parse::<i32>() {
        Ok(p) if comtool_core::valid_tcp_port(p) => None,
        _ => Some("Telnet port must be between 1 and 65535.".into()),
    }
}

/// TCP 表单校验（C# `OpenTcpAsync` 报错文案原文）：server 只校验端口，
/// client 校验 target 与重连间隔。
pub fn validate_tcp(mode: &str, target: &str, port: &str, interval: &str) -> Option<String> {
    if comtool_core::normalize_tcp_mode(mode) == "server" {
        return match port.trim().parse::<i32>() {
            Ok(p) if comtool_core::valid_tcp_port(p) => None,
            _ => Some("Port must be between 1 and 65535.".into()),
        };
    }
    if comtool_core::TcpTarget::parse(target).is_none() {
        return Some("Target must be host[:port].".into());
    }
    match interval.trim().parse::<f64>() {
        Ok(v) if v.is_finite() && v > 0.0 => None,
        _ => Some("Reconnect interval must be a positive number of seconds.".into()),
    }
}

/// 接收结果落盘：每个文件移动到保存目录（重名自动加 `(n)`），返回成功数量。
fn save_received(result: &comtool_zmodem::TransferResult) -> Result<usize, String> {
    let hook_dir = std::env::var("COMTOOL_RS_ZMODEM_SAVE_DIR")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from);
    let mut saved = 0usize;
    for file in &result.files {
        let target = if let Some(dir) = &hook_dir {
            std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
            unique_path(dir, &file.name)
        } else {
            #[cfg(windows)]
            {
                match rfd::FileDialog::new()
                    .set_title("Save received file")
                    .set_file_name(&file.name)
                    .save_file()
                {
                    Some(path) => path,
                    None => {
                        let _ = std::fs::remove_file(&file.path);
                        continue;
                    }
                }
            }
            #[cfg(not(windows))]
            {
                let dir = default_save_dir();
                std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
                unique_path(&dir, &file.name)
            }
        };
        move_file(&file.path, &target)?;
        saved += 1;
    }
    Ok(saved)
}

/// 目标已存在时依次尝试 `name (1).ext`、`name (2).ext`……。
pub fn unique_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let path = std::path::Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("file");
    let ext = path.extension().and_then(|value| value.to_str());
    for index in 1..10_000u32 {
        let file = match ext {
            Some(ext) => format!("{stem} ({index}).{ext}"),
            None => format!("{stem} ({index})"),
        };
        let candidate = dir.join(file);
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(name)
}

/// 先 `rename`；跨文件系统时退化为复制后删除源文件。
fn move_file(source: &std::path::Path, target: &std::path::Path) -> Result<(), String> {
    if std::fs::rename(source, target).is_ok() {
        return Ok(());
    }
    std::fs::copy(source, target).map_err(|error| error.to_string())?;
    let _ = std::fs::remove_file(source);
    Ok(())
}

#[cfg(not(windows))]
fn default_save_dir() -> std::path::PathBuf {
    match std::env::var_os("HOME") {
        Some(home) => std::path::PathBuf::from(home).join("Downloads"),
        None => comtool_zmodem::temp_output_dir(),
    }
}

pub struct ComtoolApp {
    pub cfg: AppConfig,
    pub fonts: FontSet,
    pub tabs: Vec<Tab>,
    pub active: usize,
    next_id: u64,
    pub ports: Vec<(String, String)>,
    pub dialog_open: bool,
    pub dialog: NewTabDialog,
    /// 配置文件路径（T8：保存新会话时写回该文件）
    pub cfg_path: std::path::PathBuf,
    /// SSH 密码重输对话框状态（T8）；None = 未打开
    pub ssh_prompt: Option<SshPrompt>,
    /// 移除会话确认框状态（M2-WP1 T4）；None = 未打开
    pub remove_confirm: Option<RemoveConfirm>,
    /// 调试钩子已处理标记（COMTOOL_RS_DEMO_DIALOG，仅首帧生效，T7 截图验收用）
    demo_dialog_done: bool,
    /// 服务器管理窗口是否打开（关闭窗口不停止服务器）。
    pub servers_open: bool,
    /// 当前选中的服务器行；None = 欢迎页。
    pub servers_selected: Option<ServerKind>,
    /// 9 行服务器宿主状态机（TFTP/FTP/HTTP 真实，其余 M3）。
    pub servers: ServerManager,
    /// 调试钩子：窗口打开后待启动的服务器（COMTOOL_RS_DEMO_SERVERS_START）。
    pub servers_demo_start: Vec<ServerKind>,
    /// FTP 面板已用系统用户名填充过一次（C# 构造 VM 时同语义）。
    pub(crate) ftp_username_prefilled: bool,
    /// 侧栏轨道页：会话 / 工具（M2-WP2）。
    pub sidebar_tab: SidebarTab,
    /// TCP 服务端客户端条的选择错误（端点已断开时显示，下一次成功操作清除）。
    pub tcp_client_error: Option<String>,
    /// 非 Windows 的 Zmodem 发送文件选择弹窗。
    pub zmodem_dialog: ZmodemSendDialog,
}

impl ComtoolApp {
    pub fn new(cfg: AppConfig, fonts: FontSet, cfg_path: std::path::PathBuf) -> Self {
        ComtoolApp {
            cfg,
            fonts,
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            ports: list_serial_ports(),
            dialog_open: false,
            dialog: NewTabDialog::default(),
            cfg_path,
            ssh_prompt: None,
            remove_confirm: None,
            demo_dialog_done: false,
            servers_open: false,
            servers_selected: None,
            servers: ServerManager::new(),
            servers_demo_start: Vec::new(),
            ftp_username_prefilled: false,
            sidebar_tab: SidebarTab::default(),
            tcp_client_error: None,
            zmodem_dialog: ZmodemSendDialog::new(),
        }
    }

    /// 新建未连接 tab（本地回显模式）。
    pub fn new_tab_plain(&mut self, title: &str) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let idx = self.tabs.len();
        self.tabs
            .push(Tab::new(id, title, DEFAULT_COLS, DEFAULT_ROWS, SCROLLBACK));
        self.active = idx;
        idx
    }

    /// 串口会话侧栏条目 (显示名, 端口)，顺序与 cfg.serial_sessions 一致（T8）。
    pub fn serial_session_entries(&self) -> Vec<(String, String)> {
        self.cfg
            .serial_sessions
            .iter()
            .map(|s| {
                let name = if s.name.is_empty() {
                    s.serial.port.clone()
                } else {
                    s.name.clone()
                };
                (name, s.serial.port.clone())
            })
            .collect()
    }

    /// SSH 会话侧栏条目 (显示名, host)，顺序与 cfg.ssh_sessions 一致（T8）。
    /// 显示名对齐 C# SshSessionRules.DisplayName：alias 为空则用 host。
    pub fn ssh_session_entries(&self) -> Vec<(String, String)> {
        self.cfg
            .ssh_sessions
            .iter()
            .map(|s| {
                let name = if s.alias.trim().is_empty() {
                    s.host.trim().to_string()
                } else {
                    s.alias.trim().to_string()
                };
                (name, s.host.trim().to_string())
            })
            .collect()
    }

    /// 配置写盘（未知字段经 extra 原样保留，与 C# config.json 双向兼容）。
    /// 失败仅记录，不阻断 UI。
    pub fn save_config(&self) {
        if let Err(e) = self.cfg.save(&self.cfg_path) {
            eprintln!("config save failed: {e}");
        }
    }

    /// 服务器设置写盘；失败写一行日志，不 panic。
    pub fn save_servers_config(&mut self) {
        if let Err(e) = self.cfg.save(&self.cfg_path) {
            let message = format!("保存配置失败：{e}");
            let kind = self.servers_selected.unwrap_or(ServerKind::Http);
            self.servers.log_notice(kind, &message);
        }
    }

    /// 新增/更新串口会话并写盘（M2-WP1：委托 core::session::upsert_serial_session，
    /// 按归一 port 去重；未知字段经 extra 保留）。
    pub fn add_serial_session(&mut self, params: &comtool_core::SerialParams) -> Option<usize> {
        let idx = comtool_core::upsert_serial_session(&mut self.cfg, params)?;
        self.save_config();
        Some(idx)
    }

    /// 新增/更新 SSH 会话并写盘（M2-WP1：委托 core::session::upsert_ssh_session）。
    /// remember_password 且密码非空 → 加密存入 passwd_enc（失败沿用旧值）；
    /// 否则 passwd_enc 不变。
    pub fn add_ssh_session(
        &mut self,
        host: &str,
        port: u16,
        user: &str,
        alias: &str,
        keyfile: &str,
        remember_password: bool,
        password: &str,
    ) -> Option<SshSession> {
        let existing_enc = self
            .cfg
            .ssh_sessions
            .iter()
            .find(|s| {
                s.key == comtool_core::ssh_key(user, host, comtool_core::normalize_ssh_port(port))
            })
            .map(|s| s.passwd_enc.clone())
            .unwrap_or_default();
        let enc = Self::next_enc(&existing_enc, remember_password, password);
        let idx = comtool_core::upsert_ssh_session(
            &mut self.cfg,
            host,
            port,
            user,
            alias,
            keyfile,
            &enc,
        )?;
        self.save_config();
        Some(self.cfg.ssh_sessions[idx].clone())
    }

    /// 新增/更新 Telnet 会话并写盘。`remember_password` 且密码非空 → 加密写入
    /// `passwd_enc`（失败沿用旧值）；否则沿用旧值（C# PasswordCache 语义）。
    pub fn add_telnet_session(
        &mut self,
        host: &str,
        port: i32,
        user: &str,
        alias: &str,
        remember_password: bool,
        password: &str,
    ) -> Option<TelnetSession> {
        let key = comtool_core::telnet_key(host, port, user);
        let existing_enc = self
            .cfg
            .telnet_sessions
            .iter()
            .find(|s| s.key == key)
            .map(|s| s.passwd_enc.clone())
            .unwrap_or_default();
        let enc = Self::next_enc(&existing_enc, remember_password, password);
        let idx = comtool_core::upsert_telnet_session(
            &mut self.cfg,
            host,
            port,
            user,
            alias,
            Some(&enc),
        )?;
        self.save_config();
        Some(self.cfg.telnet_sessions[idx].clone())
    }

    /// 新增/更新 TCP 会话并写盘（C# `TcpSessionStore.Upsert`，本任务只做 TCP）。
    pub fn add_tcp_session(
        &mut self,
        mode: &str,
        target: &str,
        port: i32,
        auto_reconnect: bool,
        interval: f64,
    ) -> Option<TcpSession> {
        let idx = comtool_core::upsert_tcp_session(
            &mut self.cfg,
            "tcp",
            mode,
            target,
            port,
            auto_reconnect,
            interval,
        )?;
        self.save_config();
        Some(self.cfg.tcp_sessions[idx].clone())
    }

    /// 下一次写盘的 passwd_enc（SSH/Telnet 共用）：remember 且密码非空 → 新密码
    /// （Windows DPAPI / 非 Windows 明文，失败沿用旧值）；否则沿用旧值。
    pub(crate) fn next_enc(existing: &str, remember: bool, password: &str) -> String {
        if !(remember && !password.trim().is_empty()) {
            return existing.to_string();
        }
        let mut enc = String::new();
        match comtool_core::store_passwd_enc(&mut enc, password) {
            Ok(()) => enc,
            Err(_) => existing.to_string(),
        }
    }

    /// 按串口会话连接新 tab（M2-WP1：整会话入参，标题 = port，对齐 C# `Title = session.Port`）；
    /// 失败则建 tab 并记录错误状态。
    pub fn open_serial_session(&mut self, s: &SerialSession) {
        let port = if s.port.trim().is_empty() {
            s.serial.port.trim().to_string()
        } else {
            s.port.trim().to_string()
        };
        let title = port.clone();
        let id = self.next_id;
        self.next_id += 1;
        let idx = self.tabs.len();
        let mut tab = Tab::new(id, &title, DEFAULT_COLS, DEFAULT_ROWS, SCROLLBACK);
        tab.session_id = Some(comtool_core::normalize_port_name(&port));
        self.tabs.push(tab);
        match open_serial(&s.serial) {
            Ok(conn) => {
                let tab = &mut self.tabs[idx];
                tab.conn = Some(conn);
                tab.sync_status();
            }
            Err(e) => {
                let tab = &mut self.tabs[idx];
                tab.status = ConnStatus::Closed(e.to_string());
            }
        }
        self.active = idx;
    }

    /// 按 SSH 会话连接：无私钥且无可用已存密码（未存/解密失败）→ 弹密码重输框（T8）。
    pub fn open_ssh_session(&mut self, s: &SshSession) {
        let has_key = !s.ssh_key.trim().is_empty();
        let has_passwd = resolve_session_password(s)
            .map(|p| !p.trim().is_empty())
            .unwrap_or(false);
        if !has_key && !has_passwd {
            self.ssh_prompt = Some(SshPrompt {
                session: s.clone(),
                password: String::new(),
                title: format!("{}@{}:{}", s.user, s.host, s.port),
            });
            return;
        }
        self.do_open_ssh_conn(s);
    }

    /// 建 tab 并发起 SSH 连接（失败记录在 tab 状态）。标题 = 显示名（alias 或 host，C# 对齐）。
    pub fn do_open_ssh_conn(&mut self, s: &SshSession) {
        let title = comtool_core::ssh_display_name(s);
        let id = self.next_id;
        self.next_id += 1;
        let idx = self.tabs.len();
        let mut tab = Tab::new(id, &title, DEFAULT_COLS, DEFAULT_ROWS, SCROLLBACK);
        tab.session_id = Some(s.key.clone());
        // SFTP 面板随 tab 建立（M2-WP5）；连接在面板首次显示时发起。
        tab.sftp = Some(crate::sftp_pane::SftpPane::new(s.clone()));
        self.tabs.push(tab);
        match open_ssh(s) {
            Ok(conn) => {
                let tab = &mut self.tabs[idx];
                tab.conn = Some(conn);
                tab.sync_status();
            }
            Err(e) => {
                let tab = &mut self.tabs[idx];
                tab.status = ConnStatus::Closed(e.to_string());
            }
        }
        self.active = idx;
    }

    /// 按 Telnet 会话连接新 tab（C# `OpenTelnetSessionAsync`：每次点击开新 tab）。
    pub fn open_telnet_session(&mut self, s: &TelnetSession) {
        let title = comtool_core::telnet_display_name(s);
        let password = resolve_passwd_enc(&s.passwd_enc).unwrap_or_default();
        let id = self.next_id;
        self.next_id += 1;
        let idx = self.tabs.len();
        let mut tab = Tab::new(id, &title, DEFAULT_COLS, DEFAULT_ROWS, SCROLLBACK);
        tab.session_id = Some(s.key.clone());
        self.tabs.push(tab);
        match open_telnet(&TelnetOpenOptions {
            host: s.host.clone(),
            port: s.port,
            user: s.user.clone(),
            password,
            columns: 100,
            rows: 30,
            timeout: std::time::Duration::ZERO,
        }) {
            Ok(conn) => {
                let tab = &mut self.tabs[idx];
                tab.conn = Some(Box::new(conn));
                tab.sync_status();
            }
            Err(e) => {
                let tab = &mut self.tabs[idx];
                tab.status = ConnStatus::Closed(e.to_string());
            }
        }
        self.active = idx;
    }

    /// 按 TCP 会话打开 tab：
    /// - client 每次点击开新 tab；
    /// - server 同 key 的 tab 仍活动 → 只切过去；已断开的残留 tab 先关掉再监听
    ///   （C# `SessionList_OnOpenRequested` 同语义）。
    pub fn open_tcp_session(&mut self, s: &TcpSession) {
        let is_server = comtool_core::normalize_tcp_mode(&s.mode) == "server";
        if is_server {
            if let Some(idx) = self.tabs.iter().position(|t| {
                t.session_id.as_deref() == Some(s.key.as_str())
                    && matches!(t.status, ConnStatus::Open)
            }) {
                self.active = idx;
                return;
            }
            self.close_tabs_for_session(&s.key);
        }

        let title = comtool_core::tcp_display_name(s);
        let id = self.next_id;
        self.next_id += 1;
        let idx = self.tabs.len();
        let mut tab = Tab::new(id, &title, DEFAULT_COLS, DEFAULT_ROWS, SCROLLBACK);
        tab.session_id = Some(s.key.clone());
        self.tabs.push(tab);

        let result: Result<Box<dyn Conn>, String> = if is_server {
            match open_tcp_server(s.port) {
                Ok(conn) => Ok(Box::new(conn)),
                Err(e) => Err(e.to_string()),
            }
        } else {
            match TcpTarget::parse(&s.target) {
                None => Err("TCP target must be host[:port].".into()),
                Some(target) => {
                    let interval =
                        comtool_core::normalize_reconnect_interval(s.auto_reconnect_interval);
                    match open_tcp_client(&TcpClientOptions {
                        host: target.host,
                        port: target.port,
                        auto_reconnect: s.auto_reconnect,
                        reconnect_interval: std::time::Duration::from_secs_f64(interval),
                        timeout: std::time::Duration::ZERO,
                    }) {
                        Ok(conn) => Ok(Box::new(conn)),
                        Err(e) => Err(e.to_string()),
                    }
                }
            }
        };
        match result {
            Ok(conn) => {
                let tab = &mut self.tabs[idx];
                tab.conn = Some(conn);
                tab.sync_status();
            }
            Err(msg) => {
                let tab = &mut self.tabs[idx];
                tab.status = ConnStatus::Closed(msg);
            }
        }
        self.active = idx;
    }

    /// 打开本地终端（C# `Local terminal`：无对话框，标题固定 `terminal`）。
    pub fn open_local_terminal(&mut self) {
        let id = self.next_id;
        self.next_id += 1;
        let idx = self.tabs.len();
        let tab = Tab::new(id, "terminal", DEFAULT_COLS, DEFAULT_ROWS, SCROLLBACK);
        self.tabs.push(tab);
        match open_local(DEFAULT_COLS, DEFAULT_ROWS) {
            Ok(conn) => {
                let tab = &mut self.tabs[idx];
                tab.conn = Some(Box::new(conn));
                tab.sync_status();
            }
            Err(e) => {
                let tab = &mut self.tabs[idx];
                tab.status = ConnStatus::Closed(e.to_string());
            }
        }
        self.active = idx;
    }
    pub fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        // 先写取消序列，再关连接（顺序与 C# 一致）。
        if let Some(tab) = self.tabs.get_mut(idx) {
            tab.cancel_zmodem();
        }
        if let Some(mut conn) = self.tabs[idx].conn.take() {
            conn.close();
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.active = 0;
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        } else if idx < self.active {
            self.active -= 1;
        }
    }

    /// (M2-WP1) 每会话连接状态（供侧栏状态点）：无 session_id 的本地空 tab 不入列。
    pub fn tab_states(&self) -> Vec<(String, ConnState)> {
        self.tabs
            .iter()
            .filter_map(|t| {
                let id = t.session_id.as_ref()?;
                let st = match &t.status {
                    ConnStatus::Open => ConnState::Open,
                    ConnStatus::Connecting => ConnState::Connecting,
                    ConnStatus::Closed(_) => ConnState::Idle,
                };
                Some((id.clone(), st))
            })
            .collect()
    }

    /// (M2-WP1) 关闭某会话的全部 tab（倒序移除，避免下标漂移）。
    pub fn close_tabs_for_session(&mut self, id: &str) {
        let idxs: Vec<usize> = (0..self.tabs.len())
            .filter(|&i| self.tabs[i].session_id.as_deref() == Some(id))
            .collect();
        for &i in idxs.iter().rev() {
            self.close_tab(i);
        }
    }

    /// (M2-WP1) 移除会话：连带关 tab → 删 config → 写盘。返回是否命中。
    pub fn remove_session(&mut self, kind: SessionKind, id: &str) -> bool {
        self.close_tabs_for_session(id);
        let ok = match kind {
            SessionKind::Serial => comtool_core::remove_serial_session(&mut self.cfg, id),
            SessionKind::Ssh => comtool_core::remove_ssh_session(&mut self.cfg, id),
            SessionKind::Telnet => comtool_core::remove_telnet_session(&mut self.cfg, id),
            SessionKind::Tcp => comtool_core::remove_tcp_session(&mut self.cfg, id),
        };
        if ok {
            self.save_config();
        }
        ok
    }

    /// (M2-WP1) 侧栏点击打开会话：每次点击开新 tab 新连接（C# 语义）。
    pub fn open_session(&mut self, kind: SessionKind, id: &str) {
        match kind {
            SessionKind::Serial => {
                if let Some(s) = self
                    .cfg
                    .serial_sessions
                    .iter()
                    .find(|s| comtool_core::normalize_port_name(&s.port) == id)
                {
                    let s = s.clone();
                    self.open_serial_session(&s);
                }
            }
            SessionKind::Ssh => {
                if let Some(s) = self.cfg.ssh_sessions.iter().find(|s| s.key == id) {
                    let s = s.clone();
                    self.open_ssh_session(&s);
                }
            }
            SessionKind::Telnet => {
                if let Some(s) = self.cfg.telnet_sessions.iter().find(|s| s.key == id) {
                    let s = s.clone();
                    self.open_telnet_session(&s);
                }
            }
            SessionKind::Tcp => {
                if let Some(s) = self.cfg.tcp_sessions.iter().find(|s| s.key == id) {
                    let s = s.clone();
                    self.open_tcp_session(&s);
                }
            }
        }
    }

    /// (M2-WP1) 编辑会话：预填新建对话框（T5 补全 Serial 高级参数与 SSH alias/key/密码字段）。
    pub fn edit_session(&mut self, kind: SessionKind, id: &str) {
        match kind {
            SessionKind::Serial => {
                if let Some(s) = self
                    .cfg
                    .serial_sessions
                    .iter()
                    .find(|s| comtool_core::normalize_port_name(&s.port) == id)
                {
                    let s = s.clone();
                    self.dialog = NewTabDialog::default();
                    self.dialog.mode = DialogMode::Serial;
                    self.dialog.port = s.port.clone();
                    self.dialog.baud = s.serial.baudrate;
                    self.dialog.bytesize = s.serial.bytesize;
                    self.dialog.parity = s.serial.parity.clone();
                    self.dialog.stopbits = s.serial.stopbits.clone();
                    self.dialog.flowcontrol = s.serial.flowcontrol.clone();
                    self.dialog.rts = s.serial.rts;
                    self.dialog.dtr = s.serial.dtr;
                    self.dialog_open = true;
                }
            }
            SessionKind::Ssh => {
                if let Some(s) = self.cfg.ssh_sessions.iter().find(|s| s.key == id) {
                    let s = s.clone();
                    self.dialog = NewTabDialog::default();
                    self.dialog.mode = DialogMode::Ssh;
                    self.dialog.host = s.host.clone();
                    self.dialog.ssh_port = s.port.to_string();
                    self.dialog.user = s.user.clone();
                    self.dialog.alias = s.alias.clone();
                    self.dialog.keyfile = s.ssh_key.clone();
                    self.dialog.password =
                        comtool_core::resolve_session_password(&s).unwrap_or_default();
                    self.dialog.remember_password = true;
                    self.dialog_open = true;
                }
            }
            SessionKind::Telnet => {
                if let Some(s) = self.cfg.telnet_sessions.iter().find(|s| s.key == id) {
                    let s = s.clone();
                    self.dialog = NewTabDialog::default();
                    self.dialog.mode = DialogMode::Telnet;
                    self.dialog.host = s.host.clone();
                    self.dialog.telnet_port = s.port.to_string();
                    self.dialog.user = s.user.clone();
                    self.dialog.alias = s.alias.clone();
                    self.dialog.password = resolve_passwd_enc(&s.passwd_enc).unwrap_or_default();
                    self.dialog.remember_password = true;
                    self.dialog_open = true;
                }
            }
            SessionKind::Tcp => {
                if let Some(s) = self.cfg.tcp_sessions.iter().find(|s| s.key == id) {
                    let s = s.clone();
                    self.dialog = NewTabDialog::default();
                    self.dialog.mode = DialogMode::Tcp;
                    self.dialog.tcp_mode = comtool_core::normalize_tcp_mode(&s.mode).to_string();
                    self.dialog.tcp_target = s.target.clone();
                    self.dialog.tcp_port = s.port.to_string();
                    self.dialog.tcp_auto_reconnect = s.auto_reconnect;
                    self.dialog.tcp_interval = format!("{}", s.auto_reconnect_interval);
                    self.dialog_open = true;
                }
            }
        }
    }

    /// 对话框端口选项：(显示文本, 实际端口名)。检测到的端口在前，
    /// 已存会话中未检测到的端口在后。
    fn port_options(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for (name, desc) in &self.ports {
            out.push((format!("{name}  [{desc}]"), name.clone()));
        }
        for s in &self.cfg.serial_sessions {
            if s.serial.port.is_empty() {
                continue;
            }
            if !out.iter().any(|(_, p)| p == &s.serial.port) {
                out.push((
                    format!("{}  ({})", s.name, s.serial.port),
                    s.serial.port.clone(),
                ));
            }
        }
        out
    }

    /// 对话框「连接」按钮的处理（T8：先保存会话到 config，再连接；M2-WP1：完整参数落盘）。
    pub fn do_connect(&mut self) {
        let d = std::mem::replace(&mut self.dialog, NewTabDialog::default());
        let result: Result<(), String> = match d.mode {
            DialogMode::Serial => {
                if let Some(err) = validate_serial(&d.port, d.baud) {
                    Err(err)
                } else {
                    let params = comtool_core::SerialParams {
                        port: d.port.clone(),
                        baudrate: d.baud,
                        bytesize: d.bytesize,
                        parity: d.parity.clone(),
                        stopbits: d.stopbits.clone(),
                        flowcontrol: d.flowcontrol.clone(),
                        rts: d.rts,
                        dtr: d.dtr,
                        extra: Default::default(),
                    };
                    self.add_serial_session(&params);
                    match self.cfg.serial_sessions.iter().find(|s| {
                        comtool_core::normalize_port_name(&s.port)
                            == comtool_core::normalize_port_name(&d.port)
                    }) {
                        Some(s) => {
                            let s = s.clone();
                            self.open_serial_session(&s);
                            Ok(())
                        }
                        None => Err("保存会话失败".into()),
                    }
                }
            }
            DialogMode::Ssh => {
                if let Some(err) = validate_ssh(&d.host, &d.ssh_port, &d.user) {
                    Err(err)
                } else {
                    let port = d.ssh_port.trim().parse::<u16>().unwrap_or(22);
                    match self.add_ssh_session(
                        &d.host,
                        port,
                        &d.user,
                        &d.alias,
                        &d.keyfile,
                        d.remember_password,
                        &d.password,
                    ) {
                        Some(sess) => {
                            if d.remember_password || d.password.trim().is_empty() {
                                // 已写盘（或未填密码）：直接用会话连接
                                self.do_open_ssh_conn(&sess);
                            } else {
                                // 不记住：内存克隆携带一次性密码，不落盘
                                let mut mem = sess;
                                let _ = store_session_password(&mut mem, &d.password);
                                self.do_open_ssh_conn(&mem);
                            }
                            Ok(())
                        }
                        None => Err("保存会话失败".into()),
                    }
                }
            }
            DialogMode::Telnet => {
                if let Some(err) = validate_telnet(&d.host, &d.telnet_port) {
                    Err(err)
                } else {
                    let port = d.telnet_port.trim().parse::<i32>().unwrap_or(23);
                    match self.add_telnet_session(
                        &d.host,
                        port,
                        &d.user,
                        &d.alias,
                        d.remember_password,
                        &d.password,
                    ) {
                        Some(sess) => {
                            if d.remember_password || d.password.trim().is_empty() {
                                self.open_telnet_session(&sess);
                            } else {
                                // 不记住：内存克隆携带一次性密码，不落盘
                                let mut mem = sess;
                                let _ = store_passwd_enc(&mut mem.passwd_enc, &d.password);
                                self.open_telnet_session(&mem);
                            }
                            Ok(())
                        }
                        None => Err("Could not save the Telnet session.".into()),
                    }
                }
            }
            DialogMode::Tcp => {
                if let Some(err) =
                    validate_tcp(&d.tcp_mode, &d.tcp_target, &d.tcp_port, &d.tcp_interval)
                {
                    Err(err)
                } else {
                    let port = d.tcp_port.trim().parse::<i32>().unwrap_or(0);
                    let interval = d.tcp_interval.trim().parse::<f64>().unwrap_or(1.0);
                    match self.add_tcp_session(
                        &d.tcp_mode,
                        &d.tcp_target,
                        port,
                        d.tcp_auto_reconnect,
                        interval,
                    ) {
                        Some(sess) => {
                            self.open_tcp_session(&sess);
                            Ok(())
                        }
                        None => Err("Could not save the TCP session.".into()),
                    }
                }
            }
        };
        match result {
            Ok(()) => self.dialog_open = false,
            Err(msg) => {
                // 校验失败：恢复表单、红字提示、对话框保持打开
                self.dialog = d;
                self.dialog.error = Some(msg);
                self.dialog_open = true;
            }
        }
    }

    /// 每帧：pump 所有 tab 的 rx、同步状态；返回是否有内容变化（需重绘）。
    pub fn pump_all(&mut self) -> bool {
        let mut any = false;
        for tab in self.tabs.iter_mut() {
            if tab.pump_rx() > 0 {
                any = true;
            }
            if tab.sync_status() {
                any = true;
            }
            // SFTP 面板：非阻塞收连接/列表/操作/进度/冲突回复。
            if let Some(pane) = tab.sftp.as_mut() {
                if pane.poll() {
                    any = true;
                }
            }
        }

        // Zmodem：把挂起的发送请求交给文件选择，再处理上一帧完成的传输结果。
        let requests: Vec<(usize, PendingSend)> = (0..self.tabs.len())
            .filter_map(|idx| {
                self.tabs[idx]
                    .zmodem
                    .take_send_request()
                    .map(|req| (idx, req))
            })
            .collect();
        for (idx, req) in requests {
            self.handle_zmodem_send_request(idx, req);
        }
        let finished: Vec<usize> = (0..self.tabs.len())
            .filter(|&idx| !self.tabs[idx].zmodem_results.is_empty())
            .collect();
        for idx in finished {
            self.handle_zmodem_results(idx);
        }
        self.handle_zmodem_auto_cancel();
        any
    }

    /// `ZRINIT` 之后选文件：钩子 → Windows 原生对话框 → 其他平台文本弹窗。
    fn handle_zmodem_send_request(&mut self, idx: usize, _request: PendingSend) {
        if let Ok(raw) = std::env::var("COMTOOL_RS_ZMODEM_SEND")
            && !raw.trim().is_empty()
        {
            let paths = crate::zmodem_tab::parse_send_paths(&raw);
            if let Some(tab) = self.tabs.get_mut(idx) {
                if paths.is_empty() {
                    tab.zmodem.cancel_send();
                } else {
                    tab.zmodem.start_send(paths);
                }
            }
            return;
        }

        #[cfg(windows)]
        {
            let files = rfd::FileDialog::new()
                .set_title("Select files to send")
                .pick_files();
            if let Some(tab) = self.tabs.get_mut(idx) {
                match files {
                    Some(files) if !files.is_empty() => tab.zmodem.start_send(files),
                    _ => tab.zmodem.cancel_send(),
                }
            }
            return;
        }

        #[cfg(not(windows))]
        {
            if let Some(tab) = self.tabs.get(idx) {
                let id = tab.id;
                self.zmodem_dialog.open_for(id);
            }
        }
    }

    /// 传输完成后落盘：保存目录钩子 → Windows 保存对话框 → `$HOME/Downloads`。
    fn handle_zmodem_results(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        let results = std::mem::take(&mut tab.zmodem_results);
        let mut status = None;
        for result in results {
            if result.is_send {
                status = Some("Files sent".to_string());
                continue;
            }
            match save_received(&result) {
                Ok(saved) => status = Some(format!("Received {saved} file(s)")),
                Err(error) => status = Some(format!("Save failed: {error}")),
            }
            if let Some(dir) = &result.temp_dir {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        if let Some(status) = status {
            tab.zmodem.set_status(status);
        }
    }

    /// 非 Windows：多行路径输入框，确认后启动发送，取消则放弃待发送。
    #[cfg(not(windows))]
    fn draw_zmodem_dialog(&mut self, ctx: &egui::Context) {
        if !self.zmodem_dialog.open {
            return;
        }
        let mut open = true;
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("Select files to send")
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("One file path per line:");
                ui.add(
                    egui::TextEdit::multiline(&mut self.zmodem_dialog.text)
                        .desired_rows(6)
                        .desired_width(420.0),
                );
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        let target = self.zmodem_dialog.target;
        if confirm {
            let paths = self.zmodem_dialog.paths();
            self.zmodem_dialog.close();
            if let Some(tab) = target.and_then(|id| self.tabs.iter_mut().find(|t| t.id == id)) {
                if paths.is_empty() {
                    tab.zmodem.cancel_send();
                } else {
                    tab.zmodem.start_send(paths);
                }
            }
        } else if cancel || !open {
            self.zmodem_dialog.close();
            if let Some(tab) = target.and_then(|id| self.tabs.iter_mut().find(|t| t.id == id)) {
                tab.zmodem.cancel_send();
            }
        }
    }

    /// 截图钩子 `COMTOOL_RS_ZMODEM_CANCEL_AFTER_MS`：会话跑够时长后自动取消一次。
    fn handle_zmodem_auto_cancel(&mut self) {
        let Ok(raw) = std::env::var("COMTOOL_RS_ZMODEM_CANCEL_AFTER_MS") else {
            return;
        };
        let Ok(ms) = raw.trim().parse::<u64>() else {
            return;
        };
        let threshold = std::time::Duration::from_millis(ms);
        for tab in self.tabs.iter_mut() {
            if tab.zmodem.is_active()
                && !tab.zmodem.is_cancelling()
                && tab
                    .zmodem
                    .active_elapsed()
                    .is_some_and(|elapsed| elapsed >= threshold)
            {
                tab.cancel_zmodem();
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // 服务器日志入行与运行时限（窗口关闭时也要计时/停止）。
        self.servers.pump_logs();
        self.servers.tick(std::time::Instant::now());
        let dirty = self.pump_all();
        if dirty {
            ctx.request_repaint();
        }

        // 调试钩子（T7 截图验收）：COMTOOL_RS_DEMO_DIALOG=serial|ssh 时首帧打开对应对话框。
        if !self.demo_dialog_done {
            self.demo_dialog_done = true;
            if let Ok(kind) = std::env::var("COMTOOL_RS_DEMO_DIALOG") {
                self.dialog = NewTabDialog::default();
                self.dialog.mode = match kind.trim().to_ascii_lowercase().as_str() {
                    "ssh" => DialogMode::Ssh,
                    "telnet" => DialogMode::Telnet,
                    "tcp" => DialogMode::Tcp,
                    _ => DialogMode::Serial,
                };
                self.dialog_open = true;
            }
            // COMTOOL_RS_DEMO_OPEN=telnet:<key>,tcp:<key>,local：首帧按顺序打开。
            if let Ok(value) = std::env::var("COMTOOL_RS_DEMO_OPEN") {
                for item in value.split(',') {
                    let item = item.trim();
                    if item == "local" {
                        self.open_local_terminal();
                    } else if let Some(key) = item.strip_prefix("telnet:") {
                        if let Some(s) = self
                            .cfg
                            .telnet_sessions
                            .iter()
                            .find(|s| s.key == key)
                            .cloned()
                        {
                            self.open_telnet_session(&s);
                        }
                    } else if let Some(key) = item.strip_prefix("tcp:") {
                        if let Some(s) =
                            self.cfg.tcp_sessions.iter().find(|s| s.key == key).cloned()
                        {
                            self.open_tcp_session(&s);
                        }
                    }
                }
            }
            // COMTOOL_RS_DEMO_REMOVE=<会话 id>：首帧打开对应移除确认窗（T7 截图用；
            // 无人点击 Remove，进程由脚本终止，不落盘）。
            // COMTOOL_RS_DEMO_SERVERS=1|tftp|ftp|http|…：首帧打开服务器窗口
            // （值为类型名时同时选中该行）；截图验收用。
            if let Ok(value) = std::env::var("COMTOOL_RS_DEMO_SERVERS") {
                if !value.trim().is_empty() {
                    self.servers_open = true;
                    if let Some(kind) = parse_demo_server_kind(&value) {
                        self.servers_selected = Some(kind);
                    }
                }
            }
            // COMTOOL_RS_DEMO_SERVERS_START=tftp,http：窗口打开后启动这些服务器。
            if let Ok(value) = std::env::var("COMTOOL_RS_DEMO_SERVERS_START") {
                self.servers_demo_start = value
                    .split(',')
                    .filter_map(parse_demo_server_kind)
                    .collect();
                if !self.servers_demo_start.is_empty() {
                    self.servers_open = true;
                }
            }
            if let Ok(id) = std::env::var("COMTOOL_RS_DEMO_REMOVE") {
                let sections =
                    crate::sidebar::build_sections(&self.cfg, &self.ports, &self.tab_states());
                for sec in &sections {
                    for row in &sec.rows {
                        if row.id == id {
                            let question = match row.kind {
                                crate::sidebar::SessionKind::Serial => {
                                    "Remove this serial session?"
                                }
                                crate::sidebar::SessionKind::Ssh => "Remove this SSH session?",
                                crate::sidebar::SessionKind::Telnet => {
                                    "Remove this Telnet session?"
                                }
                                crate::sidebar::SessionKind::Tcp => "Remove this TCP session?",
                            };
                            self.remove_confirm = Some(RemoveConfirm {
                                kind: row.kind,
                                id: row.id.clone(),
                                question: question.into(),
                                detail: row.title.clone(),
                            });
                            break;
                        }
                    }
                }
            }
        }

        // ── 顶部 tab 条 ──
        let mut close_idx: Option<usize> = None;
        let mut zmodem_cancel = false;
        egui::Panel::top("comtool_tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, tab) in self.tabs.iter().enumerate() {
                    let label = egui::RichText::new(&tab.title).small();
                    if ui
                        .selectable_label(i == self.active, label)
                        .on_hover_text(format!("{} ({:?})", tab.title, tab.status))
                        .clicked()
                    {
                        self.active = i;
                    }
                    let close_id = format!("close_{}", tab.id);
                    ui.push_id(close_id, |ui| {
                        if ui
                            .add_sized(
                                [16.0, 16.0],
                                egui::Button::new(egui::RichText::new("×").size(11.0)),
                            )
                            .clicked()
                        {
                            close_idx = Some(i);
                        }
                    });
                }
                // M2-WP1：新建入口移至侧栏头部「＋」（C# 对齐），tab 条只留 tab + 状态
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(tab) = self.tabs.get(self.active) {
                        if let Some(progress) = tab.zmodem.progress() {
                            let cancelling = tab.zmodem.is_cancelling();
                            let label = if cancelling {
                                "Cancelling..."
                            } else {
                                "Cancel"
                            };
                            if ui
                                .add_enabled(!cancelling, egui::Button::new(label))
                                .clicked()
                            {
                                zmodem_cancel = true;
                            }
                            ui.add(
                                egui::ProgressBar::new(progress.fraction.unwrap_or(0.0))
                                    .desired_width(150.0)
                                    .animate(progress.fraction.is_none())
                                    .text(progress.label.clone()),
                            );
                            if !progress.detail.is_empty() {
                                ui.label(egui::RichText::new(&progress.detail).small());
                            }
                        } else {
                            let text = tab
                                .zmodem
                                .status_text()
                                .map(str::to_string)
                                .or_else(|| tab.conn.as_ref().and_then(|c| c.status_line()))
                                .unwrap_or_else(|| status_text(&tab.status));
                            ui.label(egui::RichText::new(text).small());
                        }
                    }
                });
            });
        });
        if let Some(i) = close_idx {
            self.close_tab(i);
        }
        if zmodem_cancel && let Some(tab) = self.tabs.get_mut(self.active) {
            tab.cancel_zmodem();
        }

        // ── 左侧会话栏 ──
        crate::sidebar::draw_sidebar(self, ui);

        // ── 中央终端 ──
        let has_tab = !self.tabs.is_empty();
        if has_tab {
            egui::CentralPanel::default().show(ui, |ui| {
                draw_tcp_client_bar(self, ui);
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    let input_enabled = !self.dialog_open;
                    crate::term_view::draw_term(&ctx, ui, tab, &self.fonts, input_enabled);
                }
            });
        } else {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(60.0);
                    ui.label("Select a session from the left");
                    ui.label("or click + to add a session");
                    ui.add_space(8.0);
                    show_new_session_menu(self, ui);
                });
            });
        }

        // ── 服务器管理窗口（独立顶层 viewport；关闭不停止服务）──
        crate::servers_view::draw_servers_window(self, &ctx);

        // ── 非 Windows 的 Zmodem 发送文件选择窗 ──
        #[cfg(not(windows))]
        self.draw_zmodem_dialog(&ctx);

        // 有活动连接时保持低频重绘（光标/状态栏刷新）
        if self
            .tabs
            .iter()
            .any(|t| matches!(t.status, ConnStatus::Open))
        {
            ctx.request_repaint_after_secs(0.1);
        }
        if self.servers.any_running() {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        // Zmodem 传输期间每 8 ms 排空一次出站/事件，保持进度条流畅。
        if self.tabs.iter().any(|tab| tab.zmodem.is_active()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(8));
        }
        // SFTP 连接中/传输中保持重绘（进度条、状态行刷新）。
        if self
            .tabs
            .iter()
            .any(|t| t.sftp.as_ref().is_some_and(|p| p.transferring))
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        } else if self
            .tabs
            .iter()
            .any(|t| t.sftp.as_ref().is_some_and(|p| p.connecting || p.has_error))
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }

        // ── 新建/编辑会话对话框（M2-WP1 T5：字段与 C# ConnectionSettingsWindow 对齐）──
        if self.dialog_open {
            let port_options = self.port_options();
            let mut open = true;
            egui::Window::new("terminal - Connection settings")
                .collapsible(false)
                .resizable(false)
                .min_size(egui::vec2(340.0, 0.0))
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    // C# 连接类型是 ComboBox（Serial/SSH/Telnet/TCP）；WP1 只有 Serial/SSH，
                    // Telnet/TCP 在 WP3 追加。
                    ui.horizontal(|ui| {
                        ui.label("Connection");
                        let current = match self.dialog.mode {
                            DialogMode::Serial => "Serial",
                            DialogMode::Ssh => "SSH",
                            DialogMode::Telnet => "Telnet",
                            DialogMode::Tcp => "TCP",
                        };
                        egui::ComboBox::from_id_salt("conn_type")
                            .selected_text(current)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.dialog.mode,
                                    DialogMode::Serial,
                                    "Serial",
                                );
                                ui.selectable_value(&mut self.dialog.mode, DialogMode::Ssh, "SSH");
                                ui.selectable_value(
                                    &mut self.dialog.mode,
                                    DialogMode::Telnet,
                                    "Telnet",
                                );
                                ui.selectable_value(&mut self.dialog.mode, DialogMode::Tcp, "TCP");
                            });
                    });
                    ui.separator();
                    match self.dialog.mode {
                        DialogMode::Serial => {
                            // Port：实时枚举下拉（选中才写回）+ 手动输入框（文本为准）
                            ui.horizontal(|ui| {
                                ui.label("Port");
                                if !port_options.is_empty() {
                                    // 选中项由 port 文本决定；未选中时按钮留空（C# PortCombo
                                    // 初始 SelectedIndex=-1，不预选），避免"下拉显示 COMxx 但
                                    // 文本框为空"的错位。
                                    let sel = port_options
                                        .iter()
                                        .position(|(_, p)| p == &self.dialog.port);
                                    let btn_text =
                                        sel.map(|i| port_options[i].0.clone()).unwrap_or_default();
                                    let mut chosen = None;
                                    egui::ComboBox::from_id_salt("port_combo")
                                        .selected_text(btn_text)
                                        .show_ui(ui, |ui| {
                                            for (i, (disp, _)) in port_options.iter().enumerate() {
                                                if ui.selectable_label(sel == Some(i), disp).clicked() {
                                                    chosen = Some(i);
                                                }
                                            }
                                        });
                                    if let Some(i) = chosen {
                                        self.dialog.port = port_options[i].1.clone();
                                        self.dialog.port_index = i;
                                    }
                                }
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.dialog.port)
                                        .desired_width(FIELD_W),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Baudrate");
                                ui.add(
                                    egui::DragValue::new(&mut self.dialog.baud)
                                        .range(1..=2_000_000),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("DataBytes");
                                for b in [5u8, 6, 7, 8] {
                                    ui.selectable_value(&mut self.dialog.bytesize, b, format!("{b}"));
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Parity");
                                for p in ["None", "Odd", "Even", "Mark", "Space"] {
                                    ui.selectable_value(&mut self.dialog.parity, p.to_string(), p);
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Stopbits");
                                for s in ["1", "1.5", "2"] {
                                    ui.selectable_value(&mut self.dialog.stopbits, s.to_string(), s);
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Flow control");
                                for f in ["None", "XON/XOFF", "RTS/CTS", "DSR/DTR"] {
                                    ui.selectable_value(
                                        &mut self.dialog.flowcontrol,
                                        f.to_string(),
                                        f,
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.dialog.rts, "rts");
                                ui.checkbox(&mut self.dialog.dtr, "dtr");
                            });
                        }
                        DialogMode::Ssh => {
                            ui.horizontal(|ui| {
                                ui.label("Host");
                                ui.add(egui::TextEdit::singleline(&mut self.dialog.host).desired_width(FIELD_W));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Port");
                                ui.add(egui::TextEdit::singleline(&mut self.dialog.ssh_port).desired_width(FIELD_W));
                            });
                            ui.horizontal(|ui| {
                                ui.label("User");
                                ui.add(egui::TextEdit::singleline(&mut self.dialog.user).desired_width(FIELD_W));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Alias");
                                ui.add(egui::TextEdit::singleline(&mut self.dialog.alias).desired_width(FIELD_W));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Key file");
                                ui.add(egui::TextEdit::singleline(&mut self.dialog.keyfile).desired_width(FIELD_W));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Password");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.dialog.password)
                                        .password(true)
                                        .desired_width(FIELD_W),
                                );
                            });
                            ui.checkbox(
                                &mut self.dialog.remember_password,
                                "Remember password",
                            );
                        }
                        DialogMode::Telnet => {
                            ui.horizontal(|ui| {
                                ui.label("Host");
                                ui.add(egui::TextEdit::singleline(&mut self.dialog.host).desired_width(FIELD_W));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Port");
                                ui.add(egui::TextEdit::singleline(&mut self.dialog.telnet_port).desired_width(FIELD_W));
                            });
                            ui.horizontal(|ui| {
                                ui.label("User");
                                ui.add(egui::TextEdit::singleline(&mut self.dialog.user).desired_width(FIELD_W));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Alias");
                                ui.add(egui::TextEdit::singleline(&mut self.dialog.alias).desired_width(FIELD_W));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Password");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.dialog.password)
                                        .password(true)
                                        .desired_width(FIELD_W),
                                );
                            });
                            ui.checkbox(
                                &mut self.dialog.remember_password,
                                "Remember password",
                            );
                            ui.label(
                                egui::RichText::new(
                                    "Auto-login sends credentials only when a login prompt appears.",
                                )
                                .small()
                                .weak(),
                            );
                        }
                        DialogMode::Tcp => {
                            let is_server = self.dialog.tcp_mode == "server";
                            ui.horizontal(|ui| {
                                ui.label("Mode");
                                egui::ComboBox::from_id_salt("tcp_mode")
                                    .selected_text(if is_server { "Server" } else { "Client" })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut self.dialog.tcp_mode,
                                            "client".to_string(),
                                            "Client",
                                        );
                                        ui.selectable_value(
                                            &mut self.dialog.tcp_mode,
                                            "server".to_string(),
                                            "Server",
                                        );
                                    });
                            });
                            if is_server {
                                ui.horizontal(|ui| {
                                    ui.label("Port");
                                    ui.add(egui::TextEdit::singleline(&mut self.dialog.tcp_port).desired_width(FIELD_W));
                                });
                            } else {
                                ui.horizontal(|ui| {
                                    ui.label("Target");
                                    ui.add(egui::TextEdit::singleline(&mut self.dialog.tcp_target).desired_width(FIELD_W));
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Auto reconnect");
                                    ui.checkbox(&mut self.dialog.tcp_auto_reconnect, "Enable");
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Interval (s)");
                                    ui.add(egui::TextEdit::singleline(&mut self.dialog.tcp_interval).desired_width(FIELD_W));
                                });
                            }
                        }
                    }
                    if let Some(err) = &self.dialog.error {
                        ui.label(egui::RichText::new(err).color(egui::Color32::from_rgb(
                            200, 30, 30,
                        )));
                    }
                    ui.separator();
                    // C# ConnectionSettingsWindow：单个通栏蓝色 OPEN 按钮 + 底部「✕  Close」
                    let open_btn = egui::Button::new(
                        egui::RichText::new("OPEN").color(egui::Color32::WHITE),
                    )
                    .fill(egui::Color32::from_rgb(0x0f, 0x88, 0xeb));
                    if ui
                        .add_sized([ui.available_width(), 28.0], open_btn)
                        .clicked()
                    {
                        self.dialog.error = None;
                        self.do_connect();
                    }
                    if ui.button("✕  Close").clicked() {
                        open = false;
                    }
                });
            if !open {
                self.dialog_open = false;
            }
        }
        // ── SSH 密码重输（仅本次连接使用，不写盘，T8） ──
        if self.ssh_prompt.is_some() {
            let mut ok = false;
            let mut cancel = false;
            egui::Window::new("SSH 密码")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    if let Some(p) = self.ssh_prompt.as_mut() {
                        ui.label(&p.title);
                        ui.label("该会话无可用密码（未保存或解密失败）。输入的密码仅用于本次连接，不写入配置。");
                        ui.add(
                            egui::TextEdit::singleline(&mut p.password)
                                .password(true)
                                .hint_text("输入 SSH 密码"),
                        );
                        ui.horizontal(|ui| {
                            if ui.button("连接").clicked() {
                                ok = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
                        });
                    }
                });
            if ok {
                if let Some(mut p) = self.ssh_prompt.take() {
                    if !p.password.trim().is_empty() {
                        let _ = store_session_password(&mut p.session, &p.password); // 仅内存
                        self.do_open_ssh_conn(&p.session);
                    }
                }
            } else if cancel {
                self.ssh_prompt = None;
            }
        }

        // ── 移除会话确认（M2-WP1 T4，C# ConfirmDialog 对齐）──
        if self.remove_confirm.is_some() {
            let mut removed = false;
            let mut cancelled = false;
            if let Some(rc) = self.remove_confirm.as_ref() {
                egui::Window::new("Remove session")
                    .collapsible(false)
                    .resizable(false)
                    .min_size(egui::vec2(320.0, 0.0))
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(&ctx, |ui| {
                        ui.label(&rc.question);
                        ui.label(egui::RichText::new(&rc.detail).strong());
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui.button("Remove").clicked() {
                                removed = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancelled = true;
                            }
                        });
                    });
            }
            if removed {
                if let Some(rc) = self.remove_confirm.take() {
                    self.remove_session(rc.kind, &rc.id);
                }
            } else if cancelled {
                self.remove_confirm = None;
            }
        }
    }
}

/// TCP 服务端 tab 顶部的客户端条（C# 放在会话设置对话框，Rust 移到 tab 内，
/// 登记偏离；能力一致：列表 / 选择 / 断开）。
fn draw_tcp_client_bar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let (clients, selected) = {
        let Some(conn) = app.tabs.get(app.active).and_then(|t| t.conn.as_ref()) else {
            return;
        };
        if !conn.is_server() {
            return;
        }
        (conn.clients(), conn.selected_client())
    };

    ui.horizontal(|ui| {
        ui.label("Clients");
        let current = selected
            .clone()
            .unwrap_or_else(|| "All clients".to_string());
        let mut choice: Option<Option<String>> = None;
        egui::ComboBox::from_id_salt("tcp_clients")
            .selected_text(current)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(selected.is_none(), "All clients")
                    .clicked()
                {
                    choice = Some(None);
                }
                for ep in &clients {
                    if ui
                        .selectable_label(selected.as_deref() == Some(ep.as_str()), ep)
                        .clicked()
                    {
                        choice = Some(Some(ep.clone()));
                    }
                }
            });
        let mut disconnect = false;
        if ui.button("Disconnect").clicked() {
            disconnect = true;
        }
        if let Some(c) = choice {
            let result = app
                .tabs
                .get(app.active)
                .and_then(|t| t.conn.as_ref())
                .map(|conn| conn.select_client(c.as_deref()));
            app.tcp_client_error = result.and_then(|r| r.err());
        }
        if disconnect {
            if let Some(conn) = app.tabs.get(app.active).and_then(|t| t.conn.as_ref()) {
                conn.disconnect_client(selected.as_deref());
            }
            app.tcp_client_error = None;
        }
    });
    if let Some(err) = &app.tcp_client_error {
        ui.label(egui::RichText::new(err).color(egui::Color32::from_rgb(200, 30, 30)));
    }
}

/// 新建会话菜单（侧栏头部与空状态共用，避免两处菜单分叉）。
/// 类型顺序对齐 C# Connection 下拉：Serial / SSH / Telnet / TCP；Local terminal
/// 无对话框，直接开本地终端。
pub fn show_new_session_menu(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    ui.menu_button("+", |ui| {
        if ui.button("Serial").clicked() {
            app.dialog = NewTabDialog::default();
            app.dialog.mode = DialogMode::Serial;
            app.dialog_open = true;
            ui.close();
        }
        if ui.button("SSH").clicked() {
            app.dialog = NewTabDialog::default();
            app.dialog.mode = DialogMode::Ssh;
            app.dialog_open = true;
            ui.close();
        }
        if ui.button("Telnet").clicked() {
            app.dialog = NewTabDialog::default();
            app.dialog.mode = DialogMode::Telnet;
            app.dialog.telnet_port = "23".into();
            app.dialog_open = true;
            ui.close();
        }
        if ui.button("TCP").clicked() {
            app.dialog = NewTabDialog::default();
            app.dialog.mode = DialogMode::Tcp;
            app.dialog.tcp_mode = "client".into();
            app.dialog.tcp_target = "127.0.0.1:2345".into();
            app.dialog.tcp_port = "2345".into();
            app.dialog.tcp_interval = "1.0".into();
            app.dialog_open = true;
            ui.close();
        }
        if ui.button("Local terminal").clicked() {
            app.open_local_terminal();
            ui.close();
        }
    });
}

/// 调试钩子里的服务器类型名（大小写不敏感）。
fn parse_demo_server_kind(value: &str) -> Option<ServerKind> {
    match value.trim().to_ascii_lowercase().as_str() {
        "tftp" => Some(ServerKind::Tftp),
        "ftp" => Some(ServerKind::Ftp),
        "http" => Some(ServerKind::Http),
        "ssh" => Some(ServerKind::Ssh),
        "telnet" => Some(ServerKind::Telnet),
        "nfs" => Some(ServerKind::Nfs),
        "vnc" => Some(ServerKind::Vnc),
        "cron" => Some(ServerKind::Cron),
        "iperf" => Some(ServerKind::Iperf),
        _ => None,
    }
}

impl eframe::App for ComtoolApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.ui(ui);
    }
}

/// 供 main 构造：加载配置 + 字体。config_path 为 None 时用默认路径。
pub fn create_app(config_path: Option<std::path::PathBuf>) -> Result<ComtoolApp, String> {
    let path = config_path.unwrap_or_else(comtool_core::config::config_file);
    let cfg = AppConfig::load(&path).map_err(|e| format!("config load: {e}"))?;
    let fonts = FontSet::load_system().map_err(|e| format!("fonts: {e}"))?;
    Ok(ComtoolApp::new(cfg, fonts, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// headless 构造：fixture config（1 串口 RK3588 + 1 SSH rk3588）+ 系统字体。
    fn test_app() -> (ComtoolApp, std::path::PathBuf) {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("comtool-app-t3-{}-{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(
            &path,
            r#"{
  "serialSessions": [
    { "port": "/dev/ttyUSB0", "name": "RK3588",
      "serial": { "port": "/dev/ttyUSB0", "baudrate": 115200, "bytesize": 8,
                  "parity": "None", "stopbits": "1", "flowcontrol": "None",
                  "rts": false, "dtr": true } }
  ],
  "sshSessions": [
    { "key": "root@10.0.0.5:22", "host": "10.0.0.5", "port": 22,
      "user": "root", "alias": "rk3588" }
  ]
}"#,
        )
        .unwrap();
        let cfg = AppConfig::load(&path).unwrap();
        let fonts = comtool_term::FontSet::load_system().expect("字体加载失败");
        (ComtoolApp::new(cfg, fonts, path.clone()), path)
    }

    #[test]
    fn tab_states_maps_session_id() {
        let (mut app, _p) = test_app();
        app.new_tab_plain("t");
        assert!(
            app.tab_states().is_empty(),
            "本地空 tab 无 session_id，不入列"
        );
        app.tabs[0].session_id = Some("/dev/ttyusb0".into());
        app.tabs[0].status = ConnStatus::Open;
        app.new_tab_plain("t2");
        app.tabs[1].session_id = Some("root@10.0.0.5:22".into());
        app.tabs[1].status = ConnStatus::Connecting;
        assert_eq!(
            app.tab_states(),
            vec![
                ("/dev/ttyusb0".to_string(), ConnState::Open),
                ("root@10.0.0.5:22".to_string(), ConnState::Connecting),
            ]
        );
    }

    #[test]
    fn close_tabs_for_session() {
        let (mut app, _p) = test_app();
        app.new_tab_plain("t");
        app.tabs[0].session_id = Some("/dev/ttyusb0".into());
        app.tabs[0].status = ConnStatus::Open;
        app.new_tab_plain("t2");
        app.tabs[1].session_id = Some("root@10.0.0.5:22".into());
        app.new_tab_plain("t3");
        app.close_tabs_for_session("/dev/ttyusb0");
        assert_eq!(app.tabs.len(), 2);
        assert!(
            app.tabs
                .iter()
                .all(|t| t.session_id.as_deref() != Some("/dev/ttyusb0"))
        );
        assert!(app.active < app.tabs.len(), "active 指向有效 tab");
        app.close_tabs_for_session("root@10.0.0.5:22");
        assert_eq!(app.tabs.len(), 1);
        // 关掉最后一个 tab → tabs 为空、active 归零（不再兜底建本地 tab）
        app.tabs[0].session_id = Some("x".into());
        app.close_tabs_for_session("x");
        assert!(app.tabs.is_empty());
        assert_eq!(app.active, 0);
    }

    #[test]
    fn remove_session_updates_cfg_and_tabs() {
        let (mut app, path) = test_app();
        app.new_tab_plain("t");
        app.tabs[0].session_id = Some("/dev/ttyusb0".into());
        app.tabs[0].status = ConnStatus::Open;
        assert!(app.remove_session(SessionKind::Serial, "/dev/ttyusb0"));
        assert!(app.cfg.serial_sessions.is_empty());
        assert!(app.tabs.is_empty(), "会话 tab 连带关闭，无兜底空 tab");
        assert!(app.remove_session(SessionKind::Ssh, "root@10.0.0.5:22"));
        assert!(app.cfg.ssh_sessions.is_empty());
        assert!(
            !app.remove_session(SessionKind::Serial, "/dev/ttyusb0"),
            "二次移除不命中"
        );
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["serialSessions"].as_array().unwrap().len(), 0);
        assert_eq!(raw["sshSessions"].as_array().unwrap().len(), 0);
    }

    /// TCP 服务端 tab 的完整数据面：外部客户端连入 → 服务端 tab 终端出现数据，
    /// 状态栏出现客户端计数。覆盖 ConPTY/UI 之外的 wiring（accept 线程 → rx → term）。
    #[test]
    fn tcp_server_tab_receives_client_data() {
        use std::io::Write;
        use std::time::{Duration, Instant};

        let (mut app, _p) = test_app();
        // 取一个空闲端口（bind 0 后立即释放，回环上足够）
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port() as i32;
        let s = TcpSession {
            protocol: "tcp".into(),
            key: format!("tcp:server:{port}"),
            mode: "server".into(),
            port,
            ..Default::default()
        };
        app.open_tcp_session(&s);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].status, ConnStatus::Open);

        let mut client = std::net::TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
        client.write_all(b"CLIENT-1").unwrap();
        client.flush().unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            app.pump_all();
            let shown = app.tabs[0]
                .term
                .visible_text()
                .iter()
                .any(|l| l.contains("CLIENT-1"));
            if shown {
                break;
            }
            assert!(Instant::now() < deadline, "3s 内未收到客户端数据");
            std::thread::sleep(Duration::from_millis(10));
        }
        let line = app.tabs[0]
            .conn
            .as_ref()
            .and_then(|c| c.status_line())
            .unwrap();
        assert!(
            line.contains("1 个客户端"),
            "状态栏应显示客户端计数: {line}"
        );
        assert_eq!(app.tabs[0].conn.as_ref().unwrap().clients().len(), 1);
    }

    #[test]
    fn open_serial_session_sets_id_and_title() {
        let (mut app, _p) = test_app();
        let s = app.cfg.serial_sessions[0].clone();
        app.open_serial_session(&s);
        let t = app.tabs.last().unwrap();
        assert_eq!(t.session_id.as_deref(), Some("/dev/ttyusb0"), "归一小写");
        assert_eq!(t.title, "/dev/ttyUSB0", "C#：串口 tab 标题 = port");
    }

    #[test]
    fn validate_serial_errors() {
        assert_eq!(
            validate_serial("", 115200).as_deref(),
            Some("Port must not be empty.")
        );
        assert_eq!(
            validate_serial("   ", 115200).as_deref(),
            Some("Port must not be empty.")
        );
        assert_eq!(
            validate_serial("COM1", 0).as_deref(),
            Some("Baudrate must be a positive integer.")
        );
        assert_eq!(validate_serial("COM1", 115200), None);
    }

    #[test]
    fn validate_ssh_errors() {
        assert_eq!(
            validate_ssh("", "22", "root").as_deref(),
            Some("Host must not be empty.")
        );
        assert_eq!(
            validate_ssh("10.0.0.1", "22", " ").as_deref(),
            Some("User must not be empty.")
        );
        assert_eq!(
            validate_ssh("10.0.0.1", "abc", "root"),
            None,
            "port 非法不报错，连接时回落 22"
        );
    }

    #[test]
    fn next_enc_remember_false_keeps_existing() {
        assert_eq!(
            ComtoolApp::next_enc("ZXhwb3J0ZWQ=", false, "tmp"),
            "ZXhwb3J0ZWQ="
        );
    }

    #[test]
    fn next_enc_remember_true_stores() {
        let enc = ComtoolApp::next_enc("", true, "np");
        if cfg!(windows) {
            assert!(!enc.is_empty());
            assert_eq!(comtool_core::decrypt_password(&enc).unwrap(), "np");
        } else {
            assert_eq!(enc, "np", "非 Windows 明文");
        }
    }

    #[test]
    fn next_enc_empty_password_keeps_existing() {
        assert_eq!(ComtoolApp::next_enc("old", true, "  "), "old");
    }

    #[test]
    fn validate_telnet_cases() {
        assert_eq!(
            validate_telnet("", "23").as_deref(),
            Some("Host must not be empty.")
        );
        assert_eq!(
            validate_telnet("h", "0").as_deref(),
            Some("Telnet port must be between 1 and 65535.")
        );
        assert_eq!(
            validate_telnet("h", "65536").as_deref(),
            Some("Telnet port must be between 1 and 65535.")
        );
        assert_eq!(
            validate_telnet("h", "abc").as_deref(),
            Some("Telnet port must be between 1 and 65535.")
        );
        assert_eq!(validate_telnet(" h ", " 23 "), None);
    }

    #[test]
    fn validate_tcp_cases() {
        assert_eq!(
            validate_tcp("server", "", "0", "1").as_deref(),
            Some("Port must be between 1 and 65535.")
        );
        assert_eq!(
            validate_tcp("client", "bad host:1", "2345", "1").as_deref(),
            Some("Target must be host[:port].")
        );
        assert_eq!(
            validate_tcp("client", "h:1", "1", "0").as_deref(),
            Some("Reconnect interval must be a positive number of seconds.")
        );
        assert_eq!(
            validate_tcp("client", "h:1", "1", "abc").as_deref(),
            Some("Reconnect interval must be a positive number of seconds.")
        );
        assert_eq!(validate_tcp("client", "h", "1", "1.5"), None);
        assert_eq!(
            validate_tcp("server", "", "2345", ""),
            None,
            "server 不校验 interval"
        );
    }

    #[test]
    fn add_telnet_session_does_not_persist_unremembered_password() {
        let (mut app, path) = test_app();
        let s = app
            .add_telnet_session("10.0.0.9", 23, "root", "lab", false, "pw")
            .unwrap();
        assert_eq!(s.key, "telnet:root@10.0.0.9:23");
        assert_eq!(app.cfg.telnet_sessions.len(), 1);
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["telnetSessions"][0]["alias"], "lab");
        assert_eq!(
            raw["telnetSessions"][0]["passwd_enc"], "",
            "不记住 → 不写盘"
        );
    }

    #[test]
    fn add_tcp_sessions_normalize() {
        let (mut app, _p) = test_app();
        let c = app
            .add_tcp_session("client", "127.0.0.1:2345", 1, true, 1.0)
            .unwrap();
        assert_eq!(c.key, "tcp:client:127.0.0.1:2345");
        assert_eq!(c.port, 2345);
        let s = app.add_tcp_session("server", "", 2345, false, 1.0).unwrap();
        assert_eq!(s.key, "tcp:server:2345");
        assert_eq!(app.cfg.tcp_sessions.len(), 2);
    }

    #[test]
    fn fresh_app_has_no_tabs() {
        let (app, _p) = test_app();
        assert!(app.tabs.is_empty(), "启动不再预建终端 1");
    }

    #[test]
    fn unique_path_adds_suffix() {
        let dir = std::env::temp_dir().join(format!(
            "comtool-zm-unique-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.bin"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "a.bin"), dir.join("a (1).bin"));
        std::fs::write(dir.join("a (1).bin"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "a.bin"), dir.join("a (2).bin"));
        assert_eq!(unique_path(&dir, "fresh.bin"), dir.join("fresh.bin"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_received_moves_files_and_dedups() {
        let dir = std::env::temp_dir().join(format!(
            "comtool-zm-save-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let temp = dir.join("temp");
        let out = dir.join("out");
        std::fs::create_dir_all(&temp).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let first = temp.join("report.bin");
        let second = temp.join("report (1).bin");
        std::fs::write(&first, b"one").unwrap();
        std::fs::write(&second, b"two").unwrap();
        std::fs::write(out.join("report.bin"), b"existing").unwrap();

        let result = comtool_zmodem::TransferResult {
            is_send: false,
            files: vec![
                comtool_zmodem::ReceivedFile {
                    name: "report.bin".into(),
                    path: first,
                    size: 3,
                    expected_size: Some(3),
                },
                comtool_zmodem::ReceivedFile {
                    name: "report.bin".into(),
                    path: second,
                    size: 3,
                    expected_size: Some(3),
                },
            ],
            temp_dir: Some(temp.clone()),
            trailing: Vec::new(),
        };
        // 钩子优先于平台分支；环境变量在测试进程内也可能被其他用例设置，
        // 这里用锁避免与并行测试相互影响。
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // SAFETY: 仅此测试读写该变量，且已加锁。
        unsafe { std::env::set_var("COMTOOL_RS_ZMODEM_SAVE_DIR", &out) };
        let saved = save_received(&result).unwrap();
        unsafe { std::env::remove_var("COMTOOL_RS_ZMODEM_SAVE_DIR") };

        assert_eq!(saved, 2);
        assert_eq!(std::fs::read(out.join("report (1).bin")).unwrap(), b"one");
        assert_eq!(std::fs::read(out.join("report (2).bin")).unwrap(), b"two");
        assert_eq!(std::fs::read(out.join("report.bin")).unwrap(), b"existing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_text_variants() {
        assert_eq!(status_text(&ConnStatus::Open), "已连接");
        assert_eq!(status_text(&ConnStatus::Connecting), "连接中…");
        assert_eq!(status_text(&ConnStatus::Closed(String::new())), "未连接");
        assert_eq!(status_text(&ConnStatus::Closed("x".into())), "断开/失败: x");
    }
}
