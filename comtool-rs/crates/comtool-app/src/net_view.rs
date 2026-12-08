//! 网络扫描仪 / 端口扫描仪窗口（各自独立顶层 viewport）。
//!
//! 窗口只在对应 `*_open` 为真时显示；标题栏关闭或「关闭」按钮都会取消扫描
//! 并按 C# 语义保存输入（非法输入不覆盖上次的有效值）。状态机在 `net_ui.rs`。

use std::time::Duration;

use comtool_core::config::{NetworkScanSettings, PortScanSettings};
use comtool_net::services::SERVICE_COLUMNS;

use crate::app::ComtoolApp;
use crate::field_style::{radio_row, with_field_style};
use crate::net_ui::{NetDemo, NetDemoKind};

const OPEN_COLOR: egui::Color32 = egui::Color32::from_rgb(0x43, 0xa0, 0x47);
const CLOSED_COLOR: egui::Color32 = egui::Color32::from_rgb(0x9e, 0x9e, 0x9e);
const ERROR_COLOR: egui::Color32 = egui::Color32::from_rgb(0xc6, 0x28, 0x28);
/// C# `SidebarBorderBrush`。
const BORDER: egui::Color32 = egui::Color32::from_rgb(0xb4, 0xb4, 0xb4);
/// C# `SidebarGroupHeaderBrush`。
const HEADER_FILL: egui::Color32 = egui::Color32::from_rgb(0xee, 0xee, 0xee);
/// C# `SidebarSectionBrush`。
const HEADER_TEXT: egui::Color32 = egui::Color32::from_rgb(0x60, 0x7d, 0x8b);
/// C# `WindowTextBrush`。
const TEXT: egui::Color32 = egui::Color32::from_rgb(0x1c, 0x1c, 0x1c);
/// 服务列表头的 FontAwesome 字形与颜色，顺序同 `SERVICE_COLUMNS`。
const SERVICE_ICONS: [(char, [u8; 3]); 7] = [
    ('\u{f120}', [0x42, 0x42, 0x42]),
    ('\u{f108}', [0x19, 0x76, 0xd2]),
    ('\u{f2d0}', [0x02, 0x88, 0xd1]),
    ('\u{f07b}', [0x43, 0xa0, 0x47]),
    ('\u{f120}', [0x6a, 0x1b, 0x9a]),
    ('\u{f0c0}', [0x54, 0x6e, 0x7a]),
    ('\u{f0ac}', [0x19, 0x76, 0xd2]),
];

fn fa(size: f32) -> egui::FontId {
    egui::FontId::new(
        size,
        egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
    )
}

pub fn draw_net_windows(app: &mut ComtoolApp, ctx: &egui::Context) {
    apply_demo(app);
    draw_network_window(app, ctx);
    draw_port_window(app, ctx);
}

/// 消费验收钩子：填字段并立即开始扫描（截图用）。
fn apply_demo(app: &mut ComtoolApp) {
    for demo in std::mem::take(&mut app.net_demo) {
        apply_one_demo(app, demo);
    }
}

fn apply_one_demo(app: &mut ComtoolApp, demo: NetDemo) {
    match demo.kind {
        NetDemoKind::Network { octets, from, to } => {
            app.net_scan_open = true;
            let state = &mut app.net_scan;
            state.o1 = octets[0].clone();
            state.o2 = octets[1].clone();
            state.o3 = octets[2].clone();
            state.from = from;
            state.to = to;
            if let Some(settings) = state.start() {
                save_network(app, settings);
            }
        }
        NetDemoKind::Port { ip, range } => {
            app.port_scan_open = true;
            let state = &mut app.port_scan;
            state.ip = ip;
            state.range_mode = range.is_some();
            if let Some((from, to)) = range {
                state.from = from;
                state.to = to;
            }
            if let Some(settings) = state.start() {
                save_port(app, settings);
            }
        }
    }
}

