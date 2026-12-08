//! 左侧会话栏：单一「User sessions」列表，按类型分组（串口 / SSH / Telnet / TCP）。
//!
//! 渲染只读（点击结果收集到局部变量，面板外再执行连接动作，
//! 避免 egui 闭包内对 self 的可变/不可变借用冲突）。
//! M2-WP1：模型构建器 `build_sections` 为纯函数（headless 可测）；
//! 右键菜单 / 状态点 / 移除确认由 T4 在本文件增强。

use comtool_core::{AppConfig, SerialSession, SshSession, TcpSession, TelnetSession, session};

use crate::app::ComtoolApp;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionKind {
    Serial,
    Ssh,
    Telnet,
    Tcp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ConnState {
    #[default]
    Idle,
    Connecting,
    Open,
}

pub struct SidebarRow {
    pub kind: SessionKind,
    /// 会话 id：串口 = 归一 port（小写），SSH = `user@host:port` key。
    pub id: String,
    /// 行首行标题（MobaXterm 式：`COM99 (USB-SERIAL CH340)` / `lab (root@…:22)`）。
    pub title: String,
    /// 行副标题（串口 = `115200 8N1`；SSH 无）。
    pub sub: Option<String>,
    pub state: ConnState,
}

pub struct SidebarSection {
    pub title: String,
    pub rows: Vec<SidebarRow>,
}

fn rank(s: &ConnState) -> u8 {
    match s {
        ConnState::Idle => 0,
        ConnState::Connecting => 1,
        ConnState::Open => 2,
    }
}

/// 同 id 多条 tab 状态取优先级最高（Open > Connecting > Idle）。
fn state_of(tab_states: &[(String, ConnState)], id: &str) -> ConnState {
    let mut best = ConnState::Idle;
    for (sid, st) in tab_states {
        if sid == id && rank(st) > rank(&best) {
            best = *st;
        }
    }
    best
}

/// 构建侧栏分组（C# `MainViewModel.LoadSessions` 对齐）：
/// - 串口组 `串口`：按 port 自然序、再按 name 自然序；空组省略；
/// - SSH 组 `SSH`：按显示名（小写）序、再按 key 序；空组省略。
pub fn build_sections(
    cfg: &AppConfig,
    live_ports: &[(String, String)],
    ports_scan_succeeded: bool,
    tab_states: &[(String, ConnState)],
) -> Vec<SidebarSection> {
    let mut out: Vec<SidebarSection> = Vec::new();

    // ── 串口组 ──
    let mut serials: Vec<&SerialSession> = cfg.serial_sessions.iter().collect();
    serials.sort_by(|a, b| {
        session::natural_cmp(&a.serial.port, &b.serial.port)
            .then_with(|| session::natural_cmp(&a.name, &b.name))
    });
    if ports_scan_succeeded {
        // C# `MainViewModel.LoadSessions`：扫描成功时隐藏当前不存在的串口；
        // 扫描失败时保留全部记忆会话，便于设备重新插回后恢复。
        serials.retain(|s| {
            let port = if s.port.trim().is_empty() {
                s.serial.port.trim()
            } else {
                s.port.trim()
            };
            live_ports
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(port))
        });
    }
    if !serials.is_empty() {
        let rows = serials
            .iter()
            .map(|s| {
                // 显示 port 用顶层 port（C# Name = session.Port），空则回落 serial.port
                let port = if s.port.trim().is_empty() {
                    s.serial.port.trim().to_string()
                } else {
                    s.port.trim().to_string()
                };
                let id = session::normalize_port_name(&port);
                let detail = session::serial_detail(&s.name, &port, live_ports);
                SidebarRow {
                    kind: SessionKind::Serial,
                    id: id.clone(),
                    title: session::serial_row_title(&port, detail.as_deref()),
                    sub: Some(session::serial_connection_summary(&s.serial)),
                    state: state_of(tab_states, &id),
                }
            })
            .collect();
        out.push(SidebarSection {
            title: "串口".into(),
            rows,
        });
    }

    // ── SSH 组 ──
    let mut sshs: Vec<&SshSession> = cfg.ssh_sessions.iter().collect();
    sshs.sort_by(|a, b| {
        session::ssh_display_name(a)
            .to_lowercase()
            .cmp(&session::ssh_display_name(b).to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    if !sshs.is_empty() {
        let rows = sshs
            .iter()
            .map(|s| SidebarRow {
                kind: SessionKind::Ssh,
                id: s.key.clone(),
                title: session::ssh_row_title(s),
                sub: None,
                state: state_of(tab_states, &s.key),
            })
            .collect();
        out.push(SidebarSection {
            title: "SSH".into(),
            rows,
        });
    }

    // ── Telnet 组 ──
    let mut telnets: Vec<&TelnetSession> = cfg.telnet_sessions.iter().collect();
    telnets.sort_by(|a, b| {
        session::natural_cmp(
            &session::telnet_display_name(a),
            &session::telnet_display_name(b),
        )
        .then_with(|| a.key.cmp(&b.key))
    });
    if !telnets.is_empty() {
        let rows = telnets
            .iter()
            .map(|s| SidebarRow {
                kind: SessionKind::Telnet,
                id: s.key.clone(),
                title: session::telnet_row_title(s),
                sub: None,
                state: state_of(tab_states, &s.key),
            })
            .collect();
        out.push(SidebarSection {
            title: "Telnet".into(),
            rows,
        });
    }

    // ── TCP 组（UDP 会话保留在配置中但不显示）──
    let mut tcps: Vec<&TcpSession> = cfg
        .tcp_sessions
        .iter()
        .filter(|s| !session::is_udp_session(s))
        .collect();
    tcps.sort_by(|a, b| {
        session::natural_cmp(&session::tcp_display_name(a), &session::tcp_display_name(b))
            .then_with(|| a.key.cmp(&b.key))
    });
    if !tcps.is_empty() {
        let rows = tcps
            .iter()
            .map(|s| SidebarRow {
                kind: SessionKind::Tcp,
                id: s.key.clone(),
                title: session::tcp_row_title(s),
                sub: None,
                state: state_of(tab_states, &s.key),
            })
            .collect();
        out.push(SidebarSection {
            title: "TCP".into(),
            rows,
        });
    }

    out
}

/// 状态点颜色（对齐 C# SessionItem.IconBrush）。
fn state_color(state: ConnState) -> egui::Color32 {
    match state {
        ConnState::Idle => egui::Color32::from_rgb(0x90, 0xA4, 0xAE),
        ConnState::Connecting => egui::Color32::from_rgb(0x15, 0x65, 0xC0),
        ConnState::Open => egui::Color32::from_rgb(0x43, 0xA0, 0x47),
    }
}

/// 轨道宽度与按钮高度（C# `AppStyles.axaml` RailButton：Width=40 Height=44）。
pub const RAIL_W: f32 = 40.0;
pub const RAIL_BTN_H: f32 = 44.0;
/// rail 图标字形与颜色（C# `SessionSidebar.axaml`：FontAwesome、FontSize=16）。
pub const RAIL_GLYPH_SESSIONS: char = '\u{f005}';
pub const RAIL_GLYPH_TOOLS: char = '\u{f7d9}';
pub const RAIL_GLYPH_MACROS: char = '\u{f1d8}';
pub const RAIL_GLYPH_SFTP: char = '\u{f57d}';
pub const RAIL_COLOR_SESSIONS: [u8; 3] = [0xf2, 0xb0, 0x1e];
pub const RAIL_COLOR_TOOLS: [u8; 3] = [0xe8, 0x73, 0x4a];
pub const RAIL_COLOR_MACROS: [u8; 3] = [0x2f, 0x7e, 0xd8];
pub const RAIL_COLOR_SFTP: [u8; 3] = [0xff, 0x98, 0x00];

/// rail 按钮：FontAwesome 16px 字形 + 固定类型色，选中/悬停底色由主题给出（C# 同）。
fn rail_button(
    ui: &mut egui::Ui,
    glyph: char,
    color: [u8; 3],
    active: bool,
    rail_bg: egui::Color32,
    rail_active: egui::Color32,
    border: egui::Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(RAIL_W, RAIL_BTN_H),
        egui::Sense::click(),
    );
    // C# `Button.RailButton`：透明底（露出 rail 底色），hover/active 白底；
    // 非 active 按钮下沿 1px `SidebarBorderBrush`，active 的 BorderThickness=0。
    if active || resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, rail_active);
    } else {
        ui.painter().rect_filled(rect, 0.0, rail_bg);
    }
    // C# 按钮内容垂直居中；FontAwesome 字形的字面框比 em 框略低，
    // 按 1038×730 截图实测统一上移 1.5px。
    ui.painter().text(
        rect.center() - egui::vec2(0.0, 1.5),
        egui::Align2::CENTER_CENTER,
        glyph.to_string(),
        egui::FontId::new(
            16.0,
            egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
        ),
        egui::Color32::from_rgb(color[0], color[1], color[2]),
    );
    if !active {
        // 1px 下边框只占最后一行；线段抗锯齿会摊到两行。
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(rect.left(), rect.bottom() - 1.0),
                egui::pos2(rect.right(), rect.bottom()),
            ),
            0.0,
            border,
        );
    }
    resp
}

