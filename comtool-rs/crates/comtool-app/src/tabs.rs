//! 标签页状态（纯逻辑，无 UI 依赖，可 headless 单测）。
//!
//! 每个 Tab 持有独立的 Term / CjkOffset / 连接，切 tab 只换 active 下标，
//! 不销毁任何内容（对齐 C# 版：切 tab 不丢终端状态）。
//!
//! 与 plan 接口的偏差：`fonts: FontSet` 从 Tab 上移到 ComtoolApp 共享
//! （FontSet 加载的字体字节按 'static 泄漏，每 tab 一份会重复泄漏 17MB CJK 字体）。

use comtool_conn::{Conn, ConnStatus, LineEndingFilter, LineEndingOptions};
use comtool_term::{CjkOffset, HighlightScheme, Key, Modifiers, Term, key_to_bytes};
use comtool_zmodem::TransferResult;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::sidebar::SessionKind;
use crate::sftp_pane::SftpPane;
use crate::zmodem_tab::TabZmodem;

/// 拖拽选区（可见区格子坐标，含两端）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: (u16, u16), // (col, row)
    pub end: (u16, u16),
}

/// 拖动选区的粒度（MobaXterm 选中习惯）：双击后按词、三击后按行，
/// 单击清除选区时回到按字符。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelMode {
    #[default]
    Char,
    Word,
    Line,
}

/// 双击/三击选中后的锚点，供后续拖动按词、按行扩展。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelAnchor {
    pub mode: SelMode,
    /// 双击/三击所在行。
    pub row: u16,
    /// `SelMode::Word` 下锚点词的列区间（含两端）；其它粒度不用。
    pub word: (u16, u16),
}

/// 「录制终端输出到文件」的活动记录（C# `_recordingStream` 的标签级等价物）。
pub struct OutputRecord {
    pub path: PathBuf,
    file: std::fs::File,
    pub bytes: u64,
}

impl Selection {
    /// 归一化：返回 (min_row..=max_row, 每行 col 区间已按 min/max 处理) 的边界行
    pub fn rows(&self) -> (u16, u16) {
        let (a, b) = (self.anchor.1, self.end.1);
        (a.min(b), a.max(b))
    }

    /// 该行的列区间（含两端）。跨行选区按「线性选区」处理：首行从按下列到行尾，
    /// 末行从行首到松开列，中间各行整行；同一行时取两端的较小/较大列。
    ///
    /// 返回 `u16::MAX` 表示「到行尾」，由调用方按终端列数钳制。
    pub fn cols(&self, row: u16) -> Option<(u16, u16)> {
        let (r0, r1) = self.rows();
        if row < r0 || row > r1 {
            return None;
        }
        if r0 == r1 {
            let (a, b) = (self.anchor.0, self.end.0);
            return Some((a.min(b), a.max(b)));
        }
        // 上边界取行号较小一端，下边界取行号较大一端；与拖拽方向无关。
        let (top_col, bottom_col) = if self.anchor.1 <= self.end.1 {
            (self.anchor.0, self.end.0)
        } else {
            (self.end.0, self.anchor.0)
        };
        if row == r0 {
            Some((top_col, u16::MAX))
        } else if row == r1 {
            Some((0, bottom_col))
        } else {
            Some((0, u16::MAX))
        }
    }
}

/// 一条「特殊命令」（C# `SpecialCommandDef`）。
///
/// `ssh_signal` 为 RFC 4254 信号名；`ctrl_byte` 是串口/TCP/Telnet 的等价控制
/// 字节；`is_break` 表示硬件断流。Break 的 `ssh_signal` 仍填 `"BREAK"`，与
/// C# 表一致，但 russh 0.65 没有 break 请求 API，SSH 会话下该项不启用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecialCommand {
    pub label: &'static str,
    pub ssh_signal: Option<&'static str>,
    pub ctrl_byte: Option<u8>,
    pub is_break: bool,
}

