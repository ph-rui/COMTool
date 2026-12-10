//! 远程监控界面状态：事件消费、按活动标签启停轮询、SFTP 面板开关同步。

use std::collections::VecDeque;
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use comtool_conn::ConnStatus;
use comtool_conn::remote_monitor::{
    DEFAULT_INTERVAL, MonitorEvent, MonitorHandle, MonitorOptions, MonitorSnapshot, format_uptime,
    spawn_monitor,
};
use comtool_core::RemoteMonitorConfig;

use crate::app::ComtoolApp;
use crate::sidebar::SidebarTab;
use crate::tabs::{NoticeKind, Tab};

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
        let event = app
            .monitor
            .handle
            .as_ref()
            .and_then(|handle| handle.try_recv());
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

/// 底部远程监控条：仅当活动 SSH 会话拿到监控快照时绘制（MobaXterm 的
/// Remote monitoring 条也只在开启并收到数据后出现）。串口会话与无数据时
/// 整条不占布局，终端直接贴底。
pub fn draw_monitor_bar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let Some(snapshot) = app.monitor.snapshot.clone() else {
        return;
    };
    let history = app.monitor.cpu_history.clone();
    let options = MonitorOptions::from(&app.cfg.remote_monitor);
    let line = snapshot.format(options);

    let bar_rect = egui::Rect::from_min_size(
        ui.min_rect().min,
        egui::vec2(ui.available_width(), crate::app::STATUS_H),
    );

    ui.allocate_ui_with_layout(
        egui::vec2(bar_rect.width(), bar_rect.height()),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| draw_segments(ui, &snapshot, &history, options, &app.theme),
    );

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
        changed |= ui.checkbox(&mut cfg.show_host, "显示主机信息(Q)").changed();
        changed |= ui.checkbox(&mut cfg.show_cpu, "CPU(C)").changed();
        changed |= ui.checkbox(&mut cfg.show_ram, "RAM(R)").changed();
        changed |= ui.checkbox(&mut cfg.show_net_up, "网络上传(S)").changed();
        changed |= ui.checkbox(&mut cfg.show_net_down, "网络下载(T)").changed();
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

/// 连接状态提示行：断开 / 重连中 / 重连成功 / 重连失败。
///
/// 只在活动标签有未过期提示时绘制并返回 true；否则返回 false，由调用方
/// 回落到远程监控条。颜色取自 C# `MainWindow.axaml.cs` 的四个状态画刷
/// （`#008200` / `#e65100` / `#c62828` / `#1565c0`）。
pub fn draw_notice_bar(app: &mut ComtoolApp, ui: &mut egui::Ui) -> bool {
    let now = Instant::now();
    let Some(tab) = app.tabs.get(app.active).filter(|tab| !tab.detached) else {
        return false;
    };
    let Some(notice) = tab.notice.as_ref() else {
        return false;
    };
    if !tab.notice_active(now) {
        return false;
    }
    let color = match notice.kind {
        NoticeKind::Info => egui::Color32::from_rgb(0x00, 0x82, 0x00),
        NoticeKind::Warning => egui::Color32::from_rgb(0xe6, 0x51, 0x00),
        NoticeKind::Error => egui::Color32::from_rgb(0xc6, 0x28, 0x28),
        NoticeKind::Progress => egui::Color32::from_rgb(0x15, 0x65, 0xc0),
    };
    let text = notice.text.clone();
    let until = notice.until;
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(width, crate::app::STATUS_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(text).size(12.0).color(color))
                    .selectable(false),
            );
        },
    );
    if let Some(until) = until {
        ui.ctx()
            .request_repaint_after(until.saturating_duration_since(now));
    }
    true
}

/// 底部状态条：ZMODEM 传输期间显示进度，否则显示连接提示或远程监控分段。
///
/// 传输进度占满整条 34px 区（终端正文不被遮挡），结束后自动收起；
/// 断线/重连提示优先于监控快照，提示到期后回落到监控。
pub fn draw_status_bar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let progress = app
        .tabs
        .get(app.active)
        .filter(|tab| !tab.detached)
        .and_then(|tab| {
            let p = tab.zmodem.progress()?;
            Some(ZmodemBar {
                label: p.label.clone(),
                fraction: p.fraction,
                detail: p.detail.trim().to_string(),
                is_send: p.is_send,
                cancelling: tab.zmodem.is_cancelling(),
            })
        });
    let Some(bar) = progress else {
        if draw_notice_bar(app, ui) {
            return;
        }
        draw_monitor_bar(app, ui);
        return;
    };
    let cancel = draw_zmodem_progress(ui, &bar, &app.theme);
    if cancel && let Some(tab) = app.tabs.get_mut(app.active) {
        tab.cancel_zmodem();
    }
}