/// 侧栏最左 40 px 轨道：会话列表 / 工具页 / 宏页。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SidebarTab {
    #[default]
    Sessions,
    Tools,
    /// 宏页：录制 + 已保存宏列表（C# `IsMacrosTab`）。
    Macros,
    /// SSH 浏览器（SFTP 面板）；仅当活动 tab 是已连接的 SSH 会话时可见（C# 同）。
    SshBrowser,
}

/// SFTP 侧栏宽度区间（C# `MainWindow.axaml.cs:36,4170-4178`）：
/// `limit=max(300, 窗口宽-260)`，下限 `min(360, limit)`，上限 `min(720, limit)`。
pub fn sftp_panel_limits(window_w: f32) -> (f32, f32) {
    let limit = (window_w - 260.0).max(300.0);
    (360.0_f32.min(limit), 720.0_f32.min(limit))
}

pub fn draw_sidebar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let tab_states = app.tab_states();
    let sections = build_sections(
        &app.cfg,
        &app.ports,
        app.ports_scan_succeeded,
        &tab_states,
    );
    let rail_bg = app.theme.rail_bg;
    let rail_active = app.theme.rail_active;
    let rail_border = app.theme.border;
    let sidebar_w = app.sidebar_width;
    // SSH 浏览器页与会话页各用一份 Panel 状态：宽度互相独立（C# 同）。
    // C# `MainWindow.axaml:95` 的 460 是含 rail 的整列宽，且 `SessionSidebar`
    // 无面板内边距，只有顶部 5px 外边距；去掉 egui 默认 8px 水平内边距，
    // 内容区才与 C# 一样为 420px（否则 460-16-40=404，名称列被压到下限）。
    let frame = egui::Frame::side_top_panel(ui.style())
        // C# 侧栏与内容区之间没有分隔线（`SessionSidebar.axaml` 无 Border），
        // egui 默认的 side panel stroke 会在边界画 1px #b4b4b4，去掉。
        .stroke(egui::Stroke::NONE)
        .inner_margin(egui::Margin {
            left: 0,
            right: 0,
            top: 5,
            bottom: 0,
        });
    let panel = if !app.sidebar_visible {
        // C# 折叠时 `Sidebar.IsVisible = true`、第 0 列宽 40：只留轨道。
        // 沿用当前页的面板 id，展开后宽度与滚动状态不丢。
        let id = if app.sidebar_tab == SidebarTab::SshBrowser {
            "comtool_sftp_browser"
        } else {
            "comtool_sidebar"
        };
        egui::Panel::left(id)
            .frame(frame)
            .show_separator_line(false)
            .exact_size(RAIL_W)
            .resizable(false)
    } else if app.sidebar_tab == SidebarTab::SshBrowser {
        // SFTP 页与 C# 一样走 3px 分隔条：宽度取 `_browserSidebarWidth`
        // （默认 460），按当前窗口宽夹取。不要用 egui 面板自带的 resize：
        // 拖动时它只把内容裁剪到指针位置，面板矩形和内容区宽度保持不变，
        // 中间露出未绘制的清屏色（黑带），且松手后宽度才生效。
        let (min_w, max_w) = sftp_panel_limits(ui.available_width());
        app.sftp_width_range = (min_w, max_w);
        let width = app.browser_sidebar_width.clamp(min_w, max_w);
        egui::Panel::left("comtool_sftp_browser")
            .frame(frame)
            // Panel 默认开启 `show_separator_line`，会在边界另画一条
            // 1px #b4b4b4 竖线；C# 侧栏与内容区之间没有这条线。
            .show_separator_line(false)
            .exact_size(width)
            .resizable(false)
    } else {
        // 宽度由 `app.rs` 的 3px 分隔条控制；面板自带 resize 会另开一条
        // 不可见的拖拽热区，与分隔条抢指针且不写 config。
        egui::Panel::left("comtool_sidebar")
            .frame(frame)
            .show_separator_line(false)
            .exact_size(sidebar_w)
            .resizable(false)
    };
    panel.show(ui, |ui| {
        // C# 侧栏文本全部是 TextBlock：不可选中、指针经过会话行时为手形
        // （`SessionSidebar.axaml:169` Cursor="Hand"）。egui 默认允许选择标签
        // 文本并把指针换成 I 形文本光标，与 C# 不一致，这里统一关闭。
        ui.style_mut().interaction.selectable_labels = false;
        ui.horizontal_top(|ui| {
            // C# `SessionSidebar.axaml:8` 只有 40px rail 与内容两列，列间无
            // 分隔条和外加间距；这里不给两者之间留 item_spacing，内容区
            // 才与 C# 一样宽（420px）。
            ui.spacing_mut().item_spacing.x = 0.0;
            // C# rail 按钮 44px 高且上下紧贴（无 StackPanel 间距），下沿自带
            // 1px 分隔线；egui 默认 item_spacing.y 会把它们拉开。
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.allocate_ui_with_layout(
                egui::vec2(RAIL_W, ui.available_height()),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.painter().rect_filled(ui.max_rect(), 0.0, rail_bg);
                    if rail_button(
                        ui,
                        RAIL_GLYPH_SESSIONS,
                        RAIL_COLOR_SESSIONS,
                        app.sidebar_visible && app.sidebar_tab == SidebarTab::Sessions,
                        rail_bg,
                        rail_active,
                        rail_border,
                    )
                    .on_hover_text("会话（保存的会话列表）")
                    .clicked()
                    {
                        app.rail_click(SidebarTab::Sessions);
                    }
                    if rail_button(
                        ui,
                        RAIL_GLYPH_TOOLS,
                        RAIL_COLOR_TOOLS,
                        app.sidebar_visible && app.sidebar_tab == SidebarTab::Tools,
                        rail_bg,
                        rail_active,
                        rail_border,
                    )
                    .on_hover_text("工具（网络服务器/扫描仪）")
                    .clicked()
                    {
                        app.rail_click(SidebarTab::Tools);
                    }
                    if rail_button(
                        ui,
                        RAIL_GLYPH_MACROS,
                        RAIL_COLOR_MACROS,
                        app.sidebar_visible && app.sidebar_tab == SidebarTab::Macros,
                        rail_bg,
                        rail_active,
                        rail_border,
                    )
                    .on_hover_text("宏（命令一键发送）")
                    .clicked()
                    {
                        app.rail_click(SidebarTab::Macros);
                    }
                    // C# rail 的「SSH browser」图标：只有选中 SSH tab 且已连接时出现。
                    let sftp_visible = crate::sftp_ui::sftp_rail_visible(app.tabs.get(app.active));
                    if sftp_visible
                        && rail_button(
                            ui,
                            RAIL_GLYPH_SFTP,
                            RAIL_COLOR_SFTP,
                            app.sidebar_visible && app.sidebar_tab == SidebarTab::SshBrowser,
                            rail_bg,
                            rail_active,
                            rail_border,
                        )
                        .on_hover_text("SSH 浏览器（SFTP 文件）")
                        .clicked()
                    {
                        app.ssh_browser_click();
                    }
                },
            );
            if app.sidebar_visible {
                ui.vertical(|ui| match app.sidebar_tab {
                    SidebarTab::Sessions => draw_sessions(app, ui, &sections),
                    SidebarTab::Tools => draw_tools(app, ui),
                    SidebarTab::Macros => draw_macros(app, ui),
                    SidebarTab::SshBrowser => crate::sftp_ui::draw_sftp_pane(app, ui),
                });
            }
        });
    });
}