fn save_network(app: &mut ComtoolApp, settings: NetworkScanSettings) {
    if app.cfg.network_scan != settings {
        app.cfg.network_scan = settings;
        app.save_config();
    }
}

fn save_port(app: &mut ComtoolApp, settings: PortScanSettings) {
    if app.cfg.port_scan != settings {
        app.cfg.port_scan = settings;
        app.save_config();
    }
}

fn draw_network_window(app: &mut ComtoolApp, ctx: &egui::Context) {
    if !app.net_scan_open {
        return;
    }
    let id = egui::ViewportId::from_hash_of("comtool_net_scan");
    let builder = egui::ViewportBuilder::default()
        .with_title("网络扫描")
        .with_inner_size([880.0, 540.0])
        .with_min_inner_size([700.0, 420.0])
        .with_resizable(true);

    let mut close_requested = false;
    ctx.show_viewport_immediate(id, builder, |ctx, _class| {
        if ctx.input(|i| i.viewport().close_requested()) {
            close_requested = true;
            return;
        }
        app.net_scan.poll();
        if app.net_scan.scanning {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(ctx.style())
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
            if draw_network_body(app, ui) {
                close_requested = true;
            }
        });
    });

    if close_requested {
        if let Some(settings) = app.net_scan.close_and_save() {
            save_network(app, settings);
        }
        app.net_scan_open = false;
    }
}

fn draw_port_window(app: &mut ComtoolApp, ctx: &egui::Context) {
    if !app.port_scan_open {
        return;
    }
    let id = egui::ViewportId::from_hash_of("comtool_port_scan");
    let builder = egui::ViewportBuilder::default()
        .with_title("网络扫描")
        .with_inner_size([820.0, 480.0])
        .with_min_inner_size([640.0, 380.0])
        .with_resizable(true);

    let mut close_requested = false;
    ctx.show_viewport_immediate(id, builder, |ctx, _class| {
        if ctx.input(|i| i.viewport().close_requested()) {
            close_requested = true;
            return;
        }
        app.port_scan.poll();
        if app.port_scan.scanning {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(ctx.style())
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
            if draw_port_body(app, ui) {
                close_requested = true;
            }
        });
    });

    if close_requested {
        if let Some(settings) = app.port_scan.close_and_save() {
            save_port(app, settings);
        }
        app.port_scan_open = false;
    }
}

/// 网络扫描窗口默认客户区 880 宽，减两侧 12px 内边距后的内容宽度。
const NET_CONTENT_W: f32 = 856.0;
/// 端口扫描窗口默认客户区 820 宽，减两侧 12px 内边距后的内容宽度。
const PORT_CONTENT_W: f32 = 796.0;