/// 状态条里的一帧传输进度；渲染前先拷贝，避免借用 `app.tabs` 影响取消。
struct ZmodemBar {
    label: String,
    fraction: Option<f32>,
    detail: String,
    is_send: bool,
    cancelling: bool,
}

/// 传输进度行：`发送 文件名  [进度条] 75%  6.1 KB/s ETA 0:13    取消`。
///
/// 取消按钮先按右端定位，左侧内容再在剩余宽度内截断：窄窗口下按钮不会
/// 被文件名或速率顶出可视区，进度条也会先收窄。返回是否点击了取消。
fn draw_zmodem_progress(ui: &mut egui::Ui, bar: &ZmodemBar, theme: &crate::theme::Theme) -> bool {
    let rect = ui.max_rect();
    // 监控条自带白底分段盒，不画分隔线；进度行没有盒子，用 1px 上边线
    // 把 #f0f0f0 状态条和上方终端分开。
    ui.painter().hline(
        rect.x_range(),
        rect.top() + 0.5,
        egui::Stroke::new(1.0, theme.border),
    );

    let text = zmodem_label(bar.is_send, &bar.label);
    let text_w = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            text.clone(),
            egui::FontId::proportional(12.0),
            theme.window_text,
        )
        .size()
        .x
    });
    let btn_w = if bar.cancelling { 88.0 } else { 72.0 };
    let left_w = (rect.width() - 24.0 - btn_w).max(120.0);
    let label_w = text_w.min(280.0).min((left_w - 120.0).max(60.0));
    let bar_w = 160.0_f32.min((left_w - label_w - 68.0 - 48.0).max(64.0));
    let percent_w = 36.0;

    let btn_rect = egui::Rect::from_min_size(
        egui::pos2(rect.right() - 12.0 - btn_w, rect.center().y - 12.0),
        egui::vec2(btn_w, 24.0),
    );
    let left_rect = egui::Rect::from_min_max(
        rect.min,
        egui::pos2(rect.right() - 24.0 - btn_w, rect.max.y),
    );

    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(left_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_sized(
                egui::vec2(label_w, 18.0),
                egui::Label::new(
                    egui::RichText::new(text)
                        .size(12.0)
                        .color(theme.window_text),
                )
                .truncate()
                .selectable(false),
            );
            draw_zmodem_bar(ui, bar.fraction, theme, bar_w);
            ui.allocate_ui_with_layout(
                egui::vec2(percent_w, 18.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let percent = zmodem_percent_text(bar.fraction).unwrap_or_default();
                    ui.label(
                        egui::RichText::new(percent)
                            .size(12.0)
                            .strong()
                            .color(theme.window_text),
                    );
                },
            );
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&bar.detail)
                        .size(12.0)
                        .color(theme.session_detail),
                )
                .truncate()
                .selectable(false),
            );
        },
    );

    let mut cancel = false;
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(btn_rect)
            .layout(egui::Layout::centered_and_justified(
                egui::Direction::TopDown,
            )),
        |ui| {
            let label = if bar.cancelling {
                "正在取消…"
            } else {
                "取消"
            };
            let button =
                egui::Button::new(egui::RichText::new(label).size(12.0)).min_size(btn_rect.size());
            if ui.add_enabled(!bar.cancelling, button).clicked() {
                cancel = true;
            }
        },
    );
    cancel
}