/// 会话行高：C# `Grid MinHeight=28` 只是下限，双行内容（名称+串口参数）
/// 自然高 31px，单行按 28px 居中（`SessionSidebar.axaml:167-195`）。
const SESSION_ROW_H: f32 = 28.0;
const SESSION_ROW_H_TWO_LINE: f32 = 31.0;
/// 节标题高（C# `AppStyles.axaml:453-460` SectionHeader Height=26）。
const SESSION_SECTION_H: f32 = 26.0;
/// 行首图标列宽与图标左内边距（C# 行 `ColumnDefinitions="16,*,Auto"`，
/// 图标 `Margin="6,0,0,0"`）。
const SESSION_ICON_COL: f32 = 16.0;
const SESSION_ICON_PAD_L: f32 = 6.0;
/// 名称/详情列左内边距（C# StackPanel `Margin="6,1,4,1"`）。
const SESSION_TEXT_PAD_L: f32 = 6.0;
const SESSION_TEXT_PAD_R: f32 = 4.0;

fn draw_sessions(app: &mut ComtoolApp, ui: &mut egui::Ui, sections: &[SidebarSection]) {
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    // C# 侧栏头部（`SessionSidebar.axaml:61-140`）：28px 行，左 8 / 右 6 / 上下 2；
    // 会话页显示 15px 人员图标（#5b8fd6）、14px 标题与右侧 24×24 新建按钮。
    // 面板顶部 5px 外边距之后直接是 28px 头部行，不再额外留白。
    let (header, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 28.0),
        egui::Sense::hover(),
    );
    // C# 头部 `Margin="8,2,6,2"`：左右外边距不同，不能对整块等比收缩。
    let header_inner = egui::Rect::from_min_max(
        egui::pos2(header.left() + 8.0, header.top() + 2.0),
        egui::pos2(header.right() - 6.0, header.bottom() - 2.0),
    );
    let mut head_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(header_inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    head_ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
    head_ui.label(
        egui::RichText::new('\u{f007}'.to_string())
            .font(egui::FontId::new(
                15.0,
                egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
            ))
            .color(egui::Color32::from_rgb(0x5b, 0x8f, 0xd6)),
    );
    head_ui.label(
        egui::RichText::new("User sessions")
            .size(14.0)
            .color(app.theme.window_text),
    );
    head_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        crate::app::show_new_session_menu(app, ui);
    });
    // C# 侧栏 `Grid RowDefinitions="28,5,*"`：标题行与正文之间留 5px。
    ui.add_space(5.0);

    // C# `SessionsPanel Margin="4,0,2,0"` + `SessionListFrame`：白底、1px 边框、
    // 圆角 3、内边距 2，填满剩余高度。
    let body = sidebar_body_rect(ui);
    ui.allocate_rect(body, egui::Sense::hover());
    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    body_ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    let card_h = body_ui.available_height();
    sidebar_card(
        &mut body_ui,
        app.theme.card_bg,
        app.theme.border,
        card_h,
        |ui| draw_session_list(app, ui, sections),
    );
}

