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

use comtool_conn::{ConnStatus, list_serial_ports, open_serial, open_ssh};
use comtool_core::{resolve_session_password, store_session_password, AppConfig, SerialSession, SshSession};
use comtool_term::FontSet;

use crate::tabs::Tab;

const SCROLLBACK: u32 = 10000;
const DEFAULT_COLS: u16 = 119;
const DEFAULT_ROWS: u16 = 37;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum DialogMode {
    #[default]
    Serial,
    Ssh,
}

/// SSH 密码重输状态：输入仅用于本次连接，不写入 config（T8）。
pub struct SshPrompt {
    pub session: SshSession,
    pub password: String,
    pub title: String,
}

pub struct NewTabDialog {
    pub mode: DialogMode,
    pub port: String,
    pub port_index: usize,
    pub baud: u32,
    pub host: String,
    pub ssh_port: String,
    pub user: String,
    pub password: String,
}

impl Default for NewTabDialog {
    fn default() -> Self {
        NewTabDialog {
            mode: DialogMode::Serial,
            port: String::new(),
            port_index: 0,
            baud: 115200,
            host: String::new(),
            ssh_port: "22".into(),
            user: String::new(),
            password: String::new(),
        }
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
}

impl ComtoolApp {
    pub fn new(cfg: AppConfig, fonts: FontSet, cfg_path: std::path::PathBuf) -> Self {
        let mut app = ComtoolApp {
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
        };
        app.new_tab_plain("终端 1");
        app
    }

    /// 新建未连接 tab（本地回显模式）。
    pub fn new_tab_plain(&mut self, title: &str) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let idx = self.tabs.len();
        self.tabs.push(Tab::new(id, title, DEFAULT_COLS, DEFAULT_ROWS, SCROLLBACK));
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

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    /// 新增/更新串口会话并写盘（按 port 去重，同名会话更新波特率）。
    pub fn add_serial_session(&mut self, port: &str, baud: u32) -> Option<usize> {
        let port = port.trim();
        if port.is_empty() {
            return None;
        }
        let now = Self::now_ms();
        if let Some(s) = self.cfg.serial_sessions.iter_mut().find(|s| s.serial.port == port) {
            s.serial.baudrate = baud;
            if s.name.is_empty() {
                s.name = port.to_string();
            }
            s.updated = now;
        } else {
            self.cfg.serial_sessions.push(SerialSession {
                port: port.to_string(),
                name: port.to_string(),
                serial: comtool_core::SerialParams {
                    port: port.to_string(),
                    baudrate: baud,
                    bytesize: 8,
                    parity: "None".into(),
                    stopbits: "1".into(),
                    flowcontrol: "None".into(),
                    rts: false,
                    dtr: false,
                    extra: Default::default(),
                },
                updated: now,
                extra: Default::default(),
            });
        }
        self.save_config();
        self.cfg
            .serial_sessions
            .iter()
            .position(|s| s.serial.port == port)
    }

    /// 新增/更新 SSH 会话并写盘（T8）。key 规则与 C# SshSessionRules.Key 一致：
    /// `user@host:port`（host 小写归一），同一 key 会话更新而非重复添加。
    /// password 非空时按平台加密存入 passwd_enc（Windows DPAPI / Linux 明文）。
    pub fn add_ssh_session(
        &mut self,
        host: &str,
        port: u16,
        user: &str,
        password: &str,
    ) -> Option<SshSession> {
        let host = host.trim();
        let user = user.trim();
        if host.is_empty() || user.is_empty() {
            return None;
        }
        let port = if (1..=65535).contains(&port) {
            port
        } else {
            22
        };
        let key = format!("{user}@{}:{}", host.to_lowercase(), port);
        let now = Self::now_ms();
        let sess = match self.cfg.ssh_sessions.iter().position(|s| s.key == key) {
            Some(i) => {
                let s = &mut self.cfg.ssh_sessions[i];
                s.host = host.to_string();
                s.port = port;
                s.user = user.to_string();
                if !password.trim().is_empty() {
                    let _ = store_session_password(s, password);
                }
                s.updated = now;
                s.clone()
            }
            None => {
                let mut s = SshSession {
                    key,
                    host: host.to_string(),
                    port,
                    user: user.to_string(),
                    alias: String::new(),
                    ssh_key: String::new(),
                    passwd_enc: String::new(),
                    monitor: false,
                    updated: now,
                    extra: Default::default(),
                };
                let _ = store_session_password(&mut s, password);
                self.cfg.ssh_sessions.push(s.clone());
                s
            }
        };
        self.save_config();
        Some(sess)
    }