/// 传输行前缀：实际传输带方向，选文件等待期间替换为中文提示。
fn zmodem_label(is_send: bool, label: &str) -> String {
    match (is_send, label) {
        (true, "Select files to send...") => "正在选择要发送的文件…".to_string(),
        (true, _) => format!("发送 {label}"),
        (false, _) => format!("接收 {label}"),
    }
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
    let style = crate::dialog::Style::from_theme(&app.theme);
    let mut save = false;
    let mut cancel = false;
    let closed = crate::dialog::show(
        ctx,
        style,
        "monitor_save_dialog",
        "Save remote monitor status",
        egui::vec2(480.0, 200.0),
        egui::Margin::same(16),
        |ui, content| {
            ui.label("保存路径:");
            ui.add_space(8.0);
            ui.add(
                egui::TextEdit::singleline(&mut path)
                    .font(egui::FontId::proportional(13.0))
                    .desired_width(f32::INFINITY),
            );
            if let Some(err) = &app.monitor.last_error {
                ui.add_space(6.0);
                ui.colored_label(app.theme.danger, err);
            }
            let buttons = [
                crate::dialog::Btn::text("monitor_save_ok", "保存"),
                crate::dialog::Btn::text("monitor_save_cancel", "取消"),
            ];
            if let Some(i) = crate::dialog::row(
                ui,
                content,
                content.bottom() - 30.0,
                &buttons,
                8.0,
                crate::dialog::RowAlign::Right,
                &style,
            ) {
                if i == 0 {
                    save = true;
                } else {
                    cancel = true;
                }
            }
            false
        },
    );
    if save {
        let text = app.monitor.formatted(&app.cfg.remote_monitor);
        match save_monitor_text(Path::new(path.trim()), &text) {
            Ok(()) => {
                app.monitor.save_prompt = None;
                app.monitor.last_error = None;
            }
            Err(e) => app.monitor.last_error = Some(e),
        }
    } else if cancel || closed {
        app.monitor.save_prompt = None;
    } else if app.monitor.save_prompt.is_some() {
        app.monitor.save_prompt = Some(path);
    }
}
fn seg_frame(theme: &crate::theme::Theme) -> egui::Frame {
    // C# `Border.MonSeg`：1px #b4b4b4 边框、圆角 2、内边距 7,3、外边距 0,1。
    egui::Frame::default()
        .fill(theme.mon_seg_bg)
        .stroke(egui::Stroke::new(1.0, theme.mon_seg_border))
        .corner_radius(2.0)
        .inner_margin(egui::Margin::symmetric(7, 3))
        .outer_margin(egui::Margin::symmetric(0, 1))
}

/// 远程监控分段正文的 13px 行盒高度（C# 13px TextBlock 主窗实测 18px，
/// 与 CPU 迷你条同高，盒子总高才与 C# 的 26px 一致；epaint 默认行高
/// 会把内容撑到 20px，导致盒子高 28px）。
const SEG_LINE_HEIGHT: f32 = 18.0;

/// 远程监控分段的一个盒子：图标 13px + 5px 间距 + 13px 正文；
/// 盒子内容统一 18px 高（C# CPU 条高度，其余分段同高）。
fn seg_box(
    ui: &mut egui::Ui,
    theme: &crate::theme::Theme,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    seg_frame(theme)
        .show(ui, |ui| {
            ui.set_height(SEG_LINE_HEIGHT);
            // `with_layout` 只占内容实际宽高；`ui.horizontal` 会把行高撑到
            // 可用的 20px（水平布局的居中分支填满可用高度）。
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                add(ui);
            });
        })
        .response
        .rect
}

/// 13px 单行文本，行盒固定 18px（`TextFormat.line_height` 只改行盒，
/// 不改变字形宽度与步进）。
fn seg_line(ui: &mut egui::Ui, text: String, font: egui::FontId, color: egui::Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
    job.sections[0].format.line_height = Some(SEG_LINE_HEIGHT);
    ui.add(egui::Label::new(egui::WidgetText::LayoutJob(job.into())).selectable(false));
}

fn seg_icon(ui: &mut egui::Ui, glyph: char, color: egui::Color32) {
    seg_line(
        ui,
        glyph.to_string(),
        egui::FontId::new(13.0, egui::FontFamily::Name(crate::fonts::FA_FAMILY.into())),
        color,
    );
}

fn seg_text(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    seg_line(ui, text.to_owned(), egui::FontId::proportional(13.0), color);
}

/// C# `SegCpuText`：`{整数百分比}%`（无 `CPU` 前缀，图标承担语义）。
fn seg_cpu_text(cpu: f64) -> String {
    let pct = cpu.round().clamp(0.0, 100.0) as i32;
    format!("{pct}%")
}

/// C# `SegRamText`：`0.00 GB / 0.00 GB`。
fn seg_ram_text(used: f64, total: f64) -> String {
    format!("{used:.2} GB / {total:.2} GB")
}