fn draw_session_list(app: &mut ComtoolApp, ui: &mut egui::Ui, sections: &[SidebarSection]) {
    if sections.is_empty() {
        // C# 空态：`TextBlock` 12px、Margin 4,8,4,0、顶部对齐。
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 28.0),
            egui::Sense::hover(),
        );
        ui.painter().text(
            egui::pos2(rect.left() + 4.0, rect.top() + 8.0),
            egui::Align2::LEFT_TOP,
            "No saved sessions",
            egui::FontId::proportional(12.0),
            app.theme.window_text,
        );
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            ui.set_width(ui.available_width());
            for sec in sections {
                draw_section_header(app, ui, &sec.title);
                for row in &sec.rows {
                    draw_session_row(app, ui, row);
                }
            }
        });
}

/// 节标题：11px Bold、高 26、左内边距 8（C# `AppStyles.axaml` SectionHeader）。
fn draw_section_header(app: &ComtoolApp, ui: &mut egui::Ui, title: &str) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), SESSION_SECTION_H),
        egui::Sense::hover(),
    );
    ui.painter().text(
        egui::pos2(rect.left() + 8.0, rect.top() + 1.0),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::new(
            11.0,
            egui::FontFamily::Name(crate::fonts::UI_BOLD_FAMILY.into()),
        ),
        app.theme.sidebar_section,
    );
}

fn draw_session_row(app: &mut ComtoolApp, ui: &mut egui::Ui, row: &SidebarRow) {
    let (kind, id, title, sub, state) = (
        row.kind,
        row.id.clone(),
        row.title.clone(),
        row.sub.clone(),
        row.state,
    );
    let two_line = sub.is_some();
    let row_h = if two_line {
        SESSION_ROW_H_TWO_LINE
    } else {
        SESSION_ROW_H
    };
    let (rect, row_resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), row_h),
        egui::Sense::click(),
    );
    let row_resp = row_resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    // C# `SessionItem.IconGlyph` 为类型图标（13px），`IconBrush` 按连接状态着色：
    // 连接中 #1565c0、已连接 #43a047、空闲 #90a4ae（MainViewModel.cs:37-49）。
    ui.painter().text(
        egui::pos2(
            rect.left() + SESSION_ICON_PAD_L,
            rect.center().y,
        ),
        egui::Align2::LEFT_CENTER,
        session_kind_glyph(kind).to_string(),
        egui::FontId::new(
            13.0,
            egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
        ),
        state_color(state),
    );

    // C# 名称 11px SemiBold（XAML 局部 FontSize 覆盖样式 12px）；
    // 详情 10px；两者单行，超出省略。
    let connecting = state == ConnState::Connecting;
    let text_right = rect.right()
        - SESSION_TEXT_PAD_R
        - if connecting { 72.0 } else { 0.0 };
    // 双行内容从行顶内缩 1px（C# StackPanel Margin 上下 1）；单行内容在 28px 行内居中。
    let text_top = rect.top() + if two_line { 1.0 } else { 7.0 };
    let text_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + SESSION_ICON_COL + SESSION_TEXT_PAD_L, text_top),
        egui::pos2(text_right, rect.bottom()),
    );
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    text_ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    text_ui.add(
        egui::Label::new(
            egui::RichText::new(&title)
                .size(11.0)
                .color(app.theme.session_name)
                .font(egui::FontId::new(
                    11.0,
                    egui::FontFamily::Name(crate::fonts::UI_BOLD_FAMILY.into()),
                )),
        )
        .truncate(),
    );
    if let Some(sub) = &sub {
        // C# 两行文本间距（11px 行 + 10px 行）比 egui 默认行距多 2px。
        text_ui.add_space(2.0);
        text_ui.add(
            egui::Label::new(
                egui::RichText::new(sub)
                    .size(10.0)
                    .color(app.theme.session_detail),
            )
            .truncate(),
        );
    }
    if connecting {
        // C# `SessionConnecting`：10px SemiBold #1565c0、右外边距 6。
        ui.painter().text(
            egui::pos2(rect.right() - 6.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            "Connecting...",
            egui::FontId::new(
                10.0,
                egui::FontFamily::Name(crate::fonts::UI_BOLD_FAMILY.into()),
            ),
            egui::Color32::from_rgb(0x15, 0x65, 0xc0),
        );
    }

    if row_resp.clicked() {
        app.open_session(kind, &id);
    }
    // 行整体可点（打开会话）；右键弹 打开/编辑/移除 菜单。
    // 注意：container_context_menu 在 egui 0.37 该路径不弹（实测），
    // 用 Response::interact + context_menu。
    row_resp.context_menu(|ui| {
        if ui.button("打开").clicked() {
            app.open_session(kind, &id);
            ui.close();
        }
        if ui.button("编辑会话").clicked() {
            app.edit_session(kind, &id);
            ui.close();
        }
        if ui.button("移除会话").clicked() {
            app.remove_confirm = Some(crate::confirm::remove_prompt(
                &app.cfg,
                &app.pw_cache,
                kind,
                &id,
            ));
            ui.close();
        }
    });
}

