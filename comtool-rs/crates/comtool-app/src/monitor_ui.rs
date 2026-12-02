//! 远程监控界面状态：事件消费、按活动标签启停轮询、SFTP 面板开关同步。

use std::collections::VecDeque;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use comtool_conn::ConnStatus;
use comtool_conn::remote_monitor::{
    DEFAULT_INTERVAL, MonitorEvent, MonitorHandle, MonitorOptions, MonitorSnapshot, format_uptime,
    spawn_monitor,
};
use comtool_core::RemoteMonitorConfig;

use crate::app::ComtoolApp;
use crate::sidebar::SidebarTab;
use crate::tabs::{Tab, status_text};

/// 状态栏采样条列数（C# `CpuBarColumnCount`）。
pub const CPU_BAR_COLUMNS: usize = 28;
/// 单列最大高度（px，C# `CpuBarMaxHeight`）。
pub const CPU_BAR_MAX_HEIGHT: f32 = 18.0;
/// 单列宽度（px，56 / 28）。
pub const CPU_BAR_COLUMN_WIDTH: f32 = 2.0;

/// 监控界面状态；`handle` 存在即表示当前有后台轮询。
pub struct MonitorUiState {
    pub handle: Option<MonitorHandle>,
    pub tab_id: Option<u64>,
    pub snapshot: Option<MonitorSnapshot>,
    pub cpu_history: VecDeque<f64>,
    /// 因连续失败停止的标签，用户重新开关前不再自动重启。
    pub suppressed_tab: Option<u64>,
    /// 最近一次失败原因（轮询失败或保存失败）。
    pub last_error: Option<String>,
    /// 非 Windows 保存路径输入框的默认文件名。
    pub save_prompt: Option<String>,
}

impl MonitorUiState {
    pub fn new() -> Self {
        Self {
            handle: None,
            tab_id: None,
            snapshot: None,
            cpu_history: VecDeque::with_capacity(CPU_BAR_COLUMNS),
            suppressed_tab: None,
            last_error: None,
            save_prompt: None,
        }
    }

    /// 停止轮询并清空本次会话的展示数据（保留 `suppressed_tab`）。
    pub fn stop(&mut self) {
        self.handle.take();
        self.tab_id = None;
        self.snapshot = None;
        self.cpu_history.clear();
    }

    /// 追加一个 CPU 采样，只保留最近 28 个。
    pub fn push_cpu(&mut self, pct: Option<f64>) {
        let Some(pct) = pct else { return };
        if self.cpu_history.len() >= CPU_BAR_COLUMNS {
            self.cpu_history.pop_front();
        }
        self.cpu_history.push_back(pct);
    }

    /// 当前快照按配置渲染的整行文本；无快照为空串。
    pub fn formatted(&self, cfg: &RemoteMonitorConfig) -> String {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.format(MonitorOptions::from(cfg)))
            .unwrap_or_default()
    }

    /// 有数据时状态栏才显示监控分段。
    pub fn is_active(&self) -> bool {
        self.snapshot.is_some()
    }
}

impl Default for MonitorUiState {
    fn default() -> Self {
        Self::new()
    }
}

/// 句柄目标仍是活动标签时才继续轮询。
pub fn monitor_target_matches(handle_tab_id: u64, active_tab_id: Option<u64>) -> bool {
    Some(handle_tab_id) == active_tab_id
}

/// 可轮询的标签：SSH 会话（有 SFTP 面板）、连接已建立、该会话开启监控。
fn is_monitor_tab(tab: &Tab) -> bool {
    tab.sftp.is_some() && tab.monitor_enabled && matches!(tab.status, ConnStatus::Open)
}