    /// 按串口会话参数连接新 tab；失败则建 tab 并记录错误状态。
    pub fn open_serial_session(&mut self, port: String, baud: u32) {
        let title = format!("串口 {}", port);
        let idx = {
            let id = self.next_id;
            self.next_id += 1;
            let idx = self.tabs.len();
            self.tabs.push(Tab::new(id, &title, DEFAULT_COLS, DEFAULT_ROWS, SCROLLBACK));
            idx
        };
        match open_serial(&comtool_core::SerialParams {
            port: port.clone(),
            baudrate: baud,
            bytesize: 8,
            parity: "None".into(),
            stopbits: "1".into(),
            flowcontrol: "None".into(),
            rts: false,
            dtr: false,
            extra: Default::default(),
        }) {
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

    /// 建 tab 并发起 SSH 连接（失败记录在 tab 状态）。
    pub fn do_open_ssh_conn(&mut self, s: &SshSession) {
        let title = if s.alias.is_empty() {
            format!("SSH {}@{}", s.user, s.host)
        } else {
            s.alias.clone()
        };
        let id = self.next_id;
        self.next_id += 1;
        let idx = self.tabs.len();
        self.tabs.push(Tab::new(id, &title, DEFAULT_COLS, DEFAULT_ROWS, SCROLLBACK));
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

    /// 关闭 tab：先关连接再移除，修正 active。
    pub fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if let Some(mut conn) = self.tabs[idx].conn.take() {
            conn.close();
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.new_tab_plain("终端");
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        } else if idx < self.active {
            self.active -= 1;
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
                out.push((format!("{}  ({})", s.name, s.serial.port), s.serial.port.clone()));
            }
        }
        out
    }

    /// 对话框「连接」按钮的处理（T8：先保存会话到 config，再连接）。
    pub fn do_connect(&mut self) {
        let d = std::mem::replace(&mut self.dialog, NewTabDialog::default());
        match d.mode {
            DialogMode::Serial => {
                let port = d.port;
                let baud = d.baud;
                if !port.trim().is_empty() {
                    self.add_serial_session(&port, baud);
                    self.open_serial_session(port, baud);
                }
            }
            DialogMode::Ssh => {
                let port = d.ssh_port.trim().parse::<u16>().unwrap_or(22);
                if !d.host.trim().is_empty() && !d.user.trim().is_empty() {
                    if let Some(sess) = self.add_ssh_session(&d.host, port, &d.user, &d.password) {
                        self.open_ssh_session(&sess);
                    }
                }
            }
        }
        self.dialog_open = false;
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
        }
        any
    }

    fn status_text(tab: &Tab) -> String {
        match &tab.status {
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

    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let dirty = self.pump_all();
        if dirty {
            ctx.request_repaint();
        }

        // ── 顶部 tab 条 ──
        let mut close_idx: Option<usize> = None;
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
                            .add_sized([16.0, 16.0], egui::Button::new(egui::RichText::new("×").size(11.0)))
                            .clicked()
                        {
                            close_idx = Some(i);
                        }
                    });
                }
                ui.separator();
                if ui.button("＋ 新建").clicked() {
                    self.dialog = NewTabDialog::default();
                    self.dialog_open = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(tab) = self.tabs.get(self.active) {
                        ui.label(egui::RichText::new(Self::status_text(tab)).small());
                    }
                });
            });
        });
        if let Some(i) = close_idx {
            self.close_tab(i);
        }

        // ── 左侧会话栏 ──
        crate::sidebar::draw_sidebar(self, ui);

        // ── 中央终端 ──
        let has_tab = !self.tabs.is_empty();
        if has_tab {
            egui::CentralPanel::default().show(ui, |ui| {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    let input_enabled = !self.dialog_open;
                    crate::term_view::draw_term(&ctx, ui, tab, &self.fonts, input_enabled);
                }
            });
        } else {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label("点击右上角 ＋ 新建终端（串口 / SSH）");
            });
        }

        // 有活动连接时保持低频重绘（光标/状态栏刷新）
        if self.tabs.iter().any(|t| matches!(t.status, ConnStatus::Open)) {
            ctx.request_repaint_after_secs(0.1);
        }

        // ── 新建 tab 对话框 ──
        if self.dialog_open {
            let port_options = self.port_options();
            let mut open = true;
            egui::Window::new("新建标签页")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.dialog.mode, DialogMode::Serial, "串口");
                        ui.radio_value(&mut self.dialog.mode, DialogMode::Ssh, "SSH");
                    });
                    ui.separator();
                    match self.dialog.mode {
                        DialogMode::Serial => {
                            if port_options.is_empty() {
                                ui.label("未检测到串口，可手动输入端口名");
                                ui.text_edit_singleline(&mut self.dialog.port);
                            } else {
                                let mut idx = self.dialog.port_index.min(port_options.len() - 1);
                                egui::ComboBox::from_label("端口")
                                    .selected_text(port_options[idx].0.clone())
                                    .show_index(ui, &mut idx, port_options.len(), |i| port_options[i].0.clone());
                                self.dialog.port_index = idx;
                                self.dialog.port = port_options.get(idx).map(|o| o.1.clone()).unwrap_or_default();
                            }
                            ui.horizontal(|ui| {
                                ui.label("波特率");
                                ui.add(egui::DragValue::new(&mut self.dialog.baud).range(1200..=921600));
                            });
                        }
                        DialogMode::Ssh => {
                            ui.label("主机");
                            ui.text_edit_singleline(&mut self.dialog.host);
                            ui.horizontal(|ui| {
                                ui.label("端口");
                                ui.text_edit_singleline(&mut self.dialog.ssh_port);
                                ui.label("用户");
                                ui.text_edit_singleline(&mut self.dialog.user);
                            });
                            ui.label("密码");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.dialog.password)
                                    .password(true)
                                    .hint_text("空 = 仅密钥；未保存密码的会话连接时会弹框重输"),
                            );
                        }
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("连接").clicked() {
                            self.do_connect();
                        }
                        if ui.button("取消").clicked() || ui.button("×").clicked() {
                            open = false;
                        }
                    });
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