/// 会话类型图标（C# `SessionItem.IconGlyph`，`MainViewModel.cs:37-43`）。
fn session_kind_glyph(kind: SessionKind) -> char {
    match kind {
        SessionKind::Serial => '\u{f1e6}',
        SessionKind::Ssh => '\u{f084}',
        SessionKind::Telnet => '\u{f120}',
        SessionKind::Tcp => '\u{f0ac}',
    }
}

const TOOL_ROWS: [(char, [u8; 3], &str); 3] = [
    ('\u{f013}', [0x00, 0x89, 0x7b], "网络服务器"),
    ('\u{f7c0}', [0x5e, 0x35, 0xb1], "网络扫描仪"),
    ('\u{f1eb}', [0x21, 0x96, 0xf3], "端口扫描仪"),
];

/// 侧栏页标题：C# `Grid RowDefinitions="28,5,*"` 的第 0 行，标题 14 px、
/// 左边距 8（`SessionSidebar.axaml:68-100`），行下留 5 px 再进正文。
fn sidebar_title(app: &ComtoolApp, ui: &mut egui::Ui, title: &str) {
    // C# 标题在 28 px 行内再留 2 px 上下外边距；自定义标题栏比原生标题栏矮
    // 4 px，这里补 4 px 让标题与卡片相对窗口的纵向位置一致。
    ui.add_space(4.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::hover());
    ui.painter().text(
        egui::pos2(rect.left() + 14.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.0),
        app.theme.window_text,
    );
    ui.add_space(5.0);
}

/// 正文区：C# 工具/宏面板 `Margin="4,0,2,0"`（`SessionSidebar.axaml:217,256`）。
fn sidebar_body_rect(ui: &mut egui::Ui) -> egui::Rect {
    let avail = ui.available_rect_before_wrap();
    egui::Rect::from_min_max(
        egui::pos2(avail.left() + 4.0, avail.top()),
        egui::pos2(avail.right() - 2.0, avail.bottom()),
    )
}

/// 侧栏卡片：1 px 边框、3 px 圆角、2 px 内边距，背景取
/// `SidebarListBackgroundBrush`（`SessionSidebar.axaml` 三处 Border 同款）。
fn sidebar_card<R>(
    ui: &mut egui::Ui,
    fill: egui::Color32,
    border: egui::Color32,
    height: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let avail = ui.available_rect_before_wrap();
    let rect = egui::Rect::from_min_size(avail.min, egui::vec2(avail.width(), height));
    ui.allocate_rect(rect, egui::Sense::hover());
    ui.painter().rect(
        rect,
        3.0,
        fill,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(3.0);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    add(&mut child)
}

fn draw_tools(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    sidebar_title(app, ui, "Tools");
    let body = sidebar_body_rect(ui);
    ui.allocate_rect(body, egui::Sense::hover());
    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    body_ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    let card_h = body_ui.available_height();
    sidebar_card(
        &mut body_ui,
        app.theme.card_bg,
        app.theme.border,
        card_h,
        |ui| {
            let width = ui.available_width();
            for (idx, (glyph, color, name)) in TOOL_ROWS.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(
                    egui::vec2(width, 32.0),
                    egui::Sense::click(),
                );
                if resp.hovered() {
                    ui.painter().rect_filled(rect, 2.0, app.theme.hover_bg);
                }
                let p = ui.painter();
                p.text(
                    egui::pos2(rect.left() + 10.0 + 9.0, rect.center().y),
                    egui::Align2::CENTER_CENTER,
                    glyph.to_string(),
                    egui::FontId::new(
                        14.0,
                        egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
                    ),
                    egui::Color32::from_rgb(color[0], color[1], color[2]),
                );
                p.text(
                    egui::pos2(rect.left() + 10.0 + 18.0 + 8.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    *name,
                    egui::FontId::proportional(13.0),
                    app.theme.window_text,
                );
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    match idx {
                        0 => app.servers_open = true,
                        1 => app.open_network_scan_window(),
                        _ => app.open_port_scan_window(),
                    }
                }
            }
        },
    );
}


/// 宏行展示文本：(名称, 热键)。
pub fn macro_row_text(m: &comtool_core::macros::Macro) -> (String, Option<String>) {
    (m.name.clone(), m.hotkey.clone())
}