/// 每帧调用一次：消费事件并按活动标签启停轮询；只推进状态，不绘制。
pub fn reconcile(app: &mut ComtoolApp) {
    consume_events(app);

    let active_id = app.tabs.get(app.active).map(|tab| tab.id);
    let eligible = app.tabs.get(app.active).is_some_and(is_monitor_tab);

    let matches_active = app
        .monitor
        .tab_id
        .is_some_and(|id| monitor_target_matches(id, active_id));
    if app.monitor.handle.is_some() && (!matches_active || !eligible) {
        app.monitor.stop();
    }

    // SSH 首次连上后自动切到 SSH 浏览器页，使「远程监控」开关可见。
    if let Some(tab) = app.tabs.get_mut(app.active) {
        if tab.sftp.is_some()
            && matches!(tab.status, ConnStatus::Open)
            && !tab.ssh_browser_auto_opened
        {
            tab.ssh_browser_auto_opened = true;
            app.sidebar_tab = SidebarTab::SshBrowser;
        }
        if let Some(pane) = tab.sftp.as_mut() {
            pane.monitor_enabled = tab.monitor_enabled;
        }
    }

    if eligible && app.monitor.handle.is_none() {
        let Some(tab_id) = active_id else { return };
        if app.monitor.suppressed_tab == Some(tab_id) {
            return;
        }
        let source = app
            .tabs
            .get(app.active)
            .and_then(|tab| tab.conn.as_ref())
            .and_then(|conn| conn.exec_source());
        if let Some(source) = source {
            app.monitor.handle = Some(spawn_monitor(source, DEFAULT_INTERVAL));
            app.monitor.tab_id = Some(tab_id);
            app.monitor.snapshot = None;
            app.monitor.cpu_history.clear();
            app.monitor.last_error = None;
        }
    }
}

fn consume_events(app: &mut ComtoolApp) {
    loop {
        let event = app.monitor.handle.as_ref().and_then(|handle| handle.try_recv());
        let Some(event) = event else { break };
        match event {
            MonitorEvent::Snapshot(snapshot) => {
                let cpu = snapshot.cpu_percent;
                app.monitor.snapshot = Some(snapshot);
                app.monitor.push_cpu(cpu);
                app.monitor.last_error = None;
            }
            MonitorEvent::Failed(reason) => {
                let tab_id = app.monitor.tab_id;
                app.monitor.stop();
                app.monitor.suppressed_tab = tab_id;
                app.monitor.last_error = Some(reason.to_string());
            }
        }
    }
}

// ---- 底部状态栏绘制 ----

/// 保存默认文件名：`remote-monitor-{yyyyMMdd}-{HHmmss}.txt`（UTC，spec 偏离 12）。
pub fn default_monitor_file_name(now: SystemTime) -> String {
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let hh = tod / 3_600;
    let mm = (tod / 60) % 60;
    let ss = tod % 60;
    format!("remote-monitor-{y:04}{m:02}{d:02}-{hh:02}{mm:02}{ss:02}.txt")
}

/// Howard Hinnant `civil_from_days`：自 1970-01-01 起的天数 → (年, 月, 日)。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// 以 UTF-8 写状态栏文本；失败返回可直接展示的中文原因。
pub fn save_monitor_text(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("保存失败：{e}"))
}

