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
    Conn, ConnStatus, TcpClientOptions, TelnetOpenOptions, open_local, open_serial, open_ssh,
    open_tcp_client, open_tcp_server, open_telnet, try_list_serial_ports,
};
use comtool_core::macros::{MacroRecorder, MacroRun, MacroRunState, MacroSink, MacroStep};
use comtool_core::{
    AppConfig, Macro, SerialSession, SshSession, TcpSession, TcpTarget, TelnetSession,
    resolve_passwd_enc, resolve_session_password, store_passwd_enc, store_session_password,
};
use comtool_sftp::cache::cache_path;
use comtool_sftp::classifier::{FileKind, classify};
use comtool_sftp::conflict::ConflictAction;
use comtool_sftp::{Direction, Entry, Permission};
use comtool_term::{FontSet, HighlightScheme};

use crate::confirm::RemoveConfirm;
use crate::field_style::{checkbox_row, combo_box, editable_combo, with_field_style};
use crate::net_ui::{NetDemo, NetworkScanState, PortScanState, parse_net_demo};
use crate::servers_ui::{ServerKind, ServerManager};
use crate::sftp_pane::{CompletedRead, ReadTarget, SftpPane};
#[cfg(not(windows))]
use crate::sftp_pane::{Prompt, PromptMode};
use crate::sftp_ui::{OpenMode, SftpAct};
use crate::sftp_windows::{self, SftpWindows};
use crate::sidebar::{ConnState, SessionKind, SidebarTab};
use crate::tabs::{
    NoticeKind, ReopenSession, SerialReconnect, StopAction, Tab, serial_retry_allowed,
    serial_retry_delay,
};
use crate::zmodem_dialog::ZmodemSendDialog;
use crate::zmodem_tab::PendingSend;

const SCROLLBACK: u32 = 10000;
/// 每帧写入终端的摄取上限（所有分页共享）。按 VM release 实测约 17.4 MB/s 的
/// `term.write` 速率，128 KiB 约 7 ms，可在一帧预算内完成而不阻塞输入。
const MAX_INGEST_PER_FRAME: usize = 128 * 1024;
/// 后台串口扫描结果：成功后是 (端口名, 描述) 列表，失败是错误文案。
type PortScanResult = Result<Vec<(String, String)>, String>;
// ── 新建/编辑会话对话框（C# ConnectionSettingsWindow）尺寸常量 ──
/// 字段列宽（C# Grid ColumnDefinitions="108,*"，P/M/S 等窄字段 67px）。
const CONN_FIELD_W: f32 = 155.0;
/// DataBytes/Parity/Stopbits 的窄字段宽度（C# Width=67）。
const CONN_FIELD_NARROW_W: f32 = 67.0;
/// 标签列占位宽度（加默认 8px 项间距后与 C# 的 108px 列宽一致）。
const CONN_LABEL_W: f32 = 100.0;
/// 标签行与复选框行高（Fluent ComboBox/CheckBox 最小高度 32px）。
const CONN_ROW_H: f32 = 32.0;
/// 文本框高度（C# TextBox Height=28）。
const CONN_TEXT_H: f32 = 28.0;
/// 行间距（C# Grid RowSpacing=6）。
const CONN_ROW_GAP: f32 = 6.0;
/// Baudrate 候选项（C# `ConnectionSettingsWindow.Baudrates` 静态列表）。
const BAUD_RATES: &[&str] = &[
    "300", "600", "1200", "2400", "4800", "9600", "14400", "19200", "38400", "57600", "115200",
    "128000", "230400", "256000", "460800", "500000", "576000", "921600", "1000000", "1500000",
    "2000000",
];
const DEFAULT_COLS: u16 = 119;
const DEFAULT_ROWS: u16 = 37;

// ── 主窗口布局常量（C# 基准：MainWindow.axaml / AppStyles.axaml，spec 2026-12-03 §3.2）──
/// 标签条高度（C# Grid RowDefinitions="36,…"）。
pub const TAB_BAR_H: f32 = 36.0;
/// 单个标签最小宽度（C# TabItemBorder MinWidth=112）。
pub const TAB_MIN_W: f32 = 112.0;
/// 标签右侧间隔（C# TabItem Margin Right=2）。
pub const TAB_RIGHT_MARGIN: f32 = 2.0;
/// 标签内边距 左14 / 右8（C# TabItemBorder Padding="14,0,8,0"）。
pub const TAB_PAD_L: f32 = 14.0;
pub const TAB_PAD_R: f32 = 8.0;
/// 标签换位滑动时长（C# `TabSlideDurationMs = 120`）。
const TAB_SLIDE_SECS: f64 = 0.120;

/// 标签换位动画：从旧视觉位置滑向新槽位的起始偏移与开始时刻。
#[derive(Clone, Copy)]
struct TabSlide {
    from_x: f32,
    start: f64,
}

/// 标签换位插入点（C# `TabReorderIndex.Resolve`）：指针越过的中线数量。
/// 按视觉中线升序比较，指针恰在中线上时插入其右侧。
fn tab_insert_index(pointer_x: f32, centers: &[f32]) -> usize {
    centers.iter().filter(|x| **x <= pointer_x).count()
}

/// 120ms cubic ease-out（C# `1 - (1 - p)^3`）。
fn tab_slide_eased(p: f32) -> f32 {
    1.0 - (1.0 - p).powi(3)
}

/// 状态栏高度（C# MainWindow.axaml:330）。
pub const STATUS_H: f32 = 34.0;
/// 中央区左内边距（C# ContentArea Margin="32,0,0,0"）。
pub const CONTENT_MARGIN_L: f32 = 32.0;
/// 侧栏折叠时中央区左内边距（C# `ApplySidebarMode`：`ContentArea.Margin=8`）。
pub const CONTENT_MARGIN_COLLAPSED: f32 = 8.0;
/// 按侧栏状态返回内容列左内边距（C# `ApplySidebarMode`：折叠为 8px；
/// SSH 浏览器页 0；其余页 32；`MainWindow.axaml.cs:4149-4162`）。
pub fn content_left_margin(tab: SidebarTab, sidebar_visible: bool) -> f32 {
    if !sidebar_visible {
        CONTENT_MARGIN_COLLAPSED
    } else if tab == SidebarTab::SshBrowser {
        0.0
    } else {
        CONTENT_MARGIN_L
    }
}
/// 终端区与状态栏之间间隙（C# 同）。
pub const CONTENT_GAP_BOTTOM: f32 = 6.0;
/// 空态「+」按钮边长与圆角（C# EmptyAddButton 28×28 / CornerRadius 5）。
pub const EMPTY_BTN_SIZE: f32 = 28.0;
pub const EMPTY_BTN_RADIUS: f32 = 5.0;
/// BodyGrid 右/下外边距（C# `Margin="0,0,10,10"`）。
pub const BODY_MARGIN_RIGHT: f32 = 10.0;
pub const BODY_MARGIN_BOTTOM: f32 = 10.0;
/// 侧栏与内容之间的 GridSplitter 宽度（C# `ColumnDefinitions="260,3,*"`）。
pub const SPLITTER_W: f32 = 3.0;
/// 分隔条命中区在 3px 列以外额外扩展的宽度（仅影响鼠标命中）。
pub const SPLITTER_HIT_PAD: f32 = 3.0;
/// 侧栏宽度夹取区间（C# `ClampSidebarWidth`：260–360）。
pub const SIDEBAR_MIN_W: f32 = 260.0;
pub const SIDEBAR_MAX_W: f32 = 360.0;
/// 空态固定行合计：20+6+20+6+32（C# `RowDefinitions="*,20,6,20,6,32,2*"`）。
const EMPTY_FIXED_H: f32 = 84.0;

/// 把配置里的窗口尺寸夹到监视器内（C# `FitWindowToPrimaryScreen`）。
/// 尺寸未超出监视器时返回 `None`，不对窗口做多余的重设。
pub fn fit_window_to_monitor(size: egui::Vec2, monitor: egui::Vec2) -> Option<egui::Vec2> {
    if monitor.x <= 0.0 || monitor.y <= 0.0 || !monitor.x.is_finite() || !monitor.y.is_finite() {
        return None;
    }
    if size.x <= monitor.x && size.y <= monitor.y {
        return None;
    }
    Some(egui::vec2(size.x.min(monitor.x), size.y.min(monitor.y)))
}

/// 空态水平对齐修正。内容列 x=295、宽 733，居中后文案与按钮左沿落在
/// 579.5 / 647.5；Avalonia 取整向下（579 / 647），egui 取整向上（580 / 648）。
/// 行矩形整体左移 0.5px，使第一行文案与「+」按钮与 C# 重合；第二行因
/// egui 字形步进少 1px，落在 C# 左侧 1px，仍在 ±1px 容差内。
const EMPTY_ALIGN_NUDGE_X: f32 = -0.5;

/// 空态三行（两行文案 + 按钮行）在内容区中的矩形。C# 用
/// `*,20,6,20,6,32,2*` 三份星号行（1:2），外边距上 3；这里用同一算式。
pub fn empty_state_rows(area: egui::Rect) -> [egui::Rect; 3] {
    let top = area.top() + 3.0;
    let usable = (area.height() - 3.0).max(EMPTY_FIXED_H);
    let star = (usable - EMPTY_FIXED_H) / 3.0;
    let row = |offset: f32, h: f32| {
        egui::Rect::from_min_size(
            egui::pos2(area.left() + EMPTY_ALIGN_NUDGE_X, top + star + offset),
            egui::vec2(area.width(), h),
        )
    };
    [row(0.0, 20.0), row(26.0, 20.0), row(52.0, 32.0)]
}

/// 串口下拉显示文本（C# `SerialPortInfo.DisplayText`：`Device  DisplayLabel`；
/// DisplayLabel 去掉末尾 `(COMxx)`，`SerialPortCatalog.cs:40-56`）。
pub fn port_display_text(device: &str, description: &str) -> String {
    let device = device.trim();
    let desc = description.trim();
    let suffix = format!("({device})");
    let label = if desc.len() >= suffix.len()
        && desc
            .get(desc.len() - suffix.len()..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(&suffix))
    {
        desc[..desc.len() - suffix.len()].trim_end()
    } else {
        desc
    };
    if label.is_empty() || label.eq_ignore_ascii_case(device) {
        device.to_string()
    } else {
        format!("{device}  {label}")
    }
}

/// 2s 端口扫描的结果是否需要唤醒 UI 重绘。
///
/// 只在枚举成功且端口表（含描述文本）与上一轮不同时唤醒：拔插、改口都会
/// 体现在表里，需要立刻刷新侧栏与断线提示；表没变时由 2s 定时器的下一帧
/// 顺带收取结果即可，避免空闲界面被每轮扫描唤醒后整窗重绘。
/// 枚举失败保留旧表、界面无变化，同样不需要唤醒。
fn port_scan_needs_repaint(previous: &[(String, String)], result: &PortScanResult) -> bool {
    match result {
        Ok(ports) => ports != previous,
        Err(_) => false,
    }
}