/// C# `SegNetUpText` / `SegNetDownText`：`0.00 Mb/s`（无箭头）。
fn seg_net_text(mbps: f64) -> String {
    format!("{mbps:.2} Mb/s")
}

/// C# `PartitionSegment.Text`：`{mount}: {pct}%`。
fn seg_partition_text(mount: &str, pct: i32) -> String {
    format!("{mount}: {pct}%")
}

fn draw_segments(
    ui: &mut egui::Ui,
    snap: &MonitorSnapshot,
    history: &VecDeque<f64>,
    options: MonitorOptions,
    theme: &crate::theme::Theme,
) {
    // C# StackPanel Margin="4,0,8,0" Spacing="3"。
    ui.spacing_mut().item_spacing.x = 3.0;
    ui.add_space(4.0);
    if options.show_host
        && let Some(host) = snap.host.as_deref().filter(|h| !h.is_empty())
    {
        seg_box(ui, theme, |ui| {
            seg_icon(ui, '\u{f108}', theme.mon_icon_dark);
            seg_text(ui, host, theme.mon_seg_text);
        });
    }
    if options.show_cpu
        && let Some(cpu) = snap.cpu_percent
    {
        seg_box(ui, theme, |ui| {
            seg_icon(ui, '\u{f2db}', theme.mon_cpu_icon);
            seg_text(ui, &seg_cpu_text(cpu), theme.mon_seg_text);
            draw_cpu_bars(ui, history, theme);
        });
    }
    if options.show_ram
        && let Some((used, total)) = snap.ram
    {
        seg_box(ui, theme, |ui| {
            seg_icon(ui, '\u{f538}', theme.mon_ram_icon);
            seg_text(ui, &seg_ram_text(used, total), theme.mon_seg_text);
        });
    }
    if options.show_net_up
        && let Some(up) = snap.net_up_mbps
    {
        seg_box(ui, theme, |ui| {
            seg_icon(ui, '\u{f093}', theme.mon_net_up_icon);
            seg_text(ui, &seg_net_text(up), theme.mon_seg_text);
        });
    }
    if options.show_net_down
        && let Some(down) = snap.net_down_mbps
    {
        seg_box(ui, theme, |ui| {
            seg_icon(ui, '\u{f019}', theme.mon_net_down_icon);
            seg_text(ui, &seg_net_text(down), theme.mon_seg_text);
        });
    }
    if options.show_uptime
        && let Some(uptime) = snap.uptime
    {
        seg_box(ui, theme, |ui| {
            seg_icon(ui, '\u{f017}', theme.mon_icon_uptime);
            seg_text(ui, &format_uptime(uptime), theme.mon_seg_text);
        });
    }
    if options.show_partitions
        && let Some(partitions) = snap.partitions.as_ref().filter(|p| !p.is_empty())
    {
        for (i, (mount, pct)) in partitions.iter().enumerate() {
            let hot = *pct >= 80;
            seg_box(ui, theme, |ui| {
                // C# 只在第一个分区盒子画磁盘图标（`ShowIcon = i == 0`）。
                if i == 0 {
                    seg_icon(ui, '\u{f0a0}', theme.mon_icon_disk);
                }
                let color = if hot {
                    theme.mon_seg_hot
                } else {
                    theme.mon_seg_text
                };
                seg_text(ui, &seg_partition_text(mount, *pct as i32), color);
            });
        }
    }
    ui.add_space(8.0);
}