/// 状态栏：有监控快照时画分段盒子，否则画常规连接状态。
pub fn draw_status_bar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let snapshot = app.monitor.snapshot.clone();
    let history = app.monitor.cpu_history.clone();
    let options = MonitorOptions::from(&app.cfg.remote_monitor);
    let line = snapshot
        .as_ref()
        .map(|snap| snap.format(options))
        .unwrap_or_default();

    let bar_rect = egui::Rect::from_min_size(
        ui.min_rect().min,
        egui::vec2(ui.available_width(), 20.0),
    );

    ui.horizontal_wrapped(|ui| match &snapshot {
        Some(snap) => draw_segments(ui, snap, &history, options),
        None => {
            let text = app
                .tabs
                .get(app.active)
                .map(|tab| {
                    tab.conn
                        .as_ref()
                        .and_then(|c| c.status_line())
                        .unwrap_or_else(|| status_text(&tab.status))
                })
                .unwrap_or_default();
            ui.label(egui::RichText::new(text).small());
        }
    });

    let resp = ui.interact(
        bar_rect,
        ui.scope_id().with("monitor_status_bar"),
        egui::Sense::click(),
    );
    resp.context_menu(|ui| {
        if ui.button("复制(O)").clicked() {
            ui.ctx().copy_text(line.clone());
            ui.close();
        }
        if ui.button("保存到文件(P)").clicked() {
            save_monitor_to_file(app, line.clone());
            ui.close();
        }
        ui.separator();
        let mut changed = false;
        let cfg = &mut app.cfg.remote_monitor;
        changed |= ui
            .checkbox(&mut cfg.show_host, "显示主机信息(Q)")
            .changed();
        changed |= ui.checkbox(&mut cfg.show_cpu, "CPU(C)").changed();
        changed |= ui.checkbox(&mut cfg.show_ram, "RAM(R)").changed();
        changed |= ui.checkbox(&mut cfg.show_net_up, "网络上传(S)").changed();
        changed |= ui
            .checkbox(&mut cfg.show_net_down, "网络下载(T)")
            .changed();
        changed |= ui
            .checkbox(&mut cfg.show_uptime, "正常运行时间(X)")
            .changed();
        changed |= ui
            .checkbox(&mut cfg.show_partitions, "分区信息(Z)")
            .changed();
        if changed {
            app.save_config();
        }
    });
}

/// 保存当前监控文本：Windows 走原生另存为，其他平台弹路径输入窗。
fn save_monitor_to_file(app: &mut ComtoolApp, text: String) {
    let default_name = default_monitor_file_name(SystemTime::now());
    #[cfg(windows)]
    {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save remote monitor status")
            .set_file_name(&default_name)
            .save_file()
        else {
            return;
        };
        match save_monitor_text(&path, &text) {
            Ok(()) => app.monitor.last_error = None,
            Err(e) => app.monitor.last_error = Some(e),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        app.monitor.save_prompt = Some(default_name);
    }
}

/// 非 Windows 平台的保存路径输入窗。
pub fn draw_save_prompt(app: &mut ComtoolApp, ctx: &egui::Context) {
    let Some(mut path) = app.monitor.save_prompt.clone() else {
        return;
    };
    let mut open = true;
    egui::Window::new("Save remote monitor status")
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .show(ctx, |ui| {
            ui.label("保存路径:");
            ui.add(egui::TextEdit::singleline(&mut path).desired_width(360.0));
            ui.horizontal(|ui| {
                if ui.button("保存").clicked() {
                    let text = app.monitor.formatted(&app.cfg.remote_monitor);
                    match save_monitor_text(Path::new(path.trim()), &text) {
                        Ok(()) => {
                            app.monitor.save_prompt = None;
                            app.monitor.last_error = None;
                        }
                        Err(e) => app.monitor.last_error = Some(e),
                    }
                }
                if ui.button("取消").clicked() {
                    app.monitor.save_prompt = None;
                }
            });
            if let Some(err) = &app.monitor.last_error {
                ui.colored_label(egui::Color32::from_rgb(0xd8, 0x4a, 0x2f), err);
            }
        });
    if !open {
        app.monitor.save_prompt = None;
    } else if app.monitor.save_prompt.is_some() {
        app.monitor.save_prompt = Some(path);
    }
}

fn seg_frame(dark: bool) -> egui::Frame {
    let (fill, stroke) = if dark {
        (
            egui::Color32::from_rgb(0x2b, 0x2b, 0x2b),
            egui::Color32::from_rgb(0x3a, 0x3a, 0x3a),
        )
    } else {
        (
            egui::Color32::WHITE,
            egui::Color32::from_rgb(0xd0, 0xd0, 0xd0),
        )
    };
    egui::Frame::default()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, stroke))
        .corner_radius(3.0)
        .inner_margin(egui::Margin::symmetric(4, 1))
}