/// 标签类型图标（C# `MainViewModel.cs:137-166` KindIconGlyph，选中态不变色）。
pub fn tab_kind_icon(kind: Option<SessionKind>) -> (char, egui::Color32) {
    match kind {
        Some(SessionKind::Ssh) => ('\u{f084}', egui::Color32::from_rgb(0xf0, 0xb4, 0x29)),
        Some(SessionKind::Serial) => ('\u{f1e6}', egui::Color32::from_rgb(0x43, 0xa0, 0x47)),
        Some(SessionKind::Telnet) => ('\u{f120}', egui::Color32::from_rgb(0x00, 0x89, 0x7b)),
        Some(SessionKind::Tcp) => ('\u{f0ac}', egui::Color32::from_rgb(0xf5, 0x7c, 0x00)),
        None => ('\u{f108}', egui::Color32::from_rgb(0x60, 0x7d, 0x8b)), // C# `_ =>` Local
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum DialogMode {
    #[default]
    Serial,
    Ssh,
    Telnet,
    Tcp,
}

#[derive(Clone)]
pub struct NewTabDialog {
    pub mode: DialogMode,
    // ── serial（C# SerialPanel 全字段）──
    pub port: String,
    pub port_index: usize,
    pub baud: u32,
    /// Baudrate 输入框文本（C# 为可编辑 ComboBox；`baud` 由它同步而来）。
    pub baud_text: String,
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
            baud_text: "115200".into(),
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

/// 打开 Telnet 连接：首建标签与停止屏 R 重连共用同一参数口径。
fn telnet_conn(s: &TelnetSession) -> Result<Box<dyn Conn>, String> {
    let password = resolve_passwd_enc(&s.passwd_enc).unwrap_or_default();
    open_telnet(&TelnetOpenOptions {
        host: s.host.clone(),
        port: s.port,
        user: s.user.clone(),
        password,
        columns: 100,
        rows: 30,
        timeout: std::time::Duration::ZERO,
    })
    .map(|conn| Box::new(conn) as Box<dyn Conn>)
    .map_err(|e| e.to_string())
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

/// Windows 原生「选择要发送的文件」对话框的后台任务。
///
/// C# 用 `StorageProvider.OpenFilePickerAsync`，对话框打开期间 UI 继续绘制
/// “Select files to send...”。此前 Rust 在 `ui` 帧内同步调用 `rfd::pick_files`，
/// 整个 egui 帧被阻塞，进度浮层无法呈现；改为独立线程 + 每帧轮询结果。
struct ZmodemPicker {
    tab_id: u64,
    rx: std::sync::mpsc::Receiver<Option<Vec<std::path::PathBuf>>>,
}

pub struct ComtoolApp {
    pub cfg: AppConfig,
    pub fonts: FontSet,
    pub tabs: Vec<Tab>,
    pub active: usize,
    next_id: u64,
    pub ports: Vec<(String, String)>,
    /// 最近一次串口扫描是否成功（C# `PortScanSucceeded`）。成功时侧栏按
    /// 实际端口过滤已存会话；失败时保留旧端口表与会话，避免拔插误删。
    pub ports_scan_succeeded: bool,
    /// 后台串口扫描的接收端；`Some` 表示上一轮尚未结束。
    port_scan_rx: Option<std::sync::mpsc::Receiver<PortScanResult>>,
    /// 后台打印任务的接收端；`Some` 表示系统打印对话框尚未关闭。
    print_rx: Option<std::sync::mpsc::Receiver<(bool, String)>>,
    /// 上一轮扫描发起时刻（2s 周期，对齐 C# `DispatcherTimer`）。
    last_port_scan: std::time::Instant,
    pub dialog_open: bool,
    /// 连接设置窗口是否已首帧显示过（用于每次打开时重新居中，T42）。
    pub dialog_shown: bool,
    /// 编辑会话时的窗口标题前缀（C# `_sessionTitle ?? _sessionId`）；
    /// `None` = 新建连接，标题用 `terminal`。
    pub dialog_title: Option<String>,
    pub dialog: NewTabDialog,
    /// 配置文件路径（T8：保存新会话时写回该文件）
    pub cfg_path: std::path::PathBuf,
    /// SSH 密码重输对话框状态（T8）；None = 未打开
    pub ssh_prompt: Option<crate::ssh_password::SshPasswordPrompt>,
    /// 移除会话确认框状态（M2-WP1 T4）；None = 未打开
    pub remove_confirm: Option<RemoveConfirm>,
    /// 本进程内存中已持有密码的会话 id（C# `PasswordCache`）：移除 SSH/Telnet
    /// 会话时要在确认框里提示密码一并删除。
    pub pw_cache: std::collections::HashSet<String>,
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
    /// 当前界面主题；终端 ANSI 调色板不受影响。
    pub theme: crate::theme::Theme,
    /// 窗口是否置顶（标题栏 pin，C# `Topmost`）。
    pub pinned: bool,
    /// 全屏终端状态（C# `WindowState.FullScreen` + 隐藏标题栏，F11 切换）。
    pub fullscreen: bool,
    /// 进入全屏前的最大化状态；退出时恢复（C# `_preFullScreenState`）。
    pre_fullscreen_maximized: bool,
    /// 「设置终端标题」对话框；None = 未打开。
    pub title_dialog: Option<crate::term_dialogs::TitleDialog>,
    /// 「事件日志」对话框；None = 未打开。
    pub event_log_dialog: Option<crate::term_dialogs::EventLogDialog>,
    /// 通用错误提示框（C# `ShowErrorAsync`）；None = 未打开。
    pub error_dialog: Option<crate::term_dialogs::ErrorDialog>,
    /// 侧栏宽度（C# `_sidebarWidth`，260–360，持久化到 `sessionSidebar.width`）。
    pub sidebar_width: f32,
    /// 侧栏内容面板是否展开；折叠时只留 40px 轨道（C# `_sidebarVisible`）。
    pub sidebar_visible: bool,
    /// 正在拖动换位的标签 id；None = 未拖拽（C# r67 标签拖动）。
    tab_drag: Option<u64>,
    /// 被拖标签当前跟手水平偏移（相对布局槽位，像素）。
    tab_drag_offset: f32,
    /// 换位后其余标签的滑回动画：id → 起始偏移与开始时刻。
    tab_slides: std::collections::HashMap<u64, TabSlide>,
    /// 分隔条拖拽起点宽度；None = 未拖拽。
    splitter_drag: Option<f32>,
    /// SFTP 侧栏宽度（C# `_browserSidebarWidth`：默认 460、不落盘）。
    pub browser_sidebar_width: f32,
    /// SFTP 侧栏宽度夹取区间；`draw_sidebar` 按当前窗口宽度算出（C#
    /// `BrowserSidebarWidth`），分隔条拖拽用同一区间。
    pub sftp_width_range: (f32, f32),
    /// 最近一次非最大化/非全屏的内层尺寸；退出时写回 `config.window`
    /// （C# `_lastNormalWidth/_lastNormalHeight`）。
    last_window_size: Option<(u32, u32)>,
    /// 最近一次观察到的最大化状态；变化时写回（C# `PersistWindowSize`）。
    last_window_maximized: bool,
    /// 是否已按监视器尺寸校正过窗口（只做一次，C# `FitWindowToPrimaryScreen`）。
    window_fit_done: bool,
    /// 标题栏 logo 纹理（懒加载；窗口图标另由 eframe 设置）。
    pub(crate) logo_texture: Option<egui::TextureHandle>,
    /// 已应用到 egui 上下文的皮肤；变化时重设 `Visuals`。
    applied_skin: Option<crate::theme::Skin>,
    /// 关于窗口是否打开（WP2 Task 5 绘制）。
    pub about_open: bool,
    /// 字体设置对话框的编辑副本；None = 未打开。
    pub term_font_dialog: Option<crate::term_dialogs::FontDialog>,
    /// 实时终端重配置对话框的编辑副本；None = 未打开。
    pub term_settings_dialog: Option<crate::term_dialogs::SettingsDialog>,
    /// 终端查找条状态（Ctrl+Shift+F）。
    pub find: crate::find_ui::FindState,
    /// 语法高亮方案（全局单值，落盘 `terminal.syntaxHighlight`）。
    pub highlight_scheme: HighlightScheme,
    /// 终端子像素位图图集；首帧绘制时创建，`COMTOOL_RS_LCD=0` 时不用。
    glyph_atlas: Option<crate::glyph_atlas::GlyphAtlas>,
    /// 终端子像素抗锯齿开关（`COMTOOL_RS_LCD=0` 关闭）。
    lcd_enabled: bool,
    /// 数据到达唤醒钩子；首次拿到 `egui::Context` 后创建，分发给各连接的读线程。
    data_wake: Option<comtool_conn::WakeFn>,
    /// 网络扫描仪窗口是否打开。
    pub net_scan_open: bool,
    /// 端口扫描仪窗口是否打开。
    pub port_scan_open: bool,
    /// 网络扫描仪状态机。
    pub net_scan: NetworkScanState,
    /// 端口扫描仪状态机。
    pub port_scan: PortScanState,
    /// 扫描窗口验收钩子（COMTOOL_RS_DEMO_NETSCAN / COMTOOL_RS_DEMO_PORTSCAN）。
    pub net_demo: Vec<NetDemo>,
    /// FTP 面板已用系统用户名填充过一次（C# 构造 VM 时同语义）。
    pub(crate) ftp_username_prefilled: bool,
    /// 侧栏轨道页：会话 / 工具（M2-WP2）。
    pub sidebar_tab: SidebarTab,
    /// TCP 服务端客户端条的选择错误（端点已断开时显示，下一次成功操作清除）。
    pub tcp_client_error: Option<String>,
    /// 非 Windows 的 Zmodem 发送文件选择弹窗。
    pub zmodem_dialog: ZmodemSendDialog,
    /// Windows 原生发送文件选择框的后台结果；空表 = 当前没有对话框。
    /// 每个对话框在独立线程运行，UI 帧循环不阻塞（对齐 C# `PromptZmodemSendAsync`）。
    zmodem_pickers: Vec<ZmodemPicker>,
    /// SFTP 附属窗口：图像/文本查看器、属性、权限（M2-WP5）。
    pub sftp_windows: SftpWindows,
    /// 「打开方式...」选定程序前的目标条目（非 Windows 行内输入）。
    sftp_open_with: Option<Entry>,
    /// SFTP 验收钩子（COMTOOL_RS_SFTP_*，首帧解析一次）。
    sftp_demo: Option<SftpDemo>,
    /// 验收钩子要求常驻 SSH 浏览器页（钩子消费完后仍保持，截图期间不被回退）。
    sftp_demo_tab: bool,
    /// 远程监控界面状态（M4-WP1）。
    pub monitor: crate::monitor_ui::MonitorUiState,
    /// 宏列表（M4-WP5；持久化于 `cfg.macros`）。
    pub macros: Vec<Macro>,
    /// 侧栏宏页当前选中的宏索引。
    pub macro_selected: Option<usize>,
    /// 正在进行的录制（目标 tab 在开始时固定）。
    pub macro_recording: Option<crate::macro_ui::MacroRecording>,
    /// 正在进行的回放。
    pub macro_execution: Option<crate::macro_ui::MacroExecution>,
    /// `Ctrl+Space` 宏弹层。
    pub macro_popup: Option<crate::macro_ui::MacroPopup>,
    /// 宏编辑窗口（副本上操作，取消不改原宏）。
    pub macro_editor: Option<crate::macro_ui::MacroEditor>,
    pub macro_name_dialog: Option<crate::macro_ui::MacroNameDialog>,
    pub macro_confirm: Option<crate::macro_ui::MacroConfirm>,
    pub macro_info: Option<crate::macro_ui::MacroInfoDialog>,
    pub macro_path_dialog: Option<crate::macro_ui::MacroPathDialog>,
    /// 宏 id 计数器（与毫秒时间戳拼成 32 位十六进制，C# GUID 长度）。
    macro_id_counter: u64,
}

/// SFTP 截图验收的排队动作（每项执行一次）。
#[derive(Clone, Debug)]
struct SftpDemo {
    /// 连接就绪后先导航到的远端目录。
    path: Option<String>,
    action: Option<SftpDemoAction>,
    /// 在列表中选中该条目（COMTOOL_RS_SFTP_SELECT，截图用）。
    select: Option<String>,
    /// 第一个冲突自动应答（COMTOOL_RS_SFTP_CONFLICT=Overwrite|Skip|Rename|Cancel）。
    conflict: Option<ConflictAction>,
}

#[derive(Clone, Debug)]
enum SftpDemoAction {
    Upload(Vec<String>),
    Download { remote: String, local: String },
    View(String),
    Props(String),
    Perm(String, String),
    Delete(String),
}

/// 宏回放输出目标：Send 写终端/连接，Wait 读回滚区 + 可见区文本。
struct TabSink<'a> {
    tab: &'a mut Tab,
}

impl MacroSink for TabSink<'_> {
    fn send_text(&mut self, text: &str) {
        self.tab.send_text(text);
    }

    fn capture_output(&self) -> String {
        self.tab.term.transcript()
    }
}

impl ComtoolApp {
    pub fn new(cfg: AppConfig, fonts: FontSet, cfg_path: std::path::PathBuf) -> Self {
        let net_scan = NetworkScanState::new(cfg.network_scan.clone());
        let port_scan = PortScanState::new(cfg.port_scan.clone());
        let theme = crate::theme::Theme::for_skin(crate::theme::normalize_skin(&cfg.skin));
        let highlight_scheme = HighlightScheme::from_name(&cfg.terminal.syntax_highlight);
        let macros: Vec<Macro> = cfg.macros.iter().map(Macro::from_config).collect();
        let sidebar_width = cfg
            .session_sidebar
            .width
            .clamp(SIDEBAR_MIN_W as u32, SIDEBAR_MAX_W as u32) as f32;
        let sidebar_visible = cfg.session_sidebar.visible;
        let (cfg_window_width, cfg_window_height) = (cfg.window.width, cfg.window.height);
        let cfg_window_maximized = cfg.window.maximized;
        let (ports, ports_scan_succeeded) = match try_list_serial_ports() {
            Ok(ports) => (ports, true),
            Err(_) => (Vec::new(), false),
        };
        let mut app = ComtoolApp {
            cfg,
            fonts,
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            ports,
            ports_scan_succeeded,
            port_scan_rx: None,
            print_rx: None,
            last_port_scan: std::time::Instant::now(),
            dialog_open: false,
            dialog_shown: false,
            dialog_title: None,
            dialog: NewTabDialog::default(),
            cfg_path,
            ssh_prompt: None,
            remove_confirm: None,
            pw_cache: std::collections::HashSet::new(),
            demo_dialog_done: false,
            servers_open: false,
            servers_selected: None,
            servers: ServerManager::new(),
            servers_demo_start: Vec::new(),
            theme,
            pinned: false,
            fullscreen: false,
            pre_fullscreen_maximized: false,
            title_dialog: None,
            event_log_dialog: None,
            error_dialog: None,
            sidebar_width,
            sidebar_visible,
            tab_drag: None,
            tab_drag_offset: 0.0,
            tab_slides: std::collections::HashMap::new(),
            splitter_drag: None,
            browser_sidebar_width: 460.0,
            sftp_width_range: (360.0, 720.0),
            last_window_size: Some((cfg_window_width, cfg_window_height)),
            last_window_maximized: cfg_window_maximized,
            window_fit_done: false,
            logo_texture: None,
            applied_skin: None,
            about_open: false,
            term_font_dialog: None,
            term_settings_dialog: None,
            find: crate::find_ui::FindState::default(),
            highlight_scheme,
            glyph_atlas: None,
            lcd_enabled: std::env::var("COMTOOL_RS_LCD")
                .map(|v| v != "0")
                .unwrap_or(true),
            data_wake: None,
            net_scan_open: false,
            port_scan_open: false,
            net_scan,
            port_scan,
            net_demo: Vec::new(),
            ftp_username_prefilled: false,
            sidebar_tab: SidebarTab::default(),
            tcp_client_error: None,
            zmodem_dialog: ZmodemSendDialog::new(),
            zmodem_pickers: Vec::new(),
            sftp_windows: SftpWindows::new(),
            sftp_open_with: None,
            sftp_demo: None,
            sftp_demo_tab: false,
            monitor: crate::monitor_ui::MonitorUiState::new(),
            macros,
            macro_selected: None,
            macro_recording: None,
            macro_execution: None,
            macro_popup: None,
            macro_editor: None,
            macro_name_dialog: None,
            macro_confirm: None,
            macro_info: None,
            macro_path_dialog: None,
            macro_id_counter: 1,
        };

        // 「COMTool 启动时启动 Cron 服务器」：引擎失败只写行日志，不 panic。
        if app.cfg.servers.cron.start_with_app {
            let cfg = app.cfg.clone();
            app.servers.start(ServerKind::Cron, &cfg);
        }

        app
    }

    /// 新建未连接 tab（本地回显模式）。
    pub fn new_tab_plain(&mut self, title: &str) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let idx = self.tabs.len();
        self.tabs.push(Tab::new(
            id,
            title,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            SCROLLBACK,
            self.highlight_scheme,
        ));
        let options = self.line_ending_options();
        self.tabs[idx].set_line_ending_options(options);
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
            crate::event_log::log(&format!("配置保存失败：{}（{e}）", self.cfg_path.display()));
        }
    }

    /// 3px 侧栏分隔条（C# `ColumnDefinitions="260,3,*"` 的第 1 列）。
    ///
    /// SFTP 浏览器页用 `_browserSidebarWidth`（默认 460，按窗口宽夹取，不落盘），
    /// 会话页用 `_sidebarWidth`（260–360，松手写 `sessionSidebar.width`）。
    /// 拖动按指针绝对位移计算：egui 的 `Response::drag_delta()` 是逐帧增量，
    /// 逐帧「起点宽 + 本帧增量」会把宽度反复拉回起点（用户反馈的拖动困难）。
    ///
    /// 命中区向两侧各扩 [`SPLITTER_HIT_PAD`]：3px 宽的列在 egui 里很难按住，
    /// 但绘制宽度仍是 3px，布局与 C# 一致。
    fn draw_splitter(&mut self, ui: &mut egui::Ui) {
        if self.sidebar_visible {
            // 分隔条画的正是侧栏占位之后的第一个 3px 列：取 `available_rect`
            // 左缘（侧栏面板已经吃掉的空间之后），不再按「窗口左缘 + 宽度」
            // 重算，避免侧栏自身内边距/折叠态导致两处对不上、边界留缝。
            let body = ui.available_rect_before_wrap();
            let hit = egui::Rect::from_min_max(
                egui::pos2(body.left() - SPLITTER_HIT_PAD, body.top()),
                egui::pos2(body.left() + SPLITTER_W + SPLITTER_HIT_PAD, body.bottom()),
            );
            let grip = ui
                .interact(
                    hit,
                    ui.scope_id().with("sidebar_splitter_grip"),
                    egui::Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if grip.drag_started() {
                self.splitter_drag_started();
            }
            if grip.dragged() {
                let total_dx = ui
                    .ctx()
                    .input(|i| i.pointer.total_drag_delta())
                    .map_or(0.0, |d| d.x);
                self.splitter_dragged(total_dx);
            }
            if grip.drag_stopped() {
                self.splitter_drag_stopped();
            }

            let splitter_frame = egui::Frame::default().fill(self.theme.window_bg);
            egui::Panel::left("comtool_sidebar_splitter")
                .frame(splitter_frame)
                .show_separator_line(false)
                .exact_size(SPLITTER_W)
                .resizable(false)
                .show(ui, |_| {});
        }
    }

    /// 每帧记录窗口几何（C# `OnWindowSizeChanged`）：只记非最大化、非全屏的
    /// 尺寸；最大化状态变化时立即写回 config（C# `PersistWindowSize`）。
    pub fn observe_window_geometry(&mut self, ctx: &egui::Context) {
        let (inner_size, maximized_raw, fullscreen, monitor) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.inner_rect.map(|r| r.size()),
                v.maximized,
                v.fullscreen,
                v.monitor_size,
            )
        });
        // C# `FitWindowToPrimaryScreen`：保存的尺寸可能来自更大的显示器，
        // 直接还原会让窗口落到屏幕外。首次拿到监视器尺寸时夹取一次
        // （无显示器工作区信息，只能按整块屏幕夹取）。
        if !self.window_fit_done
            && let (Some(size), Some(monitor)) = (inner_size, monitor)
        {
            self.window_fit_done = true;
            if let Some(fitted) = fit_window_to_monitor(size, monitor) {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(fitted));
            }
        }
        let maximized = maximized_raw.unwrap_or(false);
        if let Some(size) = inner_size
            && !maximized
            && !fullscreen.unwrap_or(false)
            && !self.fullscreen
            && size.x >= 500.0
            && size.y >= 320.0
        {
            self.last_window_size = Some((
                size.x.round().max(1.0) as u32,
                size.y.round().max(1.0) as u32,
            ));
        }
        // 只有后端明确报告最大化状态时才写回，避免首帧未知（None）时把
        // config 里的 maximized=true 误清掉。
        if let Some(maximized) = maximized_raw
            && maximized != self.last_window_maximized
        {
            self.last_window_maximized = maximized;
            self.persist_window_geometry();
        }
    }

    /// 把最近一次窗口尺寸/最大化状态写回 config（C# `PersistWindowSize`）。
    pub fn persist_window_geometry(&mut self) {
        if let Some((width, height)) = self.last_window_size {
            self.cfg.window.width = width;
            self.cfg.window.height = height;
        }
        self.cfg.window.maximized = self.last_window_maximized;
        self.save_config();
    }

    /// 侧栏分隔条按下：记下起点宽度。SFTP 页用 `_browserSidebarWidth`，
    /// 其余页用 `_sidebarWidth`（C# `SetSidebarWidthForTests` 同样按页分流）。
    fn splitter_drag_started(&mut self) {
        let width = if self.sidebar_tab == SidebarTab::SshBrowser {
            self.browser_sidebar_width
        } else {
            self.sidebar_width
        };
        self.splitter_drag = Some(width);
    }

    /// 侧栏分隔条拖动：宽度 = 起点宽 + 指针自按下以来的**累计**水平位移，
    /// 按当前页区间夹取。
    ///
    /// 必须用累计位移：egui 的 `Response::drag_delta()` 是逐帧增量，若每帧
    /// 都用「起点宽 + 本帧增量」，宽度会被反复拉回起点，拖动表现为几乎不动
    /// （用户反馈的「拖动困难」）。`PointerState::total_drag_delta()` 从按下
    /// 点算起，包含拖拽阈值之前的移动。
    fn splitter_dragged(&mut self, total_dx: f32) {
        let Some(start_w) = self.splitter_drag else {
            return;
        };
        let (min_w, max_w) = if self.sidebar_tab == SidebarTab::SshBrowser {
            // 区间由 `draw_sidebar` 按当前窗口宽度算出（C#
            // `BrowserSidebarWidth`：min(360/720, 窗口宽-260)）。
            self.sftp_width_range
        } else {
            (SIDEBAR_MIN_W, SIDEBAR_MAX_W)
        };
        let width = (start_w + total_dx).clamp(min_w, max_w);
        if self.sidebar_tab == SidebarTab::SshBrowser {
            self.browser_sidebar_width = width;
        } else {
            self.sidebar_width = width;
        }
    }

    /// 侧栏分隔条松开：会话页宽度落盘（C# `sessionSidebar.width`）；
    /// SFTP 栏宽度按 C# 只保留在内存，不写 config。
    fn splitter_drag_stopped(&mut self) {
        let Some(start) = self.splitter_drag.take() else {
            return;
        };
        if self.sidebar_tab != SidebarTab::SshBrowser && start != self.sidebar_width {
            self.cfg.session_sidebar.width = self.sidebar_width.round() as u32;
            self.save_config();
        }
    }

    /// 当前 config 对应的行尾仿真开关。
    pub fn line_ending_options(&self) -> comtool_conn::LineEndingOptions {
        comtool_conn::LineEndingOptions {
            implicit_cr_in_lf: self.cfg.terminal.implicit_cr_in_lf,
            implicit_lf_in_cr: self.cfg.terminal.implicit_lf_in_cr,
        }
    }

    /// 新 tab 继承当前 config 的行尾仿真开关。
    fn inherit_line_ending(&self, tab: &mut Tab) {
        tab.set_line_ending_options(self.line_ending_options());
    }

    /// 把 dialog 确认后的开关应用到全部已连接终端（C# 共享 `LineEndingOptions`）。
    pub fn apply_line_ending_settings(&mut self) {
        let options = self.line_ending_options();
        for tab in &mut self.tabs {
            tab.set_line_ending_options(options);
        }
    }

    /// 应用字体设置：重新加载主字体族并重算全部终端度量，随后写盘。
    /// 字号按 8–48 钳制；族名为空回落 Consolas（C# `ApplyTerminalFont`）。
    /// 重新加载会泄漏一份字体字节（进程内一次性，字体设置不常改）。
    pub fn apply_terminal_font(&mut self, family: &str, size: f64, ctx: &egui::Context) {
        let family = match family.trim() {
            "" => "Consolas",
            name => name,
        };
        let size = size.clamp(8.0, 48.0);
        match FontSet::load_system_family_size(family, size as f32) {
            Ok(fonts) => {
                self.fonts = fonts;
                // 字体族/字号换了，已缓存的掩码与位图都失效。
                if let Some(atlas) = &mut self.glyph_atlas {
                    atlas.reset();
                }
                // 新字体族的 face 需要注册进 epaint，终端按族名取字才命中。
                crate::fonts::install_ui_fonts(ctx, &self.fonts);
                self.cfg.terminal.font_family = family.to_string();
                self.cfg.terminal.font_size = size;
                self.save_config();
            }
            Err(e) => eprintln!("terminal font apply failed: {e}"),
        }
    }

    /// 处理终端 Shift+右键菜单的动作（C# `OpenTerminalContextMenu` 的已接通项）。
    /// 绘制所有已脱离的标签窗口（C# `ShowDetachedTab`：850×500，最小 500×320）。
    /// 每帧用 `show_viewport_immediate` 渲染；关闭窗口时回到标签条并选中。
    fn draw_detached_tabs(&mut self, ctx: &egui::Context) {
        let indices: Vec<usize> = (0..self.tabs.len())
            .filter(|&i| self.tabs[i].detached)
            .collect();
        for idx in indices {
            if idx >= self.tabs.len() || !self.tabs[idx].detached {
                continue;
            }
            let tab_id = self.tabs[idx].id;
            let title = self.tabs[idx].title.clone();
            let viewport_id = egui::ViewportId::from_hash_of(format!("comtool_detached_{tab_id}"));
            let builder = egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size([850.0, 500.0])
                .with_min_inner_size([500.0, 320.0])
                .with_resizable(true);
            let mut close_requested = false;
            ctx.show_viewport_immediate(viewport_id, builder, |ctx, _class| {
                if ctx.input(|i| i.viewport().close_requested()) {
                    close_requested = true;
                    return;
                }
                let style = ctx.style_of(ctx.theme());
                let frame = egui::Frame::central_panel(&style).inner_margin(egui::Margin::ZERO);
                let draw_ctx = ctx.clone();
                egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
                    self.draw_tab_terminal(&draw_ctx, ui, idx, false);
                });
            });
            if close_requested {
                self.reattach_detached(idx);
            }
        }
    }

    /// 绘制一个标签的终端区（主窗口与分离窗口共用）。`with_find` 为假时
    /// 不读写主窗口的查找状态，避免分离窗口抢走活动标签的查找索引。
    fn draw_tab_terminal(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        idx: usize,
        with_find: bool,
    ) {
        let input_enabled = !self.keyboard_captured();
        // Ctrl+滚轮字号缩放（C# TerminalFontSize 8–48、±1、全局、写 config）
        let mut term_zoom: Option<i32> = None;
        let can_record = self.macro_recording.is_some()
            || (self.macro_recording.is_none() && self.macro_execution.is_none());
        let menu_state = self
            .tabs
            .get(idx)
            .map(|t| crate::term_menu::State {
                has_selection: t.sel.is_some(),
                live: matches!(t.status, ConnStatus::Open),
                zmodem_active: t.zmodem.is_active(),
                macro_count: self.macros.len(),
                can_record,
                session_kind: t.kind,
                has_tab: true,
                recording_output: t.is_recording_output(),
                scheme: self.highlight_scheme,
                encoding: self.cfg.encoding.clone(),
                read_only: t.read_only,
            })
            .unwrap_or_else(|| crate::term_menu::State {
                has_selection: false,
                live: false,
                zmodem_active: false,
                macro_count: self.macros.len(),
                can_record,
                session_kind: None,
                has_tab: false,
                recording_output: false,
                scheme: self.highlight_scheme,
                encoding: self.cfg.encoding.clone(),
                read_only: false,
            });
        let mut menu_actions = Vec::new();
        let scroll = crate::term_view::ScrollStyle {
            track: self.theme.scroll_track,
            thumb: self.theme.scroll_thumb,
            arrow: self.theme.scroll_arrow,
        };
        // 图集跨标签页共用；首帧绘制时创建（`new` 没有 egui::Context）。
        let atlas = if self.lcd_enabled {
            Some(
                self.glyph_atlas
                    .get_or_insert_with(|| crate::glyph_atlas::GlyphAtlas::new(ctx)),
            )
        } else {
            None
        };
        if let Some(tab) = self.tabs.get_mut(idx) {
            let highlights = if with_find {
                if self.find.tab_id != Some(tab.id) {
                    self.find.tab_id = Some(tab.id);
                    if self.find.open {
                        self.find.refresh(&mut tab.term);
                    }
                }
                self.find.highlight_rows(&tab.term)
            } else {
                Vec::new()
            };
            let hl = crate::term_view::Highlights {
                rows: &highlights,
                hit: self.theme.search_hit,
                current: self.theme.search_current,
            };
            // 录制旁路：只有目标 tab 仍是活动 tab 时才采集输入。
            let recording = self
                .macro_recording
                .as_ref()
                .is_some_and(|r| r.target_tab_id == tab.id);
            let record = if recording {
                self.macro_recording.as_mut().map(|r| &mut r.recorder)
            } else {
                None
            };
            crate::term_view::draw_term(
                ctx,
                ui,
                tab,
                &self.fonts,
                input_enabled,
                &hl,
                record,
                &mut term_zoom,
                &menu_state,
                &mut menu_actions,
                atlas,
                scroll,
            );
        }
        for action in std::mem::take(&mut menu_actions) {
            self.apply_term_menu_action_at(ctx, idx, action);
        }
        if let Some(step) = term_zoom {
            self.zoom_terminal_font(step);
        }
    }

    pub fn apply_term_menu_action(
        &mut self,
        ctx: &egui::Context,
        action: crate::term_menu::Action,
    ) {
        self.apply_term_menu_action_at(ctx, self.active, action);
    }

    /// 按标签下标执行终端菜单动作（分离窗口用自己的标签下标）。
    pub fn apply_term_menu_action_at(
        &mut self,
        ctx: &egui::Context,
        idx: usize,
        action: crate::term_menu::Action,
    ) {
        use crate::term_menu::Action;
        match action {
            Action::Copy => {
                if let Some(tab) = self.tabs.get_mut(idx)
                    && let Some(text) = tab.selection_text()
                {
                    ctx.copy_text(text);
                }
            }
            Action::CopyRtf => self.copy_rtf(ctx, idx),
            Action::CopyAll => {
                if let Some(text) = self.tabs.get_mut(idx).map(|tab| tab.copy_all_text()) {
                    ctx.copy_text(text);
                }
            }
            Action::Paste => {
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            Action::Find => {
                // 查找条属于主窗口，且只查活动标签；分离窗口不打开主窗口的查找条。
                if idx == self.active {
                    self.find.open();
                }
            }
            Action::OpenFont => {
                self.term_font_dialog = Some(crate::term_dialogs::FontDialog::from_config(self));
            }
            Action::SetScheme(scheme) => self.set_highlight_scheme(scheme),
            Action::MacroPopup => self.macro_popup_toggle(),
            Action::ToggleRecording => {
                if self.macro_recording.is_some() {
                    if let Some(steps) = self.stop_recording() {
                        self.macro_name_dialog = Some(crate::macro_ui::MacroNameDialog {
                            value: crate::macro_ui::default_recorded_name(&steps),
                            purpose: crate::macro_ui::NamePurpose::SaveRecording(steps),
                        });
                    }
                } else {
                    self.start_recording_for(idx);
                }
            }
            Action::ToggleOutputRecording => self.toggle_output_recording(idx),
            Action::SaveTranscript => self.save_transcript(idx),
            Action::Print => self.print_terminal(ctx, idx),
            Action::EventLog => {
                self.event_log_dialog = Some(crate::term_dialogs::EventLogDialog::new());
            }
            Action::SpecialCommand(def) => self.dispatch_special_command(idx, def),
            Action::ZmodemReceive => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.send_text("sz\r");
                }
            }
            Action::ZmodemSend => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.send_text("rz\r");
                }
            }
            Action::OpenSettings => {
                self.term_settings_dialog =
                    Some(crate::term_dialogs::SettingsDialog::from_config(self));
            }
            Action::SetEncoding(name) => {
                self.cfg.encoding = name.to_string();
                self.save_config();
            }
            Action::ResetOutput => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.term.reset_output();
                    tab.sel = None;
                    tab.sel_anchor = None;
                }
            }
            Action::ClearScrollback => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.term.clear_scrollback_and_screen();
                    tab.sel = None;
                    tab.sel_anchor = None;
                }
            }
            Action::SetTitle => {
                let current = self.tabs.get(idx).map(|t| (t.id, t.title.clone()));
                if let Some((tab_id, value)) = current {
                    self.title_dialog = Some(crate::term_dialogs::TitleDialog::new(tab_id, value));
                }
            }
            Action::ToggleScrollbar => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.scrollbar_visible = !tab.scrollbar_visible;
                }
            }
            Action::ToggleFullscreen => self.toggle_fullscreen(ctx),
            Action::ToggleReadOnly => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.read_only = !tab.read_only;
                }
            }
        }
    }

    /// 派发特殊命令（C# `DispatchSpecialCommandAsync`）：按会话类型走 SSH 信号、
    /// 串口 Break 或控制字节。失败时写事件日志并弹出错误框。
    pub fn dispatch_special_command(&mut self, idx: usize, def: crate::tabs::SpecialCommand) {
        let (sent, session_id, kind) = match self.tabs.get(idx) {
            Some(tab) => (tab.send_special(&def), tab.session_id.clone(), tab.kind),
            None => (false, None, None),
        };
        crate::event_log::log(&format!(
            "[SpecialCmd] {} (tab={}, kind={}) -> {}",
            def.label,
            session_id.as_deref().unwrap_or(""),
            crate::tabs::session_kind_name(kind),
            if sent { "sent" } else { "unsupported/failed" }
        ));
        if !sent {
            self.error_dialog = Some(crate::term_dialogs::ErrorDialog::new(format!(
                "无法发送「{}」（当前会话类型不支持或连接已断开）",
                def.label
            )));
        }
    }

    /// 「录制终端输出到文件」（C# `ToggleTerminalOutputRecordingAsync`）：
    /// 未录制时选路径并开始，已录制时停止。同一时刻只录制一个终端，
    /// 在另一个终端开始录制会先停止前一个（C# `_recordingTerminal` 单实例）。
    pub fn toggle_output_recording(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else {
            return;
        };
        if tab.is_recording_output() {
            if let Some((path, bytes)) = self.tabs[idx].stop_output_record() {
                crate::event_log::log(&format!(
                    "停止录制终端输出：{}（{bytes} 字节）",
                    path.display()
                ));
            }
            return;
        }
        let suggested = format!(
            "{}-{}.log",
            crate::event_log::safe_file_name(&tab.title),
            crate::event_log::file_stamp()
        );
        // C# 在弹保存框之前就停掉上一个终端的录制；取消保存框则全部停止。
        self.stop_other_output_recordings(idx);
        let Some(path) = self.pick_save_path(&suggested, "log") else {
            return;
        };
        match self.tabs[idx].start_output_record(&path) {
            Ok(()) => crate::event_log::log(&format!("开始录制终端输出：{}", path.display())),
            Err(e) => {
                crate::event_log::log(&format!("录制终端输出失败：{}（{e}）", path.display()))
            }
        }
    }

    /// 停止除 `keep` 之外的所有输出录制（C# 同一时刻只录一个终端）。
    fn stop_other_output_recordings(&mut self, keep: usize) {
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if i == keep {
                continue;
            }
            if let Some((path, bytes)) = tab.stop_output_record() {
                crate::event_log::log(&format!(
                    "停止录制终端输出：{}（{bytes} 字节）",
                    path.display()
                ));
            }
        }
    }

    /// 「保存到文件」（C# `SaveTerminalOutputAsync`）：完整回滚缓冲写文本文件。
    pub fn save_transcript(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else {
            return;
        };
        let text = tab.transcript_for_save();
        if text.is_empty() {
            crate::event_log::log("保存终端输出：无内容");
            return;
        }
        let suggested = format!(
            "{}-{}.txt",
            crate::event_log::safe_file_name(&tab.title),
            crate::event_log::file_stamp()
        );
        let Some(path) = self.pick_save_path(&suggested, "txt") else {
            return;
        };
        match std::fs::write(&path, text.as_bytes()) {
            Ok(()) => crate::event_log::log(&format!(
                "已保存终端输出：{}（{} 字节）",
                path.display(),
                text.len()
            )),
            Err(e) => {
                crate::event_log::log(&format!("保存终端输出失败：{}（{e}）", path.display()))
            }
        }
    }

    /// 「复制带格式文本（RTF）」：选区 → RTF（逐格颜色）+ 纯文本写剪贴板。
    /// Windows 直写 `CF_RTF`/`CF_UNICODETEXT`；其他平台或写入失败时退回纯文本。
    fn copy_rtf(&self, ctx: &egui::Context, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else {
            return;
        };
        let font_px = self.cfg.terminal.font_size as f32;
        let Some(rtf) = tab.selection_rtf(font_px, &self.cfg.terminal.font_family) else {
            crate::event_log::log("复制 RTF：无选区可复制");
            return;
        };
        let plain = tab.selection_text().unwrap_or_default();
        #[cfg(windows)]
        {
            if crate::term_clipboard::set_rtf_and_text(&rtf, &plain) {
                crate::event_log::log(&format!("已复制带格式文本（RTF）：{} 字节", rtf.len()));
            } else {
                ctx.copy_text(plain);
                crate::event_log::log("复制 RTF 失败：系统剪贴板不可写，已复制纯文本");
            }
        }
        #[cfg(not(windows))]
        {
            let _ = &rtf;
            ctx.copy_text(plain);
            crate::event_log::log("复制 RTF 仅支持 Windows，已复制纯文本");
        }
    }

    /// 「打印」：选区优先，无选区取整屏转录（C# `PrintTerminalAsync`）。
    /// PowerShell + 系统打印对话框在后台线程执行，结果由 [`Self::poll_print`] 收取。
    fn print_terminal(&mut self, ctx: &egui::Context, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else {
            return;
        };
        let text = tab
            .selection_text()
            .unwrap_or_else(|| tab.transcript_for_save());
        if text.trim().is_empty() {
            crate::event_log::log("打印：无内容可打印");
            return;
        }
        if !crate::term_print::SUPPORTED {
            crate::event_log::log("打印仅支持 Windows 系统");
            return;
        }
        if self.print_rx.is_some() {
            crate::event_log::log("打印：已有打印任务等待系统对话框");
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::term_print::print_text(&text));
            ctx.request_repaint();
        });
        self.print_rx = Some(rx);
    }

    /// 收取后台打印结果（成功/失败均写事件日志）。
    fn poll_print(&mut self, ctx: &egui::Context) {
        let result = match self.print_rx.as_ref() {
            Some(rx) => rx.try_recv(),
            None => return,
        };
        match result {
            Ok((_, msg)) => {
                self.print_rx = None;
                crate::event_log::log(&msg);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.print_rx = None;
            }
        }
    }

    /// 选择保存路径：Windows 走原生保存框；其他平台（rfd 仅在 Windows 编译）
    /// 直接写入配置文件所在目录，名字沿用建议文件名。
    fn pick_save_path(&self, suggested: &str, extension: &str) -> Option<std::path::PathBuf> {
        #[cfg(windows)]
        {
            rfd::FileDialog::new()
                .set_file_name(suggested)
                .add_filter("文件", &[extension])
                .save_file()
        }
        #[cfg(not(windows))]
        {
            let _ = extension;
            let dir = self
                .cfg_path
                .parent()
                .map(std::path::Path::to_path_buf)
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            Some(dir.join(suggested))
        }
    }

    /// 「全屏终端」/ F11（C# `ToggleFullScreen`）：进入时隐藏标题栏，退出时恢复
    /// 进入前的最大化状态。
    pub fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        if self.fullscreen {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            if self.pre_fullscreen_maximized {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
            self.fullscreen = false;
        } else {
            self.pre_fullscreen_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            self.fullscreen = true;
        }
    }

    /// Ctrl+滚轮终端字号：±1px、钳制 [8, 48]（C# `AdjustTerminalFontSize`）。
    /// 全局 FontSet 立即生效（所有终端 tab 共用同一度量），回写 config 并立即保存。
    /// 返回 false 表示已到边界、字号未变。
    pub fn zoom_terminal_font(&mut self, step: i32) -> bool {
        let cur = self.fonts.size_px();
        let next = (cur + step as f32).clamp(8.0, 48.0);
        if (next - cur).abs() < 1e-6 {
            return false;
        }
        self.fonts.set_size(next);
        self.cfg.terminal.font_size = next as f64;
        self.save_config();
        true
    }

    /// 切换明暗主题：立即生效并写盘（C# `OnLightThemeClick` / `OnDarkThemeClick`）。
    pub fn set_skin(&mut self, skin: crate::theme::Skin) {
        self.cfg.skin = match skin {
            crate::theme::Skin::Dark => "dark",
            crate::theme::Skin::Light => "light",
        }
        .to_string();
        self.theme = crate::theme::Theme::for_skin(skin);
        self.save_config();
    }

    /// 切换语法高亮方案：全部终端立即重染并写盘（C# `SetSyntaxHighlightScheme`）。
    pub fn set_highlight_scheme(&mut self, scheme: HighlightScheme) {
        self.highlight_scheme = scheme;
        for tab in &mut self.tabs {
            tab.term.set_highlight_scheme(scheme);
        }
        self.cfg.terminal.syntax_highlight = scheme.key().to_string();
        self.save_config();
    }

    /// 新宏 id：毫秒时间戳 + 递增计数，拼成 32 位十六进制（C# `Guid.ToString("N")` 长度）。
    fn new_macro_id(&mut self) -> String {
        let ts = crate::macro_ui::now_ms();
        let id = format!("{:016x}{:016x}", ts, self.macro_id_counter);
        self.macro_id_counter = self.macro_id_counter.wrapping_add(1);
        id
    }

    /// 保存宏列表到 `cfg.macros` 并写盘；未知键经 `Macro.extra` 保留。
    pub fn save_macros(&mut self) {
        self.cfg.macros = self.macros.iter().map(Macro::to_config).collect();
        self.save_config();
    }

    /// 新增宏：名称 trim 后为空或步骤为空返回 `None`；热键仅在合法且不冲突时写入。
    pub fn add_macro(
        &mut self,
        name: &str,
        steps: Vec<MacroStep>,
        hotkey: Option<&str>,
    ) -> Option<usize> {
        let name = name.trim();
        if name.is_empty() || steps.is_empty() {
            return None;
        }
        let hotkey = match hotkey {
            Some(h) if !h.trim().eq_ignore_ascii_case("<none>") => {
                crate::macro_hotkey::Hotkey::parse(h)
                    .filter(|k| !k.is_reserved())
                    .filter(|_| !crate::macro_hotkey::is_taken(&self.macros, h, None))
                    .map(|k| k.to_string())
            }
            _ => None,
        };
        let m = Macro {
            id: self.new_macro_id(),
            name: name.into(),
            steps,
            hotkey,
            ..Default::default()
        };
        self.macros.push(m);
        self.save_macros();
        Some(self.macros.len() - 1)
    }

    /// 复制宏：名称加 ` (copy)`，清空热键，新 id；步骤原样复制。
    pub fn duplicate_macro(&mut self, index: usize) -> Option<usize> {
        let src = self.macros.get(index)?.clone();
        let m = Macro {
            id: self.new_macro_id(),
            name: format!("{} (copy)", src.name),
            hotkey: None,
            ..src
        };
        self.macros.insert(index + 1, m);
        self.save_macros();
        Some(index + 1)
    }

    /// 重命名：trim 后非空才写入并保存；返回是否生效。
    pub fn rename_macro(&mut self, index: usize, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let Some(m) = self.macros.get_mut(index) else {
            return false;
        };
        m.name = name.into();
        self.save_macros();
        true
    }

    /// 删除宏并保存；顺带修正选中索引。
    pub fn delete_macro(&mut self, index: usize) {
        if index >= self.macros.len() {
            return;
        }
        self.macros.remove(index);
        self.macro_selected = match self.macro_selected {
            Some(s) if s == index => None,
            Some(s) if s > index => Some(s - 1),
            other => other,
        };
        self.save_macros();
    }

    /// 分配/清空热键：`None`/`<none>` 清空；保留组合与已占用键一律拒绝。
    pub fn assign_hotkey(&mut self, index: usize, hotkey: Option<&str>) -> bool {
        let hotkey = match hotkey {
            None => None,
            Some(h) if h.trim().is_empty() || h.trim().eq_ignore_ascii_case("<none>") => None,
            Some(h) => {
                let k = crate::macro_hotkey::Hotkey::parse(h);
                match k {
                    Some(k)
                        if !k.is_reserved()
                            && !crate::macro_hotkey::is_taken(&self.macros, h, Some(index)) =>
                    {
                        Some(k.to_string())
                    }
                    _ => return false,
                }
            }
        };
        let Some(m) = self.macros.get_mut(index) else {
            return false;
        };
        m.hotkey = hotkey;
        self.save_macros();
        true
    }

    /// 打开宏编辑窗口（副本上操作，取消不改原宏）。
    pub fn request_edit(&mut self, index: usize) {
        if let Some(m) = self.macros.get(index) {
            self.macro_editor = Some(crate::macro_ui::MacroEditor::open(m));
        }
    }

    /// 编辑窗口「确定」：按稳定 id 找回目标宏，写回步骤与热键。
    /// 与 C# 的差异（report 记录）：C# 关窗后先写步骤再校验热键，冲突时改动只留内存；
    /// Rust 先校验热键，冲突时步骤与热键都不提交，保持界面与配置一致。
    pub fn apply_editor(&mut self) {
        let Some(ed) = self.macro_editor.take() else {
            return;
        };
        let Some(index) = self.macros.iter().position(|m| m.id == ed.macro_id) else {
            // 目标宏在对话框打开期间被删除：丢弃编辑副本，不写到别的宏上。
            return;
        };
        let current = self.macros.get(index).and_then(|m| m.hotkey.clone());
        if ed.hotkey != current && !self.assign_hotkey(index, ed.hotkey.as_deref()) {
            self.macro_editor = Some(ed);
            self.macro_info = Some(crate::macro_ui::MacroInfoDialog {
                title: "宏".into(),
                message: "快捷键不可用（保留组合或已被其他宏占用），未分配。".into(),
                kind: crate::macro_ui::InfoKind::Info,
            });
            return;
        }
        let Some(m) = self.macros.get_mut(index) else {
            return;
        };
        m.steps = ed.steps;
        self.save_macros();
    }

    /// 请求重命名（命名对话框），记录宏 id。
    pub fn request_rename(&mut self, index: usize) {
        if let Some(m) = self.macros.get(index) {
            self.macro_name_dialog = Some(crate::macro_ui::MacroNameDialog {
                value: m.name.clone(),
                purpose: crate::macro_ui::NamePurpose::Rename(m.id.clone()),
            });
        }
    }

    /// 请求删除（确认对话框），记录宏 id。
    pub fn request_delete(&mut self, index: usize) {
        if let Some(m) = self.macros.get(index) {
            self.macro_confirm = Some(crate::macro_ui::MacroConfirm {
                kind: crate::macro_ui::MacroConfirmKind::Delete(m.id.clone()),
            });
        }
    }

    /// 确认删除。
    pub fn confirm_delete(&mut self) {
        if let Some(c) = self.macro_confirm.take()
            && let crate::macro_ui::MacroConfirmKind::Delete(macro_id) = c.kind
            && let Some(index) = self.macros.iter().position(|m| m.id == macro_id)
        {
            self.delete_macro(index);
        }
    }

    /// 命名对话框确定：重命名或保存录制；空名保持对话框不关闭。
    pub fn apply_name(&mut self) {
        let Some(dialog) = self.macro_name_dialog.take() else {
            return;
        };
        let Some(name) = dialog.take_trimmed() else {
            self.macro_name_dialog = Some(dialog);
            return;
        };
        match dialog.purpose {
            crate::macro_ui::NamePurpose::Rename(macro_id) => {
                if let Some(index) = self.macros.iter().position(|m| m.id == macro_id) {
                    self.rename_macro(index, &name);
                }
            }
            crate::macro_ui::NamePurpose::SaveRecording(steps) => {
                self.add_macro(&name, steps, None);
            }
        }
    }

    /// 导入 `.mxtmacros` 文本：重名追加 ` (imported)` 直到唯一；返回（导入数，警告）。
    pub fn import_macros_text(&mut self, text: &str) -> (usize, Vec<String>) {
        let parsed = comtool_core::macros::parse_macros(text);
        let total = parsed.macros.len();
        for mut m in parsed.macros {
            while self.macros.iter().any(|x| x.name == m.name) {
                m.name = format!("{} (imported)", m.name);
            }
            m.id = self.new_macro_id();
            self.macros.push(m);
        }
        self.save_macros();
        (total, parsed.warnings)
    }

    /// 导入文件；读取失败或成功都经提示对话框反馈。
    pub fn import_macros_file(&mut self, path: &std::path::Path) {
        self.macro_path_dialog = None;
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let (n, warnings) = self.import_macros_text(&text);
                let mut message = format!("导入 {n} 个宏");
                if !warnings.is_empty() {
                    message.push_str(&format!("，警告 {} 条：\n", warnings.len()));
                    for w in warnings.iter().take(3) {
                        message.push_str(w);
                        message.push('\n');
                    }
                    if warnings.len() > 3 {
                        message.push('…');
                    }
                }
                self.macro_info = Some(crate::macro_ui::MacroInfoDialog {
                    title: "导入宏".into(),
                    message,
                    kind: crate::macro_ui::InfoKind::Info,
                });
            }
            Err(e) => {
                self.macro_info = Some(crate::macro_ui::MacroInfoDialog {
                    title: "导入宏".into(),
                    message: format!("读取宏文件失败：{e}"),
                    kind: crate::macro_ui::InfoKind::Info,
                });
            }
        }
    }

    /// 导出为 `.mxtmacros` 文本。
    pub fn export_macros_text(&self) -> String {
        comtool_core::macros::export_macros(&self.macros)
    }

    /// 写入导出文件并提示结果。
    pub fn export_macros_file(&mut self, path: &std::path::Path) {
        self.macro_path_dialog = None;
        let (title, message) = match std::fs::write(path, self.export_macros_text()) {
            Ok(()) => (
                "导出宏".to_string(),
                format!("宏已导出到 \"{}\"", path.display()),
            ),
            Err(e) => ("导出宏".to_string(), format!("导出宏失败：{e}")),
        };
        self.macro_info = Some(crate::macro_ui::MacroInfoDialog {
            title,
            message,
            kind: crate::macro_ui::InfoKind::Info,
        });
    }

    /// 导入入口：Windows 原生文件对话框；其他平台行内路径输入。
    pub fn start_import(&mut self) {
        #[cfg(windows)]
        {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Macros file", &["mxtmacros"])
                .pick_file()
            {
                self.import_macros_file(&path);
            }
        }
        #[cfg(not(windows))]
        {
            self.macro_path_dialog = Some(crate::macro_ui::MacroPathDialog {
                purpose: crate::macro_ui::PathPurpose::Import,
                value: String::new(),
            });
        }
    }

    /// 导出入口：先显示明文警告，确认后再选路径。
    pub fn start_export(&mut self) {
        self.macro_info = Some(crate::macro_ui::MacroInfoDialog {
            title: "导出宏".into(),
            message: crate::macro_ui::EXPORT_WARNING.into(),
            kind: crate::macro_ui::InfoKind::ExportWarning,
        });
    }

    /// 导出警告「是(Y)」：继续选路径。
    pub fn confirm_export_warning(&mut self) {
        if let Some(d) = self.macro_info.take()
            && d.kind == crate::macro_ui::InfoKind::ExportWarning
        {
            self.finish_export();
        }
    }

    /// 选择导出路径并写入。
    pub fn finish_export(&mut self) {
        #[cfg(windows)]
        {
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name("MobaXterm Macros.mxtmacros")
                .add_filter("Macros file", &["mxtmacros"])
                .save_file()
            {
                self.export_macros_file(&path);
            }
        }
        #[cfg(not(windows))]
        {
            self.macro_path_dialog = Some(crate::macro_ui::MacroPathDialog {
                purpose: crate::macro_ui::PathPurpose::Export,
                value: "MobaXterm Macros.mxtmacros".into(),
            });
        }
    }

    /// 是否正在录制宏。
    pub fn is_recording(&self) -> bool {
        self.macro_recording.is_some()
    }

    /// 录制目标 tab id（开始时固定，中途切 tab 不改变）。
    pub fn recording_target(&self) -> Option<u64> {
        self.macro_recording.as_ref().map(|r| r.target_tab_id)
    }

    /// 开始录制：需要活动 tab，且不在录制/回放中。
    pub fn start_recording(&mut self) -> bool {
        self.start_recording_for(self.active)
    }

    /// 为指定标签开始录制；分离窗口的终端菜单用它避免录到主窗口活动标签。
    pub fn start_recording_for(&mut self, idx: usize) -> bool {
        if self.macro_recording.is_some() || self.macro_execution.is_some() {
            return false;
        }
        let Some(tab) = self.tabs.get(idx) else {
            return false;
        };
        self.macro_recording = Some(crate::macro_ui::MacroRecording {
            target_tab_id: tab.id,
            recorder: MacroRecorder::default(),
        });
        true
    }

    /// 停止录制（逻辑毫秒时间）；无输入返回 `None`，调用方据此放弃保存。
    pub fn stop_recording_at(&mut self, now_ms: i64) -> Option<Vec<MacroStep>> {
        let mut rec = self.macro_recording.take()?;
        let steps = rec.recorder.finish(now_ms);
        (!steps.is_empty()).then_some(steps)
    }

    /// 停止录制并合成步骤（真实时间）。
    pub fn stop_recording(&mut self) -> Option<Vec<MacroStep>> {
        self.stop_recording_at(crate::macro_ui::now_ms())
    }

    /// 开始回放（真实时钟）。
    pub fn start_macro(&mut self, index: usize) -> bool {
        self.start_macro_at(index, crate::macro_ui::now_ms())
    }

    /// 开始回放（指定逻辑时钟）：目标 tab 固定为开始时的活动 tab（Review Focus 1/6）。
    pub fn start_macro_at(&mut self, index: usize, now_ms: i64) -> bool {
        // 宏对话框是模态的（C# `ShowDialog`），期间不响应背景侧栏/菜单的执行请求。
        if self.macro_modal_open() {
            return false;
        }
        if self.macro_recording.is_some() || self.macro_execution.is_some() {
            return false;
        }
        let Some(tab) = self.tabs.get(self.active) else {
            return false;
        };
        let Some(m) = self.macros.get(index) else {
            return false;
        };
        let run = MacroRun::new(m, now_ms);
        self.macro_execution = Some(crate::macro_ui::MacroExecution {
            target_tab_id: tab.id,
            run,
        });
        true
    }

    /// 每帧推进回放（真实时钟）。
    pub fn tick_macro(&mut self) {
        self.tick_macro_at(crate::macro_ui::now_ms());
    }

    /// 每帧推进回放：目标 tab 已关闭则取消；Completed/Cancelled 后清空。
    pub fn tick_macro_at(&mut self, now_ms: i64) {
        let Some(exec) = self.macro_execution.as_mut() else {
            return;
        };
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == exec.target_tab_id) else {
            self.macro_execution = None;
            return;
        };
        let mut sink = TabSink { tab };
        let state = exec.run.tick(now_ms, &mut sink);
        if state != MacroRunState::Running {
            self.macro_execution = None;
        }
    }

    /// 取消回放。
    pub fn cancel_macro(&mut self) {
        self.macro_execution = None;
    }

    /// 宏对话框是否占用键盘。C# 中这些对话框是独立窗口，键盘事件不会落到
    /// 终端；egui 中它们与终端同属一个 OS 窗口，需显式屏蔽终端输入。
    pub fn macro_modal_open(&self) -> bool {
        self.macro_editor.is_some()
            || self.macro_name_dialog.is_some()
            || self.macro_confirm.is_some()
            || self.macro_info.is_some()
            || self.macro_path_dialog.is_some()
    }

    /// 是否有 UI 占用键盘。终端输入与宏热键都以此为准：C# 的对话框是独立
    /// 窗口，键盘事件不会落到终端；egui 同属一个 OS 窗口，必须显式判断。
    /// 新增对话框时只改这一处，避免各调用点遗漏。
    pub fn keyboard_captured(&self) -> bool {
        self.dialog_open
            || self.find.open
            || self.about_open
            || self.term_font_dialog.is_some()
            || self.term_settings_dialog.is_some()
            || self.title_dialog.is_some()
            || self.event_log_dialog.is_some()
            || self.error_dialog.is_some()
            || self.ssh_prompt.is_some()
            || self.remove_confirm.is_some()
            || self.monitor.save_prompt.is_some()
            || self.zmodem_dialog.open
            || self.macro_modal_open()
    }

    /// 任一对话框/浮层占用键盘时，宏热键与 `Ctrl+Space` 不生效。
    fn macro_keys_blocked(&self) -> bool {
        self.keyboard_captured()
    }

    /// 每帧宏键盘处理：`Ctrl+Space` 弹层 → 弹层导航 → 热键触发 → 推进回放。
    fn handle_macro_keys(&mut self, ctx: &egui::Context) {
        if !self.macro_keys_blocked() {
            // Ctrl+Space：无输入焦点时切换弹层。
            let ctrl_space =
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Space));
            if ctrl_space && ctx.memory(|m| m.focused().is_none()) {
                self.macro_popup_toggle();
            }
            if self.macro_popup.is_some() {
                let up =
                    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
                let down =
                    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
                if up {
                    self.macro_popup_move(-1);
                }
                if down {
                    self.macro_popup_move(1);
                }
                let enter =
                    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                let escape =
                    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                if enter {
                    if let Some(i) = self.macro_popup_take() {
                        self.start_macro(i);
                    }
                } else if escape {
                    self.macro_popup = None;
                }
            } else if self.macro_recording.is_none() && self.macro_execution.is_none() {
                // 热键：取本帧第一个命中的按键事件，消费后再启动回放。
                let mut hit: Option<(usize, egui::Key, egui::Modifiers)> = None;
                ctx.input(|i| {
                    'outer: for ev in &i.events {
                        let egui::Event::Key {
                            key,
                            pressed: true,
                            modifiers,
                            ..
                        } = ev
                        else {
                            continue;
                        };
                        for idx in 0..self.macros.len() {
                            if let Some(h) = self.hotkey_for(idx)
                                && h.matches_egui(*key, modifiers)
                            {
                                hit = Some((idx, *key, *modifiers));
                                break 'outer;
                            }
                        }
                    }
                });
                if let Some((idx, key, modifiers)) = hit {
                    ctx.input_mut(|i| {
                        i.events.retain(|e| {
                            !matches!(
                                e,
                                egui::Event::Key {
                                    key: k,
                                    pressed: true,
                                    modifiers: m,
                                    ..
                                } if *k == key && *m == modifiers
                            )
                        });
                    });
                    self.start_macro(idx);
                }
            }
        }
        self.tick_macro();
    }

    /// 宏 id 对应热键（解析失败视为无）。
    pub fn hotkey_for(&self, index: usize) -> Option<crate::macro_hotkey::Hotkey> {
        self.macros
            .get(index)
            .and_then(|m| m.hotkey.as_deref())
            .and_then(crate::macro_hotkey::Hotkey::parse)
    }

    /// `Ctrl+Space` 弹层开关：已开则关；无宏/录制中/执行中不打开。
    pub fn macro_popup_toggle(&mut self) {
        if self.macro_popup.is_some() {
            self.macro_popup = None;
            return;
        }
        if self.macros.is_empty()
            || self.macro_recording.is_some()
            || self.macro_execution.is_some()
        {
            return;
        }
        self.macro_popup = Some(crate::macro_ui::MacroPopup::default());
    }

    /// 弹层选中行上下移动（环绕）。
    pub fn macro_popup_move(&mut self, delta: i32) {
        let len = self.macros.len();
        let Some(popup) = self.macro_popup.as_mut() else {
            return;
        };
        if len == 0 {
            return;
        }
        let cur = popup.selected.min(len - 1) as i32;
        popup.selected = (cur + delta).rem_euclid(len as i32) as usize;
    }

    /// 弹层当前选中索引（宏少于一页时钳制）。
    pub fn macro_popup_selected(&self) -> Option<usize> {
        let popup = self.macro_popup.as_ref()?;
        (!self.macros.is_empty()).then(|| popup.selected.min(self.macros.len() - 1))
    }

    /// 关闭弹层并返回选中索引。
    pub fn macro_popup_take(&mut self) -> Option<usize> {
        let popup = self.macro_popup.take()?;
        (!self.macros.is_empty()).then(|| popup.selected.min(self.macros.len() - 1))
    }

    /// 写回某 SSH 会话的 `monitor` 开关并立即保存。
    pub fn set_session_monitor(&mut self, key: &str, enabled: bool) {
        if let Some(session) = self.cfg.ssh_sessions.iter_mut().find(|s| s.key == key) {
            session.monitor = enabled;
            self.save_config();
        }
    }

    /// 同步标签、SFTP 面板与配置中的远程监控开关。
    pub fn set_monitor_enabled(&mut self, tab_id: u64, enabled: bool) {
        let key = {
            let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
                return;
            };
            tab.monitor_enabled = enabled;
            if let Some(pane) = tab.sftp.as_mut() {
                pane.monitor_enabled = enabled;
            }
            tab.session_id.clone()
        };
        if self.monitor.suppressed_tab == Some(tab_id) {
            self.monitor.suppressed_tab = None;
        }
        if let Some(key) = key {
            self.set_session_monitor(&key, enabled);
        }
    }

    /// 打开网络扫描仪窗口（工具页入口）。
    pub fn open_network_scan_window(&mut self) {
        self.net_scan_open = true;
    }

    /// 打开端口扫描仪窗口（工具页入口）。
    pub fn open_port_scan_window(&mut self) {
        self.port_scan_open = true;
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
    #[allow(clippy::too_many_arguments)]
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
        let mut tab = Tab::new(
            id,
            &title,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            SCROLLBACK,
            self.highlight_scheme,
        );
        self.inherit_line_ending(&mut tab);
        tab.session_id = Some(comtool_core::normalize_port_name(&port));
        tab.kind = Some(SessionKind::Serial);
        tab.serial = Some(s.serial.clone());
        self.tabs.push(tab);
        match open_serial(&s.serial) {
            Ok(conn) => {
                let tab = &mut self.tabs[idx];
                tab.conn = Some(conn);
                tab.sync_status();
            }
            Err(e) => {
                let msg = e.to_string();
                let tab = &mut self.tabs[idx];
                tab.status = ConnStatus::Closed(msg.clone());
                tab.set_notice(format!("连接失败：{msg}"), NoticeKind::Error, None);
            }
        }
        self.active = idx;
    }

    /// 标签右键「Reconnect now」：按串口参数快照重新打开（C# `ReconnectSerialNow`）。
    /// 已连接的标签不重连；失败记录在状态里，沿用标签原有内容。
    pub fn reconnect_serial(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        if tab.serial.is_none() || matches!(tab.status, ConnStatus::Open) {
            return;
        }
        if let Some(mut old) = tab.conn.take() {
            old.close();
        }
        let state = tab
            .serial_reconnect
            .get_or_insert_with(SerialReconnect::new);
        state.retry_now();
        let title = tab.title.clone();
        tab.set_notice(
            format!("正在重连 {title}…"),
            NoticeKind::Progress,
            None,
        );
        self.begin_serial_open(idx);
    }

    /// 在后台线程打开串口（驱动卡住时不冻结 UI）；结果由
    /// [`Self::poll_serial_reconnects`] 收取。
    fn begin_serial_open(&mut self, idx: usize) {
        // 释放上一次的句柄：读线程报错后写线程可能仍持有端口，不关掉会让
        // 重新打开报「端口被占用」。
        if let Some(mut old) = self.tabs.get_mut(idx).and_then(|tab| tab.conn.take()) {
            old.close();
        }
        let Some(params) = self.tabs.get(idx).and_then(|t| t.serial.clone()) else {
            return;
        };
        let Some(state) = self.tabs.get_mut(idx).and_then(|t| t.serial_reconnect.as_mut()) else {
            return;
        };
        if state.pending.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("serial-reconnect".into())
            .spawn(move || {
                let result = open_serial(&params).map_err(|e| e.to_string());
                let _ = tx.send(result);
            });
        match spawned {
            Ok(_) => state.pending = Some(rx),
            Err(e) => {
                eprintln!("serial reconnect thread failed: {e}");
                state.mark_failed(std::time::Instant::now());
            }
        }
    }

    /// 每帧轮询串口自动重连：收后台结果、按退避排下一次，端口不在时不空转。
    fn poll_serial_reconnects(&mut self, ctx: &egui::Context) {
        let now = std::time::Instant::now();
        for idx in 0..self.tabs.len() {
            if self.tabs[idx].serial_reconnect.is_none() {
                continue;
            }
            let mut outcome: Option<Result<Box<dyn Conn>, String>> = None;
            if let Some(state) = self.tabs[idx].serial_reconnect.as_mut()
                && let Some(rx) = state.pending.as_ref()
            {
                match rx.try_recv() {
                    Ok(r) => outcome = Some(r),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        outcome = Some(Err("串口重连线程异常退出".into()));
                    }
                }
            }
            if let Some(result) = outcome {
                match result {
                    Ok(conn) => {
                        let title = self.tabs[idx].title.clone();
                        let (cols, rows) = self.tabs[idx].term.size();
                        conn.resize(cols, rows);
                        let tab = &mut self.tabs[idx];
                        if let Some(mut old) = tab.conn.take() {
                            old.close();
                        }
                        tab.conn = Some(conn);
                        // 新连接视为一次状态变化，让 sync_status 记录「已连接」。
                        tab.ever_open = true;
                        tab.status = ConnStatus::Connecting;
                        // 重连流程结束：置 None，否则 due=None 会让每帧都再开一次。
                        tab.serial_reconnect = None;
                        tab.sync_status();
                        tab.set_notice(
                            format!("已连接 {title}"),
                            NoticeKind::Info,
                            Some(std::time::Duration::from_secs(3)),
                        );
                        crate::event_log::log(&format!("串口 {title} 已重新连接"));
                    }
                    Err(e) => {
                        let tab = &mut self.tabs[idx];
                        if let Some(state) = tab.serial_reconnect.as_mut() {
                            state.mark_failed(now);
                        }
                        let attempts = tab
                            .serial_reconnect
                            .as_ref()
                            .map(|s| s.attempts)
                            .unwrap_or(0);
                        let delay = serial_retry_delay(attempts).as_secs();
                        tab.set_notice(
                            format!(
                                "正在重连 {}（第 {attempts} 次，{delay} 秒后重试）…",
                                tab.title
                            ),
                            NoticeKind::Warning,
                            None,
                        );
                        crate::event_log::log(&format!(
                            "串口 {} 重连失败（第 {attempts} 次）：{e}",
                            tab.title
                        ));
                    }
                }
            }

            let due = self.tabs[idx]
                .serial_reconnect
                .as_ref()
                .is_some_and(|state| state.is_due(now));
            if !due || matches!(self.tabs[idx].status, ConnStatus::Open) {
                continue;
            }
            let Some(port) = self.tabs[idx].serial.as_ref().map(|p| p.port.clone()) else {
                continue;
            };
            let present = self.ports.iter().any(|(name, _)| {
                comtool_core::normalize_port_name(name)
                    == comtool_core::normalize_port_name(&port)
            });
            if !serial_retry_allowed(self.ports_scan_succeeded, present) {
                let tab = &mut self.tabs[idx];
                tab.set_notice(
                    format!("连接已断开：{}（等待端口恢复）", tab.title),
                    NoticeKind::Warning,
                    None,
                );
                // 端口不在时下一次扫描（2 s 周期）再看，避免 due 已过每帧空转。
                if let Some(state) = tab.serial_reconnect.as_mut() {
                    state.defer(now, std::time::Duration::from_secs(2));
                }
                continue;
            }
            self.begin_serial_open(idx);
        }

        // 在途尝试每 100ms 收一次结果；退避中则在到期时唤醒。
        let mut wake: Option<std::time::Duration> = None;
        for tab in &self.tabs {
            let Some(state) = tab.serial_reconnect.as_ref() else {
                continue;
            };
            let delay = if state.pending.is_some() {
                Some(std::time::Duration::from_millis(100))
            } else {
                state
                    .due
                    .map(|due| due.saturating_duration_since(now))
            };
            if let Some(delay) = delay {
                wake = Some(wake.map_or(delay, |cur| cur.min(delay)));
            }
        }
        if let Some(delay) = wake {
            ctx.request_repaint_after(delay);
        }
    }

    /// 停止屏 R：用本次连接的会话副本重新连接（SSH / Telnet）。
    pub fn restart_stopped(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        if !tab.stop_screen || tab.restart_pending {
            return;
        }
        let Some(reopen) = tab.reopen.clone() else {
            tab.set_notice("重连失败：没有可用的会话参数", NoticeKind::Error, None);
            return;
        };
        if let Some(mut old) = tab.conn.take() {
            old.close();
        }
        let result: Result<Box<dyn Conn>, String> = match &reopen {
            ReopenSession::Ssh(s) => open_ssh(s).map_err(|e| e.to_string()),
            ReopenSession::Telnet(s) => telnet_conn(s),
        };
        match result {
            Ok(conn) => {
                let (cols, rows) = tab.term.size();
                conn.resize(cols, rows);
                tab.conn = Some(conn);
                tab.restart_pending = true;
                tab.set_notice("正在重新连接…", NoticeKind::Progress, None);
                crate::event_log::log(&format!("[{}] 正在重新连接…", tab.title));
            }
            Err(e) => {
                let text = format!("重连失败：{e}");
                tab.set_notice(text.clone(), NoticeKind::Error, None);
                crate::event_log::log(&format!("[{}] {text}", tab.title));
            }
        }
    }

    /// 消费停止屏按键：Enter 关标签、R 重连、S 保存终端输出。
    ///
    /// 主窗口与脱离窗口的终端都可能置请求；按索引倒序处理，关闭标签不会
    /// 影响尚未处理的较小索引。
    fn handle_stop_actions(&mut self) {
        let mut actions: Vec<(usize, StopAction)> = self
            .tabs
            .iter_mut()
            .enumerate()
            .filter_map(|(idx, tab)| tab.stop_action.take().map(|action| (idx, action)))
            .collect();
        actions.sort_by_key(|(idx, _)| std::cmp::Reverse(*idx));
        for (idx, action) in actions {
            match action {
                StopAction::Close => self.close_tab(idx),
                StopAction::Restart => self.restart_stopped(idx),
                StopAction::Save => self.save_transcript(idx),
            }
        }
    }

    /// 标签双击脱离：只对已连接的标签生效（C# `OnTabDoubleTapped` 的 `IsAlive`）。
    /// 标签保留在 `tabs` 中并标记 `detached`，独立视口每帧渲染；关闭窗口时回到标签条。
    pub fn detach_tab(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        if tab.detached || !matches!(tab.status, ConnStatus::Open) {
            return;
        }
        tab.detached = true;
        if self.active == idx {
            self.active = (0..self.tabs.len())
                .find(|&i| i != idx && !self.tabs[i].detached)
                .unwrap_or(0);
        }
    }

    /// 标签当前视觉偏移：拖动中的标签取跟手偏移，其余取滑回动画的缓动值。
    fn tab_slide_offset(&self, id: u64, now: f64) -> f32 {
        let Some(slide) = self.tab_slides.get(&id) else {
            return 0.0;
        };
        let p = ((now - slide.start) / TAB_SLIDE_SECS) as f32;
        if !p.is_finite() || p >= 1.0 {
            0.0
        } else {
            slide.from_x * (1.0 - tab_slide_eased(p.max(0.0)))
        }
    }

    /// 标签拖动换位（C# r67 `MoveTab` + r67.1 换位动画）。
    ///
    /// 用「布局槽位 + 当前动画偏移」得到视觉中线，指针越过某中线即插入其前；
    /// 换位后其余标签从旧视觉位置滑向新槽位（120ms ease-out），被拖标签直接
    /// 跟随指针。拖动中改序只改数据，本帧仍按旧槽位绘制，下一帧从新槽位续接。
    fn reorder_dragged_tab(
        &mut self,
        ctx: &egui::Context,
        rects: &[(u64, egui::Rect)],
        now: f64,
    ) {
        let Some(drag_id) = self.tab_drag else {
            return;
        };
        if !ctx.input(|i| i.pointer.primary_down()) {
            // 松手：被拖标签从当前跟手偏移滑回槽位（C# EndTabDrag）。
            if self.tab_drag_offset.abs() > 0.5 {
                self.tab_slides.insert(
                    drag_id,
                    TabSlide {
                        from_x: self.tab_drag_offset,
                        start: now,
                    },
                );
            }
            self.tab_drag = None;
            self.tab_drag_offset = 0.0;
            ctx.request_repaint();
            return;
        }
        let Some(pos) = ctx.pointer_latest_pos() else {
            return;
        };

        let old_visual: std::collections::HashMap<u64, f32> = rects
            .iter()
            .map(|(id, rect)| {
                let offset = if *id == drag_id {
                    self.tab_drag_offset
                } else {
                    self.tab_slide_offset(*id, now)
                };
                (*id, rect.center().x + offset)
            })
            .collect();
        let mut centers: Vec<f32> = rects
            .iter()
            .filter(|(id, _)| *id != drag_id)
            .map(|(id, rect)| rect.center().x + self.tab_slide_offset(*id, now))
            .collect();
        centers.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let insert_at = tab_insert_index(pos.x, &centers);

        let visible: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| !tab.detached)
            .map(|tab| tab.id)
            .collect();
        let Some(from_vis) = visible.iter().position(|id| *id == drag_id) else {
            self.tab_drag = None;
            return;
        };
        if insert_at == from_vis {
            return;
        }
        let mut new_visible = visible.clone();
        new_visible.remove(from_vis);
        let to = insert_at.min(new_visible.len());
        new_visible.insert(to, drag_id);
        if new_visible == visible {
            return;
        }

        let active_id = self.tabs.get(self.active).map(|tab| tab.id);
        let layout: Vec<(u64, bool)> = self
            .tabs
            .iter()
            .map(|tab| (tab.id, tab.detached))
            .collect();
        let old_tabs = std::mem::take(&mut self.tabs);
        let mut by_id: std::collections::HashMap<u64, Tab> =
            old_tabs.into_iter().map(|tab| (tab.id, tab)).collect();
        let mut new_tabs = Vec::with_capacity(by_id.len());
        let mut vis_iter = new_visible.into_iter();
        for (id, detached) in layout {
            if detached {
                if let Some(tab) = by_id.remove(&id) {
                    new_tabs.push(tab);
                }
            } else if let Some(id) = vis_iter.next()
                && let Some(tab) = by_id.remove(&id)
            {
                new_tabs.push(tab);
            }
        }
        self.tabs = new_tabs;
        if let Some(id) = active_id
            && let Some(idx) = self.tabs.iter().position(|tab| tab.id == id)
        {
            self.active = idx;
        }

        // 新槽位按新顺序重新排；旧视觉位置与新槽位之差作为滑动起点。
        let widths: std::collections::HashMap<u64, f32> = rects
            .iter()
            .map(|(id, rect)| (*id, rect.width()))
            .collect();
        let start_x = rects.first().map(|(_, rect)| rect.left()).unwrap_or(0.0);
        let mut x = start_x;
        for tab in self.tabs.iter().filter(|tab| !tab.detached) {
            let Some(w) = widths.get(&tab.id).copied() else {
                continue;
            };
            let new_center = x + w * 0.5;
            if tab.id == drag_id {
                self.tab_drag_offset = pos.x - new_center;
            } else {
                let old_x = old_visual.get(&tab.id).copied().unwrap_or(new_center);
                let from_x = old_x - new_center;
                if from_x.abs() > 0.5 {
                    self.tab_slides.insert(
                        tab.id,
                        TabSlide {
                            from_x,
                            start: now,
                        },
                    );
                } else {
                    self.tab_slides.remove(&tab.id);
                }
            }
            x += w + TAB_RIGHT_MARGIN;
        }
        ctx.request_repaint();
    }

    /// 关闭独立标签窗口：连接仍在线时回到标签条并选中（C# `InsertDetachedTab`），
    /// 已断开的标签随窗口关闭而移除（C# `DisposeDetachedTab`）。
    fn reattach_detached(&mut self, idx: usize) {
        if idx >= self.tabs.len() || !self.tabs[idx].detached {
            return;
        }
        if matches!(self.tabs[idx].status, ConnStatus::Open) {
            self.tabs[idx].detached = false;
            self.active = idx;
        } else {
            self.tabs[idx].detached = false;
            self.close_tab(idx);
        }
    }

    /// 侧栏轨道图标点击（C# `OnRailTabRequested`）：已展开且就在该页 → 折叠；
    /// 否则切到该页并展开。轨道本身始终显示。
    pub fn rail_click(&mut self, tab: SidebarTab) {
        if self.sidebar_visible && self.sidebar_tab == tab {
            self.set_sidebar_visible(false);
            return;
        }
        self.sidebar_tab = tab;
        if !self.sidebar_visible {
            self.set_sidebar_visible(true);
        }
    }

    /// SSH 浏览器轨道图标点击（C# `OnSshBrowserRequested`）：浏览器已展开 → 折叠；
    /// 否则选中当前（或最近一个）已连接的 SSH tab 并展开浏览器页。
    pub fn ssh_browser_click(&mut self) {
        if self.sidebar_visible && self.sidebar_tab == SidebarTab::SshBrowser {
            self.set_sidebar_visible(false);
            return;
        }
        let current_ok = self
            .tabs
            .get(self.active)
            .is_some_and(|t| crate::sftp_ui::sftp_rail_visible(Some(t)));
        let target = if current_ok {
            Some(self.active)
        } else {
            (0..self.tabs.len()).find(|&i| crate::sftp_ui::sftp_rail_visible(self.tabs.get(i)))
        };
        let Some(idx) = target else {
            return;
        };
        self.active = idx;
        self.sidebar_tab = SidebarTab::SshBrowser;
        if !self.sidebar_visible {
            self.set_sidebar_visible(true);
        }
    }

    /// 展开/折叠侧栏内容面板，并持久化 `sessionSidebar.visible`（C# `SetSidebarVisible`）。
    pub fn set_sidebar_visible(&mut self, visible: bool) {
        if self.sidebar_visible == visible {
            return;
        }
        self.sidebar_visible = visible;
        self.cfg.session_sidebar.visible = visible;
        self.save_config();
    }

    /// 按 SSH 会话连接：用户名为空时先弹登录框补录用户名；无私钥且无可用已存
    /// 密码（未存/解密失败）时弹密码重输框（T8/T35）。
    pub fn open_ssh_session(&mut self, s: &SshSession) {
        let has_key = !s.ssh_key.trim().is_empty();
        let has_passwd = resolve_session_password(s)
            .map(|p| !p.trim().is_empty())
            .unwrap_or(false);
        if s.user.trim().is_empty() || (!has_key && !has_passwd) {
            self.ssh_prompt = Some(crate::ssh_password::SshPasswordPrompt::new(s));
            return;
        }
        self.do_open_ssh_conn(s);
    }

    /// 用密码框输入的密码连接：连接成功后写入进程内密码缓存；勾选「记住密码」
    /// 时把密码写入配置（C# `RememberSshPassword`）。
    pub fn open_ssh_session_with_password(
        &mut self,
        s: &SshSession,
        password: &str,
        remember: bool,
    ) {
        self.open_ssh_conn_inner(s, Some((password, remember)));
    }

    /// SSH 登录框提交：用户名为空时先补录用户名并写回，随后发起连接。
    /// 密码允许为空；空密码不写盘，由 SSH 传输层尝试 `none` 认证。
    pub fn submit_ssh_login(&mut self, mut prompt: crate::ssh_password::SshPasswordPrompt) {
        let password = prompt.password.plain().to_string();
        let remember = prompt.remember;
        if prompt.needs_username {
            let user = prompt.username.trim().to_string();
            if user.is_empty() {
                self.ssh_prompt = Some(prompt);
                return;
            }
            if let Some(dialog) = prompt.pending_dialog.take() {
                // SSH 设置窗「连接」时用户名为空：补录后按原表单保存会话。
                let port = dialog.ssh_port.trim().parse::<u16>().unwrap_or(22);
                match self.add_ssh_session(
                    &dialog.host,
                    port,
                    &user,
                    &dialog.alias,
                    &dialog.keyfile,
                    remember,
                    &password,
                ) {
                    Some(session) => {
                        self.open_ssh_session_with_password(&session, &password, remember);
                    }
                    None => {
                        // 保存失败（理论上 host/user 已校验）：回到设置窗显示错误。
                        let mut dialog = dialog;
                        dialog.error = Some("Could not save the SSH session.".into());
                        self.dialog = dialog;
                        self.dialog_open = true;
                    }
                }
                return;
            }
            // 已存在的空用户名会话：补录后更新 key 与配置。
            let old_key = prompt.session.key.clone();
            let host = prompt.session.host.clone();
            let port = prompt.session.port;
            let new_key = comtool_core::ssh_key(&user, &host, port);
            prompt.session.user = user.clone();
            prompt.session.key = new_key.clone();
            if old_key != new_key {
                self.rewrite_ssh_session_key(&old_key, &new_key, &user);
            }
        }
        self.open_ssh_session_with_password(&prompt.session, &password, remember);
    }

    /// 空用户名会话补录用户名后，把 key/user 写回配置并同步已开 tab 与密码缓存。
    /// 若新 key 已存在，删除空用户名的占位项，沿用已有会话。
    fn rewrite_ssh_session_key(&mut self, old_key: &str, new_key: &str, user: &str) {
        let Some(pos) = self.cfg.ssh_sessions.iter().position(|s| s.key == old_key) else {
            return;
        };
        if self
            .cfg
            .ssh_sessions
            .iter()
            .any(|s| s.key == new_key && s.key != old_key)
        {
            self.cfg.ssh_sessions.remove(pos);
        } else {
            let s = &mut self.cfg.ssh_sessions[pos];
            s.key = new_key.to_string();
            s.user = user.to_string();
        }
        for tab in &mut self.tabs {
            if tab.session_id.as_deref() == Some(old_key) {
                tab.session_id = Some(new_key.to_string());
            }
        }
        if self.pw_cache.remove(old_key) {
            self.pw_cache.insert(new_key.to_string());
        }
        self.save_config();
    }

    /// 建 tab 并发起 SSH 连接（失败记录在 tab 状态）。标题 = 显示名（alias 或 host，C# 对齐）。
    pub fn do_open_ssh_conn(&mut self, s: &SshSession) {
        self.open_ssh_conn_inner(s, None);
    }

    fn open_ssh_conn_inner(&mut self, s: &SshSession, typed: Option<(&str, bool)>) {
        let title = comtool_core::ssh_display_name(s);
        let id = self.next_id;
        self.next_id += 1;
        let idx = self.tabs.len();
        let mut tab = Tab::new(
            id,
            &title,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            SCROLLBACK,
            self.highlight_scheme,
        );
        self.inherit_line_ending(&mut tab);
        tab.session_id = Some(s.key.clone());
        tab.kind = Some(SessionKind::Ssh);
        // 远程监控开关随会话配置恢复（M4-WP1）。
        tab.monitor_enabled = s.monitor;
        tab.ssh_browser_auto_opened = false;
        // SFTP 面板随 tab 建立（M2-WP5）；连接在面板首次显示时发起。
        tab.sftp = Some(crate::sftp_pane::SftpPane::new(s.clone()));
        self.tabs.push(tab);
        // 连接用会话副本：把本次输入（可能为空）写入内存中的 `passwd_enc`，
        // 不改配置。空密码会清空副本中的已存密码，由 SSH 传输层走 `none` 认证。
        let mut conn_session = s.clone();
        if let Some((password, _)) = typed {
            let _ = store_session_password(&mut conn_session, password);
        }
        // R 重连用本次实际连接的内存副本：手输但未勾「记住密码」的密码只在这里。
        self.tabs[idx].reopen = Some(ReopenSession::Ssh(conn_session.clone()));
        let has_passwd = resolve_session_password(&conn_session)
            .map(|p| !p.trim().is_empty())
            .unwrap_or(false);
        match open_ssh(&conn_session) {
            Ok(conn) => {
                let tab = &mut self.tabs[idx];
                tab.conn = Some(conn);
                tab.sync_status();
                // C# 连接成功后把非空密码放进进程内 `PasswordCache`，供删除确认框
                // 提示「密码会一并删除」；空密码不进缓存（C# `Set("")` 视为移除）。
                if has_passwd {
                    self.pw_cache.insert(s.key.clone());
                }
                // C# 只在连接成功后按「记住密码」写盘，避免把错误密码存进配置；
                // 空密码不写盘（C# `RememberSshPassword` 要求密码非空）。
                if let Some((password, true)) = typed
                    && !password.trim().is_empty()
                    && let Some(saved) = self
                        .cfg
                        .ssh_sessions
                        .iter_mut()
                        .find(|cfg_s| cfg_s.key == s.key)
                {
                    let _ = store_session_password(saved, password);
                    self.save_config();
                }
            }
            Err(e) => {
                let msg = e.to_string();
                let tab = &mut self.tabs[idx];
                tab.status = ConnStatus::Closed(msg.clone());
                tab.set_notice(format!("连接失败：{msg}"), NoticeKind::Error, None);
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
        let mut tab = Tab::new(
            id,
            &title,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            SCROLLBACK,
            self.highlight_scheme,
        );
        self.inherit_line_ending(&mut tab);
        tab.session_id = Some(s.key.clone());
        tab.kind = Some(SessionKind::Telnet);
        // R 重连用的会话副本（含本次手输、未落盘的密码）。
        tab.reopen = Some(ReopenSession::Telnet(s.clone()));
        self.tabs.push(tab);
        let has_passwd = !password.trim().is_empty();
        match telnet_conn(s) {
            Ok(conn) => {
                let tab = &mut self.tabs[idx];
                tab.conn = Some(conn);
                tab.sync_status();
                if has_passwd {
                    self.pw_cache.insert(s.key.clone());
                }
            }
            Err(e) => {
                let msg = e.to_string();
                let tab = &mut self.tabs[idx];
                tab.status = ConnStatus::Closed(msg.clone());
                tab.set_notice(format!("连接失败：{msg}"), NoticeKind::Error, None);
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
        let mut tab = Tab::new(
            id,
            &title,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            SCROLLBACK,
            self.highlight_scheme,
        );
        self.inherit_line_ending(&mut tab);
        tab.session_id = Some(s.key.clone());
        tab.kind = Some(SessionKind::Tcp);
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
        let mut tab = Tab::new(
            id,
            "terminal",
            DEFAULT_COLS,
            DEFAULT_ROWS,
            SCROLLBACK,
            self.highlight_scheme,
        );
        self.inherit_line_ending(&mut tab);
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
        let tab_id = self.tabs[idx].id;
        // 录制目标 tab 关闭：与 C# 一致，停止录制并进入命名保存流程。
        if self
            .macro_recording
            .as_ref()
            .is_some_and(|r| r.target_tab_id == tab_id)
            && let Some(steps) = self.stop_recording()
        {
            self.macro_name_dialog = Some(crate::macro_ui::MacroNameDialog {
                value: crate::macro_ui::default_recorded_name(&steps),
                purpose: crate::macro_ui::NamePurpose::SaveRecording(steps),
            });
        }
        // 回放目标 tab 关闭即取消（Review Focus 6）。
        if self
            .macro_execution
            .as_ref()
            .is_some_and(|e| e.target_tab_id == tab_id)
        {
            self.cancel_macro();
        }
        // 录制输出随 tab 关闭停止（C# 关闭 tab 时 StopTerminalOutputRecording）。
        if let Some((path, bytes)) = self.tabs[idx].stop_output_record() {
            crate::event_log::log(&format!(
                "停止录制终端输出：{}（{bytes} 字节）",
                path.display()
            ));
        }
        // 先写取消序列，再关连接（顺序与 C# 一致）。
        if let Some(tab) = self.tabs.get_mut(idx) {
            tab.cancel_zmodem();
        }
        if let Some(mut conn) = self.tabs[idx].conn.take() {
            conn.close();
        }
        // SFTP 面板随 tab 释放：句柄 drop 触发 worker 的 Shutdown。
        self.sftp_windows.close_tab(tab_id);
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
                if t.detached {
                    return None;
                }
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

    /// 确认移除当前 `remove_confirm` 里的会话（C# `OnSessionRemoveRequested`）。
    pub fn confirm_remove(&mut self) {
        if let Some(rc) = self.remove_confirm.take() {
            self.remove_session(rc.kind, &rc.id);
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
        // C# 确认后无论配置里是否还有该会话都会清密码缓存。
        self.pw_cache.remove(id);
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
                    self.dialog.baud_text = s.serial.baudrate.to_string();
                    self.dialog.bytesize = s.serial.bytesize;
                    self.dialog.parity = s.serial.parity.clone();
                    self.dialog.stopbits = s.serial.stopbits.clone();
                    self.dialog.flowcontrol = s.serial.flowcontrol.clone();
                    self.dialog.rts = s.serial.rts;
                    self.dialog.dtr = s.serial.dtr;
                    self.dialog_title = Some(if s.name.trim().is_empty() {
                        s.port.clone()
                    } else {
                        s.name.clone()
                    });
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
                    self.dialog_title = Some(if s.alias.trim().is_empty() {
                        s.key.clone()
                    } else {
                        s.alias.clone()
                    });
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
                    self.dialog_title = Some(if s.alias.trim().is_empty() {
                        s.key.clone()
                    } else {
                        s.alias.clone()
                    });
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
                    self.dialog_title = Some(s.key.clone());
                    self.dialog_open = true;
                }
            }
        }
    }

    /// 2s 周期串口扫描（C# `RefreshPorts`）：后台线程枚举，成功后更新端口表
    /// 并把 `ports_scan_succeeded` 置真；失败保留旧表与会话，避免拔插误删。
    fn poll_port_scan(&mut self, ctx: &egui::Context) {
        const INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);
        if let Some(rx) = self.port_scan_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(ports)) => {
                    // 端口从枚举结果中消失且标签仍显示 Open：按断线处理
                    // （C# `ApplyPortScan` 的 `missing` + `MarkSerialDisconnected`）。
                    // 只在「上一次有、这一次没有」时处理，避免枚举抖动误杀。
                    let previous: Vec<String> = self
                        .ports
                        .iter()
                        .map(|(name, _)| comtool_core::normalize_port_name(name))
                        .collect();
                    let current: Vec<String> = ports
                        .iter()
                        .map(|(name, _)| comtool_core::normalize_port_name(name))
                        .collect();
                    self.ports = ports;
                    self.ports_scan_succeeded = true;
                    self.port_scan_rx = None;
                    for tab in self.tabs.iter_mut() {
                        let Some(params) = tab.serial.as_ref() else {
                            continue;
                        };
                        let key = comtool_core::normalize_port_name(&params.port);
                        if previous.contains(&key)
                            && !current.contains(&key)
                            && matches!(tab.status, ConnStatus::Open)
                        {
                            // 驱动仍占着句柄时先释放，读线程退出后状态才可靠。
                            if let Some(conn) = tab.conn.as_mut() {
                                conn.close();
                            }
                            tab.sync_status();
                            crate::event_log::log(&format!("[{}] 串口已从系统中移除", tab.title));
                        }
                    }
                }
                Ok(Err(_)) => {
                    self.port_scan_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(INTERVAL);
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.port_scan_rx = None;
                }
            }
        }
        if self.last_port_scan.elapsed() >= INTERVAL {
            self.last_port_scan = std::time::Instant::now();
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ctx.clone();
            let previous = self.ports.clone();
            std::thread::spawn(move || {
                let result = try_list_serial_ports();
                let wake = port_scan_needs_repaint(&previous, &result);
                let _ = tx.send(result);
                // 端口表没变时由 2s 定时器在下一帧收取结果即可；每轮都唤醒
                // 会让空闲界面持续整窗重绘（软件渲染下每秒数帧 CPU）。
                if wake {
                    ctx.request_repaint();
                }
            });
            self.port_scan_rx = Some(rx);
        }
        ctx.request_repaint_after(INTERVAL);
    }

    /// 对话框端口选项：(显示文本, 实际端口名)。检测到的端口在前，
    /// 已存会话中未检测到的端口在后。
    fn port_options(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for (name, desc) in &self.ports {
            out.push((port_display_text(name, desc), name.clone()));
        }
        for s in &self.cfg.serial_sessions {
            if s.serial.port.is_empty() {
                continue;
            }
            if !out.iter().any(|(_, p)| p == &s.serial.port) {
                out.push((port_display_text(&s.serial.port, ""), s.serial.port.clone()));
            }
        }
        out
    }

    /// 对话框「连接」按钮的处理（T8：先保存会话到 config，再连接；M2-WP1：完整参数落盘）。
    pub fn do_connect(&mut self) {
        let d = std::mem::take(&mut self.dialog);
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
                let port = d.ssh_port.trim().parse::<u16>().unwrap_or(22);
                if d.host.trim().is_empty() {
                    Err("Host must not be empty.".into())
                } else if d.user.trim().is_empty() {
                    // T35：用户名为空时不报错，转登录框补录用户名（密码一并补录）。
                    let session = SshSession {
                        key: comtool_core::ssh_key("", &d.host, port),
                        host: d.host.trim().to_string(),
                        port,
                        user: String::new(),
                        alias: d.alias.clone(),
                        ssh_key: d.keyfile.clone(),
                        passwd_enc: String::new(),
                        monitor: false,
                        updated: 0,
                        extra: Default::default(),
                    };
                    let mut prompt = crate::ssh_password::SshPasswordPrompt::new(&session);
                    if !d.password.trim().is_empty() {
                        prompt.password =
                            crate::ssh_password::PasswordBuffer::from_plain(&d.password);
                    }
                    prompt.remember = d.remember_password;
                    prompt.pending_dialog = Some(d.clone());
                    self.ssh_prompt = Some(prompt);
                    Ok(())
                } else {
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

    /// 把「数据到达 → 立即重绘」回调分发给当前所有连接的读线程。
    ///
    /// 回调只在首次注入（`Waker::set_once`），之后每帧只做一次指针克隆；
    /// 重连产生的新连接在下一帧自动接上。
    fn wire_data_wake(&mut self, ctx: &egui::Context) {
        let wake = match self.data_wake.clone() {
            Some(wake) => wake,
            None => {
                let ctx = ctx.clone();
                let wake: comtool_conn::WakeFn = std::sync::Arc::new(move || ctx.request_repaint());
                self.data_wake = Some(wake.clone());
                wake
            }
        };
        for tab in &mut self.tabs {
            if let Some(waker) = tab.conn.as_ref().and_then(|conn| conn.waker()) {
                waker.set_once(wake.clone());
            }
        }
    }

    /// 每帧：pump 所有 tab 的 rx、同步状态、轮询 SFTP 面板。
    ///
    /// 摄取总量按 [`MAX_INGEST_PER_FRAME`] 在分页间共享，超出的数据留在连接通道，
    /// 由下一帧继续：单帧 `term.write` 不再随积压线性变长（8 MB 突发实测单帧
    /// 100 ms+，见 `docs/superpowers/plans/2026-12-08-comtool-term-responsiveness.md`）。
    ///
    /// 返回 `true` 表示本帧摄取预算已用尽、通道里仍有积压，调用方应立刻
    /// 排下一帧继续；否则本帧已全部入终端，等待读线程唤醒即可。
    pub fn pump_all(&mut self) -> bool {
        let mut budget = MAX_INGEST_PER_FRAME;
        let mut truncated = false;
        // 先结算上一帧 R 重连的结果：成功时在收新数据前清屏，否则会把新
        // shell 的首屏提示一并擦掉。
        for tab in self.tabs.iter_mut() {
            if tab.restart_pending {
                tab.poll_restart();
            }
        }
        for tab in self.tabs.iter_mut() {
            let (n, more) = tab.pump_rx_budget(budget);
            budget = budget.saturating_sub(n);
            truncated |= more;
            tab.sync_status();
            // SFTP 面板：非阻塞收连接/列表/操作/进度/冲突回复。
            if let Some(pane) = tab.sftp.as_mut() {
                pane.poll();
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
        self.poll_zmodem_picker();
        let finished: Vec<usize> = (0..self.tabs.len())
            .filter(|&idx| !self.tabs[idx].zmodem_results.is_empty())
            .collect();
        for idx in finished {
            self.handle_zmodem_results(idx);
        }
        self.handle_zmodem_auto_cancel();
        truncated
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
            let Some(tab_id) = self.tabs.get(idx).map(|tab| tab.id) else {
                return;
            };
            let (tx, rx) = std::sync::mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("zmodem-picker".into())
                .spawn(move || {
                    let files = rfd::FileDialog::new()
                        .set_title("Select files to send")
                        .pick_files();
                    let _ = tx.send(files);
                });
            match spawned {
                Ok(_) => self.zmodem_pickers.push(ZmodemPicker { tab_id, rx }),
                Err(e) => {
                    eprintln!("zmodem picker thread failed: {e}");
                    if let Some(tab) = self.tabs.get_mut(idx) {
                        tab.zmodem.cancel_send();
                    }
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

    /// 每帧轮询 Windows 文件对话框结果；返回是否有状态变化（需要重绘）。
    ///
    /// 多标签同时收到 ZRINIT 时各自有独立对话框；结果按标签 id 归还，标签
    /// 已关闭则丢弃。取消、关闭对话框或线程异常结束都按 C#
    /// `PromptZmodemSendAsync` 的取消路径处理。
    fn poll_zmodem_picker(&mut self) -> bool {
        if self.zmodem_pickers.is_empty() {
            return false;
        }
        let mut changed = false;
        let mut index = 0;
        while index < self.zmodem_pickers.len() {
            let (tab_id, result) = match self.zmodem_pickers[index].rx.try_recv() {
                Ok(files) => (self.zmodem_pickers[index].tab_id, Some(files)),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    index += 1;
                    continue;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    (self.zmodem_pickers[index].tab_id, None)
                }
            };
            self.zmodem_pickers.remove(index);
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
                match result {
                    Some(Some(files)) if !files.is_empty() => tab.zmodem.start_send(files),
                    _ => tab.zmodem.cancel_send(),
                }
            }
            changed = true;
        }
        changed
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
        let style = crate::dialog::Style::from_theme(&self.theme);
        let mut confirm = false;
        let mut cancel = false;
        let closed = crate::dialog::show(
            ctx,
            style,
            "zmodem_send_dialog",
            "Select files to send",
            egui::vec2(520.0, 300.0),
            egui::Margin::same(16),
            |ui, content| {
                ui.label("One file path per line:");
                let buttons_y = content.bottom() - 30.0;
                let edit_rect = egui::Rect::from_min_max(
                    egui::pos2(content.left(), content.top() + 26.0),
                    egui::pos2(content.right(), buttons_y - 8.0),
                );
                ui.add_sized(
                    [edit_rect.width(), edit_rect.height()],
                    egui::TextEdit::multiline(&mut self.zmodem_dialog.text)
                        .desired_width(f32::INFINITY),
                );
                let buttons = [
                    crate::dialog::Btn::text("zmodem_ok", "OK"),
                    crate::dialog::Btn::text("zmodem_cancel", "Cancel"),
                ];
                if let Some(i) = crate::dialog::row(
                    ui,
                    content,
                    buttons_y,
                    &buttons,
                    8.0,
                    crate::dialog::RowAlign::Right,
                    &style,
                ) {
                    if i == 0 {
                        confirm = true;
                    } else {
                        cancel = true;
                    }
                }
                false
            },
        );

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
        } else if cancel || closed {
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

    // ── SFTP 面板与附属窗口（M2-WP5）─────────────────────────────────────

    fn tab_pane(&self, tab_id: u64) -> Option<&SftpPane> {
        self.tabs.iter().find(|t| t.id == tab_id)?.sftp.as_ref()
    }

    fn tab_pane_mut(&mut self, tab_id: u64) -> Option<&mut SftpPane> {
        self.tabs.iter_mut().find(|t| t.id == tab_id)?.sftp.as_mut()
    }

    fn set_pane_status(&mut self, tab_id: u64, text: String) {
        if let Some(p) = self.tab_pane_mut(tab_id) {
            p.set_status(text);
        }
    }

    #[cfg(not(windows))]
    fn set_pane_prompt(&mut self, tab_id: u64, mode: PromptMode, title: &str) {
        if let Some(p) = self.tab_pane_mut(tab_id) {
            p.prompt = Some(Prompt {
                mode,
                title: title.to_string(),
                ok_label: "确定".into(),
                cancel_label: "取消".into(),
                text: String::new(),
            });
        }
    }

    /// 打开远端条目（双击/右键「打开」，对齐 C# OpenEntryAsync）。
    pub fn open_sftp_entry(&mut self, tab_id: u64, entry: Entry, mode: OpenMode) {
        if entry.is_dir || entry.is_symlink {
            if let Some(p) = self.tab_pane_mut(tab_id) {
                p.enter(&entry.path);
            }
            return;
        }
        match mode {
            OpenMode::Auto => {
                let max = match classify(&entry.name) {
                    FileKind::Image => Some(sftp_windows::MAX_IMAGE_BYTES),
                    FileKind::Text => Some(sftp_windows::MAX_TEXT_BYTES),
                    FileKind::Other => None,
                };
                match max {
                    Some(limit) if entry.size <= limit => self.pane_read(tab_id, &entry, limit),
                    Some(_) => {
                        self.set_pane_status(
                            tab_id,
                            format!("Too large for the built-in viewer: {}", entry.name),
                        );
                        self.sftp_cache_open(tab_id, entry, None);
                    }
                    None => self.sftp_cache_open(tab_id, entry, None),
                }
            }
            OpenMode::TextEditor => {
                self.sftp_cache_open(tab_id, entry, Some(sftp_windows::text_editor_program()))
            }
            OpenMode::With(program) => self.sftp_cache_open(tab_id, entry, Some(program)),
            OpenMode::SystemDefault => self.sftp_cache_open(tab_id, entry, None),
        }
    }

    fn pane_read(&mut self, tab_id: u64, entry: &Entry, max: u64) {
        if let Some(p) = self.tab_pane_mut(tab_id) {
            p.read_file_async(entry, max, ReadTarget::Viewer, None);
        }
    }

    /// 缓存到本地后交系统程序打开（C# DownloadToCacheAsync + launcher）。
    fn sftp_cache_open(&mut self, tab_id: u64, entry: Entry, program: Option<String>) {
        let home = self
            .tab_pane(tab_id)
            .map(|p| p.home.clone())
            .unwrap_or_default();
        let cache = cache_path(
            &comtool_core::config::config_dir().join("remote-cache"),
            &home,
            &entry.path,
        );
        if let Some(p) = self.tab_pane_mut(tab_id) {
            p.read_file_async(&entry, u64::MAX, ReadTarget::Cache(cache, program), None);
        }
    }

    /// 取回查看器/缓存读取结果（每帧 drain，返回本帧是否有活动）。
    fn drain_sftp_reads(&mut self) -> bool {
        let mut done: Vec<(u64, Vec<CompletedRead>)> = Vec::new();
        for tab in self.tabs.iter_mut() {
            let Some(pane) = tab.sftp.as_mut() else {
                continue;
            };
            if pane.completed_reads.is_empty() {
                continue;
            }
            done.push((tab.id, std::mem::take(&mut pane.completed_reads)));
        }
        let had = !done.is_empty();
        for (tab_id, reads) in done {
            for read in reads {
                if read.err.is_some() {
                    continue; // 状态行已由面板写好
                }
                match &read.target {
                    ReadTarget::Viewer => {
                        if matches!(classify(&read.name), FileKind::Image) {
                            self.sftp_windows.open_image(tab_id, read.name, read.bytes);
                        } else {
                            self.sftp_windows.open_text(tab_id, read.name, read.bytes);
                        }
                    }
                    ReadTarget::Cache(cache, program) => {
                        if let Some(parent) = cache.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if let Err(e) = std::fs::write(cache, &read.bytes) {
                            self.set_pane_status(tab_id, format!("Cache failed: {e}"));
                            continue;
                        }
                        self.set_pane_status(tab_id, format!("Cached: {}", read.name));
                        if sftp_windows::launch_local(cache, program.as_deref()).is_err() {
                            self.set_pane_status(
                                tab_id,
                                format!("Could not open: {}", cache.display()),
                            );
                        }
                    }
                }
            }
        }
        had
    }

    /// 面板渲染期收集的动作，绘制结束后统一执行。
    pub fn apply_sftp_act(&mut self, ctx: &egui::Context, tab_id: u64, act: SftpAct) {
        match act {
            SftpAct::UploadFiles(paths) => {
                let files = if paths.is_empty() {
                    self.sftp_pick_files(tab_id)
                } else {
                    paths
                };
                if files.is_empty() {
                    return;
                }
                let cur = self
                    .tab_pane(tab_id)
                    .map(|p| p.path_input.clone())
                    .unwrap_or_default();
                if cur.is_empty() {
                    return;
                }
                if let Some(p) = self.tab_pane_mut(tab_id) {
                    p.start_transfer(Direction::Upload, files, cur);
                }
            }
            SftpAct::DownloadTo(dir) => {
                let dir = if dir.is_empty() {
                    self.sftp_pick_folder(tab_id)
                } else {
                    dir
                };
                if dir.is_empty() {
                    return;
                }
                let Some(entry) = self
                    .tab_pane(tab_id)
                    .and_then(|p| p.selected_entry())
                    .cloned()
                else {
                    return;
                };
                if let Some(p) = self.tab_pane_mut(tab_id) {
                    p.start_transfer(Direction::Download, vec![entry.path], dir);
                }
            }
            SftpAct::Open(entry, mode) => {
                if let OpenMode::With(program) = &mode
                    && program.is_empty()
                {
                    // 「打开方式...」：先选程序。Windows 原生对话框，其余行内输入。
                    self.sftp_open_with = Some(entry.clone());
                    #[cfg(windows)]
                    {
                        if let Some(p) = rfd::FileDialog::new()
                            .set_title("选择用于打开文件的程序")
                            .pick_file()
                        {
                            self.sftp_open_with = None;
                            let prog = p.to_string_lossy().into_owned();
                            self.open_sftp_entry(tab_id, entry, OpenMode::With(prog));
                        }
                    }
                    #[cfg(not(windows))]
                    {
                        self.set_pane_prompt(
                            tab_id,
                            PromptMode::OpenWith,
                            "选择用于打开文件的程序",
                        );
                    }
                } else {
                    self.open_sftp_entry(tab_id, entry, mode);
                }
            }
            SftpAct::OpenWithProgram(program) => {
                let Some(entry) = self.sftp_open_with.take() else {
                    return;
                };
                let program = program.trim().to_string();
                if program.is_empty() {
                    return;
                }
                self.sftp_cache_open(tab_id, entry, Some(program));
            }
            SftpAct::CopyPath(path) => {
                self.set_pane_status(tab_id, format!("Path copied: {path}"));
                ctx.copy_text(path);
            }
            SftpAct::SendPath(path) => {
                let mut sent = false;
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let Some(conn) = t.conn.as_ref()
                {
                    conn.tx(path.as_bytes());
                    sent = true;
                }
                // 无活动终端时静默（C# PathToTerminal 未接线同语义）。
                if sent {
                    self.set_pane_status(tab_id, format!("Path sent to terminal: {path}"));
                }
            }
            SftpAct::NewFolder(name) => {
                if let Some(p) = self.tab_pane_mut(tab_id) {
                    p.new_folder(&name);
                }
            }
            SftpAct::NewFile(name) => {
                if let Some(p) = self.tab_pane_mut(tab_id) {
                    p.new_file(&name);
                }
            }
            SftpAct::Rename(name) => {
                if let Some(p) = self.tab_pane_mut(tab_id) {
                    p.rename_selected(&name);
                }
            }
            SftpAct::Props(entry) => self.sftp_windows.open_props(tab_id, entry),
            SftpAct::Perm(entry) => self.sftp_windows.open_perm(tab_id, entry),
            SftpAct::Delete(entry) => self.sftp_windows.open_delete(tab_id, entry),
            SftpAct::SetMonitor(enabled) => self.set_monitor_enabled(tab_id, enabled),
        }
    }

    /// 上传来源选择：Windows 原生多选对话框；其他平台行内输入（允许目录）。
    fn sftp_pick_files(&mut self, tab_id: u64) -> Vec<String> {
        #[cfg(windows)]
        {
            let _ = tab_id; // Windows 原生对话框不依赖 tab。
            rfd::FileDialog::new()
                .set_title("上传到当前文件夹")
                .pick_files()
                .map(|v| {
                    v.into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default()
        }
        #[cfg(not(windows))]
        {
            self.set_pane_prompt(
                tab_id,
                PromptMode::UploadPath,
                "上传到当前文件夹（每行一个路径，可用目录）",
            );
            Vec::new()
        }
    }

    /// 下载目标目录选择：Windows 原生对话框；其他平台行内输入。
    fn sftp_pick_folder(&mut self, tab_id: u64) -> String {
        #[cfg(windows)]
        {
            let _ = tab_id; // Windows 原生对话框不依赖 tab。
            rfd::FileDialog::new()
                .set_title("选择下载到本地目录")
                .pick_folder()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
        #[cfg(not(windows))]
        {
            self.set_pane_prompt(
                tab_id,
                PromptMode::DownloadPath,
                "下载到本地目录（输入完整路径）",
            );
            String::new()
        }
    }

    /// 解析 SFTP 验收钩子（截图脚本用；生产环境不设，行为不变）。
    fn parse_sftp_demo() -> Option<SftpDemo> {
        let mut demo = SftpDemo {
            path: None,
            action: None,
            select: None,
            conflict: None,
        };
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_PATH")
            && !v.trim().is_empty()
        {
            demo.path = Some(comtool_sftp::normalize(v.trim()));
        }
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_UPLOAD")
            && !v.trim().is_empty()
        {
            demo.action = Some(SftpDemoAction::Upload(
                v.split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect(),
            ));
        }
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_DOWNLOAD")
            && let Some((r, l)) = v.split_once('|')
        {
            demo.action = Some(SftpDemoAction::Download {
                remote: r.trim().to_string(),
                local: l.trim().to_string(),
            });
        }
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_VIEW")
            && !v.trim().is_empty()
        {
            demo.action = Some(SftpDemoAction::View(v.trim().to_string()));
        }
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_PROPS")
            && !v.trim().is_empty()
        {
            demo.action = Some(SftpDemoAction::Props(v.trim().to_string()));
        }
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_DELETE")
            && !v.trim().is_empty()
        {
            demo.action = Some(SftpDemoAction::Delete(v.trim().to_string()));
        }
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_CHMOD")
            && let Some((p, o)) = v.split_once('|')
        {
            demo.action = Some(SftpDemoAction::Perm(
                p.trim().to_string(),
                o.trim().to_string(),
            ));
        }
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_SELECT")
            && !v.trim().is_empty()
        {
            demo.select = Some(comtool_sftp::normalize(v.trim()));
        }
        if let Ok(v) = std::env::var("COMTOOL_RS_SFTP_CONFLICT") {
            demo.conflict = match v.trim() {
                "Overwrite" => Some(ConflictAction::Overwrite),
                "Skip" => Some(ConflictAction::Skip),
                "Rename" => Some(ConflictAction::Rename),
                "Cancel" => Some(ConflictAction::Cancel),
                _ => None,
            };
        }
        (demo.path.is_some()
            || demo.action.is_some()
            || demo.select.is_some()
            || demo.conflict.is_some())
        .then_some(demo)
    }

    /// 驱动验收钩子：导航 → 等列表就绪 → 执行动作（每项一次）。
    fn pump_sftp_demo(&mut self) {
        if self.sftp_demo.is_none() {
            return;
        }
        // 全部消费完就摘掉钩子，不再逐帧检查（截图脚本据标记文件判断可以截屏）。
        if let Some(d) = self.sftp_demo.as_ref()
            && d.path.is_none()
            && d.action.is_none()
            && d.select.is_none()
            && d.conflict.is_none()
        {
            self.sftp_demo = None;
            if let Ok(mark) = std::env::var("COMTOOL_RS_DEMO_SFTP_MARK") {
                let _ = std::fs::write(mark, b"READY\n");
            }
            return;
        }
        let Some(tab_id) = self.tabs.get(self.active).map(|t| t.id) else {
            return;
        };
        // 冲突自动应答（截图：冲突面板出现后按设定处理）。
        // 放在就绪门槛前：冲突只会在传输中出现，而门槛要求 !transferring。
        if let Some(answer) = self.sftp_demo.as_ref().and_then(|d| d.conflict)
            && self
                .tab_pane(tab_id)
                .is_some_and(|p| p.conflict_ctx.is_some())
        {
            if let Some(p) = self.tab_pane_mut(tab_id) {
                p.answer_conflict(answer);
            }
            self.sftp_demo.as_mut().unwrap().conflict = None;
        }
        let ready = self
            .tab_pane(tab_id)
            .map(|p| p.is_ready() && !p.transferring && !p.path_input.is_empty())
            .unwrap_or(false);
        if !ready {
            return;
        }
        if self.sftp_demo.as_ref().unwrap().path.is_some() {
            let want = self.sftp_demo.as_ref().unwrap().path.clone().unwrap();
            let cur = self
                .tab_pane(tab_id)
                .map(|p| p.path_input.clone())
                .unwrap_or_default();
            if cur != want {
                if let Some(p) = self.tab_pane_mut(tab_id) {
                    p.navigate(&want);
                }
                return;
            }
            self.sftp_demo.as_mut().unwrap().path = None;
        }
        // 选中条目（截图：列表显示选中行）
        if let Some(want) = self.sftp_demo.as_ref().and_then(|d| d.select.clone()) {
            let found = self
                .tab_pane(tab_id)
                .and_then(|p| p.entries.iter().find(|e| e.path == want))
                .is_some();
            if found {
                if let Some(p) = self.tab_pane_mut(tab_id) {
                    p.set_selected(Some(want));
                }
                self.sftp_demo.as_mut().unwrap().select = None;
            }
            return;
        }
        let Some(action) = self.sftp_demo.as_ref().and_then(|d| d.action.clone()) else {
            return;
        };
        match &action {
            SftpDemoAction::Upload(paths) => {
                let paths = paths.clone();
                let cur = self
                    .tab_pane(tab_id)
                    .map(|p| p.path_input.clone())
                    .unwrap_or_default();
                if let Some(p) = self.tab_pane_mut(tab_id) {
                    p.start_transfer(Direction::Upload, paths, cur);
                }
                self.sftp_demo.as_mut().unwrap().action = None;
            }
            SftpDemoAction::Download { remote, local } => {
                let (remote, local) = (remote.clone(), local.clone());
                if let Some(p) = self.tab_pane_mut(tab_id) {
                    p.start_transfer(Direction::Download, vec![remote], local);
                }
                self.sftp_demo.as_mut().unwrap().action = None;
            }
            SftpDemoAction::View(_)
            | SftpDemoAction::Props(_)
            | SftpDemoAction::Perm(_, _)
            | SftpDemoAction::Delete(_) => {
                let target = match &action {
                    SftpDemoAction::View(p)
                    | SftpDemoAction::Props(p)
                    | SftpDemoAction::Delete(p) => p.clone(),
                    SftpDemoAction::Perm(p, _) => p.clone(),
                    _ => unreachable!(),
                };
                let entry = self
                    .tab_pane(tab_id)
                    .and_then(|p| p.entries.iter().find(|e| e.path == target))
                    .cloned();
                let Some(entry) = entry else { return }; // 等列表加载
                match action {
                    SftpDemoAction::View(_) => self.open_sftp_entry(tab_id, entry, OpenMode::Auto),
                    SftpDemoAction::Props(_) => self.sftp_windows.open_props(tab_id, entry),
                    SftpDemoAction::Perm(_, octal) => {
                        self.sftp_windows.open_perm(tab_id, entry);
                        if let Some(w) = self.sftp_windows.perm.as_mut()
                            && let Some(m) = Permission::from_octal_text(&octal)
                        {
                            w.permission = m;
                            w.rwx_text = m.to_rwx();
                            w.octal_text = m.to_octal_text();
                        }
                    }
                    SftpDemoAction::Delete(_) => self.sftp_windows.open_delete(tab_id, entry),
                    _ => unreachable!(),
                }
                self.sftp_demo.as_mut().unwrap().action = None;
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // 数据到达由读线程唤醒重绘：连接建立/重连后在本帧补齐回调。
        self.wire_data_wake(&ctx);
        // 窗口几何：每帧记录，最大化状态变化时写回（C# `PersistWindowSize`）。
        self.observe_window_geometry(&ctx);
        // F11：全屏终端切换（C# `OnWindowKeyDown` 无条件处理，先于终端输入消费）。
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F11)) {
            self.toggle_fullscreen(&ctx);
        }
        // 串口列表 2s 周期刷新（对齐 C# RefreshPorts；后台扫描，不阻塞 UI）。
        self.poll_port_scan(&ctx);
        self.poll_print(&ctx);
        // 主题：启动时按配置应用；切换后下一帧重设 Visuals。
        let skin = crate::theme::normalize_skin(&self.cfg.skin);
        if self.applied_skin != Some(skin) {
            crate::theme::apply(&ctx, &self.theme);
            self.applied_skin = Some(skin);
        }
        // 查找：Ctrl+Shift+F 打开（有标签时）。
        if !self.tabs.is_empty()
            && ui.input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::F))
        {
            self.find.open();
        }
        self.handle_macro_keys(&ctx);
        // 服务器日志入行与运行时限（窗口关闭时也要计时/停止）。
        self.servers.pump_logs();
        self.servers.tick(std::time::Instant::now());
        // 本帧摄取的字节已经画出来了；只有预算耗尽（通道里还有积压）才需要
        // 立刻排下一帧。数据到达本身由读线程唤醒（`Waker`），不再按 16 ms
        // 定时重绘——软件渲染环境里每帧代价以几十毫秒计，省下的帧直接变成
        // 输入响应余量。
        if self.pump_all() {
            ctx.request_repaint();
        }
        // 串口断线自动重连：收后台打开结果、按 2s/5s 退避排下一次。
        self.poll_serial_reconnects(&ctx);
        // 关键字前缀暂存：15 ms 后补发，避免等下一次输入或低频重绘。
        if self.tabs.iter().any(|tab| tab.zmodem.has_pending_keyword()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(comtool_zmodem::FLUSH_MS));
        }
        // 远程监控：消费事件、按活动标签启停轮询、同步 SFTP 开关。
        crate::monitor_ui::reconcile(self);
        // SFTP：SSH 断开后侧栏退回会话页；驱动验收钩子；取回查看器字节。
        let active_tab = self.tabs.get(self.active).filter(|t| !t.detached);
        let rail = crate::sftp_ui::sftp_rail_visible(active_tab);
        if rail && (self.sftp_demo_tab || self.sftp_demo.is_some()) {
            // 验收钩子期间固定显示 SSH 浏览器页：连接就绪前侧栏会被回退到会话页，
            // 钩子消费完就摘除，若只在钩子存续期切换会漏掉后到的就绪时点。
            self.sidebar_tab = SidebarTab::SshBrowser;
        } else if self.sidebar_tab == SidebarTab::SshBrowser && !rail {
            self.sidebar_tab = SidebarTab::Sessions;
        }
        self.pump_sftp_demo();
        if self.drain_sftp_reads() {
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
            // COMTOOL_RS_DEMO_OPEN=serial:<port>,telnet:<key>,tcp:<key>,local：
            // 首帧按顺序打开。`serial:` 接受已保存会话的端口名（不区分大小写）。
            if let Ok(value) = std::env::var("COMTOOL_RS_DEMO_OPEN") {
                for item in value.split(',') {
                    let item = item.trim();
                    if item == "local" {
                        self.open_local_terminal();
                    } else if let Some(port) = item.strip_prefix("serial:") {
                        if let Some(s) = self
                            .cfg
                            .serial_sessions
                            .iter()
                            .find(|s| {
                                comtool_core::normalize_port_name(&s.port)
                                    == comtool_core::normalize_port_name(port)
                                    || comtool_core::normalize_port_name(&s.serial.port)
                                        == comtool_core::normalize_port_name(port)
                            })
                            .cloned()
                        {
                            self.open_serial_session(&s);
                        }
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
                    } else if let Some(key) = item.strip_prefix("ssh:")
                        && let Some(s) =
                            self.cfg.ssh_sessions.iter().find(|s| s.key == key).cloned()
                    {
                        self.open_ssh_session(&s);
                    }
                }
            }
            // COMTOOL_RS_DEMO_REMOVE=<会话 id>：首帧打开对应移除确认窗（T7 截图用；
            // 无人点击 Remove，进程由脚本终止，不落盘）。
            // COMTOOL_RS_DEMO_TERM_FONT=1 / COMTOOL_RS_DEMO_TERM_SETTINGS=1：
            // 首帧打开终端字体设置 / 实时终端重配置对话框（截图验收用）。
            if std::env::var("COMTOOL_RS_DEMO_TERM_FONT").is_ok_and(|v| v.trim() == "1") {
                self.term_font_dialog = Some(crate::term_dialogs::FontDialog::from_config(self));
            }
            if std::env::var("COMTOOL_RS_DEMO_TERM_SETTINGS").is_ok_and(|v| v.trim() == "1") {
                self.term_settings_dialog =
                    Some(crate::term_dialogs::SettingsDialog::from_config(self));
            }
            // COMTOOL_RS_DEMO_SERVERS=1|tftp|ftp|http|…：首帧打开服务器窗口
            // （值为类型名时同时选中该行）；截图验收用。
            if let Ok(value) = std::env::var("COMTOOL_RS_DEMO_SERVERS")
                && !value.trim().is_empty()
            {
                self.servers_open = true;
                if let Some(kind) = parse_demo_server_kind(&value) {
                    self.servers_selected = Some(kind);
                }
            }
            // COMTOOL_RS_DEMO_NETSCAN=172.16.66.1-254 / COMTOOL_RS_DEMO_PORTSCAN=IP:1-1000：
            // 首帧打开扫描窗口并立即开始（截图验收用）。
            for key in ["COMTOOL_RS_DEMO_NETSCAN", "COMTOOL_RS_DEMO_PORTSCAN"] {
                if let Ok(value) = std::env::var(key)
                    && let Some(demo) = parse_net_demo(&value)
                {
                    self.net_demo.push(demo);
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
            // COMTOOL_RS_DEMO_SSH_PASSWORD=<会话 key 或 host>：首帧打开 SSH 密码框
            // （截图验收用；进程由脚本终止，不发起连接、不落盘）。
            if let Ok(target) = std::env::var("COMTOOL_RS_DEMO_SSH_PASSWORD") {
                let target = target.trim().to_string();
                if let Some(s) = self
                    .cfg
                    .ssh_sessions
                    .iter()
                    .find(|s| s.key == target || s.host == target)
                    .cloned()
                {
                    self.ssh_prompt = Some(crate::ssh_password::SshPasswordPrompt::new(&s));
                }
            }
            // COMTOOL_RS_DEMO_SSH_LOGIN=<host[:port]>：首帧打开「SSH login」形态
            // （用户名为空，Rust 扩展；截图验收用，不连接、不落盘）。
            if let Ok(target) = std::env::var("COMTOOL_RS_DEMO_SSH_LOGIN") {
                let target = target.trim().to_string();
                if !target.is_empty() {
                    let (host, port) = match target.rsplit_once(':') {
                        Some((host, port)) => (host.to_string(), port.parse::<u16>().unwrap_or(22)),
                        None => (target, 22),
                    };
                    let session = SshSession {
                        key: comtool_core::ssh_key("", &host, port),
                        host,
                        port,
                        user: String::new(),
                        alias: String::new(),
                        ssh_key: String::new(),
                        passwd_enc: String::new(),
                        monitor: false,
                        updated: 0,
                        extra: Default::default(),
                    };
                    self.ssh_prompt = Some(crate::ssh_password::SshPasswordPrompt::new(&session));
                }
            }
            if let Ok(id) = std::env::var("COMTOOL_RS_DEMO_REMOVE") {
                let sections = crate::sidebar::build_sections(
                    &self.cfg,
                    &self.ports,
                    self.ports_scan_succeeded,
                    &self.tab_states(),
                );
                for sec in &sections {
                    for row in &sec.rows {
                        if row.id == id {
                            // COMTOOL_RS_DEMO_REMOVE_NOTE=1：截图时伪造「本进程已持有
                            // 密码」，验证备注行排版（C# 备注依赖真实连接成功后写入缓存）。
                            if std::env::var("COMTOOL_RS_DEMO_REMOVE_NOTE")
                                .is_ok_and(|v| v.trim() == "1")
                            {
                                self.pw_cache.insert(row.id.clone());
                            }
                            self.remove_confirm = Some(crate::confirm::remove_prompt(
                                &self.cfg,
                                &self.pw_cache,
                                row.kind,
                                &row.id,
                            ));
                            break;
                        }
                    }
                }
            }
            // COMTOOL_RS_DEMO_SIDEBAR=tools|macros|sessions：首帧切换侧栏页
            // （截图验收用；SFTP 钩子优先）。
            if let Ok(value) = std::env::var("COMTOOL_RS_DEMO_SIDEBAR") {
                self.sidebar_tab = match value.trim().to_ascii_lowercase().as_str() {
                    "tools" => SidebarTab::Tools,
                    "macros" => SidebarTab::Macros,
                    _ => SidebarTab::Sessions,
                };
            }
            // COMTOOL_RS_DEMO_SFTP=1：切到 SSH 浏览器轨道页并解析 SFTP 验收动作。
            if std::env::var("COMTOOL_RS_DEMO_SFTP").is_ok() && self.sftp_demo.is_none() {
                self.sftp_demo = Self::parse_sftp_demo();
                self.sftp_demo_tab = true;
                let has_sftp_tab = self.tabs.get(self.active).is_some_and(|t| t.sftp.is_some());
                if !has_sftp_tab && let Some(s) = self.cfg.ssh_sessions.first().cloned() {
                    self.open_ssh_session(&s);
                }
                self.sidebar_tab = SidebarTab::SshBrowser;
            }
            // COMTOOL_RS_DEMO_ABOUT=1：首帧打开关于对话框（截图验收用）。
            if std::env::var("COMTOOL_RS_DEMO_ABOUT").is_ok() {
                self.about_open = true;
            }
            // COMTOOL_RS_DEMO_MACRO_EDIT=<索引>：首帧打开对应宏的编辑窗（截图验收用；
            // 配置需已有至少一个宏）。
            if let Some(idx) = std::env::var("COMTOOL_RS_DEMO_MACRO_EDIT")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                && idx < self.macros.len()
            {
                self.request_edit(idx);
                // COMTOOL_RS_DEMO_MACRO_STEP=1：同时打开首行步骤编辑（截图验收用）。
                if std::env::var("COMTOOL_RS_DEMO_MACRO_STEP").is_ok_and(|v| v.trim() == "1")
                    && let Some(ed) = self.macro_editor.as_mut()
                    && let Some(step) = ed.steps.first().cloned()
                {
                    ed.step_editor = Some(crate::macro_ui::StepEditor::new(Some(&step), 0));
                }
            }
            // COMTOOL_RS_DEMO_MACRO_POPUP=1：首帧打开 Ctrl+Space 宏弹层（截图验收用）。
            if std::env::var("COMTOOL_RS_DEMO_MACRO_POPUP").is_ok_and(|v| v.trim() == "1")
                && !self.macros.is_empty()
            {
                self.macro_popup = Some(crate::macro_ui::MacroPopup::default());
            }
            // 宏命名/删除/提示、事件日志、错误框、终端标题：截图验收钩子。
            if std::env::var("COMTOOL_RS_DEMO_MACRO_NAME").is_ok_and(|v| v.trim() == "1")
                && !self.macros.is_empty()
            {
                self.request_rename(0);
            }
            if std::env::var("COMTOOL_RS_DEMO_MACRO_DELETE").is_ok_and(|v| v.trim() == "1")
                && !self.macros.is_empty()
            {
                self.request_delete(0);
            }
            if let Ok(kind) = std::env::var("COMTOOL_RS_DEMO_MACRO_INFO") {
                let (title, message, kind) = if kind.trim() == "export" {
                    (
                        "导出宏",
                        "警告：宏将在不加密的情况下导出。如果宏包含机密信息，这可能是危险的。您确定要继续吗？",
                        crate::macro_ui::InfoKind::ExportWarning,
                    )
                } else {
                    (
                        "导入宏",
                        "导入 3 个宏，警告 1 条：第 2 行缺少名称，已跳过。",
                        crate::macro_ui::InfoKind::Info,
                    )
                };
                self.macro_info = Some(crate::macro_ui::MacroInfoDialog {
                    title: title.into(),
                    message: message.into(),
                    kind,
                });
            }
            if std::env::var("COMTOOL_RS_DEMO_EVENT_LOG").is_ok_and(|v| v.trim() == "1") {
                self.event_log_dialog = Some(crate::term_dialogs::EventLogDialog::new());
            }
            if std::env::var("COMTOOL_RS_DEMO_ERROR").is_ok_and(|v| v.trim() == "1") {
                self.error_dialog = Some(crate::term_dialogs::ErrorDialog::new(
                    "无法打开串口 COM3：Access is denied. (os error 5)",
                ));
            }
            if std::env::var("COMTOOL_RS_DEMO_TITLE").is_ok_and(|v| v.trim() == "1")
                && let Some(tab) = self.tabs.get(self.active)
            {
                self.title_dialog = Some(crate::term_dialogs::TitleDialog::new(
                    tab.id,
                    tab.title.clone(),
                ));
            }
        }

        let has_tab = self.tabs.iter().any(|t| !t.detached);

        // ── 自绘标题栏（C# RootGrid 第 0 行，35px）──
        // 无边框窗口的边缘缩放先于所有面板处理，热区只在窗口最外 5px。
        // 全屏时隐藏标题栏（C# `TitleBar.IsVisible = false`），内容从窗口顶部开始。
        if !self.fullscreen {
            crate::titlebar::handle_window_edges(&ctx, ui.max_rect());
            crate::titlebar::draw_titlebar(self, ui);
        }

        // ── BodyGrid 外边距：右/下各 10px（C# `Margin="0,0,10,10"`）──
        let margin_frame = egui::Frame::default().fill(self.theme.window_bg);
        egui::Panel::right("comtool_right_margin")
            .frame(margin_frame)
            .show_separator_line(false)
            .exact_size(BODY_MARGIN_RIGHT)
            .show(ui, |_| {});
        egui::Panel::bottom("comtool_bottom_margin")
            .frame(margin_frame)
            .show_separator_line(false)
            .exact_size(BODY_MARGIN_BOTTOM)
            .show(ui, |_| {});

        // ── 左侧会话栏（C# BodyGrid 第 0 列：整高，贯穿标签条/状态栏行）──
        crate::sidebar::draw_sidebar(self, ui);

        // ── 3px GridSplitter（C# 第 1 列）──
        self.draw_splitter(ui);

        // C# `ApplySidebarMode`：SSH 浏览器（SFTP）页时 `ContentArea.Margin`
        // 清零，其余页左内边距 32px（`MainWindow.axaml.cs:4156`）。侧栏页
        // 切换会立即改变内容列起点，标签条、状态栏、查找条随之对齐。
        let content_left = content_left_margin(self.sidebar_tab, self.sidebar_visible);

        // ── 顶部 tab 条（C# TabHost：内容列内、高 36、下沿 1px 分隔线）──
        // C# `TabHost.IsVisible="{Binding HasTabs}"`：无标签时整条隐藏。
        // C# 标签条没有应用菜单按钮，也没有标签条级右键菜单；主题/关于在
        // 标题栏右键，宏与语法高亮在终端右键菜单与侧栏。分离到独立窗口的
        // 标签不占标签条（C# `RemoveTabForDetach`），但仍保留在 `tabs` 中。
        let mut close_idx: Option<usize> = None;
        let mut detach_idx: Option<usize> = None;
        let mut reconnect_idx: Option<usize> = None;
        let mut tab_rects: Vec<(u64, egui::Rect)> = Vec::new();
        let now = ctx.input(|i| i.time);
        self.tab_slides
            .retain(|_, slide| now - slide.start < TAB_SLIDE_SECS);
        if !self.tab_slides.is_empty() || self.tab_drag.is_some() {
            ctx.request_repaint();
        }
        let mut tab_items: Vec<TabItem> = Vec::new();
        if has_tab {
            // C# `TabBarBackgroundBrush`：深色标签条比窗口底色浅一档（#2b2b2b）。
            let tab_frame = egui::Frame::side_top_panel(ui.style())
                .fill(self.theme.tab_bar_bg)
                .inner_margin(egui::Margin {
                    left: content_left as i8,
                    right: 0,
                    top: 0,
                    bottom: 0,
                });
            egui::Panel::top("comtool_tabs")
                .frame(tab_frame)
                .exact_size(TAB_BAR_H)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = TAB_RIGHT_MARGIN;
                        for i in 0..self.tabs.len() {
                            if self.tabs[i].detached {
                                continue;
                            }
                            tab_items.push(layout_tab_item(
                                self,
                                ui,
                                i,
                                &mut close_idx,
                                &mut detach_idx,
                                &mut reconnect_idx,
                                &mut tab_rects,
                            ));
                        }
                        // M2-WP1：新建入口移至侧栏头部「＋」（C# 对齐），tab 条只留 tab。
                        // ZMODEM 进度在底部状态条显示（见 draw_status_bar）。
                    });

                    // 先画其余标签、最后画被拖标签：跟手标签恒在最上层
                    // （C# r67.2 `RaiseTabDragZIndex`）。
                    let drag_id = self.tab_drag;
                    let pointer_x = ctx.pointer_latest_pos().map(|p| p.x);
                    for item in tab_items.iter().filter(|it| Some(it.id) != drag_id) {
                        let offset = self.tab_slide_offset(item.id, now);
                        paint_tab_item(ui, item, offset, 1.0);
                    }
                    if let Some(item) = tab_items.iter().find(|it| Some(it.id) == drag_id) {
                        let offset = pointer_x
                            .map(|x| x - item.rect.center().x)
                            .unwrap_or(self.tab_drag_offset);
                        self.tab_drag_offset = offset;
                        paint_tab_item(ui, item, offset, 0.6);
                    }
                });
        }
        if self.tab_drag.is_some() {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if let Some(i) = close_idx {
            self.close_tab(i);
        }
        if let Some(i) = detach_idx {
            self.detach_tab(i);
        }
        if let Some(i) = reconnect_idx {
            self.reconnect_serial(i);
        }
        self.reorder_dragged_tab(&ctx, &tab_rects, now);

        // ── 底部状态条：ZMODEM 传输期进度、断线/重连提示，否则远程监控快照。
        //    都没有时不占高度，终端直接贴底。──
        let zmodem_active = self
            .tabs
            .get(self.active)
            .filter(|tab| !tab.detached)
            .is_some_and(|tab| tab.zmodem.is_active());
        let notice_active = has_tab
            && self
                .tabs
                .get(self.active)
                .filter(|tab| !tab.detached)
                .is_some_and(|tab| tab.notice_active(std::time::Instant::now()));
        let show_monitor_bar = has_tab && self.monitor.snapshot.is_some() && !zmodem_active;
        let show_status_bar = zmodem_active || notice_active || show_monitor_bar;
        if show_status_bar {
            // 0.37 无 side_bottom_panel 构造器；用无样式 Frame + 自设填充与内边距。
            let status_frame = egui::Frame::default()
                .fill(self.theme.status_bg)
                .inner_margin(egui::Margin {
                    left: content_left as i8,
                    right: 0,
                    top: 0,
                    bottom: 0,
                });
            // C# 状态栏顶边没有分隔线（`MainWindow.axaml` 只有背景色）；
            // egui 默认会给 bottom 面板画 1px #b4b4b4，去掉后分段盒子按
            // 34px 区高垂直居中。
            egui::Panel::bottom("comtool_status_bar")
                .frame(status_frame)
                .show_separator_line(false)
                .exact_size(STATUS_H)
                .show(ui, |ui| {
                    crate::monitor_ui::draw_status_bar(self, ui);
                });
        }

        // ── 中央区（C# ContentArea 左内边距 32px；终端与监控条间 6px 间隙）──
        let central_frame = egui::Frame::central_panel(ui.style()).inner_margin(egui::Margin {
            left: content_left as i8,
            right: 0,
            top: 0,
            bottom: if show_status_bar {
                CONTENT_GAP_BOTTOM as i8
            } else {
                0
            },
        });
        if has_tab {
            egui::CentralPanel::default()
                .frame(central_frame)
                .show(ui, |ui| {
                    draw_tcp_client_bar(self, ui);
                    crate::macro_ui::draw_recording_banner(self, ui);
                    let active = self.active;
                    self.draw_tab_terminal(&ctx, ui, active, true);
                    crate::find_ui::draw_find_bar(self, ui);
                });
        } else {
            egui::CentralPanel::default()
                .frame(central_frame)
                .show(ui, |ui| {
                    // 空态（C# `EmptyState`）：`*,20,6,20,6,32,2*` 三份星号行
                    // （1:2）把两行 12px 文案放在内容区上 1/3，28×28 accent
                    // 「＋」按钮在中线下方；无标签时没有标签条，内容区从 y=35 起。
                    let rows = empty_state_rows(ui.max_rect());
                    let color = self.theme.window_text;
                    for (row, text) in [
                        (rows[0], "Select a session from the left"),
                        (rows[1], "or click + to add a session"),
                    ] {
                        ui.put(
                            row,
                            egui::Label::new(egui::RichText::new(text).size(12.0).color(color))
                                .selectable(false),
                        );
                    }
                    let btn = egui::Rect::from_center_size(
                        rows[2].center(),
                        egui::vec2(EMPTY_BTN_SIZE, EMPTY_BTN_SIZE),
                    );
                    ui.scope_builder(
                        egui::UiBuilder::new().max_rect(btn).layout(
                            egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        ),
                        |ui| show_empty_add_button(self, ui),
                    );
                });
        }

        // ── 服务器管理窗口（独立顶层 viewport；关闭不停止服务）──
        crate::servers_view::draw_servers_window(self, &ctx);

        // ── 网络/端口扫描窗口（独立顶层 viewport；关窗取消扫描并保存输入）──
        crate::net_view::draw_net_windows(self, &ctx);

        // ── SFTP 附属窗口（查看器/属性/权限，独立 viewport）──
        crate::sftp_windows::draw_sftp_windows(self, &ctx);

        // ── 双击脱离的标签窗口（独立 viewport；关窗回到标签条）──
        self.draw_detached_tabs(&ctx);
        // 停止屏上的 Enter/R/S 在终端绘制期间记到标签上，这里统一执行。
        self.handle_stop_actions();

        // ── 关于对话框 ──
        // 关于、宏对话框与非 Windows 保存路径框都按模态处理：先铺一层透明
        // 输入屏蔽，再画提升到 Foreground 的窗口（保持原外观）。
        if self.about_open
            || self.term_font_dialog.is_some()
            || self.term_settings_dialog.is_some()
            || self.title_dialog.is_some()
            || self.event_log_dialog.is_some()
            || self.error_dialog.is_some()
            || self.macro_modal_open()
            || self.monitor.save_prompt.is_some()
        {
            crate::macro_ui::block_background(&ctx, "comtool_modal_backdrop");
        }
        crate::about::draw_about(self, &ctx);

        // ── 终端字体设置 / 实时终端重配置（C# 两个对话框窗口）──
        if let crate::term_dialogs::Outcome::Apply((family, size)) =
            crate::term_dialogs::draw_font_dialog(self, &ctx)
        {
            self.apply_terminal_font(&family, size, &ctx);
        }
        if let crate::term_dialogs::Outcome::Apply(settings) =
            crate::term_dialogs::draw_settings_dialog(self, &ctx)
        {
            self.cfg.terminal.implicit_cr_in_lf = settings.implicit_cr_in_lf;
            self.cfg.terminal.implicit_lf_in_cr = settings.implicit_lf_in_cr;
            self.apply_line_ending_settings();
            self.save_config();
        }
        // 设置终端标题（C# `SetTerminalTitleAsync`）：只改本 tab 标题，不持久化。
        if let crate::term_dialogs::Outcome::Apply((tab_id, title)) =
            crate::term_dialogs::draw_title_dialog(self, &ctx)
            && let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
        {
            tab.title = title;
        }

        // ── 宏：编辑窗口、步骤对话框、Ctrl+Space 弹层、命名/删除/提示、路径输入 ──
        crate::macro_ui::draw_macro_editor(self, &ctx);
        crate::macro_ui::draw_step_editor(self, &ctx);
        crate::macro_ui::draw_macro_popup(self, &ctx);
        crate::macro_ui::draw_macro_dialogs(self, &ctx);
        crate::macro_ui::draw_macro_path_dialog(self, &ctx);

        // ── 非 Windows 的远程监控保存路径框 ──
        crate::monitor_ui::draw_save_prompt(self, &ctx);

        // ── 非 Windows 的 Zmodem 发送文件选择窗 ──
        #[cfg(not(windows))]
        self.draw_zmodem_dialog(&ctx);

        // ── 事件日志（最后绘制，压在其他窗口之上）──
        crate::term_dialogs::draw_event_log_dialog(self, &ctx);
        crate::term_dialogs::draw_error_dialog(self, &ctx);

        // 有活动连接时保留 1s 心跳：连接状态轮询与状态栏刷新。数据到达由
        // 读线程唤醒（`Waker`），不再用 10 Hz 轮询驱动画面。
        if self
            .tabs
            .iter()
            .any(|t| matches!(t.status, ConnStatus::Open))
        {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        // R 重连进行中：连接线程不保证每次都唤醒 UI，按 100 ms 轮询直到
        // Open/Closed 落定。
        if self.tabs.iter().any(|t| t.restart_pending) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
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
        } else if self
            .tabs
            .iter()
            .any(|t| t.sftp.as_ref().is_some_and(|p| p.busy()))
        {
            // 列表/删除/重命名/chmod/读文件请求在途：结果到达即显示。
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        // 宏回放按帧推进：保持 ~60 fps，步骤间隔才与定义一致。
        if self.macro_execution.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }

        // ── 新建/编辑会话对话框（C# ConnectionSettingsWindow：独立 OS 窗口）──
        if self.dialog_open {
            let port_options = self.port_options();
            let mut open = true;
            let first_frame = !self.dialog_shown;
            let bg = self.theme.window_bg;
            let dark = matches!(
                crate::theme::normalize_skin(&self.cfg.skin),
                crate::theme::Skin::Dark
            );
            // C# 客户区 380×500（Min 360×440、CanResize=True、ShowInTaskbar=False、
            // WindowStartupLocation=CenterOwner）：用独立系统窗口复刻，标题栏负责拖动
            // 与缩放；主窗口不再被 egui 客户区高度截断。
            // 标题同 C# `$"{_sessionTitle ?? _sessionId} - Connection settings"`。
            let title = format!(
                "{} - Connection settings",
                self.dialog_title.as_deref().unwrap_or("terminal")
            );
            let mut builder = egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size([380.0, 500.0])
                .with_min_inner_size([360.0, 440.0])
                .with_resizable(true)
                .with_taskbar(false);
            if first_frame && let Some(parent) = ctx.input(|i| i.viewport().outer_rect) {
                // 居中于主窗口；31 为系统标题栏高度估值（同 ssh_password）。
                let pos = parent.center() - egui::vec2(380.0, 500.0 + 31.0) * 0.5;
                builder = builder.with_position([pos.x.round(), pos.y.round()]);
            }
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("comtool_conn_settings"),
                builder,
                |ui, _class| {
                    self.dialog_shown = true;
                    if ui.input(|i| i.viewport().close_requested()) {
                        open = false;
                    }
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(bg))
                        .show(ui, |ui| {
                            // C# 对话框正文为纯黑（Fluent TextBlock 默认）与
                            // #b3b3b3 占位；深色沿用主题文字色。
                            ui.visuals_mut().override_text_color = Some(if dark {
                                self.theme.window_text
                            } else {
                                egui::Color32::BLACK
                            });
                            ui.visuals_mut().weak_text_color = Some(if dark {
                                self.theme.window_text
                            } else {
                                egui::Color32::from_rgb(0xb3, 0xb3, 0xb3)
                            });
                            ui.spacing_mut().interact_size.y = CONN_ROW_H;
                            // C# 客户区原点：Grid Margin=12；底部 Close 固定右下（100×30，上距列表 10）。
                            let full = ui.max_rect();
                            let area = full.shrink(12.0);
                            let close_rect = egui::Rect::from_min_size(
                                egui::pos2(area.right() - 100.0, area.bottom() - 30.0),
                                egui::vec2(100.0, 30.0),
                            );
                            let list_rect = egui::Rect::from_min_max(
                                area.min,
                                egui::pos2(area.right(), close_rect.top() - 10.0),
                            );
                            let mut list = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(list_rect)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                            );
                            egui::ScrollArea::vertical()
                                .id_salt("conn_settings_scroll")
                                .auto_shrink([false, false])
                                .show(&mut list, |ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                                    group_box(ui, "Connection", |ui| {
                                        with_field_style(ui, |ui| {
                                            // Connection 类型（C# ConnectionTypeCombo，内容宽 76）。
                                            let mode_labels =
                                                ["Serial", "SSH", "Telnet", "TCP"];
                                            let mode_idx = match self.dialog.mode {
                                                DialogMode::Serial => 0,
                                                DialogMode::Ssh => 1,
                                                DialogMode::Telnet => 2,
                                                DialogMode::Tcp => 3,
                                            };
                                            if let Some(i) = combo_box(
                                                ui,
                                                "conn_type",
                                                egui::vec2(76.0, CONN_ROW_H),
                                                mode_labels[mode_idx],
                                                false,
                                                &mode_labels,
                                                Some(mode_idx),
                                            ) {
                                                self.dialog.mode = match i {
                                                    1 => DialogMode::Ssh,
                                                    2 => DialogMode::Telnet,
                                                    3 => DialogMode::Tcp,
                                                    _ => DialogMode::Serial,
                                                };
                                            }
                                            ui.add_space(8.0);
                                            // C# 各面板的 TextBox 为 Height=28，而 Fluent
                                            // ComboBox 为 32；下拉框用 allocate_exact_size 固定
                                            // 32，文本框行则按 28 排版（行距 6 后步进 34）。
                                            ui.spacing_mut().interact_size.y = CONN_TEXT_H;
                                            match self.dialog.mode {
                                                DialogMode::Serial => {
                                                    // Port：C# PortCombo 无手动输入框；无端口显示占位。
                                                    let port_sel = port_options
                                                        .iter()
                                                        .position(|(_, p)| p == &self.dialog.port);
                                                    let port_text = port_sel
                                                        .map(|i| port_options[i].0.clone())
                                                        .unwrap_or_else(|| {
                                                            // C# PlaceholderText：未选中任何端口时
                                                            // 始终显示该占位（即使列表非空）。
                                                            "No serial ports".to_string()
                                                        });
                                                    let port_weak = port_sel.is_none();
                                                    let port_labels: Vec<&str> = port_options
                                                        .iter()
                                                        .map(|(disp, _)| disp.as_str())
                                                        .collect();
                                                    grid_row(ui, CONN_ROW_H, "Port", |ui| {
                                                        if let Some(i) = combo_box(
                                                            ui,
                                                            "port_combo",
                                                            egui::vec2(CONN_FIELD_W, CONN_ROW_H),
                                                            &port_text,
                                                            port_weak,
                                                            &port_labels,
                                                            port_sel,
                                                        ) {
                                                            self.dialog.port =
                                                                port_options[i].1.clone();
                                                            self.dialog.port_index = i;
                                                        }
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_ROW_H, "Baudrate", |ui| {
                                                        editable_combo(
                                                            ui,
                                                            "baud_combo",
                                                            &mut self.dialog.baud_text,
                                                            BAUD_RATES,
                                                            CONN_FIELD_W,
                                                            CONN_ROW_H,
                                                        );
                                                        if let Ok(v) =
                                                            self.dialog.baud_text.trim().parse()
                                                        {
                                                            self.dialog.baud = v;
                                                        }
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_ROW_H, "DataBytes", |ui| {
                                                        let labels = ["5", "6", "7", "8"];
                                                        let idx = (self.dialog.bytesize as usize)
                                                            .saturating_sub(5)
                                                            .min(3);
                                                        if let Some(i) = combo_box(
                                                            ui,
                                                            "bytesize_combo",
                                                            egui::vec2(
                                                                CONN_FIELD_NARROW_W,
                                                                CONN_ROW_H,
                                                            ),
                                                            labels[idx],
                                                            false,
                                                            &labels,
                                                            Some(idx),
                                                        ) {
                                                            self.dialog.bytesize =
                                                                [5, 6, 7, 8][i];
                                                        }
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_ROW_H, "Parity", |ui| {
                                                        let labels = [
                                                            "None", "Odd", "Even", "Mark", "Space",
                                                        ];
                                                        let idx = labels
                                                            .iter()
                                                            .position(|p| *p == self.dialog.parity)
                                                            .unwrap_or(0);
                                                        if let Some(i) = combo_box(
                                                            ui,
                                                            "parity_combo",
                                                            egui::vec2(
                                                                CONN_FIELD_NARROW_W,
                                                                CONN_ROW_H,
                                                            ),
                                                            labels[idx],
                                                            false,
                                                            &labels,
                                                            Some(idx),
                                                        ) {
                                                            self.dialog.parity =
                                                                labels[i].to_string();
                                                        }
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_ROW_H, "Stopbits", |ui| {
                                                        let labels = ["1", "1.5", "2"];
                                                        let idx = labels
                                                            .iter()
                                                            .position(|s| *s == self.dialog.stopbits)
                                                            .unwrap_or(0);
                                                        if let Some(i) = combo_box(
                                                            ui,
                                                            "stopbits_combo",
                                                            egui::vec2(
                                                                CONN_FIELD_NARROW_W,
                                                                CONN_ROW_H,
                                                            ),
                                                            labels[idx],
                                                            false,
                                                            &labels,
                                                            Some(idx),
                                                        ) {
                                                            self.dialog.stopbits =
                                                                labels[i].to_string();
                                                        }
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_ROW_H, "Flow control", |ui| {
                                                        let labels = [
                                                            "None",
                                                            "XON/XOFF",
                                                            "RTS/CTS",
                                                            "DSR/DTR",
                                                        ];
                                                        let idx = labels
                                                            .iter()
                                                            .position(|f| {
                                                                *f == self.dialog.flowcontrol
                                                            })
                                                            .unwrap_or(0);
                                                        if let Some(i) = combo_box(
                                                            ui,
                                                            "flow_combo",
                                                            egui::vec2(CONN_FIELD_W, CONN_ROW_H),
                                                            labels[idx],
                                                            false,
                                                            &labels,
                                                            Some(idx),
                                                        ) {
                                                            self.dialog.flowcontrol =
                                                                labels[i].to_string();
                                                        }
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    // C# rts/dtr 复选框行（Fluent 行高 32，框 20 居中）。
                                                    ui.spacing_mut().interact_size.y = CONN_ROW_H;
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 18.0;
                                                        checkbox_row(ui, &mut self.dialog.rts, "rts");
                                                        checkbox_row(ui, &mut self.dialog.dtr, "dtr");
                                                    });
                                                    ui.spacing_mut().interact_size.y = CONN_TEXT_H;
                                                    ui.add_space(CONN_ROW_GAP);
                                                }
                                                DialogMode::Ssh => {
                                                    grid_row(ui, CONN_TEXT_H, "Host", |ui| {
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.host,
                                                            ),
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_TEXT_H, "Port", |ui| {
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.ssh_port,
                                                            ),
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_TEXT_H, "User", |ui| {
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.user,
                                                            ),
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_TEXT_H, "Alias", |ui| {
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.alias,
                                                            ),
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_TEXT_H, "Key file", |ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W - 34.0,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.keyfile,
                                                            ),
                                                        );
                                                        // C# `KeyFileBrowseButton`：30×28、FA f141「…」，
                                                        // 与文本框间距 4，合计占满 155 字段列。
                                                        ui.spacing_mut().interact_size =
                                                            egui::vec2(30.0, CONN_TEXT_H);
                                                        let browse = ui.add_sized(
                                                            [30.0, CONN_TEXT_H],
                                                            egui::Button::new(
                                                                egui::RichText::new('\u{f141}').font(
                                                                    egui::FontId::new(
                                                                        14.0,
                                                                        egui::FontFamily::Name(
                                                                            crate::fonts::FA_FAMILY.into(),
                                                                        ),
                                                                    ),
                                                                ),
                                                            ),
                                                        );
                                                        if browse
                                                            .on_hover_text(
                                                                "Browse for SSH key file",
                                                            )
                                                            .clicked()
                                                        {
                                                            #[cfg(windows)]
                                                            if let Some(path) =
                                                                rfd::FileDialog::new()
                                                                    .set_title("Select SSH key")
                                                                    .pick_file()
                                                            {
                                                                self.dialog.keyfile =
                                                                    path.display().to_string();
                                                            }
                                                        }
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_TEXT_H, "Password", |ui| {
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.password,
                                                            )
                                                            .password(true),
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_ROW_H, "", |ui| {
                                                        checkbox_row(
                                                            ui,
                                                            &mut self.dialog.remember_password,
                                                            "Remember password",
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                }
                                                DialogMode::Telnet => {
                                                    grid_row(ui, CONN_TEXT_H, "Host", |ui| {
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.host,
                                                            ),
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_TEXT_H, "Port", |ui| {
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.telnet_port,
                                                            ),
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_TEXT_H, "User", |ui| {
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.user,
                                                            ),
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_TEXT_H, "Alias", |ui| {
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.alias,
                                                            ),
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_TEXT_H, "Password", |ui| {
                                                        add_conn_text(
                                                            ui,
                                                            CONN_FIELD_W,
                                                            egui::TextEdit::singleline(
                                                                &mut self.dialog.password,
                                                            )
                                                            .password(true),
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    grid_row(ui, CONN_ROW_H, "", |ui| {
                                                        checkbox_row(
                                                            ui,
                                                            &mut self.dialog.remember_password,
                                                            "Remember password",
                                                        );
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    ui.label(
                                                        egui::RichText::new(
                                                            "Auto-login sends credentials only when a login prompt appears.",
                                                        )
                                                        .size(10.0)
                                                        .weak(),
                                                    );
                                                    ui.add_space(CONN_ROW_GAP);
                                                }
                                                DialogMode::Tcp => {
                                                    let is_server =
                                                        self.dialog.tcp_mode == "server";
                                                    grid_row(ui, CONN_ROW_H, "Mode", |ui| {
                                                        let labels = ["Client", "Server"];
                                                        let idx = usize::from(is_server);
                                                        if let Some(i) = combo_box(
                                                            ui,
                                                            "tcp_mode",
                                                            egui::vec2(CONN_FIELD_W, CONN_ROW_H),
                                                            labels[idx],
                                                            false,
                                                            &labels,
                                                            Some(idx),
                                                        ) {
                                                            self.dialog.tcp_mode = if i == 1 {
                                                                "server".to_string()
                                                            } else {
                                                                "client".to_string()
                                                            };
                                                        }
                                                    });
                                                    ui.add_space(CONN_ROW_GAP);
                                                    if is_server {
                                                        grid_row(ui, CONN_TEXT_H, "Port", |ui| {
                                                            add_conn_text(
                                                                ui,
                                                                CONN_FIELD_W,
                                                                egui::TextEdit::singleline(
                                                                    &mut self.dialog.tcp_port,
                                                                ),
                                                            );
                                                        });
                                                        ui.add_space(CONN_ROW_GAP);
                                                    } else {
                                                        grid_row(ui, CONN_TEXT_H, "Target", |ui| {
                                                            add_conn_text(
                                                                ui,
                                                                CONN_FIELD_W,
                                                                egui::TextEdit::singleline(
                                                                    &mut self.dialog.tcp_target,
                                                                ),
                                                            );
                                                        });
                                                        ui.add_space(CONN_ROW_GAP);
                                                        grid_row(
                                                            ui,
                                                            CONN_ROW_H,
                                                            "Auto reconnect",
                                                            |ui| {
                                                                checkbox_row(
                                                                    ui,
                                                                    &mut self.dialog
                                                                        .tcp_auto_reconnect,
                                                                    "Enable",
                                                                );
                                                            },
                                                        );
                                                        ui.add_space(CONN_ROW_GAP);
                                                        grid_row(
                                                            ui,
                                                            CONN_TEXT_H,
                                                            "Interval (s)",
                                                            |ui| {
                                                                add_conn_text(
                                                                    ui,
                                                                    CONN_FIELD_W,
                                                                    egui::TextEdit::singleline(
                                                                        &mut self.dialog
                                                                            .tcp_interval,
                                                                    ),
                                                                );
                                                            },
                                                        );
                                                        ui.add_space(CONN_ROW_GAP);
                                                    }
                                                }
                                            }
                                        });
                                        if let Some(err) = &self.dialog.error {
                                            ui.label(egui::RichText::new(err).color(self.theme.danger));
                                            ui.add_space(CONN_ROW_GAP);
                                        }
                                        // C# SerialOpenButton：通栏 30px 蓝色 OPEN，圆角 4、无边框。
                                        let open_btn = egui::Button::new(
                                            egui::RichText::new("OPEN").color(egui::Color32::WHITE),
                                        )
                                        .fill(self.theme.open_btn)
                                        .stroke(egui::Stroke::NONE)
                                        .corner_radius(4.0);
                                        // egui 按钮高度下限取 `spacing.interact_size.y`，
                                        // 本对话框内容区为 32；临时改 30 才能得到 C# 的 30px。
                                        ui.spacing_mut().interact_size.y = 30.0;
                                        if ui
                                            .add_sized([ui.available_width(), 30.0], open_btn)
                                            .clicked()
                                        {
                                            self.dialog.error = None;
                                            self.do_connect();
                                        }
                                    });
                                });
                            // C# CloseButton：100×30、右下、圆角 4、蓝底白字。
                            // 同样把按钮高度下限收到 30（此处位于滚动区外层的 ui）。
                            ui.spacing_mut().interact_size.y = 30.0;
                            let close = ui.place(
                                close_rect,
                                egui::Button::new(
                                    egui::RichText::new("✕  Close").color(egui::Color32::WHITE),
                                )
                                .fill(self.theme.open_btn)
                                .stroke(egui::Stroke::NONE)
                                .corner_radius(4.0),
                            );
                            if close.clicked() {
                                open = false;
                            }
                        });
                },
            );
            if !open {
                self.dialog_open = false;
            }
            if !self.dialog_open {
                self.dialog_shown = false;
                self.dialog_title = None;
            }
        }

        // ── SSH 密码重输（C# `SshPasswordDialog`，T34）：独立视口 + 主窗模态遮罩 ──
        if self.ssh_prompt.is_some() {
            crate::macro_ui::block_background(&ctx, "ssh_password_backdrop");
        }
        crate::ssh_password::draw(self, &ctx);

        // ── 移除会话确认（M2-WP1 T4，C# `ConfirmDialog` 像素对齐，T33）──
        crate::confirm::draw(self, &ctx);
    }
}

/// C# `GroupBox` 外观：1px `#666666` 圆角 4 边框，标题 12px 压在左上顶边。
/// 边框顶端比控件顶高 10px，内容区内缩 14px（与 C# 截图像素一致）。
fn group_box(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    let width = ui.available_width();
    let left = ui.cursor().left();
    let top = ui.cursor().top();
    let border_top = top + 10.0;
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_size(
                egui::pos2(left + 14.0, border_top + 18.0),
                egui::vec2(width - 28.0, ui.available_height()),
            ))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    add(&mut inner);
    let content_bottom = inner.min_rect().bottom();
    let border = egui::Rect::from_min_max(
        egui::pos2(left, border_top),
        egui::pos2(left + width, content_bottom + 14.0),
    );
    ui.advance_cursor_after_rect(egui::Rect::from_min_max(
        egui::pos2(left, top),
        egui::pos2(left + width, border.bottom()),
    ));
    let painter = ui.painter();
    painter.rect_stroke(
        border,
        4.0,
        egui::Stroke::new(1.0, crate::field_style::FIELD_BORDER),
        egui::StrokeKind::Inside,
    );
    let color = ui.visuals().text_color();
    let bg = ui.visuals().window_fill;
    let galley = painter.layout_no_wrap(title.to_owned(), egui::FontId::proportional(16.0), color);
    let pos = egui::pos2(border.left() + 9.0, border_top - galley.size().y * 0.5);
    // 标题压住顶边：只擦掉标题文字覆盖的那一段顶边（C# 保留左圆角与左边框），
    // 再落字。
    painter.rect_filled(
        egui::Rect::from_min_max(
            egui::pos2(border.left() + 7.0, border_top - 9.0),
            egui::pos2(pos.x + galley.size().x + 6.0, border_top + 6.0),
        ),
        0.0,
        bg,
    );
    painter.galley(pos, galley, color);
}

/// 连接对话框的单行文本框（C# `TextBox Height="28"`）：egui 的 TextEdit
/// 最小高度取 `spacing.interact_size.y`，会被下拉框的 32 撑高 4px；
/// 放置期间固定为 28，并让文字在框内垂直居中（C# Fluent 默认）。
fn add_conn_text(ui: &mut egui::Ui, width: f32, edit: egui::TextEdit<'_>) -> egui::Response {
    let prev = ui.spacing().interact_size.y;
    ui.spacing_mut().interact_size.y = CONN_TEXT_H;
    let response = ui.add_sized([width, CONN_TEXT_H], edit.align(egui::Align2::LEFT_CENTER));
    ui.spacing_mut().interact_size.y = prev;
    response
}

/// 标签 + 字段两列行，标签列占 100px（加默认 8px 间距 = C# 的 108px 列宽）。
fn grid_row(ui: &mut egui::Ui, row_h: f32, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        // 标签列必须占满宽度：`allocate_ui_with_layout` 会按内容收缩，
        // 导致字段列跟着标签文字宽度浮动。这里直接占位后自绘左对齐文字。
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(CONN_LABEL_W, row_h), egui::Sense::hover());
        if !label.is_empty() {
            let font = egui::TextStyle::Body.resolve(ui.style());
            let color = ui.visuals().text_color();
            let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
            ui.painter().galley(
                egui::pos2(rect.left(), rect.center().y - galley.size().y * 0.5 - 1.0),
                galley,
                color,
            );
        }
        add(ui);
    });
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
        ui.label(egui::RichText::new(err).color(app.theme.danger));
    }
}

/// 新建会话菜单（侧栏头部与空状态共用，避免两处菜单分叉）。
/// 类型顺序对齐 C# Connection 下拉：Serial / SSH / Telnet / TCP；Local terminal
/// 无对话框，直接开本地终端。
/// 标题超宽截断加省略号（C# TabTitle 的 TextTrimming="CharacterEllipsis"）。
fn truncate_title(ctx: &egui::Context, text: &str, font_id: &egui::FontId, max_w: f32) -> String {
    let full = ctx
        .fonts_mut(|f| f.layout_no_wrap(text.to_string(), font_id.clone(), egui::Color32::WHITE));
    if full.rect.width() <= max_w {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        let candidate = format!("{out}{c}\u{2026}");
        let g = ctx.fonts_mut(|f| {
            f.layout_no_wrap(candidate.clone(), font_id.clone(), egui::Color32::WHITE)
        });
        if g.rect.width() > max_w {
            break;
        }
        out.push(c);
    }
    format!("{out}\u{2026}")
}

/// 标签条单帧绘制数据。先分配响应、再统一绘制，才能把被拖标签画在
/// 相邻标签之上（C# r67.2 `RaiseTabDragZIndex`）。
struct TabItem {
    id: u64,
    rect: egui::Rect,
    tab_bg: egui::Color32,
    tab_border: egui::Color32,
    title: String,
    title_color: egui::Color32,
    icon: char,
    icon_color: egui::Color32,
    icon_w: f32,
    close_rect: egui::Rect,
    /// 关闭钮 hover 底色；`None` = 未悬停。
    close_hover_bg: Option<egui::Color32>,
}

/// 画单个标签（C# `AppStyles.axaml` TabItemBorder/TabKindIcon/TabTitle/TabCloseButton）：
/// 高 36、MinWidth 112、内边距左 14/右 8、右边距 2、圆角 4,4,0,0；
/// 类型图标 13px（类型色恒定，选中不变色，C# r48）；标题 12px；
/// 关闭钮 16×16、✕ 10px、hover 底 #d9d9d9（选中 tab 上 #5a5a5a）。
#[allow(clippy::too_many_arguments)]
fn layout_tab_item(
    app: &mut ComtoolApp,
    ui: &mut egui::Ui,
    i: usize,
    close_idx: &mut Option<usize>,
    detach_idx: &mut Option<usize>,
    reconnect_idx: &mut Option<usize>,
    rects: &mut Vec<(u64, egui::Rect)>,
) -> TabItem {
    let tab = &app.tabs[i];
    let tab_id = tab.id;
    let tab_kind = tab.kind;
    let tab_connected = matches!(tab.status, ConnStatus::Open);
    let tab_title = tab.title.clone();
    let selected = i == app.active;
    let (tab_bg, tab_border) = if selected {
        (app.theme.tab_sel_bg, app.theme.tab_sel_border)
    } else {
        (app.theme.tab_unsel_bg, app.theme.tab_unsel_border)
    };
    let title_color = if selected {
        app.theme.tab_sel_fg
    } else {
        app.theme.window_text
    };
    let (icon_ch, icon_color) = tab_kind_icon(tab_kind);

    let fa_id = egui::FontId::new(13.0, egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()));
    let title_id = egui::FontId::new(12.0, egui::FontFamily::Proportional);
    let icon_w = ui.ctx().fonts_mut(|f| {
        f.layout_no_wrap(icon_ch.to_string(), fa_id.clone(), icon_color)
            .rect
            .width()
    });
    let max_title_w = 110.0;
    let title = truncate_title(ui.ctx(), &tab_title, &title_id, max_title_w);
    let title_w = ui.ctx().fonts_mut(|f| {
        f.layout_no_wrap(title.clone(), title_id.clone(), title_color)
            .rect
            .width()
    });

    // C# TabItemBorder：Height 36、MinWidth 112、Padding 14,0,8,0、Margin 0,0,2,0。
    let content_w = TAB_PAD_L + icon_w + 4.0 + title_w + 6.0 + 16.0 + TAB_PAD_R;
    let w = TAB_MIN_W.max(content_w).min(240.0);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(w, TAB_BAR_H), egui::Sense::click_and_drag());
    rects.push((tab_id, rect));

    // 关闭钮：16×16，距标签右缘 8px（C# TabCloseButton）。
    let close_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - TAB_PAD_R - 8.0, rect.center().y),
        egui::vec2(16.0, 16.0),
    );
    let close_resp = ui.interact(
        close_rect,
        ui.make_persistent_id(format!("close_tab_{tab_id}")),
        egui::Sense::click(),
    );

    if close_resp.clicked() {
        *close_idx = Some(i);
    } else if resp.clicked() {
        app.active = i;
    }
    if resp.drag_started() {
        app.tab_drag = Some(tab_id);
        app.tab_drag_offset = 0.0;
        // 该标签自己的滑回动画让位给跟手位移。
        app.tab_slides.remove(&tab_id);
    }
    // C# `OnTabDoubleTapped`：只对已连接的标签脱离；关闭钮上的双击不算。
    if resp.double_clicked() && !close_resp.hovered() {
        *detach_idx = Some(i);
    }
    // C# 标签右键菜单：仅串口标签有「Reconnect now」，断线时启用。
    if tab_kind == Some(SessionKind::Serial) {
        resp.context_menu(|ui| {
            if ui
                .add_enabled(!tab_connected, egui::Button::new("Reconnect now"))
                .clicked()
            {
                *reconnect_idx = Some(i);
                ui.close();
            }
        });
    }
    resp.on_hover_text("Double click to detach as a window");

    TabItem {
        id: tab_id,
        rect,
        tab_bg,
        tab_border,
        title,
        title_color,
        icon: icon_ch,
        icon_color,
        icon_w,
        close_rect,
        close_hover_bg: (close_resp.hovered() && app.tab_drag.is_none()).then_some(if selected {
            egui::Color32::from_rgb(0x5a, 0x5a, 0x5a)
        } else {
            egui::Color32::from_rgb(0xd9, 0xd9, 0xd9)
        }),
    }
}

/// 按视觉偏移绘制标签。被拖标签以 0.6 不透明度画在最后（C# `Border.dragging`
/// 的 Opacity 0.6），保证跟手标签不被相邻标签盖住。
fn paint_tab_item(ui: &egui::Ui, item: &TabItem, offset: f32, opacity: f32) {
    let mut p = ui.painter().clone();
    if opacity < 1.0 {
        p.multiply_opacity(opacity);
    }
    let rect = item.rect.translate(egui::vec2(offset, 0.0));
    let close_rect = item.close_rect.translate(egui::vec2(offset, 0.0));
    let cy = rect.center().y;
    let rounding = egui::CornerRadius {
        nw: 4,
        ne: 4,
        sw: 0,
        se: 0,
    };
    p.rect(
        rect,
        rounding,
        item.tab_bg,
        egui::Stroke::new(1.0, item.tab_border),
        egui::StrokeKind::Inside,
    );

    let fa_id = egui::FontId::new(13.0, egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()));
    let title_id = egui::FontId::new(12.0, egui::FontFamily::Proportional);
    // 类型图标 13px：颜色随类型，不随选中态变化。
    p.text(
        egui::pos2(rect.left() + TAB_PAD_L, cy),
        egui::Align2::LEFT_CENTER,
        item.icon.to_string(),
        fa_id,
        item.icon_color,
    );
    // 标题 12px。
    p.text(
        egui::pos2(rect.left() + TAB_PAD_L + item.icon_w + 4.0, cy),
        egui::Align2::LEFT_CENTER,
        item.title.clone(),
        title_id,
        item.title_color,
    );

    if let Some(hover_c) = item.close_hover_bg {
        p.rect_filled(close_rect, 3.0, hover_c);
    }
    p.text(
        close_rect.center(),
        egui::Align2::CENTER_CENTER,
        "×",
        egui::FontId::new(10.0, egui::FontFamily::Proportional),
        item.title_color,
    );
}

/// 「＋」新建会话按钮（accent 底白字，C# SidebarAddButton 24×24 圆角 4 /
/// 空态 EmptyAddButton 28×28 圆角 5）+ 类型菜单。
pub fn show_new_session_menu(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    new_session_button(ui, app, 24.0, 4, 13.0);
}

/// 空态的「＋」按钮（C# `EmptyAddButton`：28×28、accent 底、白字、圆角 5）。
pub fn show_empty_add_button(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    new_session_button(ui, app, EMPTY_BTN_SIZE, EMPTY_BTN_RADIUS as u8, 14.0);
}

fn new_session_button(
    ui: &mut egui::Ui,
    app: &mut ComtoolApp,
    size: f32,
    radius: u8,
    glyph_size: f32,
) {
    // 加号用 FontAwesome f067 字形（C# 同款，白色）。
    // C# EmptyAddButton/SidebarAddButton：常态 AccentBrush、hover AccentHoverBrush。
    // 0.37 的 Button.fill() 不区分状态，用 scope 覆盖各状态 weak_bg_fill 实现 hover 变色。
    ui.scope(|ui| {
        {
            let v = ui.visuals_mut();
            v.widgets.inactive.weak_bg_fill = app.theme.accent;
            v.widgets.hovered.weak_bg_fill = app.theme.accent_hover;
            v.widgets.active.weak_bg_fill = app.theme.accent_hover;
        }
        let btn = egui::Button::new(
            egui::RichText::new("\u{f067}")
                .font(egui::FontId::new(
                    glyph_size,
                    egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
                ))
                .color(egui::Color32::WHITE),
        )
        .corner_radius(radius)
        .stroke(egui::Stroke::NONE)
        .min_size(egui::vec2(size, size));
        egui::menu::MenuButton::from_button(btn).ui(ui, |ui| {
            new_session_menu_items(app, ui);
        });
    });
}

/// 新建会话菜单条目（C# 空态/侧栏 MenuFlyout 同款：Serial/SSH/Telnet/TCP/Local terminal）。
pub fn new_session_menu_items(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    if new_session_item(ui, '\u{f1e6}', [0x43, 0xa0, 0x47], "Serial").clicked() {
        app.dialog = NewTabDialog::default();
        app.dialog.mode = DialogMode::Serial;
        app.dialog_open = true;
        ui.close();
    }
    if new_session_item(ui, '\u{f084}', [0xf0, 0xb4, 0x29], "SSH").clicked() {
        app.dialog = NewTabDialog::default();
        app.dialog.mode = DialogMode::Ssh;
        app.dialog_open = true;
        ui.close();
    }
    if new_session_item(ui, '\u{f120}', [0x00, 0x89, 0x7b], "Telnet").clicked() {
        app.dialog = NewTabDialog::default();
        app.dialog.mode = DialogMode::Telnet;
        app.dialog.telnet_port = "23".into();
        app.dialog_open = true;
        ui.close();
    }
    if new_session_item(ui, '\u{f0ac}', [0xf5, 0x7c, 0x00], "TCP").clicked() {
        app.dialog = NewTabDialog::default();
        app.dialog.mode = DialogMode::Tcp;
        app.dialog.tcp_mode = "client".into();
        app.dialog.tcp_target = "127.0.0.1:2345".into();
        app.dialog.tcp_port = "2345".into();
        app.dialog.tcp_interval = "1.0".into();
        app.dialog_open = true;
        ui.close();
    }
    if new_session_item(ui, '\u{f108}', [0x60, 0x7d, 0x8b], "Local terminal").clicked() {
        app.open_local_terminal();
        ui.close();
    }
}

/// 菜单行：14px FontAwesome 类型图标（C# `MenuItem.Icon` 颜色）+ 正文。
fn new_session_item(ui: &mut egui::Ui, glyph: char, color: [u8; 3], label: &str) -> egui::Response {
    use egui::text::{LayoutJob, TextFormat};
    let mut job = LayoutJob::default();
    job.append(
        &glyph.to_string(),
        0.0,
        TextFormat {
            font_id: egui::FontId::new(
                14.0,
                egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
            ),
            color: egui::Color32::from_rgb(color[0], color[1], color[2]),
            ..Default::default()
        },
    );
    job.append(
        label,
        8.0,
        TextFormat {
            font_id: egui::FontId::new(13.0, egui::FontFamily::Proportional),
            color: ui.visuals().text_color(),
            ..Default::default()
        },
    );
    ui.add(egui::Button::new(job))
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

    /// 退出时写回窗口尺寸（C# `Window.Closing` → `PersistWindowSize`）。
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.persist_window_geometry();
    }
}