/// 「特殊命令」子菜单顶层 5 项（C# `SpecialCommands.TopLevel`）。
pub const SPECIAL_TOP: [SpecialCommand; 5] = [
    SpecialCommand {
        label: "Break",
        ssh_signal: Some("BREAK"),
        ctrl_byte: None,
        is_break: true,
    },
    SpecialCommand {
        label: "SIGINT（中断）",
        ssh_signal: Some("INT"),
        ctrl_byte: Some(0x03),
        is_break: false,
    },
    SpecialCommand {
        label: "SIGTERM（终止）",
        ssh_signal: Some("TERM"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGKILL（强制结束）",
        ssh_signal: Some("KILL"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGHUP（挂断）",
        ssh_signal: Some("HUP"),
        ctrl_byte: None,
        is_break: false,
    },
];

/// 「更多信号」子菜单（C# `SpecialCommands.More`）。
pub const SPECIAL_MORE: [SpecialCommand; 14] = [
    SpecialCommand {
        label: "SIGABRT（中止）",
        ssh_signal: Some("ABRT"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGALRM（闹钟）",
        ssh_signal: Some("ALRM"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGCONT（继续）",
        ssh_signal: Some("CONT"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGSTOP（停止）",
        ssh_signal: Some("STOP"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGTSTP（暂停）",
        ssh_signal: Some("TSTP"),
        ctrl_byte: Some(0x1A),
        is_break: false,
    },
    SpecialCommand {
        label: "SIGTTIN（终端输入）",
        ssh_signal: Some("TTIN"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGTTOU（终端输出）",
        ssh_signal: Some("TTOU"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGURG（紧急）",
        ssh_signal: Some("URG"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGUSR1（用户 1）",
        ssh_signal: Some("USR1"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGUSR2（用户 2）",
        ssh_signal: Some("USR2"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGVTALRM（虚拟闹钟）",
        ssh_signal: Some("VTALRM"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGXCPU（CPU 超限）",
        ssh_signal: Some("XCPU"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGXFSZ（文件大小超限）",
        ssh_signal: Some("XFSZ"),
        ctrl_byte: None,
        is_break: false,
    },
    SpecialCommand {
        label: "SIGQUIT（注销）",
        ssh_signal: Some("QUIT"),
        ctrl_byte: Some(0x1C),
        is_break: false,
    },
];

/// 该命令对给定会话类型是否可用（C# `SpecialCommands.IsAvailable`）。
///
/// 与 C# 的唯一差异：SSH 会话不启用 Break，因 russh 0.65 未提供 RFC 4335
/// `break` 通道请求；其余矩阵逐项一致。
pub fn special_available(def: &SpecialCommand, kind: Option<SessionKind>) -> bool {
    match kind {
        Some(SessionKind::Ssh) => def.ssh_signal.is_some() && !def.is_break,
        Some(SessionKind::Serial) => def.is_break || def.ctrl_byte.is_some(),
        Some(SessionKind::Tcp | SessionKind::Telnet) => def.ctrl_byte.is_some(),
        None => false,
    }
}

/// C# `SessionKind` 枚举名（事件日志用）。
pub fn session_kind_name(kind: Option<SessionKind>) -> &'static str {
    match kind {
        Some(SessionKind::Ssh) => "Ssh",
        Some(SessionKind::Serial) => "Serial",
        Some(SessionKind::Tcp) => "Tcp",
        Some(SessionKind::Telnet) => "Telnet",
        None => "Local",
    }
}

/// 状态栏文案；调用方应先试 `Conn::status_line()`，取不到再用本函数。
pub fn status_text(status: &ConnStatus) -> String {
    match status {
        ConnStatus::Open => "已连接".into(),
        ConnStatus::Connecting => "连接中…".into(),
        ConnStatus::Closed(m) => {
            if m.is_empty() {
                "未连接".into()
            } else {
                format!("断开/失败: {m}")
            }
        }
    }
}

/// 状态条提示的语义色（C# `StatusInfoBrush` / `StatusWarningBrush` /
/// `StatusErrorBrush` / `StatusProgressBrush`：绿 / 橙 / 红 / 蓝）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Warning,
    Error,
    Progress,
}

/// 底部状态条的一行提示；`until` 为 None 时一直显示，直到被替换或清除。
#[derive(Clone, Debug)]
pub struct StatusNotice {
    pub text: String,
    pub kind: NoticeKind,
    pub until: Option<Instant>,
}

/// SSH/Telnet 停止屏上三个按键请求（由 app 消费）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopAction {
    Close,
    Restart,
    Save,
}

/// 停止屏文案（MobaXterm `SessionStoppedBehavior.PromptText` 的中文版）。
///
/// 前三行与 MobaXterm 的 `Session stopped` / `Press <return>…` / `Press R…` /
/// `Press S…` 一一对应；`R`/`S` 接受大小写（见 `term_view::handle_key`）。
pub const STOP_SCREEN_TEXT: &str =
    "\r\n会话已停止\r\n按 Enter 关闭标签\r\n按 R 重新连接\r\n按 S 保存终端输出\r\n";

/// 断线后「按 R 重新连接」所需的会话副本。
///
/// 存的是创建标签时实际用于连接的副本：本次手输、未勾选「记住密码」的密码
/// 只存在于这份内存副本（`passwd_enc` 为进程内加密值），不会写回配置文件。
#[derive(Clone)]
pub enum ReopenSession {
    Ssh(comtool_core::SshSession),
    Telnet(comtool_core::TelnetSession),
}

/// 串口断线后的自动重连退避（C# `SerialTabState.ReconnectAttempts` /
/// `NextReconnectAt` 的等价状态）。
pub struct SerialReconnect {
    /// 已失败的尝试次数；成功或手动重连时清零。
    pub attempts: u32,
    /// 下一次允许尝试的时刻；None = 立即可试。
    pub due: Option<Instant>,
    /// 后台打开串口的返回值通道；None = 没有在途尝试。
    pub pending: Option<std::sync::mpsc::Receiver<Result<Box<dyn Conn>, String>>>,
}

impl Default for SerialReconnect {
    fn default() -> Self {
        Self::new()
    }
}

impl SerialReconnect {
    pub fn new() -> Self {
        Self {
            attempts: 0,
            due: None,
            pending: None,
        }
    }

    /// 一次打开失败：累计次数并按 C# 规则排下一次（前 5 次 2 s，之后 5 s）。
    pub fn mark_failed(&mut self, now: Instant) {
        self.attempts = self.attempts.saturating_add(1);
        self.due = Some(now + serial_retry_delay(self.attempts));
        self.pending = None;
    }

    /// 已经到点且没有在途尝试。
    pub fn is_due(&self, now: Instant) -> bool {
        self.pending.is_none() && self.due.is_none_or(|at| now >= at)
    }

    /// 端口暂不在系统中：延后下一次检查，避免 `due` 已过导致每帧空转。
    pub fn defer(&mut self, now: Instant, delay: Duration) {
        self.due = Some(now + delay);
    }

    /// 手动立即重试：清零退避。
    pub fn retry_now(&mut self) {
        self.attempts = 0;
        self.due = None;
        self.pending = None;
    }

    /// 连接恢复：结束重连流程并清零计数。
    pub fn finish_success(&mut self) {
        self.attempts = 0;
        self.due = None;
        self.pending = None;
    }
}

/// 串口重连退避：前 5 次每 2 s，之后每 5 s（C# `TryReconnectSerial`）。
pub fn serial_retry_delay(attempts: u32) -> Duration {
    if attempts <= 5 {
        Duration::from_secs(2)
    } else {
        Duration::from_secs(5)
    }
}

/// 是否允许发起下一次串口重连：端口枚举失败时按「未知」放行，
/// 枚举成功时端口必须仍在列表中（C# `ApplyPortScan` 的 `current.Contains`）。
pub fn serial_retry_allowed(scan_succeeded: bool, port_present: bool) -> bool {
    !scan_succeeded || port_present
}

pub struct Tab {
    pub id: u64,
    pub title: String,
    /// 所属会话 id（M2-WP1）：串口 = 归一 port（小写），SSH = `user@host:port` key；
    /// 本地空 tab 为 None。侧栏状态映射 / 移除会话连带关 tab 都按此字段。
    pub session_id: Option<String>,
    /// 会话类型（C# `SessionItem.Kind`），供标签条类型图标；本地终端 = None（C# `Local`）。
    pub kind: Option<SessionKind>,
    /// 终端仿真核心（grid + 光标 + 历史）。
    pub term: Term,
    /// CJK ink 居中偏移缓存。
    pub off: CjkOffset,
    /// 选区（None = 无）。
    pub sel: Option<Selection>,
    /// 双击/三击选中后的拖动粒度与锚点；单击清除时一起复位。
    pub sel_anchor: Option<SelAnchor>,
    /// 活动连接（串口或 SSH）；None = 未连接。
    pub conn: Option<Box<dyn Conn>>,
    /// 连接状态。
    pub status: ConnStatus,
    /// 曾成功进入 Open：区分「首次连接失败」（不显示停止屏）与「连上后断开」。
    pub ever_open: bool,
    /// SSH/Telnet 停止屏已显示：期间只接受 Enter / R / S。
    pub stop_screen: bool,
    /// 停止屏按键请求，由 app 每帧消费。
    pub stop_action: Option<StopAction>,
    /// 本次连接使用的会话副本（含本次手输、未落盘的密码），供 R 重连。
    pub reopen: Option<ReopenSession>,
    /// 正在按 R 重连：连接 Open 后结束停止屏，Closed 后显示失败原因。
    pub restart_pending: bool,
    /// 串口断线自动重连状态；None = 不在重连流程。
    pub serial_reconnect: Option<SerialReconnect>,
    /// 底部状态条临时提示（断开、重连中、重连成功等）。
    pub notice: Option<StatusNotice>,
    /// 行尾仿真（每连接一份，跨读块保留待决 CR）。
    pub line_ending: LineEndingFilter,
    /// Zmodem 检测/会话状态（每 tab 独立）。
    pub zmodem: TabZmodem,
    /// 已完成的 Zmodem 传输结果（由 app 取走做保存对话框/状态提示）。
    pub zmodem_results: Vec<TransferResult>,
    /// SFTP 面板状态（仅 SSH tab；M2-WP5）。drop 即断开 SFTP 连接。
    pub sftp: Option<SftpPane>,
    /// 该 SSH 会话是否启用远程监控（持久化在 `sshSessions[].monitor`）。
    pub monitor_enabled: bool,
    /// SSH 首次连上后已自动切到浏览器页（只做一次）。
    pub ssh_browser_auto_opened: bool,
    /// 串口参数快照：标签右键「Reconnect now」按此重新打开（C# `SerialTabState.Config`）。
    pub serial: Option<comtool_core::SerialParams>,
    /// 标签已分离为独立窗口（C# `_detachedTabs`）：主窗口标签条与内容区跳过该标签。
    pub detached: bool,
    /// 只读终端（C# `IsReadOnlyTerminal`）：拦截键盘输入，选择/复制/滚动照常。
    pub read_only: bool,
    /// 终端滚动条是否显示（C# 默认 16px 常显，可在「终端显示」菜单切换）。
    pub scrollbar_visible: bool,
    /// 终端输出录制文件（C# `_recordingTerminal`/`_recordingStream`）。
    pub output_record: Option<OutputRecord>,
    /// 滚轮折算的不足一行余量（C# `_wheelResidual`），换向时清零。
    pub wheel_residual: f32,
}

impl Tab {
    pub fn new(
        id: u64,
        title: &str,
        cols: u16,
        rows: u16,
        scrollback: u32,
        scheme: HighlightScheme,
    ) -> Self {
        let mut term = Term::new(cols, rows, scrollback);
        term.set_highlight_scheme(scheme);
        Tab {
            id,
            title: title.to_string(),
            session_id: None,
            kind: None,
            term,
            off: CjkOffset::new(),
            sel: None,
            sel_anchor: None,
            conn: None,
            status: ConnStatus::Closed(String::new()),
            ever_open: false,
            stop_screen: false,
            stop_action: None,
            reopen: None,
            restart_pending: false,
            serial_reconnect: None,
            notice: None,
            line_ending: LineEndingFilter::default(),
            zmodem: TabZmodem::new(),
            zmodem_results: Vec::new(),
            sftp: None,
            monitor_enabled: false,
            ssh_browser_auto_opened: false,
            serial: None,
            detached: false,
            read_only: false,
            scrollbar_visible: true,
            output_record: None,
            wheel_residual: 0.0,
        }
    }

    /// 更新行尾仿真开关（不丢已扣留的 `\r`，与 C# 共享开关对象同语义）。
    pub fn set_line_ending_options(&mut self, options: LineEndingOptions) {
        self.line_ending.set_options(options);
    }

    /// 是否正在把该标签的终端输出写入文件。
    pub fn is_recording_output(&self) -> bool {
        self.output_record.is_some()
    }

    /// 开始录制（截断同名文件，与 C# `FileMode.Create` 一致）。
    pub fn start_output_record(&mut self, path: &Path) -> std::io::Result<()> {
        let file = std::fs::File::create(path)?;
        self.output_record = Some(OutputRecord {
            path: path.to_path_buf(),
            file,
            bytes: 0,
        });
        Ok(())
    }

    /// 停止录制并返回 (文件路径, 已写字节数)。
    pub fn stop_output_record(&mut self) -> Option<(PathBuf, u64)> {
        self.output_record
            .take()
            .map(|record| (record.path, record.bytes))
    }

    /// 把送给终端仿真的字节追加写盘；写失败时停止录制并记入运行日志。
    pub fn record_output(&mut self, bytes: &[u8]) {
        let mut failed = None;
        if let Some(record) = self.output_record.as_mut() {
            match record.file.write_all(bytes) {
                Ok(()) => record.bytes += bytes.len() as u64,
                Err(e) => failed = Some((record.path.clone(), e)),
            }
        }
        if let Some((path, e)) = failed {
            self.output_record = None;
            crate::event_log::log(&format!(
                "录制终端输出写入失败：{}（{e}）",
                path.display()
            ));
        }
    }

    /// 复制全部：完整回滚缓冲 + 可见区的纯文本（C#「复制全部」）。
    pub fn copy_all_text(&mut self) -> String {
        let (cols, rows) = self.term.size();
        if cols > 0 && rows > 0 {
            self.sel = Some(Selection {
                anchor: (0, 0),
                end: (cols - 1, rows - 1),
            });
            self.sel_anchor = None;
        }
        self.term.transcript()
    }

    /// 「保存到文件」的文本：完整回滚缓冲 + 可见区，逐行以 `\n` 结尾
    /// （C# `TerminalTranscript.Capture`；末尾空白行已省略）。
    pub fn transcript_for_save(&self) -> String {
        let mut text = self.term.transcript();
        if !text.is_empty() {
            text.push('\n');
        }
        text
    }

    /// 消费连接接收队列到终端（非阻塞 drain）。返回本次写入字节数。
    ///
    /// 终端可能产生需要回写给对端的应答（Windows ConPTY 的 `ESC[6n` 光标查询，
    /// 不应答则本地 shell 不启动），在这里立刻写回。
    pub fn pump_rx(&mut self) -> usize {
        self.pump_rx_budget(usize::MAX).0
    }

    /// 同 [`Self::pump_rx`]，但本次最多写入 `budget` 字节到达终端。
    ///
    /// 返回（写入字节数，是否因预算耗尽提前停止）。`budget` 为 0 时本帧不读，
    /// 但也不声称有积压，避免调用方空转重绘。超前的块留在通道里，下一帧继续，
    /// 字节顺序与 Zmodem/行尾过滤的跨块状态都不受影响。
    pub fn pump_rx_budget(&mut self, budget: usize) -> (usize, bool) {
        let mut n = 0usize;
        let mut truncated = false;
        let mut to_record: Vec<u8> = Vec::new();
        if let Some(conn) = self.conn.as_ref() {
            let rx = conn.rx();
            let mut transformed = Vec::new();
            if budget > 0 {
                while let Ok(chunk) = rx.try_recv() {
                    let terminal = self.zmodem.feed(&chunk);
                    if !terminal.is_empty() {
                        transformed.clear();
                        self.line_ending.transform(&terminal, &mut transformed);
                        if !transformed.is_empty() {
                            self.term.write(&transformed);
                            to_record.extend_from_slice(&transformed);
                            n += transformed.len();
                        }
                    }
                    if n >= budget {
                        truncated = true;
                        break;
                    }
                }
            }
            for chunk in self.zmodem.take_out() {
                conn.tx(&chunk);
            }
            let trailing = self.zmodem.poll();
            if !trailing.is_empty() {
                transformed.clear();
                self.line_ending.transform(&trailing, &mut transformed);
                if !transformed.is_empty() {
                    self.term.write(&transformed);
                    to_record.extend_from_slice(&transformed);
                    n += transformed.len();
                }
            }
            self.zmodem_results.extend(self.zmodem.take_results());
            let replies = self.term.take_pty_writes();
            if !replies.is_empty() {
                conn.tx(&replies);
            }
        }
        if !to_record.is_empty() {
            self.record_output(&to_record);
        }
        (n, truncated)
    }

    /// 取消 Zmodem 传输：写一次与 C# 相同的取消序列。
    pub fn cancel_zmodem(&mut self) {
        if let Some(sequence) = self.zmodem.cancel()
            && let Some(conn) = self.conn.as_ref()
        {
            conn.tx(&sequence);
        }
    }

    /// 同步连接状态（UI 每帧调用，状态变化时返回 true）。
    pub fn sync_status(&mut self) -> bool {
        let Some(s) = self.conn.as_ref().map(|conn| conn.status()) else {
            return false;
        };
        let changed = self.status != s;
        self.status = s;
        let open = matches!(self.status, ConnStatus::Open);
        let closed = matches!(self.status, ConnStatus::Closed(_));
        if open {
            self.ever_open = true;
        }
        // 连接结束：结算行尾仿真扣留的裸 CR（C# `LineEndingStream` 的 EOF 分支）。
        if changed && closed {
            let mut out = Vec::new();
            self.line_ending.finish(&mut out);
            if !out.is_empty() {
                self.term.write(&out);
            }
        }
        if changed {
            crate::event_log::log(&format!(
                "[{}] 连接状态：{}",
                self.title,
                status_text(&self.status)
            ));
            if closed {
                self.on_disconnected();
            }
        }
        changed
    }

    /// 连接断开后的会话态：SSH/Telnet 写停止屏，串口进入自动重连。
    fn on_disconnected(&mut self) {
        let reason = match &self.status {
            ConnStatus::Closed(m) => m.clone(),
            _ => String::new(),
        };
        if !self.ever_open {
            // 首次连接就没成功：没有可停止的会话，只在状态条给出原因。
            let text = if reason.is_empty() {
                "连接失败".to_string()
            } else {
                format!("连接失败：{reason}")
            };
            self.set_notice(text, NoticeKind::Error, None);
            return;
        }
        match self.kind {
            Some(SessionKind::Ssh | SessionKind::Telnet) => {
                if !self.stop_screen {
                    self.stop_screen = true;
                    self.term.write(STOP_SCREEN_TEXT.as_bytes());
                    self.term.scroll_to_offset(0);
                }
                self.set_notice("会话已停止", NoticeKind::Warning, None);
            }
            Some(SessionKind::Serial) => {
                self.serial_reconnect
                    .get_or_insert_with(SerialReconnect::new);
                self.set_notice(
                    format!("连接已断开：{}", self.title),
                    NoticeKind::Warning,
                    None,
                );
            }
            _ => {}
        }
    }

    /// 设置底部状态条提示；`ttl` 到期后自动收起。
    pub fn set_notice(&mut self, text: impl Into<String>, kind: NoticeKind, ttl: Option<Duration>) {
        self.notice = Some(StatusNotice {
            text: text.into(),
            kind,
            until: ttl.map(|d| Instant::now() + d),
        });
    }

    /// 状态条提示是否仍在显示期内（None/过期 = 不占高度）。
    pub fn notice_active(&self, now: Instant) -> bool {
        self.notice
            .as_ref()
            .is_some_and(|n| n.until.is_none_or(|until| now < until))
    }

    /// 轮询 R 重连结果：`Some(true)` 已恢复，`Some(false)` 失败，`None` 进行中。
    pub fn poll_restart(&mut self) -> Option<bool> {
        if !self.restart_pending {
            return None;
        }
        let status = self
            .conn
            .as_ref()
            .map(|conn| conn.status())
            .unwrap_or_else(|| ConnStatus::Closed("连接已关闭".into()));
        match status {
            ConnStatus::Open => {
                self.restart_pending = false;
                self.stop_screen = false;
                self.stop_action = None;
                // 对应 C# `TerminalView.ClearScreen()`（`ESC[H ESC[2J ESC[3J`）：
                // 3J 连回滚一起清。只清可见屏时，旧停止屏仍留在回滚里，底部状态条
                // 收起后终端长高 2 行会把它们拉回顶部，看起来像重连后残留。
                self.term.write(b"\x1b[H\x1b[2J\x1b[3J");
                // SFTP 抽屉跟着新连接重新握手；未打开过时不做事。
                if let Some(pane) = self.sftp.as_mut() {
                    pane.reconnect_after_ssh_restart();
                }
                self.set_notice("已连接", NoticeKind::Info, Some(Duration::from_secs(3)));
                Some(true)
            }
            ConnStatus::Closed(m) => {
                self.restart_pending = false;
                let text = if m.is_empty() {
                    "重连失败".to_string()
                } else {
                    format!("重连失败：{m}")
                };
                self.set_notice(text, NoticeKind::Error, None);
                Some(false)
            }
            ConnStatus::Connecting => None,
        }
    }

    /// 选区文本（行首尾空白不去除，保留列对齐）。
    pub fn selection_text(&self) -> Option<String> {
        let sel = self.sel?;
        let lines = self.term.visible_text();
        let (r0, r1) = sel.rows();
        let mut out = String::new();
        for (i, line) in lines.iter().enumerate() {
            let r = i as u16;
            if r < r0 || r > r1 {
                continue;
            }
            if let Some((c0, c1)) = sel.cols(r) {
                // 宽字符感知：按可见宽度截取（c1 含）
                let chars: Vec<char> = line.chars().collect();
                let mut w = 0usize;
                let mut start = None;
                let mut end = None;
                for (j, ch) in chars.iter().enumerate() {
                    let cw = if ch.is_ascii() { 1 } else { 2 };
                    if start.is_none() && w + cw > c0 as usize {
                        start = Some(j);
                    }
                    if w > c1 as usize {
                        end = Some(j);
                        break;
                    }
                    w += cw;
                }
                if let (Some(s), Some(e)) = (start, end) {
                    let seg: String = chars[s..e.min(chars.len())].iter().collect();
                    out.push_str(&seg);
                } else if let Some(s) = start {
                    out.push_str(&chars[s..].iter().collect::<String>());
                }
            }
            out.push('\n');
        }
        out.pop();
        Some(out)
    }

    /// 选区 RTF（保留逐格前景/背景色）；无选区时返回 `None`。
    pub fn selection_rtf(&self, font_px: f32, font_family: &str) -> Option<String> {
        let sel = self.sel?;
        let lines = self.term.visible_lines();
        crate::term_rtf::build_rtf(
            &lines,
            &sel,
            self.term.default_fg(),
            self.term.default_bg(),
            font_px,
            font_family,
        )
    }

    /// egui 按键 → xterm 字节并发送（无连接时本地回显）。
    pub fn send_key(&mut self, key: Key, mods: Modifiers) {
        // 传输期间前端按键不属于 ZMODEM 字节流（C# `ZmodemStream.Write` 同样忽略）。
        if self.zmodem.is_active() {
            return;
        }
        // 串口断线重连中：连接已释放，不能本地回显（那是「没连上也能打字」的假象）。
        if self.serial_reconnect.is_some() {
            return;
        }
        let bytes = key_to_bytes(key, mods);
        if !bytes.is_empty() {
            if let Some(conn) = self.conn.as_ref() {
                conn.tx(&bytes);
            } else {
                self.term.write(&bytes);
            }
            // 终端惯例：输入即回到底部跟随最新输出，即使此前滚到了历史。
            self.term.scroll_to_offset(0);
        }
    }

    /// 任意文本（可打印输入/粘贴）→ 字节。
    pub fn send_text(&mut self, s: &str) {
        if self.zmodem.is_active() || self.serial_reconnect.is_some() {
            return;
        }
        let bytes = s.as_bytes();
        if let Some(conn) = self.conn.as_ref() {
            conn.tx(bytes);
        } else {
            self.term.write(bytes);
        }
        if !bytes.is_empty() {
            self.term.scroll_to_offset(0);
        }
    }

    /// 派发一条特殊命令（C# `DispatchSpecialCommandAsync`）。返回是否已发送：
    /// SSH 走协议信号；串口 Break 走硬件断流；控制字节经连接发送。
    pub fn send_special(&self, def: &SpecialCommand) -> bool {
        let Some(kind) = self.kind else {
            return false;
        };
        let Some(conn) = self.conn.as_ref() else {
            return false;
        };
        match kind {
            SessionKind::Ssh => {
                if def.is_break {
                    conn.send_break().is_ok()
                } else if let Some(signal) = def.ssh_signal {
                    conn.send_signal(signal).is_ok()
                } else {
                    false
                }
            }
            SessionKind::Serial if def.is_break => conn.send_break().is_ok(),
            SessionKind::Serial | SessionKind::Tcp | SessionKind::Telnet => {
                match def.ctrl_byte {
                    Some(byte) => {
                        conn.tx(&[byte]);
                        true
                    }
                    None => false,
                }
            }
        }
    }
}

/// 测试用内存连接：`rx` 侧挂到 [`Tab`]，测试端持 `tx` 直接向队列注入数据，
/// `sent` 记录回写给对端的字节。`tabs` 与 `term_view` 的测试共用。
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use std::sync::{Arc, Mutex, mpsc};

    pub(crate) struct LoopConn {
        rx: mpsc::Receiver<Vec<u8>>,
        pub(crate) sent: Arc<Mutex<Vec<u8>>>,
    }

    impl Conn for LoopConn {
        fn kind(&self) -> &'static str {
            "loop"
        }
        fn rx(&self) -> &mpsc::Receiver<Vec<u8>> {
            &self.rx
        }
        fn tx(&self, bytes: &[u8]) {
            self.sent.lock().unwrap().extend_from_slice(bytes);
        }
        fn status(&self) -> ConnStatus {
            ConnStatus::Open
        }
        fn close(&mut self) {}
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn loop_conn() -> (LoopConn, mpsc::Sender<Vec<u8>>, Arc<Mutex<Vec<u8>>>) {
        let (tx, rx) = mpsc::channel();
        let sent = Arc::new(Mutex::new(Vec::new()));
        (
            LoopConn {
                rx,
                sent: Arc::clone(&sent),
            },
            tx,
            sent,
        )
    }

    /// 状态固定的连接：测试断线/重连状态机时替代真实传输。
    pub(crate) struct StaticConn {
        rx: mpsc::Receiver<Vec<u8>>,
        status: ConnStatus,
    }

    impl Conn for StaticConn {
        fn kind(&self) -> &'static str {
            "static"
        }
        fn rx(&self) -> &mpsc::Receiver<Vec<u8>> {
            &self.rx
        }
        fn tx(&self, _bytes: &[u8]) {}
        fn status(&self) -> ConnStatus {
            self.status.clone()
        }
        fn close(&mut self) {}
    }

    pub(crate) fn static_conn(status: ConnStatus) -> StaticConn {
        let (_tx, rx) = mpsc::channel();
        StaticConn { rx, status }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::loop_conn as make_loop;
    use super::*;
    use comtool_conn::ConnStatus;
    use std::sync::{Arc, Mutex, mpsc};

    /// 记录特殊命令的 mock：信号、Break 与普通发送分别留痕。
    struct SpecialConn {
        rx: mpsc::Receiver<Vec<u8>>,
        signals: Arc<Mutex<Vec<String>>>,
        breaks: Arc<Mutex<usize>>,
        sent: Arc<Mutex<Vec<u8>>>,
        break_ok: bool,
    }

    #[derive(Clone, Default)]
    struct SpecialTrace {
        signals: Arc<Mutex<Vec<String>>>,
        breaks: Arc<Mutex<usize>>,
        sent: Arc<Mutex<Vec<u8>>>,
    }

    impl Conn for SpecialConn {
        fn kind(&self) -> &'static str {
            "special"
        }
        fn rx(&self) -> &mpsc::Receiver<Vec<u8>> {
            &self.rx
        }
        fn tx(&self, bytes: &[u8]) {
            self.sent.lock().unwrap().extend_from_slice(bytes);
        }
        fn send_signal(&self, name: &str) -> Result<(), String> {
            self.signals.lock().unwrap().push(name.to_string());
            Ok(())
        }
        fn send_break(&self) -> Result<(), String> {
            *self.breaks.lock().unwrap() += 1;
            if self.break_ok {
                Ok(())
            } else {
                Err("break unsupported".into())
            }
        }
        fn status(&self) -> ConnStatus {
            ConnStatus::Open
        }
        fn close(&mut self) {}
    }

    fn make_special(break_ok: bool) -> (SpecialConn, SpecialTrace) {
        let (_tx, rx) = mpsc::channel();
        let trace = SpecialTrace::default();
        (
            SpecialConn {
                rx,
                signals: Arc::clone(&trace.signals),
                breaks: Arc::clone(&trace.breaks),
                sent: Arc::clone(&trace.sent),
                break_ok,
            },
            trace,
        )
    }

    #[test]
    fn special_signals_and_break_route_to_connection() {
        let mut tab = Tab::new(1, "t", 80, 24, 100, HighlightScheme::Default);
        let (conn, trace) = make_special(true);
        tab.conn = Some(Box::new(conn));
        tab.kind = Some(SessionKind::Ssh);

        assert!(tab.send_special(&SPECIAL_TOP[2]), "SIGTERM 应发往 SSH");
        assert_eq!(trace.signals.lock().unwrap().as_slice(), ["TERM"]);
        assert!(tab.send_special(&SPECIAL_MORE[9]), "SIGUSR2 应发往 SSH");
        assert_eq!(trace.signals.lock().unwrap().as_slice(), ["TERM", "USR2"]);

        // SSH Break：russh 无 break 请求，连接返回 Err。
        let (conn, trace) = make_special(false);
        tab.conn = Some(Box::new(conn));
        assert!(!tab.send_special(&SPECIAL_TOP[0]));
        assert_eq!(*trace.breaks.lock().unwrap(), 1);

        // 串口 Break：走硬件断流。
        let (conn, trace) = make_special(true);
        tab.conn = Some(Box::new(conn));
        tab.kind = Some(SessionKind::Serial);
        assert!(tab.send_special(&SPECIAL_TOP[0]));
        assert_eq!(*trace.breaks.lock().unwrap(), 1);
    }

    #[test]
    fn special_ctrl_bytes_follow_session_kind() {
        for kind in [
            SessionKind::Serial,
            SessionKind::Tcp,
            SessionKind::Telnet,
        ] {
            let mut tab = Tab::new(1, "t", 80, 24, 100, HighlightScheme::Default);
            let (conn, trace) = make_special(true);
            tab.conn = Some(Box::new(conn));
            tab.kind = Some(kind);
            assert!(tab.send_special(&SPECIAL_TOP[1]), "{kind:?} SIGINT");
            assert_eq!(trace.sent.lock().unwrap().as_slice(), [0x03], "{kind:?}");
            assert!(
                !tab.send_special(&SPECIAL_TOP[2]),
                "{kind:?} 无 SIGTERM 控制字节"
            );
            assert_eq!(trace.sent.lock().unwrap().as_slice(), [0x03], "{kind:?}");
        }

        // 本地终端（kind=None）不发送任何内容。
        let mut tab = Tab::new(1, "t", 80, 24, 100, HighlightScheme::Default);
        let (conn, trace) = make_special(true);
        tab.conn = Some(Box::new(conn));
        assert!(!tab.send_special(&SPECIAL_TOP[1]));
        assert!(trace.sent.lock().unwrap().is_empty());
    }

    /// 19 项特殊命令的可用性矩阵：除 SSH Break 外与 C# `SpecialCommands.IsAvailable` 一致。
    #[test]
    fn special_matrix_matches_csharp_except_ssh_break() {
        let all: Vec<&SpecialCommand> = SPECIAL_TOP.iter().chain(SPECIAL_MORE.iter()).collect();
        let count = |kind: Option<SessionKind>| {
            all.iter()
                .filter(|d| special_available(d, kind))
                .count()
        };
        assert_eq!(count(Some(SessionKind::Ssh)), 18, "SSH 仅 Break 置灰");
        assert_eq!(count(Some(SessionKind::Serial)), 4, "串口 Break + 3 个控制字节");
        assert_eq!(count(Some(SessionKind::Tcp)), 3, "TCP 仅控制字节");
        assert_eq!(count(Some(SessionKind::Telnet)), 3, "Telnet 仅控制字节");
        assert_eq!(count(None), 0, "本地终端全置灰");

        // SSH：除 Break 外全部可用，含 OpenSSH 扩展信号。
        assert!(!special_available(&SPECIAL_TOP[0], Some(SessionKind::Ssh)));
        for def in all.iter().filter(|d| !d.is_break) {
            assert!(special_available(def, Some(SessionKind::Ssh)), "{}", def.label);
        }

        // 串口：Break 与三个带控制字节的信号。
        let serial: Vec<&str> = all
            .iter()
            .filter(|d| special_available(d, Some(SessionKind::Serial)))
            .map(|d| d.label)
            .collect();
        assert_eq!(
            serial,
            ["Break", "SIGINT（中断）", "SIGTSTP（暂停）", "SIGQUIT（注销）"]
        );
    }

    #[test]
    fn tab_switch_preserves_state() {
        let mut tabs: Vec<Tab> = vec![
            Tab::new(1, "com1", 80, 24, 1000, HighlightScheme::Default),
            Tab::new(2, "com2", 80, 24, 1000, HighlightScheme::Default),
        ];
        tabs[0].term.write(b"hello tab0\r\n");
        tabs[1].term.write(b"world tab1\r\n");

        // 切到 tab1 再切回 tab0：两个 tab 内容都必须保留
        let visible = tabs[0].term.visible_text();
        assert!(
            visible.iter().any(|l| l.contains("hello tab0")),
            "tab0 内容丢失: {visible:?}"
        );
        assert!(
            tabs[1]
                .term
                .visible_text()
                .iter()
                .any(|l| l.contains("world tab1")),
            "tab1 内容丢失"
        );
    }

    /// 关键字着色器会把疑似关键字前缀暂存 15 ms；测试里补发一次再断言文本，
    /// 避免依赖测试线程被调度的快慢（RULES 正则在首次使用时才编译）。
    fn pump_settled(tab: &mut Tab) -> usize {
        let mut n = tab.pump_rx();
        while tab.zmodem.has_pending_keyword() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            n += tab.pump_rx();
        }
        n
    }

    #[test]
    fn send_text_returns_to_latest_after_scrolling_back() {
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        let (conn, _tx, sent) = make_loop();
        tab.conn = Some(Box::new(conn));
        for i in 0..40 {
            tab.term.write(format!("line {i}\r\n").as_bytes());
        }
        tab.term.scroll_to_offset(tab.term.history_size());
        assert!(tab.term.display_offset() > 0, "前置条件：已滚到历史");
        tab.send_text("x");
        assert_eq!(tab.term.display_offset(), 0, "发送文本后应回到底部");
        assert_eq!(&sent.lock().unwrap()[..], b"x");
    }

    #[test]
    fn send_enter_returns_to_latest_after_scrolling_back() {
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        let (conn, _tx, sent) = make_loop();
        tab.conn = Some(Box::new(conn));
        for i in 0..40 {
            tab.term.write(format!("line {i}\r\n").as_bytes());
        }
        tab.term.scroll_to_offset(tab.term.history_size());
        assert!(tab.term.display_offset() > 0, "前置条件：已滚到历史");
        tab.send_key(Key::Enter, Modifiers::default());
        assert_eq!(tab.term.display_offset(), 0, "回车后应回到底部");
        assert_eq!(&sent.lock().unwrap()[..], b"\r");
    }

    #[test]
    fn pump_rx_applies_line_ending_options() {
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        tab.set_line_ending_options(LineEndingOptions {
            implicit_cr_in_lf: true,
            implicit_lf_in_cr: true,
        });
        let (conn, tx, _sent) = make_loop();
        tab.conn = Some(Box::new(conn));
        tx.send(b"a\nb".to_vec()).unwrap();
        pump_settled(&mut tab);
        let lines = tab.term.visible_text();
        assert_eq!(lines[0], "a", "裸 LF 前必须补 CR（回到行首）: {lines:?}");
        assert_eq!(lines[1], "b", "裸 LF 不得形成缩进: {lines:?}");
    }

    #[test]
    fn pump_rx_holds_cr_across_read_chunks() {
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        tab.set_line_ending_options(LineEndingOptions {
            implicit_cr_in_lf: false,
            implicit_lf_in_cr: true,
        });
        let (conn, tx, _sent) = make_loop();
        tab.conn = Some(Box::new(conn));
        // \r 在上一块末尾、\n 在下一块开头：必须识别为一个 CRLF，
        // 不能在块尾先补 LF、再让下一块的 LF 多换一行。
        tx.send(b"x\r".to_vec()).unwrap();
        tab.pump_rx();
        tx.send(b"\ny".to_vec()).unwrap();
        tab.pump_rx();
        let lines = tab.term.visible_text();
        assert_eq!(
            (lines[0].as_str(), lines[1].as_str()),
            ("x", "y"),
            "跨块 CRLF 不得产生空行: {lines:?}"
        );
    }

    /// 预算切分：一帧只吃预算内的块，剩余块留在通道，顺序不变。
    #[test]
    fn pump_rx_budget_splits_queue_without_reordering() {
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        let (conn, tx, _sent) = make_loop();
        tab.conn = Some(Box::new(conn));
        tx.send(vec![b'#'; 100]).unwrap();
        tx.send(vec![b'%'; 100]).unwrap();
        tx.send(vec![b'&'; 100]).unwrap();
        // 预算 150：第一帧吃完前两块（200 B）后停止，第三块留在队列。
        assert_eq!(tab.pump_rx_budget(150), (200, true));
        assert_eq!(tab.pump_rx_budget(150), (100, false));
        assert_eq!(tab.pump_rx_budget(150), (0, false));
    }

    /// 预算为 0 表示本帧不读，但不得声称还有积压（否则 pump_all 空转重绘）。
    #[test]
    fn pump_rx_budget_zero_does_not_claim_backlog() {
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        let (conn, tx, _sent) = make_loop();
        tab.conn = Some(Box::new(conn));
        tx.send(b"xyz".to_vec()).unwrap();
        assert_eq!(tab.pump_rx_budget(0), (0, false));
        assert_eq!(tab.pump_rx_budget(usize::MAX), (3, false));
    }

    #[test]
    fn pump_rx_drains_into_term() {
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        let (conn, tx, _sent) = make_loop();
        tab.conn = Some(Box::new(conn));
        tx.send(b"ping".to_vec()).unwrap();
        tx.send(b" pong".to_vec()).unwrap();
        assert_eq!(tab.pump_rx(), 9, "一次 drain 全部队列");
        assert!(
            tab.term
                .visible_text()
                .iter()
                .any(|l| l.contains("ping pong"))
        );
        assert_eq!(tab.pump_rx(), 0, "drain 后队列为空");
        tab.sync_status();
        assert_eq!(tab.status, ConnStatus::Open);
    }

    #[test]
    fn pump_rx_replies_to_cursor_query() {
        // Windows ConPTY 启动 shell 前发 ESC[6n 并阻塞；终端必须回 ESC[row;colR。
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        let (conn, tx, sent) = make_loop();
        tab.conn = Some(Box::new(conn));
        tx.send(b"\x1b[6n".to_vec()).unwrap();
        tab.pump_rx();
        let reply = String::from_utf8(sent.lock().unwrap().clone()).unwrap();
        assert_eq!(reply, "\x1b[1;1R", "光标在首行首列");
        assert!(
            tab.term.visible_text().iter().all(|l| l.is_empty()),
            "DSR 不应写入可见区"
        );
    }

    #[test]
    fn selection_cols_use_linear_rows_not_a_rectangle() {
        // 从第 0 行第 7 列拖到第 2 行第 2 列：首行 7..行尾、末行 0..2、中间整行。
        let sel = Selection {
            anchor: (7, 0),
            end: (2, 2),
        };
        assert_eq!(sel.cols(0), Some((7, u16::MAX)));
        assert_eq!(sel.cols(1), Some((0, u16::MAX)));
        assert_eq!(sel.cols(2), Some((0, 2)));
        assert_eq!(sel.cols(3), None);

        // 反向拖拽（向上）与正向相同的行区间，不因 anchor/end 交换而错位。
        let sel = Selection {
            anchor: (2, 2),
            end: (7, 0),
        };
        assert_eq!(sel.cols(0), Some((7, u16::MAX)));
        assert_eq!(sel.cols(1), Some((0, u16::MAX)));
        assert_eq!(sel.cols(2), Some((0, 2)));

        // 单行仍是两端列之间的闭区间。
        let sel = Selection {
            anchor: (5, 1),
            end: (2, 1),
        };
        assert_eq!(sel.cols(1), Some((2, 5)));
    }

    #[test]
    fn selection_text_cjk_aware() {
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        tab.term.write(b"\xe4\xbd\xa0\xe5\xa5\xbdab\r\n"); // 你好ab
        // 列宽：你=0-1，好=2-3，a=4，b=5；选区 行0 列2..=4 → 「好a」
        tab.sel = Some(Selection {
            anchor: (2, 0),
            end: (4, 0),
        });
        let s = tab.selection_text().unwrap();
        assert_eq!(s, "好a", "选区按可见宽度截取: {s:?}");
    }

    #[allow(clippy::type_complexity)]
    fn tab_with_loop() -> (Tab, mpsc::Sender<Vec<u8>>, Arc<Mutex<Vec<u8>>>) {
        let mut tab = Tab::new(1, "t", 80, 24, 1000, HighlightScheme::Default);
        let (conn, tx, sent) = make_loop();
        tab.conn = Some(Box::new(conn));
        (tab, tx, sent)
    }

    #[test]
    fn zmodem_plain_bytes_reach_terminal() {
        let (mut tab, tx, _sent) = tab_with_loop();
        // 尾字符不能是关键字前缀（"world" 的 "d" 是 disconnected 等的前缀，
        // 会被着色器暂存 15 ms 后补发）；这里只验证收发 wiring。
        tx.send(b"hello world!".to_vec()).unwrap();
        tab.pump_rx();
        assert!(
            tab.term
                .visible_text()
                .iter()
                .any(|l| l.contains("hello world!"))
        );
        assert!(!tab.zmodem.is_active());
    }

    #[test]
    fn zmodem_zrqinit_starts_receive_and_replies() {
        let (mut tab, tx, sent) = tab_with_loop();
        tx.send(comtool_zmodem::encode_hex_header(
            comtool_zmodem::FRAME_ZRQINIT,
            [0; 4],
        ))
        .unwrap();
        tab.pump_rx();
        assert!(tab.zmodem.is_active(), "ZRQINIT 必须启动接收会话");
        let mut replied = false;
        for _ in 0..400 {
            tab.pump_rx();
            if sent.lock().unwrap().windows(4).any(|w| w == b"**\x18B") {
                replied = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(replied, "接收器必须发出 ZRINIT");
        tab.cancel_zmodem();
    }

    #[test]
    fn zmodem_zrinit_pends_send_and_blocks_keys() {
        let (mut tab, tx, sent) = tab_with_loop();
        tx.send(comtool_zmodem::encode_hex_header(
            comtool_zmodem::FRAME_ZRINIT,
            [0, 0, 0, 0x23],
        ))
        .unwrap();
        tab.pump_rx();
        assert!(tab.zmodem.take_send_request().is_some());
        tab.send_text("x");
        tab.send_key(Key::Enter, Default::default());
        assert!(
            !sent.lock().unwrap().contains(&b'x'),
            "传输挂起期间按键不得写入连接"
        );
    }

    #[test]
    fn zmodem_cancel_writes_csharp_sequence() {
        let (mut tab, tx, sent) = tab_with_loop();
        tx.send(comtool_zmodem::encode_hex_header(
            comtool_zmodem::FRAME_ZRINIT,
            [0, 0, 0, 0x23],
        ))
        .unwrap();
        tab.pump_rx();
        tab.cancel_zmodem();
        assert!(
            sent.lock()
                .unwrap()
                .windows(16)
                .any(|w| w == crate::zmodem_tab::cancel_sequence().as_slice())
        );
        assert!(!tab.zmodem.is_active());
    }

    #[test]
    fn send_key_without_conn_echoes() {
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        tab.send_text("中");
        tab.send_key(Key::Enter, Default::default());
        assert!(tab.term.visible_text().iter().any(|l| l.contains("中")));
    }

    #[test]
    fn pump_rx_highlights_keywords_and_flushes_pending() {
        let (conn, tx, _sent) = make_loop();
        let mut tab = Tab::new(1, "t", 40, 6, 100, comtool_term::HighlightScheme::Default);
        tab.conn = Some(Box::new(conn));

        tx.send(b"err".to_vec()).unwrap();
        tab.pump_rx();
        // `feed` 与 `poll` 在同一次 pump 内：若线程恰在两者之间被调度超过
        // FLUSH_MS，前缀会被立即补发而不留在暂存区。两种时序都必须不丢字节，
        // 因此只在仍有暂存时等待补发；暂存语义本身由 keyword 单测覆盖。
        if tab.zmodem.has_pending_keyword() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let flushed = tab.zmodem.poll();
            tab.term.write(&flushed);
        }
        // 着色器本身已在 keyword 单测覆盖；此处验证不丢字节。
        assert!(tab.term.visible_text().join("").contains("err"));
    }

    #[test]
    fn binary_chunk_is_not_mutated() {
        let mut z = TabZmodem::new();
        let out = z.feed(b"\x00\x01error");
        assert_eq!(out, b"\x00\x01error".to_vec());
    }

    fn temp_log_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "comtool-record-{tag}-{}-{}.log",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ))
    }

    #[test]
    fn output_record_captures_terminal_bytes() {
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        let (conn, tx, _sent) = make_loop();
        tab.conn = Some(Box::new(conn));
        let path = temp_log_path("bytes");
        tab.start_output_record(&path).unwrap();

        tx.send(b"ab".to_vec()).unwrap();
        tx.send(b"cd".to_vec()).unwrap();
        // 关键字着色器可能暂存末尾 15 ms 的潜在关键字前缀；等一次补发再收尾。
        assert_eq!(pump_settled(&mut tab), 4);
        let (stopped_path, bytes) = tab.stop_output_record().expect("录制应处于活动状态");
        assert_eq!(stopped_path, path);
        assert_eq!(bytes, 4);
        assert_eq!(std::fs::read(&path).unwrap(), b"abcd");
        assert!(!tab.is_recording_output());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn transcript_for_save_appends_newline_and_omits_blank_tail() {
        let mut tab = Tab::new(1, "t", 20, 5, 100, HighlightScheme::Default);
        tab.term.write(b"one\r\ntwo\r\n");
        assert_eq!(tab.transcript_for_save(), "one\ntwo\n");
        let mut empty = Tab::new(2, "e", 20, 5, 100, HighlightScheme::Default);
        empty.term.write(b"\r\n\r\n");
        assert_eq!(empty.transcript_for_save(), "");
    }

    fn connected_tab(kind: SessionKind, status: ConnStatus) -> Tab {
        use crate::tabs::test_support::static_conn;
        let mut tab = Tab::new(1, "s", 20, 5, 1000, HighlightScheme::Default);
        tab.kind = Some(kind);
        tab.status = ConnStatus::Open;
        tab.ever_open = true;
        tab.conn = Some(Box::new(static_conn(status)));
        tab
    }

    #[test]
    fn ssh_disconnect_writes_stop_screen_once() {
        let mut tab = connected_tab(SessionKind::Ssh, ConnStatus::Closed("ssh: EOF".into()));
        assert!(tab.sync_status());
        assert!(tab.stop_screen);
        let shown = tab.term.transcript();
        assert!(shown.contains("会话已停止"));
        assert_eq!(shown.matches("会话已停止").count(), 1);
        assert_eq!(
            tab.notice.as_ref().map(|n| n.kind),
            Some(NoticeKind::Warning)
        );

        // 状态未再变化时重复 sync 不应重复写停止屏。
        tab.sync_status();
        assert_eq!(
            tab.term.transcript().matches("会话已停止").count(),
            1,
            "停止屏只写一次"
        );
    }

    #[test]
    fn telnet_disconnect_also_shows_stop_screen() {
        let mut tab = connected_tab(SessionKind::Telnet, ConnStatus::Closed("EOF".into()));
        tab.sync_status();
        assert!(tab.stop_screen);
        assert!(tab.term.transcript().contains("按 R 重新连接"));
    }

    #[test]
    fn serial_disconnect_starts_retry_without_stop_screen() {
        let mut tab = connected_tab(SessionKind::Serial, ConnStatus::Closed("read error".into()));
        assert!(tab.sync_status());
        assert!(!tab.stop_screen, "串口不显示停止屏，终端内容保留");
        assert!(tab.serial_reconnect.is_some());
        let notice = tab.notice.as_ref().unwrap();
        assert_eq!(notice.kind, NoticeKind::Warning);
        assert!(notice.text.contains("连接已断开"));
    }

    #[test]
    fn first_connect_failure_has_no_stop_screen() {
        use crate::tabs::test_support::static_conn;
        let mut tab = Tab::new(1, "s", 20, 5, 1000, HighlightScheme::Default);
        tab.kind = Some(SessionKind::Ssh);
        tab.status = ConnStatus::Connecting;
        tab.conn = Some(Box::new(static_conn(ConnStatus::Closed(
            "ssh: authentication failed".into(),
        ))));
        assert!(tab.sync_status());
        assert!(!tab.stop_screen, "从未连上时不显示停止屏");
        let notice = tab.notice.as_ref().unwrap();
        assert_eq!(notice.kind, NoticeKind::Error);
        assert!(notice.text.starts_with("连接失败："));
    }

    #[test]
    fn restart_success_clears_stop_screen() {
        let mut tab = connected_tab(SessionKind::Ssh, ConnStatus::Open);
        tab.stop_screen = true;
        tab.restart_pending = true;
        tab.status = ConnStatus::Closed("ssh: EOF".into());
        assert_eq!(tab.poll_restart(), Some(true));
        assert!(!tab.stop_screen);
        assert!(!tab.restart_pending);
        let notice = tab.notice.as_ref().unwrap();
        assert_eq!(notice.kind, NoticeKind::Info);
        assert!(notice.until.is_some(), "成功提示自动收起");
    }

    #[test]
    fn restart_failure_keeps_stop_screen() {
        let mut tab = connected_tab(SessionKind::Ssh, ConnStatus::Closed("auth failed".into()));
        tab.stop_screen = true;
        tab.restart_pending = true;
        assert_eq!(tab.poll_restart(), Some(false));
        assert!(tab.stop_screen, "重连失败时保留停止屏，可再按 R");
        let notice = tab.notice.as_ref().unwrap();
        assert_eq!(notice.kind, NoticeKind::Error);
        assert!(notice.text.contains("重连失败"));
    }

    #[test]
    fn restart_clear_drops_old_stop_screen_from_scrollback() {
        let mut tab = connected_tab(SessionKind::Ssh, ConnStatus::Open);
        tab.term.write(b"old output\r\n");
        tab.term.write(STOP_SCREEN_TEXT.as_bytes());
        tab.stop_screen = true;
        tab.restart_pending = true;
        assert_eq!(tab.poll_restart(), Some(true));
        // C# `ClearScreen()` 带 3J：回滚一并清掉。否则状态条收起、终端长高时
        // 旧的停止屏末尾两行会被拉回顶部。
        assert_eq!(tab.term.history_size(), 0);
        assert!(!tab.term.transcript().contains("会话已停止"));
    }

    #[test]
    fn serial_retry_backoff_matches_csharp() {
        assert_eq!(serial_retry_delay(1), Duration::from_secs(2));
        assert_eq!(serial_retry_delay(5), Duration::from_secs(2));
        assert_eq!(serial_retry_delay(6), Duration::from_secs(5));
        assert_eq!(serial_retry_delay(100), Duration::from_secs(5));
    }

    #[test]
    fn serial_retry_waits_for_due_and_present_port() {
        let now = Instant::now();
        let mut state = SerialReconnect::new();
        assert!(state.is_due(now), "首次断开立即尝试");
        state.mark_failed(now);
        assert_eq!(state.attempts, 1);
        assert!(!state.is_due(now), "失败后按退避等待");
        assert!(state.is_due(now + Duration::from_secs(2)));
        state.finish_success();
        assert_eq!(state.attempts, 0);
        assert!(state.is_due(now), "成功后清零退避");

        state.defer(now, Duration::from_secs(2));
        assert!(!state.is_due(now), "端口缺失时延后检查，不空转");
        assert!(state.is_due(now + Duration::from_secs(2)));

        assert!(serial_retry_allowed(false, false), "扫描失败时按未知放行");
        assert!(!serial_retry_allowed(true, false), "端口不在时不空转");
        assert!(serial_retry_allowed(true, true));
    }

    #[test]
    fn notice_expires_and_status_bar_hides() {
        let now = Instant::now();
        let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        tab.notice = Some(StatusNotice {
            text: "已连接".into(),
            kind: NoticeKind::Info,
            until: Some(now + Duration::from_secs(3)),
        });
        assert!(tab.notice_active(now));
        assert!(!tab.notice_active(now + Duration::from_secs(3)));
        tab.notice = Some(StatusNotice {
            text: "会话已停止".into(),
            kind: NoticeKind::Warning,
            until: None,
        });
        assert!(tab.notice_active(now + Duration::from_secs(3600)));
    }
}