fn draw_segments(
    ui: &mut egui::Ui,
    snap: &MonitorSnapshot,
    history: &VecDeque<f64>,
    options: MonitorOptions,
) {
    let dark = ui.visuals().dark_mode;
    if options.show_host
        && let Some(host) = snap.host.as_deref().filter(|h| !h.is_empty())
    {
        seg_frame(dark).show(ui, |ui| {
            ui.label(host);
        });
    }
    if options.show_cpu
        && let Some(cpu) = snap.cpu_percent
    {
        let pct = cpu.round().clamp(0.0, 100.0) as i32;
        seg_frame(dark).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("CPU {pct}%"));
                draw_cpu_bars(ui, history);
            });
        });
    }
    if options.show_ram
        && let Some((used, total)) = snap.ram
    {
        seg_frame(dark).show(ui, |ui| {
            ui.label(format!("RAM {used:.2} GB / {total:.2} GB"));
        });
    }
    if options.show_net_up
        && let Some(up) = snap.net_up_mbps
    {
        seg_frame(dark).show(ui, |ui| {
            ui.label(format!("↑{up:.2} Mb/s"));
        });
    }
    if options.show_net_down
        && let Some(down) = snap.net_down_mbps
    {
        seg_frame(dark).show(ui, |ui| {
            ui.label(format!("↓{down:.2} Mb/s"));
        });
    }
    if options.show_uptime
        && let Some(uptime) = snap.uptime
    {
        seg_frame(dark).show(ui, |ui| {
            ui.label(format!("UP {}", format_uptime(uptime)));
        });
    }
    if options.show_partitions
        && let Some(partitions) = snap.partitions.as_ref().filter(|p| !p.is_empty())
    {
        for (mount, pct) in partitions {
            let hot = *pct >= 80;
            seg_frame(dark).show(ui, |ui| {
                let mut text = egui::RichText::new(format!("{mount}: {pct}%"));
                if hot {
                    text = text.color(if dark {
                        egui::Color32::from_rgb(0xff, 0x6b, 0x6b)
                    } else {
                        egui::Color32::from_rgb(0xd8, 0x4a, 0x2f)
                    });
                }
                ui.label(text);
            });
        }
    }
}

/// 28 列迷你 CPU 条：新样本在右端，历史不足时左侧留空。
fn draw_cpu_bars(ui: &mut egui::Ui, history: &VecDeque<f64>) {
    let size = egui::vec2(
        CPU_BAR_COLUMNS as f32 * CPU_BAR_COLUMN_WIDTH,
        CPU_BAR_MAX_HEIGHT,
    );
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let base = rect.bottom();
    let offset = CPU_BAR_COLUMNS.saturating_sub(history.len());
    for (i, value) in history.iter().enumerate() {
        let pct = value.clamp(0.0, 100.0);
        let height = CPU_BAR_MAX_HEIGHT * (pct / 100.0) as f32;
        let x = rect.left() + (offset + i) as f32 * CPU_BAR_COLUMN_WIDTH;
        let col = egui::Rect::from_min_max(
            egui::pos2(x, base - height),
            egui::pos2(x + CPU_BAR_COLUMN_WIDTH - 0.5, base),
        );
        ui.painter().rect_filled(col, 0.0, cpu_bar_color(pct));
    }
}

/// 颜色分档与 C# `CpuBarColor` 一致：≥80 红、≥50 橙、其余绿。
fn cpu_bar_color(pct: f64) -> egui::Color32 {
    let pct = pct.round().clamp(0.0, 100.0) as i32;
    if pct >= 80 {
        egui::Color32::from_rgb(0xd8, 0x4a, 0x2f)
    } else if pct >= 50 {
        egui::Color32::from_rgb(0xe8, 0xa3, 0x1a)
    } else {
        egui::Color32::from_rgb(0x2e, 0x9e, 0x4f)
    }
}