/// 宏页：录制/停止按钮 + 已保存宏列表。
/// 右键菜单、双击执行、导入导出在 Task 6 接入。
fn draw_macros(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    sidebar_title(app, ui, "宏");
    let body = sidebar_body_rect(ui);
    ui.allocate_rect(body, egui::Sense::hover());
    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    body_ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

    // 通栏按钮：录制新宏 / 停止录制宏（无活动 tab 或回放中禁用）。
    let can_toggle = app.tabs.get(app.active).is_some()
        && (app.is_recording() || app.macro_execution.is_none());
    let label = if app.is_recording() { "停止录制宏" } else { "录制新宏" };
    let disabled = !can_toggle;
    let text_color = if disabled {
        app.theme.disabled_text
    } else {
        app.theme.window_text
    };
    let galley = body_ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(11.0),
        text_color,
    );
    // C# `Button.MacroRecordButton`：MinHeight 30、Padding 8,4、图标 14 + 间距 6。
    let btn_w = 8.0 + 14.0 + 6.0 + galley.size().x + 8.0;
    let (btn_rect, btn_resp) =
        body_ui.allocate_exact_size(egui::vec2(btn_w, 30.0), egui::Sense::click());
    let btn_fill = if disabled {
        app.theme.btn_bg
    } else if btn_resp.hovered() {
        app.theme.hover_bg
    } else {
        app.theme.card_bg
    };
    body_ui.painter().rect(
        btn_rect,
        3.0,
        btn_fill,
        egui::Stroke::new(
            1.0,
            if disabled {
                app.theme.btn_bg
            } else {
                app.theme.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    let icon_c = egui::pos2(btn_rect.left() + 8.0 + 7.0, btn_rect.center().y);
    let p = body_ui.painter();
    let red = if disabled {
        egui::Color32::from_rgba_unmultiplied(0xe0, 0x31, 0x31, 140)
    } else {
        egui::Color32::from_rgb(0xe0, 0x31, 0x31)
    };
    if app.is_recording() {
        p.circle_filled(icon_c, 5.5, red);
    } else {
        p.circle_stroke(
            icon_c,
            5.5,
            egui::Stroke::new(
                1.2,
                if disabled {
                    app.theme.disabled_text
                } else {
                    egui::Color32::from_rgb(0x8a, 0x8a, 0x8a)
                },
            ),
        );
        p.circle_filled(icon_c, 3.0, red);
    }
    body_ui.painter().galley(
        egui::pos2(
            btn_rect.left() + 8.0 + 14.0 + 6.0,
            btn_rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        text_color,
    );
    if btn_resp
        .on_hover_cursor(if can_toggle {
            egui::CursorIcon::PointingHand
        } else {
            egui::CursorIcon::Default
        })
        .on_hover_text("录制新宏 / 停止录制")
        .clicked()
        && can_toggle
    {
        if app.is_recording() {
            if let Some(steps) = app.stop_recording() {
                app.macro_name_dialog = Some(crate::macro_ui::MacroNameDialog {
                    value: crate::macro_ui::default_recorded_name(&steps),
                    purpose: crate::macro_ui::NamePurpose::SaveRecording(steps),
                });
            }
        } else {
            app.start_recording();
        }
    }
    body_ui.add_space(4.0);

    // 「已保存的宏」标题卡：C# `Border` Padding 6,4、圆角 3、1 px 边框。
    let header_color = if app.macros.is_empty() {
        egui::Color32::from_rgb(0x9e, 0x9e, 0x9e)
    } else {
        egui::Color32::from_rgb(0x3c, 0x40, 0x43)
    };
    let (head_rect, _) = body_ui.allocate_exact_size(
        egui::vec2(body_ui.available_width(), 25.0),
        egui::Sense::hover(),
    );
    body_ui.painter().rect(
        head_rect,
        3.0,
        app.theme.card_bg,
        egui::Stroke::new(1.0, app.theme.border),
        egui::StrokeKind::Inside,
    );
    body_ui.painter().text(
        egui::pos2(head_rect.left() + 7.0, head_rect.center().y),
        egui::Align2::LEFT_CENTER,
        "已保存的宏",
        egui::FontId::proportional(11.0),
        header_color,
    );
    body_ui.add_space(4.0);

    let list_h = body_ui.available_height();
    sidebar_card(
        &mut body_ui,
        app.theme.card_bg,
        app.theme.border,
        list_h,
        |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for i in 0..app.macros.len() {
                        let (name, hotkey) = macro_row_text(&app.macros[i]);
                        let selected = app.macro_selected == Some(i);
                        let (slot, row_resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 23.0),
                            egui::Sense::click(),
                        );
                        // C# `Border.MacroRow`：Margin 2,1、Padding 4,3、圆角 2。
                        let row = egui::Rect::from_min_max(
                            egui::pos2(slot.left() + 2.0, slot.top() + 1.0),
                            egui::pos2(slot.right() - 2.0, slot.bottom() - 1.0),
                        );
                        let fill = if selected {
                            app.theme.row_sel_bg
                        } else if row_resp.hovered() {
                            app.theme.hover_bg
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        if fill != egui::Color32::TRANSPARENT {
                            ui.painter().rect_filled(row, 2.0, fill);
                        }
                        let c = egui::pos2(row.left() + 4.0 + 6.5, row.center().y);
                        ui.painter().circle_stroke(
                            c,
                            5.5,
                            egui::Stroke::new(1.2, egui::Color32::from_rgb(0x6e, 0x6e, 0x6e)),
                        );
                        ui.painter().add(egui::epaint::Shape::Path(
                            egui::epaint::PathShape::convex_polygon(
                                vec![
                                    egui::pos2(c.x - 1.5, c.y - 3.0),
                                    egui::pos2(c.x - 1.5, c.y + 3.0),
                                    egui::pos2(c.x + 3.0, c.y),
                                ],
                                egui::Color32::from_rgb(0x21, 0x96, 0xf3),
                                egui::Stroke::NONE,
                            ),
                        ));
                        let text_x = row.left() + 4.0 + 13.0 + 6.0;
                        let name_galley = ui.painter().layout_no_wrap(
                            name,
                            egui::FontId::proportional(11.0),
                            app.theme.window_text,
                        );
                        let name_w = name_galley.size().x;
                        ui.painter().galley(
                            egui::pos2(text_x, row.center().y - name_galley.size().y / 2.0),
                            name_galley,
                            app.theme.window_text,
                        );
                        if let Some(h) = &hotkey {
                            ui.painter().text(
                                egui::pos2(text_x + name_w + 6.0, row.center().y),
                                egui::Align2::LEFT_CENTER,
                                h,
                                egui::FontId::proportional(10.0),
                                egui::Color32::from_rgb(0x9e, 0x9e, 0x9e),
                            );
                        }
                        // C# `OnMacroRowTapped`：单击执行（MobaXterm 行为），
                        // 右键只选中并打开上下文菜单。
                        if row_resp.clicked() {
                            app.macro_selected = Some(i);
                            app.start_macro(i);
                        } else if row_resp.secondary_clicked() {
                            app.macro_selected = Some(i);
                        }
                        row_resp.context_menu(|ui| {
                            let label = app.macros[i].name.clone();
                            if ui.button(format!("重命名 \"{label}\"")).clicked() {
                                app.request_rename(i);
                                ui.close();
                            }
                            if ui.button(format!("编辑 \"{label}\"")).clicked() {
                                app.request_edit(i);
                                ui.close();
                            }
                            if ui.button(format!("复制 \"{label}\"")).clicked() {
                                app.duplicate_macro(i);
                                ui.close();
                            }
                            if ui.button(format!("删除 \"{label}\"")).clicked() {
                                app.request_delete(i);
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(format!("分配快捷键 \"{label}\"")).clicked() {
                                app.request_edit(i);
                                ui.close();
                            }
                            if ui.button(format!("执行 \"{label}\"")).clicked() {
                                app.start_macro(i);
                                ui.close();
                            }
                            ui.add_enabled(false, egui::Button::new("创建桌面快捷方式(W)"))
                                .on_disabled_hover_text("暂不支持（框架已预留）");
                            ui.separator();
                            if ui.button("导入宏(Y)").clicked() {
                                app.start_import();
                                ui.close();
                            }
                            if ui.button("导出宏(Z)").clicked() {
                                app.start_export();
                                ui.close();
                            }
                        });
                    }
                });
        },
    );
}


#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use comtool_core::{SerialParams, SerialSession, SshSession};

    fn sp(port: &str, baud: u32) -> SerialParams {
        SerialParams {
            port: port.into(),
            baudrate: baud,
            ..Default::default()
        }
    }

    fn ssp(port: &str, baud: u32, name: &str) -> SerialSession {
        SerialSession {
            port: port.into(),
            name: name.into(),
            serial: sp(port, baud),
            updated: 0,
            extra: Default::default(),
        }
    }

    fn ssh(host: &str, user: &str, alias: &str) -> SshSession {
        SshSession {
            key: comtool_core::ssh_key(user, host, 22),
            host: host.into(),
            port: 22,
            user: user.into(),
            alias: alias.into(),
            ssh_key: String::new(),
            passwd_enc: String::new(),
            monitor: false,
            updated: 0,
            extra: Default::default(),
        }
    }

    #[test]
    fn empty_cfg_no_sections() {
        let cfg = AppConfig::default();
        assert!(build_sections(&cfg, &[], true, &[]).is_empty());
    }

    #[test]
    fn session_row_metrics_match_csharp() {
        // `SessionSidebar.axaml:167`（MinHeight=28、列 16/*/Auto）、
        // `AppStyles.axaml:453-460`（SectionHeader Height=26）。
        assert_eq!(SESSION_ROW_H, 28.0);
        assert_eq!(SESSION_ROW_H_TWO_LINE, 31.0);
        assert_eq!(SESSION_SECTION_H, 26.0);
        assert_eq!(SESSION_ICON_COL, 16.0);
        assert_eq!(SESSION_ICON_PAD_L, 6.0);
        assert_eq!(SESSION_TEXT_PAD_L, 6.0);
    }

    #[test]
    fn session_kind_glyphs_match_csharp() {
        // `MainViewModel.cs:37-43` `SessionItem.IconGlyph`。
        assert_eq!(session_kind_glyph(SessionKind::Serial), '\u{f1e6}');
        assert_eq!(session_kind_glyph(SessionKind::Ssh), '\u{f084}');
        assert_eq!(session_kind_glyph(SessionKind::Telnet), '\u{f120}');
        assert_eq!(session_kind_glyph(SessionKind::Tcp), '\u{f0ac}');
    }

    #[test]
    fn serial_group_sorted_and_formatted() {
        let mut cfg = AppConfig::default();
        cfg.serial_sessions = vec![ssp("COM10", 9600, ""), ssp("COM2", 115200, "my-board")];
        let secs = build_sections(&cfg, &[], false, &[]);
        assert_eq!(secs.len(), 1, "只有串口组");
        assert_eq!(secs[0].title, "串口");
        assert_eq!(secs[0].rows.len(), 2);
        // 自然序：COM2 在 COM10 前
        assert_eq!(secs[0].rows[0].id, "com2");
        assert_eq!(
            secs[0].rows[0].title, "COM2 (my-board)",
            "name≠port → detail"
        );
        assert_eq!(secs[0].rows[0].sub.as_deref(), Some("115200 8N1"));
        assert_eq!(secs[0].rows[1].id, "com10");
        assert_eq!(
            secs[0].rows[1].title, "COM10",
            "name 空且无实时描述 → 裸 port"
        );
    }

    #[test]
    fn serial_detail_from_live_ports() {
        let mut cfg = AppConfig::default();
        cfg.serial_sessions = vec![ssp("COM2", 9600, "")];
        let live = vec![("COM2".into(), "USB-CH340".into())];
        let secs = build_sections(&cfg, &live, true, &[]);
        assert_eq!(secs[0].rows[0].title, "COM2 (USB-CH340)");
    }

    #[test]
    fn serial_sessions_filtered_when_scan_succeeded() {
        let mut cfg = AppConfig::default();
        cfg.serial_sessions = vec![ssp("COM2", 9600, ""), ssp("COM9", 115200, "")];
        let live = vec![("COM2".into(), "USB-CH340".into())];

        // 扫描成功：只保留当前存在的端口。
        let secs = build_sections(&cfg, &live, true, &[]);
        assert_eq!(secs.len(), 1);
        assert_eq!(secs[0].rows.len(), 1);
        assert_eq!(secs[0].rows[0].id, "com2");

        // 扫描失败：保留全部记忆会话。
        let secs = build_sections(&cfg, &live, false, &[]);
        assert_eq!(secs[0].rows.len(), 2);

        // 扫描成功但没有串口：整组省略。
        let secs = build_sections(&cfg, &[], true, &[]);
        assert!(secs.is_empty());
    }

    #[test]
    fn ssh_group_formatted() {
        let mut cfg = AppConfig::default();
        cfg.ssh_sessions = vec![ssh("10.0.0.1", "u", "b"), ssh("10.0.0.2", "u", "a")];
        let secs = build_sections(&cfg, &[], true, &[]);
        assert_eq!(secs.len(), 1, "只有 SSH 组");
        assert_eq!(secs[0].title, "SSH");
        assert_eq!(
            secs[0].rows[0].title, "a (u@10.0.0.2:22)",
            "按 alias 小写序"
        );
        assert_eq!(secs[0].rows[0].sub, None, "SSH 无副标题");
        assert_eq!(secs[0].rows[1].title, "b (u@10.0.0.1:22)");
        assert_eq!(secs[0].rows[0].id, "u@10.0.0.2:22");
    }

    #[test]
    fn state_priority_and_hide_empty() {
        let mut cfg = AppConfig::default();
        cfg.ssh_sessions = vec![ssh("10.0.0.1", "root", "lab")];
        let secs = build_sections(&cfg, &[], true, &[]);
        assert_eq!(secs.len(), 1);
        assert_eq!(secs[0].rows[0].state, ConnState::Idle, "无 tab → Idle");

        let states = vec![
            ("root@10.0.0.1:22".to_string(), ConnState::Connecting),
            ("root@10.0.0.1:22".to_string(), ConnState::Open),
        ];
        let secs = build_sections(&cfg, &[], true, &states);
        assert_eq!(
            secs[0].rows[0].state,
            ConnState::Open,
            "Open 优先于 Connecting"
        );
    }

    #[test]
    fn section_order_and_ids() {
        let mut cfg = AppConfig::default();
        cfg.serial_sessions = vec![ssp("COM2", 9600, "")];
        cfg.ssh_sessions = vec![ssh("10.0.0.1", "root", "")];
        let secs = build_sections(&cfg, &[], false, &[]);
        assert_eq!(secs.len(), 2);
        assert_eq!(secs[0].title, "串口", "组序固定：串口在前");
        assert_eq!(secs[1].title, "SSH");
        assert_eq!(secs[0].rows[0].id, "com2", "串口 id = 归一 port");
        assert_eq!(secs[1].rows[0].id, "root@10.0.0.1:22", "SSH id = key");
        assert_eq!(secs[0].rows[0].kind, SessionKind::Serial);
        assert_eq!(secs[1].rows[0].kind, SessionKind::Ssh);
    }

    #[test]
    fn telnet_and_tcp_groups_and_order() {
        let mut cfg = AppConfig::default();
        cfg.serial_sessions = vec![ssp("COM2", 9600, "")];
        cfg.ssh_sessions = vec![ssh("10.0.0.1", "root", "")];
        cfg.telnet_sessions = vec![
            TelnetSession {
                host: "b".into(),
                port: 23,
                user: "u".into(),
                alias: "zeta".into(),
                ..Default::default()
            },
            TelnetSession {
                host: "a".into(),
                port: 23,
                user: "u".into(),
                alias: "alpha".into(),
                ..Default::default()
            },
        ];
        cfg.tcp_sessions = vec![
            TcpSession {
                protocol: "tcp".into(),
                mode: "server".into(),
                port: 2345,
                ..Default::default()
            },
            TcpSession {
                protocol: "tcp".into(),
                mode: "client".into(),
                target: "127.0.0.1:2345".into(),
                port: 2345,
                ..Default::default()
            },
            TcpSession {
                protocol: "udp".into(),
                mode: "client".into(),
                target: "a:53".into(),
                port: 2345,
                ..Default::default()
            },
        ];
        let secs = build_sections(&cfg, &[], false, &[]);
        let titles: Vec<&str> = secs.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["串口", "SSH", "Telnet", "TCP"]);
        assert_eq!(secs[2].rows[0].title, "alpha (u@a:23)");
        assert_eq!(secs[2].rows[1].title, "zeta (u@b:23)");
        assert_eq!(secs[3].rows.len(), 2, "UDP 不显示");
        assert_eq!(secs[3].rows[0].title, "127.0.0.1:2345 (TCP client)");
        assert_eq!(
            secs[3].rows[1].title,
            "TCP server :2345 (Listening on 0.0.0.0:2345)"
        );
        assert_eq!(secs[3].rows[0].kind, SessionKind::Tcp);
    }

    #[test]
    fn telnet_state_dot_follows_tabs() {
        let mut cfg = AppConfig::default();
        cfg.telnet_sessions = vec![TelnetSession {
            host: "h".into(),
            port: 23,
            user: "u".into(),
            key: "telnet:u@h:23".into(),
            ..Default::default()
        }];
        let states = vec![("telnet:u@h:23".to_string(), ConnState::Connecting)];
        let secs = build_sections(&cfg, &[], true, &states);
        assert_eq!(secs[0].rows[0].state, ConnState::Connecting);
    }

    #[test]
    fn macro_row_text_carries_name_and_hotkey() {
        let m = comtool_core::macros::Macro {
            name: "deploy".into(),
            hotkey: Some("F5".into()),
            ..Default::default()
        };
        assert_eq!(macro_row_text(&m), ("deploy".into(), Some("F5".into())));
        let plain = comtool_core::macros::Macro {
            name: "plain".into(),
            ..Default::default()
        };
        assert_eq!(macro_row_text(&plain), ("plain".into(), None));
    }

    #[test]
    fn sftp_panel_limits_match_csharp() {
        // C#：limit=max(300, W-260)，min=min(360,limit)，max=min(720,limit)。
        assert_eq!(sftp_panel_limits(850.0), (360.0, 590.0));
        assert_eq!(sftp_panel_limits(700.0), (360.0, 440.0));
        assert_eq!(sftp_panel_limits(600.0), (340.0, 340.0));
        assert_eq!(sftp_panel_limits(400.0), (300.0, 300.0));
    }

    #[test]
    fn rail_icons_and_geometry_match_csharp() {
        // 字形/颜色/几何均出自 C# SessionSidebar.axaml + AppStyles.axaml（spec §3.2）
        assert_eq!(RAIL_GLYPH_SESSIONS, '\u{f005}');
        assert_eq!(RAIL_GLYPH_TOOLS, '\u{f7d9}');
        assert_eq!(RAIL_GLYPH_MACROS, '\u{f1d8}');
        assert_eq!(RAIL_GLYPH_SFTP, '\u{f57d}');
        assert_eq!(RAIL_COLOR_SESSIONS, [0xf2, 0xb0, 0x1e]);
        assert_eq!(RAIL_COLOR_TOOLS, [0xe8, 0x73, 0x4a]);
        assert_eq!(RAIL_COLOR_MACROS, [0x2f, 0x7e, 0xd8]);
        assert_eq!(RAIL_COLOR_SFTP, [0xff, 0x98, 0x00]);
        assert_eq!(RAIL_W, 40.0);
        assert_eq!(RAIL_BTN_H, 44.0);
    }
}