/// 供 main 构造：加载配置 + 字体。config_path 为 None 时用默认路径。
pub fn create_app(
    ctx: &egui::Context,
    config_path: Option<std::path::PathBuf>,
) -> Result<ComtoolApp, String> {
    let path = config_path.unwrap_or_else(comtool_core::config::config_file);
    // 运行日志与 C# 同放在配置目录；配置文件路径可被 --config 改写。
    let log_path = path
        .parent()
        .map(|dir| dir.join("run.log"))
        .unwrap_or_else(|| std::path::PathBuf::from("run.log"));
    crate::event_log::init(log_path.clone());
    crate::event_log::log(&format!(
        "COMTool Rust starting, log={}",
        log_path.display()
    ));
    let cfg = AppConfig::load(&path).map_err(|e| format!("config load: {e}"))?;
    // 按 config 中的 terminal.fontFamily / fontSize 加载字体（字体族设置与
    // Ctrl+滚轮缩放都会落盘，重启后保持）。
    let fonts =
        FontSet::load_system_family_size(&cfg.terminal.font_family, cfg.terminal.font_size as f32)
            .map_err(|e| format!("fonts: {e}"))?;
    crate::fonts::install_ui_fonts(ctx, &fonts);
    Ok(ComtoolApp::new(cfg, fonts, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::{Selection, status_text};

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
    fn layout_constants_match_csharp() {
        // 数值出处见常量定义处注释（C# MainWindow.axaml / AppStyles.axaml，spec §3.2）
        assert_eq!(TAB_BAR_H, 36.0);
        assert_eq!(TAB_MIN_W, 112.0);
        assert_eq!(TAB_RIGHT_MARGIN, 2.0);
        assert_eq!(TAB_PAD_L, 14.0);
        assert_eq!(TAB_PAD_R, 8.0);
        assert_eq!(STATUS_H, 34.0);
        assert_eq!(CONTENT_MARGIN_L, 32.0);
        assert_eq!(CONTENT_GAP_BOTTOM, 6.0);
        assert_eq!(EMPTY_BTN_SIZE, 28.0);
        assert_eq!(EMPTY_BTN_RADIUS, 5.0);
        assert_eq!(BODY_MARGIN_RIGHT, 10.0);
        assert_eq!(BODY_MARGIN_BOTTOM, 10.0);
        assert_eq!(SPLITTER_W, 3.0);
        assert_eq!(SIDEBAR_MIN_W, 260.0);
        assert_eq!(SIDEBAR_MAX_W, 360.0);
    }

    #[test]
    fn stop_screen_enter_closes_active_tab() {
        let (mut app, _p) = test_app();
        let id = app.next_id;
        app.next_id += 1;
        app.tabs.push(Tab::new(
            id,
            "stopped",
            40,
            10,
            100,
            HighlightScheme::Default,
        ));
        app.active = 0;
        assert!(app.tabs[0].stop_action.is_none());
        app.tabs[0].stop_action = Some(crate::tabs::StopAction::Close);
        app.handle_stop_actions();
        assert!(app.tabs.is_empty(), "Enter 关闭停止屏所在标签");
    }

    fn serial_tab_with_params(app: &mut ComtoolApp, port: &str) -> usize {
        let mut tab = Tab::new(1, "SER", 40, 10, 100, HighlightScheme::Default);
        tab.kind = Some(SessionKind::Serial);
        tab.serial = Some(comtool_core::SerialParams {
            port: port.to_string(),
            baudrate: 115200,
            ..Default::default()
        });
        tab.status = ConnStatus::Closed("gone".into());
        tab.ever_open = true;
        app.tabs.push(tab);
        app.tabs.len() - 1
    }

    #[test]
    fn serial_retry_defers_while_port_absent() {
        let (mut app, _p) = test_app();
        app.ports_scan_succeeded = true;
        app.ports = Vec::new();
        let idx = serial_tab_with_params(&mut app, "COM9");
        app.tabs[idx].serial_reconnect = Some(SerialReconnect::new());
        app.poll_serial_reconnects(&egui::Context::default());
        let tab = &app.tabs[idx];
        let notice = tab.notice.as_ref().expect("应提示等待端口恢复");
        assert!(notice.text.contains("等待端口恢复"));
        let state = tab.serial_reconnect.as_ref().unwrap();
        assert!(state.pending.is_none(), "端口不在时不发起打开线程");
        assert!(
            !state.is_due(std::time::Instant::now()),
            "检查时刻应向后顺延，避免每帧空转"
        );
    }

    #[test]
    fn serial_reconnect_result_replaces_conn() {
        let (mut app, _p) = test_app();
        let idx = serial_tab_with_params(&mut app, "COM9");
        let (tx, rx) = std::sync::mpsc::channel();
        let mut state = SerialReconnect::new();
        state.attempts = 2;
        state.pending = Some(rx);
        app.tabs[idx].serial_reconnect = Some(state);
        tx.send(Ok(Box::new(crate::tabs::test_support::static_conn(
            ConnStatus::Open,
        ))))
        .unwrap();
        app.poll_serial_reconnects(&egui::Context::default());
        let tab = &app.tabs[idx];
        assert!(tab.serial_reconnect.is_none(), "成功后结束重连流程");
        assert!(tab.conn.is_some());
        assert!(matches!(tab.status, ConnStatus::Open));
        let notice = tab.notice.as_ref().unwrap();
        assert_eq!(notice.kind, NoticeKind::Info);
        assert!(notice.text.contains("已连接"));
    }

    #[test]
    fn empty_state_rows_match_csharp_grid() {
        // 1038×730 窗口：内容列 x=295、宽 733；标题栏 35、下边距 10 → 高 685。
        let area = egui::Rect::from_min_size(egui::pos2(295.0, 35.0), egui::vec2(733.0, 685.0));
        let rows = empty_state_rows(area);
        let star = (685.0 - 3.0 - 84.0) / 3.0;
        assert!((rows[0].top() - (38.0 + star)).abs() < 0.01);
        assert!((rows[1].top() - (64.0 + star)).abs() < 0.01);
        assert!((rows[2].top() - (90.0 + star)).abs() < 0.01);
        assert!((rows[0].height() - 20.0).abs() < 0.01);
        assert!((rows[1].height() - 20.0).abs() < 0.01);
        assert!((rows[2].height() - 32.0).abs() < 0.01);
        // 28px 按钮在 32px 行内居中 → 上沿 291.33（C# 实测 291）。
        let btn_top = rows[2].center().y - EMPTY_BTN_SIZE / 2.0;
        assert!((btn_top - 291.333).abs() < 0.01);
    }

    #[test]
    fn conn_dialog_geometry_matches_csharp() {
        // 出处：avalonia/src/COMTool.App/Views/ConnectionSettingsWindow.axaml
        // （Width=380 Height=500 Margin=12、内容列 108/*、字段 155/67、
        // TextBox 28、按钮 30）与 cs-ref-r50-dialog.png 像素实测。
        assert_eq!(CONN_FIELD_W, 155.0);
        assert_eq!(CONN_FIELD_NARROW_W, 67.0);
        // 标签列 100 + 水平项间距 8 = C# Grid 第 0 列 108，字段列从 x=134 起。
        assert_eq!(CONN_LABEL_W + 8.0, 108.0);
        assert_eq!(CONN_ROW_H, 32.0);
        assert_eq!(CONN_TEXT_H, 28.0);
        assert_eq!(CONN_ROW_GAP, 6.0);
        // C# KeyFileBox：字段列 155 − 浏览按钮 30 − 间距 4 = 121。
        assert_eq!(CONN_FIELD_W - 30.0 - 4.0, 121.0);
        // C# CloseButton：100×30，客户区右下角留 12px 边距。
        let client = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(380.0, 500.0));
        let area = client.shrink(12.0);
        let close = egui::Rect::from_min_size(
            egui::pos2(area.right() - 100.0, area.bottom() - 30.0),
            egui::vec2(100.0, 30.0),
        );
        assert_eq!(
            close,
            egui::Rect::from_min_size(egui::pos2(268.0, 458.0), egui::vec2(100.0, 30.0))
        );
    }

    #[test]
    fn sftp_sidebar_uses_browser_width_for_layout() {
        // 回归：SFTP 页曾用 egui 面板自带的 resize，拖动时只裁剪内容、面板矩形
        // 不动，中间露出清屏色（黑带）。现在与 C# 一样走 3px 分隔条 + 固定宽度。
        let (mut app, _p) = test_app();
        app.sidebar_tab = SidebarTab::SshBrowser;
        app.sidebar_visible = true;
        app.browser_sidebar_width = 430.0;
        let ctx = egui::Context::default();
        crate::fonts::install_ui_fonts(
            &ctx,
            &comtool_term::FontSet::load_system().expect("字体加载失败"),
        );
        let mut central_left = 0.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(850.0, 500.0),
                )),
                ..Default::default()
            },
            |ui| {
                crate::sidebar::draw_sidebar(&mut app, ui);
                egui::Panel::left("split_test")
                    .exact_size(SPLITTER_W)
                    .show(ui, |_| {});
                central_left = egui::CentralPanel::default()
                    .show(ui, |_| {})
                    .response
                    .rect
                    .left();
            },
        );
        output.textures_delta.clear();
        assert_eq!(app.sftp_width_range, (360.0, 590.0));
        assert!(
            (central_left - (430.0 + SPLITTER_W)).abs() < 0.5,
            "内容列应从 {:.1} 开始，实际 {central_left:.1}",
            430.0 + SPLITTER_W
        );
    }

    #[test]
    fn sftp_sidebar_splitter_drag_keeps_browser_width_in_memory() {
        // C# `SetSidebarWidthForTests`：SSH 浏览器页改 `_browserSidebarWidth`，
        // 与会话页的 `_sidebarWidth` 互不干扰；该宽度不落盘。
        let (mut app, _p) = test_app();
        app.sidebar_tab = SidebarTab::SshBrowser;
        app.sftp_width_range = (360.0, 580.0);
        app.browser_sidebar_width = 460.0;
        let session_width = app.sidebar_width;
        let saved_session_width = app.cfg.session_sidebar.width;

        app.splitter_drag_started();
        app.splitter_dragged(-40.0);
        assert_eq!(app.browser_sidebar_width, 420.0);
        assert_eq!(app.sidebar_width, session_width);
        // 指针继续左移越过下限，按 360 夹取。
        app.splitter_dragged(-1000.0);
        assert_eq!(app.browser_sidebar_width, 360.0);
        app.splitter_drag_stopped();
        assert_eq!(app.cfg.session_sidebar.width, saved_session_width);

        // 会话页仍按 260–360 夹取并写回 config。
        app.sidebar_tab = SidebarTab::Sessions;
        app.sidebar_width = 300.0;
        app.splitter_drag_started();
        app.splitter_dragged(10.0);
        app.splitter_drag_stopped();
        assert_eq!(app.sidebar_width, 310.0);
        assert_eq!(app.cfg.session_sidebar.width, 310);
    }

    #[test]
    fn fit_window_to_monitor_clamps_only_when_needed() {
        // C# `FitWindowToPrimaryScreen`：尺寸超出监视器时按监视器夹取，
        // 否则不动（避免每次都重设窗口尺寸）。
        assert_eq!(
            super::fit_window_to_monitor(egui::vec2(1052.0, 742.0), egui::vec2(1920.0, 1080.0)),
            None
        );
        assert_eq!(
            super::fit_window_to_monitor(egui::vec2(2000.0, 900.0), egui::vec2(1920.0, 1080.0)),
            Some(egui::vec2(1920.0, 900.0))
        );
        assert_eq!(
            super::fit_window_to_monitor(egui::vec2(2000.0, 1500.0), egui::vec2(1920.0, 1080.0)),
            Some(egui::vec2(1920.0, 1080.0))
        );
        // 监视器尺寸未知（0/NaN）时不做夹取。
        assert_eq!(
            super::fit_window_to_monitor(egui::vec2(2000.0, 1500.0), egui::vec2(0.0, 0.0)),
            None
        );
    }

    #[test]
    fn splitter_follows_pointer_absolute_movement() {
        // 回归 1（拖动困难）：egui 的 `drag_delta()` 是逐帧增量。若每帧都用
        // 「起点宽 + 本帧增量」，连续拖动时宽度会被反复拉回起点，侧栏几乎
        // 拖不动。这里用真实指针事件逐帧拖拽，断言宽度跟随指针。
        //
        // 回归 2（拖动时出现黑边）：分隔条必须是与侧栏、内容区首尾相接的
        // 3px 布局列。旧实现用 egui 自带的可拖拽 Panel，拖动期间只裁剪绘制、
        // 布局仍按旧宽度推进，侧栏右缘与内容区之间会留出无人绘制的窄带。
        // 这里逐帧断言「侧栏占位恰好等于宽度，紧随其后是 3px 分隔条」。
        use egui::{Event, PointerButton, Pos2, RawInput, Rect, vec2};

        let (mut app, _p) = test_app();
        app.sidebar_tab = SidebarTab::SshBrowser;
        app.sidebar_visible = true;
        app.browser_sidebar_width = 460.0;
        let ctx = egui::Context::default();
        crate::fonts::install_ui_fonts(
            &ctx,
            &comtool_term::FontSet::load_system().expect("字体加载失败"),
        );

        let screen = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 560.0));
        // 返回 (本帧绘制用的侧栏宽, 侧栏占位后的左缘, 分隔条占位后的左缘)。
        let shot_frame = |app: &mut ComtoolApp, events: Vec<Event>| -> (f32, f32, f32) {
            let input = RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut out = (0.0, 0.0, 0.0);
            let mut output = ctx.run_ui(input, |ui| {
                crate::sidebar::draw_sidebar(app, ui);
                let drawn_w = app.browser_sidebar_width;
                let after_sidebar = ui.available_rect_before_wrap().left();
                app.draw_splitter(ui);
                out = (
                    drawn_w,
                    after_sidebar,
                    ui.available_rect_before_wrap().left(),
                );
                egui::CentralPanel::default().show(ui, |_| {});
            });
            output.textures_delta.clear();
            out
        };
        // 每帧都必须首尾相接：侧栏占位 == 本帧宽度，紧随其后正好 3px。
        let assert_contiguous = |frame: (f32, f32, f32), ctx_label: &str| {
            let (drawn_w, after_sidebar, after_splitter) = frame;
            assert!(
                (after_sidebar - drawn_w).abs() < 0.5,
                "{ctx_label}: 侧栏占位应等于本帧宽度 {drawn_w}，实际 {after_sidebar}"
            );
            assert!(
                (after_splitter - (after_sidebar + SPLITTER_W)).abs() < 0.5,
                "{ctx_label}: 分隔条应紧贴侧栏右缘占 3px，实际 {after_sidebar} -> {after_splitter}"
            );
        };

        let y = 280.0;
        assert_contiguous(
            shot_frame(&mut app, vec![Event::PointerMoved(Pos2::new(461.0, y))]),
            "拖拽前",
        );
        assert_contiguous(
            shot_frame(
                &mut app,
                vec![
                    Event::PointerButton {
                        pos: Pos2::new(461.0, y),
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    Event::PointerMoved(Pos2::new(461.0, y)),
                ],
            ),
            "按下",
        );
        // 分三段左拖：460 -> 440 -> 420 -> 400。
        for x in [441.0_f32, 421.0, 401.0] {
            assert_contiguous(
                shot_frame(&mut app, vec![Event::PointerMoved(Pos2::new(x, y))]),
                &format!("拖动到 {x}"),
            );
        }
        assert!(
            (app.browser_sidebar_width - 400.0).abs() < 1.0,
            "侧栏宽度应跟随指针到 400，实际 {}",
            app.browser_sidebar_width
        );
        // 手指不动再来一帧：布局按新宽度重排，侧栏 400 + 分隔条 3px。
        let frame = shot_frame(&mut app, vec![]);
        assert!(
            (frame.1 - 400.0).abs() < 1.0,
            "静止帧侧栏占位应为 400，实际 {}",
            frame.1
        );
        assert_contiguous(frame, "静止");

        // 反向拖回右侧，越过起点：400 -> 440 -> 480。
        for x in [441.0_f32, 481.0] {
            assert_contiguous(
                shot_frame(&mut app, vec![Event::PointerMoved(Pos2::new(x, y))]),
                &format!("右拖到 {x}"),
            );
        }
        assert!(
            (app.browser_sidebar_width - 480.0).abs() < 1.0,
            "右拖后侧栏宽度应为 480，实际 {}",
            app.browser_sidebar_width
        );

        shot_frame(
            &mut app,
            vec![Event::PointerButton {
                pos: Pos2::new(481.0, y),
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        assert!(app.splitter_drag.is_none(), "松开后拖拽状态应清除");
    }

    #[test]
    fn window_geometry_persists_on_exit() {
        // C# `PersistWindowSize`：退出时把正常态尺寸写回 `config.window`。
        let (mut app, path) = test_app();
        app.last_window_size = Some((1000, 640));
        app.last_window_maximized = false;
        app.persist_window_geometry();

        let cfg = AppConfig::load(&path).unwrap();
        assert_eq!(cfg.window.width, 1000);
        assert_eq!(cfg.window.height, 640);
        assert!(!cfg.window.maximized);
        // 其他字段不受影响。
        assert_eq!(cfg.ssh_sessions.len(), 1);
    }

    #[test]
    fn conn_text_edit_matches_csharp_height() {
        // C# 连接设置 SSH/TCP/Telnet 页的 TextBox 为 Height=28；egui 的
        // TextEdit 会把 28 撑到 interact_size.y（本对话框 32），本用例锁定 28。
        let ctx = egui::Context::default();
        crate::fonts::install_ui_fonts(
            &ctx,
            &comtool_term::FontSet::load_system().expect("字体加载失败"),
        );
        let mut value = "22".to_string();
        let mut rect = egui::Rect::NOTHING;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(380.0, 500.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.spacing_mut().interact_size.y = CONN_ROW_H;
                let response =
                    super::add_conn_text(ui, CONN_FIELD_W, egui::TextEdit::singleline(&mut value));
                rect = response.rect;
            },
        );
        output.textures_delta.clear();
        assert!(
            (rect.height() - CONN_TEXT_H).abs() < 0.01,
            "文本框高 {}",
            rect.height()
        );
        assert!((rect.width() - CONN_FIELD_W).abs() < 0.01);
    }

    #[test]
    fn edit_session_sets_window_title_like_csharp() {
        // C# `Title = $"{_sessionTitle ?? _sessionId} - Connection settings"`。
        let (mut app, _dir) = test_app();
        app.edit_session(SessionKind::Serial, "/dev/ttyusb0");
        assert_eq!(app.dialog_title.as_deref(), Some("RK3588"));
        app.edit_session(SessionKind::Ssh, "root@10.0.0.5:22");
        assert_eq!(app.dialog_title.as_deref(), Some("rk3588"));
    }

    #[test]
    fn port_display_text_matches_csharp() {
        // C# `SerialPortInfo.DisplayText` 与 `RemoveTrailingDevice`。
        assert_eq!(
            super::port_display_text("COM202", "USB-SERIAL CH340 (COM202)"),
            "COM202  USB-SERIAL CH340"
        );
        assert_eq!(
            super::port_display_text("COM210", "USB-Enhanced-SERIAL-A CH344 (COM210)"),
            "COM210  USB-Enhanced-SERIAL-A CH344"
        );
        assert_eq!(super::port_display_text("COM9", ""), "COM9");
        assert_eq!(super::port_display_text("COM9", "usb"), "COM9  usb");
    }

    #[test]
    fn port_scan_wakes_only_when_list_changes() {
        // 2s 扫描：表不变或枚举失败都不唤醒 UI；拔插（增删）与描述变化
        // （驱动重装后同口换名）必须唤醒，侧栏与断线提示才跟得上。
        let previous = vec![(
            "COM209".to_string(),
            "USB-Enhanced-SERIAL-D CH344 (COM209)".to_string(),
        )];
        assert!(!super::port_scan_needs_repaint(
            &previous,
            &Ok(previous.clone())
        ));
        assert!(!super::port_scan_needs_repaint(&[], &Ok(Vec::new())));
        assert!(super::port_scan_needs_repaint(&previous, &Ok(Vec::new())));
        assert!(super::port_scan_needs_repaint(
            &previous,
            &Ok(vec![
                ("COM209".to_string(), "USB-Enhanced-SERIAL-D CH344 (COM209)".to_string()),
                ("COM210".to_string(), "USB-Enhanced-SERIAL-A CH344 (COM210)".to_string()),
            ])
        ));
        assert!(super::port_scan_needs_repaint(
            &previous,
            &Ok(vec![(
                "COM209".to_string(),
                "USB-SERIAL CH344 (COM209)".to_string()
            )])
        ));
        assert!(!super::port_scan_needs_repaint(
            &previous,
            &Err("enumeration failed".to_string())
        ));
    }

    #[test]
    fn content_margin_follows_sidebar_tab() {
        // C# `ApplySidebarMode`：SSH 浏览器页内容列贴左，其余页内缩 32px。
        assert_eq!(
            super::content_left_margin(SidebarTab::SshBrowser, true),
            0.0
        );
        for tab in [SidebarTab::Sessions, SidebarTab::Tools, SidebarTab::Macros] {
            assert_eq!(super::content_left_margin(tab, true), CONTENT_MARGIN_L);
            assert_eq!(
                super::content_left_margin(tab, false),
                CONTENT_MARGIN_COLLAPSED
            );
        }
        assert_eq!(
            super::content_left_margin(SidebarTab::SshBrowser, false),
            CONTENT_MARGIN_COLLAPSED
        );
    }

    #[test]
    fn rail_icon_toggles_panel_and_persists_visibility() {
        let (mut app, path) = test_app();
        assert!(app.sidebar_visible);
        assert_eq!(app.sidebar_tab, SidebarTab::Sessions);

        // 另一个图标切页并保持展开。
        app.rail_click(SidebarTab::Tools);
        assert!(app.sidebar_visible);
        assert_eq!(app.sidebar_tab, SidebarTab::Tools);

        // 同一个图标再次点击折叠，页面保持。
        app.rail_click(SidebarTab::Tools);
        assert!(!app.sidebar_visible);
        assert_eq!(app.sidebar_tab, SidebarTab::Tools);
        assert!(!app.cfg.session_sidebar.visible);
        let saved = AppConfig::load(&path).unwrap();
        assert!(!saved.session_sidebar.visible);

        // 第三次点击重新展开同一页。
        app.rail_click(SidebarTab::Tools);
        assert!(app.sidebar_visible);
        assert_eq!(app.sidebar_tab, SidebarTab::Tools);
        assert!(app.cfg.session_sidebar.visible);
    }

    #[test]
    fn ssh_browser_icon_toggles_panel() {
        let (mut app, _path) = test_app();
        let session = app.cfg.ssh_sessions[0].clone();
        let mut tab = crate::tabs::Tab::new(
            99,
            "ssh",
            DEFAULT_COLS,
            DEFAULT_ROWS,
            SCROLLBACK,
            HighlightScheme::Default,
        );
        tab.kind = Some(SessionKind::Ssh);
        tab.status = ConnStatus::Open;
        tab.sftp = Some(crate::sftp_pane::SftpPane::new(session));
        app.tabs.push(tab);
        app.active = app.tabs.len() - 1;

        app.ssh_browser_click();
        assert!(app.sidebar_visible);
        assert_eq!(app.sidebar_tab, SidebarTab::SshBrowser);

        // 再点一次折叠，浏览器页保留，轨道仍在。
        app.ssh_browser_click();
        assert!(!app.sidebar_visible);
        assert_eq!(app.sidebar_tab, SidebarTab::SshBrowser);

        app.ssh_browser_click();
        assert!(app.sidebar_visible);
    }

    #[test]
    fn detached_tab_reattaches_and_dead_tab_closes() {
        let (mut app, _path) = test_app();
        let mut tab = crate::tabs::Tab::new(
            77,
            "serial",
            DEFAULT_COLS,
            DEFAULT_ROWS,
            SCROLLBACK,
            HighlightScheme::Default,
        );
        tab.kind = Some(SessionKind::Serial);
        tab.status = ConnStatus::Open;
        app.tabs.push(tab);
        app.active = 0;
        app.detach_tab(0);
        assert!(app.tabs[0].detached);
        assert_eq!(app.active, 0); // 无其它标签时保留下标，主窗口显示空态

        app.reattach_detached(0);
        assert!(!app.tabs[0].detached);
        assert_eq!(app.active, 0);

        // 分离期间断线的标签，关窗即移除。
        app.tabs[0].detached = true;
        app.tabs[0].status = ConnStatus::Closed("gone".into());
        app.reattach_detached(0);
        assert!(app.tabs.is_empty());
    }

    #[test]
    fn tab_insert_index_uses_visual_midlines() {
        // C# `TabReorderIndex.Resolve`：指针越过某标签中线即插入其前。
        let centers = [100.0, 220.0, 340.0];
        assert_eq!(tab_insert_index(50.0, &centers), 0);
        assert_eq!(tab_insert_index(100.0, &centers), 1, "恰在中线上插入其右侧");
        assert_eq!(tab_insert_index(200.0, &centers), 1);
        assert_eq!(tab_insert_index(300.0, &centers), 2);
        assert_eq!(tab_insert_index(500.0, &centers), 3);
    }

    #[test]
    fn tab_slide_ease_matches_csharp_cubic_out() {
        // C# `1 - (1 - p)^3`，120ms 内从起点滑到 0，端点精确落位。
        assert!((tab_slide_eased(0.0) - 0.0).abs() < 1e-6);
        assert!((tab_slide_eased(0.5) - 0.875).abs() < 1e-6);
        assert!((tab_slide_eased(1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn tab_kind_icons_match_csharp() {
        use crate::sidebar::SessionKind;
        // 字形/颜色出处：C# MainViewModel.cs KindIconGlyph / KindIconBrush
        assert_eq!(tab_kind_icon(Some(SessionKind::Ssh)).0, '\u{f084}');
        assert_eq!(tab_kind_icon(Some(SessionKind::Serial)).0, '\u{f1e6}');
        assert_eq!(tab_kind_icon(Some(SessionKind::Telnet)).0, '\u{f120}');
        assert_eq!(tab_kind_icon(Some(SessionKind::Tcp)).0, '\u{f0ac}');
        assert_eq!(tab_kind_icon(None).0, '\u{f108}'); // 本地终端 = C# Local
        assert_eq!(
            tab_kind_icon(Some(SessionKind::Ssh)).1,
            egui::Color32::from_rgb(0xf0, 0xb4, 0x29)
        );
        assert_eq!(
            tab_kind_icon(Some(SessionKind::Serial)).1,
            egui::Color32::from_rgb(0x43, 0xa0, 0x47)
        );
        assert_eq!(
            tab_kind_icon(Some(SessionKind::Telnet)).1,
            egui::Color32::from_rgb(0x00, 0x89, 0x7b)
        );
        assert_eq!(
            tab_kind_icon(Some(SessionKind::Tcp)).1,
            egui::Color32::from_rgb(0xf5, 0x7c, 0x00)
        );
        assert_eq!(
            tab_kind_icon(None).1,
            egui::Color32::from_rgb(0x60, 0x7d, 0x8b)
        );
    }

    #[test]
    fn zoom_terminal_font_clamps_and_persists() {
        let (mut app, _p) = test_app();
        app.new_tab_plain("local");
        let n_tabs = app.tabs.len();
        let base = app.fonts.size_px();
        // 步进 +1 并写回 config
        assert!(app.zoom_terminal_font(1));
        assert!((app.fonts.size_px() - (base + 1.0)).abs() < 1e-6);
        assert!((app.cfg.terminal.font_size - (base + 1.0) as f64).abs() < 1e-9);
        // 钳制上界 48
        for _ in 0..60 {
            app.zoom_terminal_font(1);
        }
        assert!((app.fonts.size_px() - 48.0).abs() < 1e-6);
        assert!(!app.zoom_terminal_font(1), "已到上界应返回 false");
        // 钳制下界 8
        for _ in 0..80 {
            app.zoom_terminal_font(-1);
        }
        assert!((app.fonts.size_px() - 8.0).abs() < 1e-6);
        assert!(!app.zoom_terminal_font(-1), "已到下界应返回 false");
        // 配置已落盘为 8
        let raw = std::fs::read_to_string(&app.cfg_path).unwrap();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v["terminal"]["fontSize"].as_f64(), Some(8.0));
        // tab 数量与连接状态不受缩放影响（本地 tab 未建立连接）
        assert_eq!(app.tabs.len(), n_tabs);
        assert!(
            app.tabs
                .iter()
                .all(|t| !matches!(t.status, ConnStatus::Open))
        );
    }

    #[test]
    fn cron_autostart_with_app() {
        let dir = std::env::temp_dir().join(format!("comtool-app-cron-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(
            &path,
            r#"{"servers":{"cron":{"cronExpression":"* * * * *","startWithApp":true}}}"#,
        )
        .unwrap();

        let cfg = AppConfig::load(&path).unwrap();
        let fonts = comtool_term::FontSet::load_system().expect("字体加载失败");
        let mut app = ComtoolApp::new(cfg, fonts, path);
        assert!(app.servers.row(ServerKind::Cron).running);
        app.servers.stop(ServerKind::Cron);
        assert!(!app.servers.row(ServerKind::Cron).running);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_window_open_flags() {
        let (mut app, _path) = test_app();
        assert!(!app.net_scan_open && !app.port_scan_open);
        app.open_network_scan_window();
        assert!(app.net_scan_open);
        app.open_port_scan_window();
        assert!(app.port_scan_open);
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

    fn empty_user_session() -> SshSession {
        SshSession {
            key: "@10.0.0.9:22".into(),
            host: "10.0.0.9".into(),
            port: 22,
            user: String::new(),
            alias: String::new(),
            ssh_key: String::new(),
            passwd_enc: String::new(),
            monitor: false,
            updated: 0,
            extra: Default::default(),
        }
    }

    #[test]
    fn empty_user_session_opens_login_prompt() {
        let (mut app, _p) = test_app();
        app.open_ssh_session(&empty_user_session());
        let prompt = app.ssh_prompt.as_ref().expect("应打开登录框");
        assert!(prompt.needs_username);
        assert_eq!(prompt.label(), "Login for 10.0.0.9:22");
        assert!(app.tabs.is_empty(), "补录用户名前不建 tab");
    }

    #[test]
    fn connect_dialog_empty_user_opens_login_prompt() {
        let (mut app, _p) = test_app();
        app.dialog.mode = DialogMode::Ssh;
        app.dialog.host = "10.0.0.9".into();
        app.dialog.ssh_port = "22".into();
        app.dialog.user.clear();
        app.dialog.password = "tmp".into();
        app.do_connect();
        let prompt = app.ssh_prompt.as_ref().expect("应打开登录框");
        assert!(prompt.needs_username);
        assert!(prompt.pending_dialog.is_some());
        assert_eq!(prompt.password.plain(), "tmp");
        assert!(!prompt.can_submit());
        assert!(app.tabs.is_empty());
    }

    #[test]
    fn login_username_rewrites_session_key_and_tabs() {
        let (mut app, _p) = test_app();
        app.cfg.ssh_sessions.push(empty_user_session());
        app.new_tab_plain("t");
        app.tabs[0].session_id = Some("@10.0.0.9:22".into());
        app.rewrite_ssh_session_key("@10.0.0.9:22", "alice@10.0.0.9:22", "alice");
        let saved = app
            .cfg
            .ssh_sessions
            .iter()
            .find(|s| s.key == "alice@10.0.0.9:22")
            .expect("应写回补录后的 key");
        assert_eq!(saved.user, "alice");
        assert!(
            app.cfg.ssh_sessions.iter().all(|s| s.key != "@10.0.0.9:22"),
            "旧空用户名 key 应移除"
        );
        assert_eq!(app.tabs[0].session_id.as_deref(), Some("alice@10.0.0.9:22"));
    }

    #[test]
    fn login_username_merges_into_existing_session() {
        let (mut app, _p) = test_app();
        app.cfg.ssh_sessions.push(empty_user_session());
        app.cfg.ssh_sessions.push(SshSession {
            key: "alice@10.0.0.9:22".into(),
            user: "alice".into(),
            ..empty_user_session()
        });
        app.rewrite_ssh_session_key("@10.0.0.9:22", "alice@10.0.0.9:22", "alice");
        assert_eq!(
            app.cfg
                .ssh_sessions
                .iter()
                .filter(|s| s.key == "alice@10.0.0.9:22")
                .count(),
            1,
            "目标 key 已存在时删除占位项，不产生重复 key"
        );
    }

    #[test]
    fn submit_login_requires_username() {
        let (mut app, _p) = test_app();
        let prompt = crate::ssh_password::SshPasswordPrompt::new(&empty_user_session());
        app.submit_ssh_login(prompt);
        let prompt = app.ssh_prompt.as_ref().expect("用户名为空时保留登录框");
        assert!(prompt.needs_username);
        assert!(app.tabs.is_empty());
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
    fn terminal_display_actions_update_tab_state() {
        let (mut app, _path) = test_app();
        let idx = app.new_tab_plain("local");
        let ctx = egui::Context::default();
        use crate::term_menu::Action;

        app.apply_term_menu_action_at(&ctx, idx, Action::ToggleReadOnly);
        assert!(app.tabs[idx].read_only);
        app.apply_term_menu_action_at(&ctx, idx, Action::ToggleScrollbar);
        assert!(!app.tabs[idx].scrollbar_visible);

        app.tabs[idx].term.write(b"hello\r\nworld\r\n");
        app.apply_term_menu_action_at(&ctx, idx, Action::ResetOutput);
        assert!(
            app.tabs[idx]
                .term
                .visible_text()
                .iter()
                .all(|line| line.trim().is_empty())
        );

        app.apply_term_menu_action_at(&ctx, idx, Action::ClearScrollback);
        assert_eq!(app.tabs[idx].term.history_size(), 0);

        app.apply_term_menu_action_at(&ctx, idx, Action::SetTitle);
        let dialog = app.title_dialog.as_ref().expect("标题对话框应打开");
        assert_eq!(dialog.tab_id, app.tabs[idx].id);
        assert_eq!(dialog.value, "local");
    }

    #[test]
    fn output_recording_is_single_terminal_and_toggles() {
        let (mut app, path) = test_app();
        let a = app.new_tab_plain("rec-a");
        let b = app.new_tab_plain("rec-b");

        app.toggle_output_recording(a);
        assert!(app.tabs[a].is_recording_output());
        app.tabs[a].record_output(b"first");

        // C# 同一时刻只录一个终端：开始录制 b 时自动停止 a。
        app.toggle_output_recording(b);
        assert!(!app.tabs[a].is_recording_output());
        assert!(app.tabs[b].is_recording_output());
        app.tabs[b].record_output(b"second");
        app.toggle_output_recording(b);
        assert!(!app.tabs[b].is_recording_output());

        let dir = path.parent().unwrap();
        let contents: Vec<Vec<u8>> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "log"))
            .map(|p| std::fs::read(p).unwrap())
            .collect();
        assert!(contents.iter().any(|c| c == b"first"));
        assert!(contents.iter().any(|c| c == b"second"));
    }

    #[cfg(not(windows))]
    #[test]
    fn copy_rtf_falls_back_to_plain_text_off_windows() {
        let (mut app, _path) = test_app();
        let ctx = egui::Context::default();
        let idx = app.new_tab_plain("rtf");
        app.tabs[idx].term.write(b"hello\r\nworld\r\n");
        app.tabs[idx].sel = Some(Selection {
            anchor: (0, 0),
            end: (4, 0),
        });
        app.apply_term_menu_action_at(&ctx, idx, crate::term_menu::Action::CopyRtf);
        let copied = ctx.output(|o| {
            o.commands
                .iter()
                .any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t.contains("hello")))
        });
        assert!(copied, "非 Windows 应退回纯文本剪贴板");
    }

    #[cfg(not(windows))]
    #[test]
    fn print_action_off_windows_logs_without_spawning() {
        let (mut app, _path) = test_app();
        let ctx = egui::Context::default();
        let idx = app.new_tab_plain("print");
        app.tabs[idx].term.write(b"hello\r\n");
        app.apply_term_menu_action_at(&ctx, idx, crate::term_menu::Action::Print);
        assert!(app.print_rx.is_none(), "非 Windows 不应起打印线程");
    }

    #[test]
    fn save_transcript_writes_full_scrollback() {
        let (mut app, path) = test_app();
        let idx = app.new_tab_plain("save-t");
        app.tabs[idx].term.write(b"alpha\r\nbeta\r\n");
        app.save_transcript(idx);

        let dir = path.parent().unwrap();
        let file = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|ext| ext == "txt"))
            .expect("应生成 .txt 文件");
        assert_eq!(std::fs::read_to_string(file).unwrap(), "alpha\nbeta\n");
    }

    #[test]
    fn event_log_action_opens_dialog_and_captures_keyboard() {
        let (mut app, _path) = test_app();
        let ctx = egui::Context::default();
        let idx = app.new_tab_plain("log");
        app.apply_term_menu_action_at(&ctx, idx, crate::term_menu::Action::EventLog);
        assert!(app.event_log_dialog.is_some());
        assert!(app.keyboard_captured());
    }

    #[test]
    fn special_command_on_local_tab_reports_unsupported() {
        let (mut app, _path) = test_app();
        let ctx = egui::Context::default();
        let idx = app.new_tab_plain("special");
        app.apply_term_menu_action_at(
            &ctx,
            idx,
            crate::term_menu::Action::SpecialCommand(crate::tabs::SPECIAL_TOP[1]),
        );
        let dialog = app.error_dialog.as_ref().expect("不支持时应弹错误框");
        assert!(dialog.message.contains("SIGINT"));
        assert!(app.keyboard_captured());
    }

    #[test]
    fn fullscreen_toggle_tracks_state() {
        let (mut app, _path) = test_app();
        let ctx = egui::Context::default();
        assert!(!app.fullscreen);
        app.toggle_fullscreen(&ctx);
        assert!(app.fullscreen);
        app.toggle_fullscreen(&ctx);
        assert!(!app.fullscreen);
    }

    #[test]
    fn status_text_variants() {
        assert_eq!(status_text(&ConnStatus::Open), "已连接");
        assert_eq!(status_text(&ConnStatus::Connecting), "连接中…");
        assert_eq!(status_text(&ConnStatus::Closed(String::new())), "未连接");
        assert_eq!(status_text(&ConnStatus::Closed("x".into())), "断开/失败: x");
    }
}