/// 窗口拉宽时把内容整体水平居中，左右留白对称；默认宽度下偏移为 0，
/// 布局与逐像素对齐时完全一致。C# 的 Grid 在加宽后仍左对齐，这里按
/// 用户要求补上自动排版。
fn draw_centered_body(
    ui: &mut egui::Ui,
    natural_w: f32,
    add: impl FnOnce(&mut egui::Ui) -> bool,
) -> bool {
    let avail = ui.available_rect_before_wrap();
    let width = avail.width().min(natural_w);
    let offset = (avail.width() - width) * 0.5;
    if offset <= 0.5 {
        return add(ui);
    }
    let rect = egui::Rect::from_min_size(
        egui::pos2(avail.left() + offset, avail.top()),
        egui::vec2(width, avail.height()),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    add(&mut child)
}

fn draw_network_body(app: &mut ComtoolApp, ui: &mut egui::Ui) -> bool {
    draw_centered_body(ui, NET_CONTENT_W, |ui| draw_network_body_at(app, ui))
}

fn draw_network_body_at(app: &mut ComtoolApp, ui: &mut egui::Ui) -> bool {
    let width = ui.available_width();

    // 顶部表单：C# Border Padding="12,8"，内含 24px 高输入框与 25px 高按钮，
    // 外框高 43px（1+8+25+8+1）。
    let (header, _) = ui.allocate_exact_size(egui::vec2(width, 43.0), egui::Sense::hover());
    let painter = ui.painter().clone();
    painter.rect(
        header,
        3.0,
        egui::Color32::WHITE,
        egui::Stroke::new(1.0, BORDER),
        egui::StrokeKind::Inside,
    );
    let cy = header.center().y;
    painter.text(
        egui::pos2(header.left() + 213.0, cy),
        egui::Align2::RIGHT_CENTER,
        "IP 地址范围:",
        egui::FontId::proportional(12.0),
        TEXT,
    );
    for x in [254.0, 298.0, 342.0] {
        painter.text(
            egui::pos2(header.left() + x, cy),
            egui::Align2::CENTER_CENTER,
            ".",
            egui::FontId::proportional(12.0),
            TEXT,
        );
    }
    painter.text(
        egui::pos2(header.left() + 395.5, cy),
        egui::Align2::CENTER_CENTER,
        "-->",
        egui::FontId::proportional(12.0),
        TEXT,
    );

    let xs = [217.0, 261.0, 305.0, 349.0, 414.0];
    let mut responses = Vec::with_capacity(5);
    {
        let fields = [
            &mut app.net_scan.o1,
            &mut app.net_scan.o2,
            &mut app.net_scan.o3,
            &mut app.net_scan.from,
            &mut app.net_scan.to,
        ];
        for (index, (x, text)) in xs.iter().zip(fields).enumerate() {
            let rect =
                egui::Rect::from_min_size(egui::pos2(header.left() + x, cy - 12.5), egui::vec2(32.0, 24.0));
            responses.push(octet_box_at(ui, index, rect, text));
        }
    }
    // MobaXterm 式跳格：当前框有焦点、恰好 3 位且 0–255 时跳到下一框。
    let texts = [
        app.net_scan.o1.clone(),
        app.net_scan.o2.clone(),
        app.net_scan.o3.clone(),
        app.net_scan.from.clone(),
        app.net_scan.to.clone(),
    ];
    for index in 0..4 {
        if responses[index].changed()
            && responses[index].has_focus()
            && valid_octet(&texts[index])
        {
            ui.memory_mut(|memory| memory.request_focus(responses[index + 1].id));
        }
    }

    let start_rect = egui::Rect::from_min_size(
        egui::pos2(header.left() + 464.0, cy - 12.5),
        egui::vec2(97.0, 24.0),
    );
    let start = action_button(
        ui,
        &app.theme,
        start_rect,
        '\u{f04b}',
        "Start scan",
        !app.net_scan.scanning,
        "Start scan",
    );
    if start.clicked()
        && let Some(settings) = app.net_scan.start()
    {
        save_network(app, settings);
    }
    let stop_rect = egui::Rect::from_min_size(
        egui::pos2(header.left() + 567.0, cy - 12.5),
        egui::vec2(67.0, 24.0),
    );
    let stop = action_button(
        ui,
        &app.theme,
        stop_rect,
        '\u{f28d}',
        "停止",
        app.net_scan.scanning,
        "停止扫描",
    );
    if stop.clicked() {
        app.net_scan.stop();
    }

    // 状态行：C# StackPanel Margin="2,6,2,0"，无内容时不占高度。
    let has_status = !app.net_scan.status.is_empty() || !app.net_scan.error.is_empty();
    let mut x = header.left() + 2.0;
    let status_y = header.bottom() + 7.0;
    if !app.net_scan.status.is_empty() {
        let galley = painter.layout_no_wrap(
            app.net_scan.status.clone(),
            egui::FontId::proportional(12.0),
            HEADER_TEXT,
        );
        x += galley.size().x + 10.0;
        painter.galley(egui::pos2(header.left() + 2.0, status_y), galley, HEADER_TEXT);
    }
    if !app.net_scan.error.is_empty() {
        painter.text(
            egui::pos2(x, status_y),
            egui::Align2::LEFT_TOP,
            &app.net_scan.error,
            egui::FontId::proportional(12.0),
            ERROR_COLOR,
        );
    }
    let table_top = header.bottom() + if has_status { 28.0 } else { 12.0 };

    let content_bottom = ui.max_rect().bottom();
    let close_top = content_bottom - 25.0;
    let table = egui::Rect::from_min_max(
        egui::pos2(header.left(), table_top),
        egui::pos2(header.right(), close_top - 10.0),
    );
    painter.rect(
        table,
        3.0,
        egui::Color32::WHITE,
        egui::Stroke::new(1.0, BORDER),
        egui::StrokeKind::Inside,
    );
    let band = egui::Rect::from_min_max(
        egui::pos2(table.left() + 1.0, table.top() + 1.0),
        egui::pos2(table.right() - 1.0, table.top() + 26.0),
    );
    painter.rect_filled(band, 0.0, HEADER_FILL);
    painter.hline(
        band.x_range(),
        band.bottom(),
        egui::Stroke::new(1.0, BORDER),
    );
    // C# 表头列宽：IP 130、名称 161、7 个服务列各 61，最后一列右侧留白。
    let table_x = table.left();
    let cell_cy = band.center().y;
    draw_header_cell(&painter, table_x + 69.0, cell_cy, None, "IP 地址");
    draw_header_cell(&painter, table_x + 210.0, cell_cy, None, "名称");
    for (index, (glyph, color)) in SERVICE_ICONS.iter().enumerate() {
        let cx = table_x + 321.5 + 61.0 * index as f32;
        draw_header_cell(
            &painter,
            cx,
            cell_cy,
            Some((*glyph, egui::Color32::from_rgb(color[0], color[1], color[2]))),
            SERVICE_COLUMNS[index].label,
        );
    }
    for boundary in [130.0, 291.0, 352.0, 413.0, 474.0, 535.0, 596.0, 657.0] {
        painter.vline(
            table_x + boundary,
            band.top() + 5.0..=band.bottom() - 6.0,
            egui::Stroke::new(1.0, BORDER),
        );
    }

    let rows_rect = egui::Rect::from_min_max(
        egui::pos2(table.left() + 1.0, band.bottom() + 1.0),
        egui::pos2(table.right() - 1.0, table.bottom() - 1.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rows_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    if !app.net_scan.rows.is_empty() {
        let row_w = rows_rect.width() - 2.0;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                ui.add_space(3.0);
                for row in &app.net_scan.rows {
                    let (row_rect, _) =
                        ui.allocate_exact_size(egui::vec2(row_w, 19.0), egui::Sense::hover());
                    let p = ui.painter();
                    let rcy = row_rect.center().y;
                    p.text(
                        egui::pos2(table_x + 69.0, rcy),
                        egui::Align2::CENTER_CENTER,
                        row.ip.to_string(),
                        egui::FontId::proportional(11.0),
                        TEXT,
                    );
                    let name_clip = egui::Rect::from_min_max(
                        egui::pos2(table_x + 130.0, row_rect.top()),
                        egui::pos2(table_x + 291.0, row_rect.bottom()),
                    );
                    if !row.name.is_empty() {
                        p.with_clip_rect(name_clip).text(
                            egui::pos2(table_x + 210.0, rcy),
                            egui::Align2::CENTER_CENTER,
                            &row.name,
                            egui::FontId::proportional(11.0),
                            TEXT,
                        );
                    }
                    for (index, cell) in row.cells.iter().enumerate() {
                        let (glyph, color) = if cell.pending {
                            ('\u{f141}', CLOSED_COLOR)
                        } else if cell.open {
                            ('\u{f00c}', OPEN_COLOR)
                        } else {
                            ('\u{f00d}', CLOSED_COLOR)
                        };
                        p.text(
                            egui::pos2(table_x + 320.5 + 60.0 * index as f32, rcy),
                            egui::Align2::CENTER_CENTER,
                            glyph.to_string(),
                            fa(12.0),
                            color,
                        );
                    }
                }
            });
    }

    let close_rect = egui::Rect::from_min_size(
        egui::pos2(header.center().x - 36.5, close_top),
        egui::vec2(73.0, 25.0),
    );
    action_button(
        ui,
        &app.theme,
        close_rect,
        '\u{f00d}',
        "关闭",
        true,
        "",
    )
    .clicked()
}

fn draw_port_body(app: &mut ComtoolApp, ui: &mut egui::Ui) -> bool {
    draw_centered_body(ui, PORT_CONTENT_W, |ui| draw_port_body_at(app, ui))
}

fn draw_port_body_at(app: &mut ComtoolApp, ui: &mut egui::Ui) -> bool {
    let width = ui.available_width();
    let (header, _) = ui.allocate_exact_size(egui::vec2(width, 131.0), egui::Sense::hover());
    let painter = ui.painter().clone();
    painter.rect(
        header,
        3.0,
        egui::Color32::WHITE,
        egui::Stroke::new(1.0, BORDER),
        egui::StrokeKind::Inside,
    );

    // IP 地址行：Padding 顶部 10，文本框 260×32。
    let ip_cy = header.top() + 27.0;
    painter.text(
        egui::pos2(header.left() + 13.0, ip_cy),
        egui::Align2::LEFT_CENTER,
        "IP 地址:",
        egui::FontId::proportional(12.0),
        TEXT,
    );
    let field_rect = egui::Rect::from_min_size(
        egui::pos2(header.left() + 63.0, ip_cy - 16.0),
        egui::vec2(260.0, 32.0),
    );
    {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(field_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        with_field_style(&mut child, |ui| {
            ui.add_sized(
                field_rect.size(),
                egui::TextEdit::singleline(&mut app.port_scan.ip)
                    .font(egui::FontId::proportional(12.0))
                    .margin(egui::Margin::symmetric(11, 0))
                    .align(egui::Align2::LEFT_CENTER),
            );
        });
    }

    // 单选行与端口范围输入。
    let radio_cy = header.top() + 68.5;
    if radio_at(ui, header.left() + 13.0, radio_cy, !app.port_scan.range_mode, "仅扫描已知端口").clicked() {
        app.port_scan.range_mode = false;
    }
    if radio_at(ui, header.left() + 139.0, radio_cy, app.port_scan.range_mode, "扫描端口范围").clicked() {
        app.port_scan.range_mode = true;
    }
    let from_rect = egui::Rect::from_min_size(
        egui::pos2(header.left() + 253.0, radio_cy - 16.0),
        egui::vec2(64.0, 32.0),
    );
    let to_rect = egui::Rect::from_min_size(
        egui::pos2(header.left() + 362.0, radio_cy - 16.0),
        egui::vec2(64.0, 32.0),
    );
    if app.port_scan.range_mode {
        port_field(ui, from_rect, &mut app.port_scan.from);
        port_field(ui, to_rect, &mut app.port_scan.to);
    } else {
        disabled_field(ui, from_rect, &app.port_scan.from);
        disabled_field(ui, to_rect, &app.port_scan.to);
    }
    painter.text(
        egui::pos2((from_rect.right() + to_rect.left()) * 0.5, radio_cy),
        egui::Align2::CENTER_CENTER,
        "-->",
        egui::FontId::proportional(12.0),
        TEXT,
    );

    // 按钮行右对齐：Stop 右缘距内容右缘 12px，两按钮间距 8。
    let stop_x = header.right() - 13.0 - 67.0;
    let start_x = stop_x - 8.0 - 97.0;
    let button_y = header.top() + 95.0;
    let start = action_button(
        ui,
        &app.theme,
        egui::Rect::from_min_size(egui::pos2(start_x, button_y), egui::vec2(97.0, 24.0)),
        '\u{f04b}',
        "Start scan",
        !app.port_scan.scanning,
        "Start scan",
    );
    if start.clicked()
        && let Some(settings) = app.port_scan.start()
    {
        save_port(app, settings);
    }
    let stop = action_button(
        ui,
        &app.theme,
        egui::Rect::from_min_size(egui::pos2(stop_x, button_y), egui::vec2(67.0, 24.0)),
        '\u{f28d}',
        "停止",
        app.port_scan.scanning,
        "停止",
    );
    if stop.clicked() {
        app.port_scan.stop();
    }

    let has_status = !app.port_scan.status.is_empty() || !app.port_scan.error.is_empty();
    let mut x = header.left() + 2.0;
    let status_y = header.bottom() + 7.0;
    if !app.port_scan.status.is_empty() {
        let galley = painter.layout_no_wrap(
            app.port_scan.status.clone(),
            egui::FontId::proportional(12.0),
            HEADER_TEXT,
        );
        x += galley.size().x + 10.0;
        painter.galley(egui::pos2(header.left() + 2.0, status_y), galley, HEADER_TEXT);
    }
    if !app.port_scan.error.is_empty() {
        painter.text(
            egui::pos2(x, status_y),
            egui::Align2::LEFT_TOP,
            &app.port_scan.error,
            egui::FontId::proportional(12.0),
            ERROR_COLOR,
        );
    }

    let content_bottom = ui.max_rect().bottom();
    let close_top = content_bottom - 25.0;
    let result_top = header.bottom() + if has_status { 28.0 } else { 12.0 };
    let result = egui::Rect::from_min_max(
        egui::pos2(header.left(), result_top),
        egui::pos2(header.right(), close_top - 10.0),
    );
    painter.rect(
        result,
        3.0,
        egui::Color32::WHITE,
        egui::Stroke::new(1.0, BORDER),
        egui::StrokeKind::Inside,
    );
    let result_inner = result.shrink(1.0);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(result_inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            // C# 结果框：Border Padding=2 + TextBox 默认左/上内边距，行高 14。
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(9.0);
            for line in app.port_scan.result.lines() {
                let galley = ui.painter().layout_no_wrap(
                    line.to_owned(),
                    egui::FontId::monospace(12.0),
                    TEXT,
                );
                let (row, _) = ui.allocate_exact_size(
                    egui::vec2(galley.size().x.max(result_inner.width() - 4.0), 14.0),
                    egui::Sense::hover(),
                );
                ui.painter().galley(
                    egui::pos2(row.left() + 12.0, row.center().y - galley.size().y * 0.5),
                    galley,
                    TEXT,
                );
            }
        });

    let close_rect = egui::Rect::from_min_size(
        egui::pos2(header.center().x - 36.5, close_top),
        egui::vec2(73.0, 25.0),
    );
    action_button(
        ui,
        &app.theme,
        close_rect,
        '\u{f00d}',
        "关闭",
        true,
        "",
    )
    .clicked()
}

fn valid_octet(text: &str) -> bool {
    text.len() == 3 && text.parse::<u16>().is_ok_and(|value| value <= 255)
}

fn octet_box_at(
    ui: &mut egui::Ui,
    index: usize,
    rect: egui::Rect,
    text: &mut String,
) -> egui::Response {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    with_field_style(&mut child, |ui| {
        ui.add_sized(
            rect.size(),
            egui::TextEdit::singleline(text)
                .id_salt(("net_scan_octet", index))
                .char_limit(3)
                .font(egui::FontId::proportional(12.0))
                .margin(egui::Margin::ZERO)
                .align(egui::Align2::CENTER_CENTER),
        )
    })
}

fn port_field(ui: &mut egui::Ui, rect: egui::Rect, text: &mut String) {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    with_field_style(&mut child, |ui| {
        ui.add_sized(
            rect.size(),
            egui::TextEdit::singleline(text)
                .font(egui::FontId::proportional(12.0))
                .align(egui::Align2::CENTER_CENTER),
        );
    });
}

fn disabled_field(ui: &egui::Ui, rect: egui::Rect, text: &str) {
    let painter = ui.painter();
    painter.rect(
        rect,
        2.0,
        egui::Color32::from_rgb(0xcc, 0xcc, 0xcc),
        egui::Stroke::new(1.0, egui::Color32::from_rgb(0xb8, 0xb8, 0xb8)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(12.0),
        egui::Color32::from_rgb(0x7a, 0x7a, 0x7a),
    );
}

/// 自绘 C# `Button.SidebarActionButton`：accent 底、白字、3px 圆角、
/// 11px 图标 + 6px 间距 + 11px 文本；禁用时整体按 C# 0.5 不透明度降为浅灰。
fn action_button(
    ui: &mut egui::Ui,
    theme: &crate::theme::Theme,
    rect: egui::Rect,
    glyph: char,
    label: &str,
    enabled: bool,
    tip: &str,
) -> egui::Response {
    let resp = ui.interact(
        rect,
        ui.scope_id().with((
            "scan_action",
            label,
            rect.left() as i32,
            rect.top() as i32,
        )),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let fill = if !enabled {
        egui::Color32::from_rgb(0xe6, 0xe6, 0xe6)
    } else if resp.hovered() {
        theme.accent_hover
    } else {
        theme.accent
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, fill);
    let white = if enabled {
        egui::Color32::WHITE
    } else {
        egui::Color32::from_rgb(0xf2, 0xf2, 0xf2)
    };
    let icon = painter.layout_no_wrap(glyph.to_string(), fa(11.0), white);
    let text = painter.layout_no_wrap(label.to_owned(), egui::FontId::proportional(11.0), white);
    let total = icon.size().x + 6.0 + text.size().x;
    let x0 = rect.center().x - total * 0.5;
    let cy = rect.center().y;
    painter.galley(
        egui::pos2(x0, cy - icon.size().y * 0.5),
        icon.clone(),
        white,
    );
    painter.galley(
        egui::pos2(x0 + icon.size().x + 6.0, cy - text.size().y * 0.5),
        text,
        white,
    );
    if enabled && !tip.is_empty() {
        resp.on_hover_text(tip)
    } else {
        resp
    }
}

fn radio_at(ui: &mut egui::Ui, left: f32, cy: f32, checked: bool, text: &str) -> egui::Response {
    let text_w = ui
        .painter()
        .layout_no_wrap(
            text.to_owned(),
            egui::FontId::proportional(12.0),
            egui::Color32::WHITE,
        )
        .size()
        .x;
    let width = 20.0 + 8.0 + text_w + 2.0;
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_size(
                egui::pos2(left, cy - 10.0),
                egui::vec2(width, 20.0),
            ))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    radio_row(&mut child, checked, text)
}

fn draw_header_cell(
    painter: &egui::Painter,
    center_x: f32,
    cy: f32,
    icon: Option<(char, egui::Color32)>,
    label: &str,
) {
    let label_galley = painter.layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(11.0),
        HEADER_TEXT,
    );
    let (icon_w, icon_galley) = match icon {
        Some((glyph, color)) => {
            let g = painter.layout_no_wrap(glyph.to_string(), fa(10.0), color);
            let w = g.size().x;
            (w + 3.0, Some((g, color)))
        }
        None => (0.0, None),
    };
    let total = icon_w + label_galley.size().x;
    let x0 = center_x - total * 0.5;
    if let Some((g, color)) = icon_galley {
        painter.galley(egui::pos2(x0, cy - g.size().y * 0.5), g, color);
    }
    painter.galley(
        egui::pos2(x0 + icon_w, cy - label_galley.size().y * 0.5),
        label_galley,
        HEADER_TEXT,
    );
}