/// 56×18 迷你 CPU 条：C# `Border` 轨道 #1f1f1f、圆角 2，28 列 × 2px
/// 自左向右排列，新样本在右端；历史不足时左侧列高为 0。
fn draw_cpu_bars(ui: &mut egui::Ui, history: &VecDeque<f64>, theme: &crate::theme::Theme) {
    let size = egui::vec2(
        CPU_BAR_COLUMNS as f32 * CPU_BAR_COLUMN_WIDTH,
        CPU_BAR_MAX_HEIGHT,
    );
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, 2.0, theme.mon_cpu_track);
    let base = rect.bottom();
    let offset = CPU_BAR_COLUMNS.saturating_sub(history.len());
    let painter = ui.painter().with_clip_rect(rect);
    for (i, value) in history.iter().enumerate() {
        let pct = value.clamp(0.0, 100.0);
        let height = CPU_BAR_MAX_HEIGHT * (pct / 100.0) as f32;
        let x = rect.left() + (offset + i) as f32 * CPU_BAR_COLUMN_WIDTH;
        let col = egui::Rect::from_min_max(
            egui::pos2(x, base - height),
            egui::pos2(x + CPU_BAR_COLUMN_WIDTH, base),
        );
        painter.rect_filled(col, 0.0, cpu_bar_color(pct));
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

/// C# `ZmodemProgress` 为整数百分比；与 `ProgressBar` 的
/// `ShowProgressText` 一致，不定进度（`None`）不显示。
fn zmodem_percent_text(fraction: Option<f32>) -> Option<String> {
    fraction.map(|f| format!("{}%", (f * 100.0).round().clamp(0.0, 100.0) as u32))
}

/// 传输进度条：常规 160×8 圆角胶囊，轨道用主题边框色、填充用主题强调色。
/// 不定进度（`None`，选文件或未知大小）时画一段往返扫动的色块。
fn draw_zmodem_bar(
    ui: &mut egui::Ui,
    fraction: Option<f32>,
    theme: &crate::theme::Theme,
    width: f32,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 8.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, theme.border);
    match fraction {
        Some(fraction) => {
            let width = rect.width() * fraction.clamp(0.0, 1.0);
            if width > 0.0 {
                painter.rect_filled(
                    egui::Rect::from_min_size(rect.min, egui::vec2(width, rect.height())),
                    4.0,
                    theme.accent,
                );
            }
        }
        None => {
            let phase = (ui.input(|i| i.time) as f32 * 0.6).fract();
            let block_width = 48.0;
            let x = rect.left() - block_width + phase * (rect.width() + block_width);
            let block = egui::Rect::from_min_size(
                egui::pos2(x, rect.top()),
                egui::vec2(block_width, rect.height()),
            );
            ui.painter()
                .with_clip_rect(rect)
                .rect_filled(block, 4.0, theme.accent);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        seg_cpu_text, seg_net_text, seg_partition_text, seg_ram_text, zmodem_label,
        zmodem_percent_text,
    };

    #[test]
    fn zmodem_label_prefixes_direction_and_localizes_picker() {
        assert_eq!(zmodem_label(true, "ser16k.bin"), "发送 ser16k.bin");
        assert_eq!(zmodem_label(false, "ser16k.bin"), "接收 ser16k.bin");
        assert_eq!(
            zmodem_label(true, "Select files to send..."),
            "正在选择要发送的文件…"
        );
    }

    #[test]
    fn zmodem_percent_text_matches_integer_percent() {
        assert_eq!(zmodem_percent_text(Some(0.0)), Some("0%".into()));
        assert_eq!(zmodem_percent_text(Some(0.37)), Some("37%".into()));
        assert_eq!(zmodem_percent_text(Some(1.0)), Some("100%".into()));
        assert_eq!(zmodem_percent_text(None), None);
    }

    /// C# `Border.MonSeg` 的盒子高 = 1 边框 + 3 内边距 + 18 内容 + 3 + 1
    /// = 26px；外层 `Margin="0,1"` 再加 2px。此前 epaint 的 13px 默认行高
    /// 把内容撑到 20px，盒子变成 28px（截图差 2px），用 18px 行盒修正。
    #[test]
    fn seg_box_height_matches_csharp() {
        let ctx = egui::Context::default();
        crate::fonts::install_ui_fonts(&ctx, &comtool_term::FontSet::default());
        let theme = crate::theme::Theme::for_skin(crate::theme::Skin::Light);
        let mut rect = egui::Rect::NOTHING;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            rect = super::seg_box(ui, &theme, |ui| {
                super::seg_icon(ui, '\u{f108}', theme.mon_icon_dark);
                super::seg_text(ui, "zhangrui2", theme.mon_seg_text);
            });
        });
        output.textures_delta.clear();
        assert_eq!(rect.height(), 28.0, "26px 盒子 + 上下各 1px 外边距");
    }

    #[test]
    fn segment_texts_match_csharp_view_model() {
        assert_eq!(seg_cpu_text(2.4), "2%");
        assert_eq!(seg_cpu_text(100.0), "100%");
        assert_eq!(seg_ram_text(2.2, 15.61), "2.20 GB / 15.61 GB");
        assert_eq!(seg_net_text(0.014), "0.01 Mb/s");
        assert_eq!(seg_partition_text("/", 42), "/: 42%");
    }
}
