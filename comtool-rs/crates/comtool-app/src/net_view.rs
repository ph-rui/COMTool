//! 网络扫描仪 / 端口扫描仪窗口（各自独立顶层 viewport）。
//!
//! 窗口只在对应 `*_open` 为真时显示；标题栏关闭或「关闭」按钮都会取消扫描
//! 并按 C# 语义保存输入（非法输入不覆盖上次的有效值）。状态机在 `net_ui.rs`。

use std::time::Duration;

use comtool_core::config::{NetworkScanSettings, PortScanSettings};
use comtool_net::services::SERVICE_COLUMNS;

use crate::app::ComtoolApp;
use crate::field_style::radio_row;
use crate::net_ui::{NetDemo, NetDemoKind};

const OPEN_COLOR: egui::Color32 = egui::Color32::from_rgb(0x43, 0xa0, 0x47);
const GRAY: egui::Color32 = egui::Color32::from_rgb(0x9e, 0x9e, 0x9e);
const ERROR_COLOR: egui::Color32 = egui::Color32::from_rgb(0xc6, 0x28, 0x28);
/// IP / 名称 / 7 个服务列。
const COL_W: [f32; 9] = [120.0, 160.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0];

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
        egui::CentralPanel::default().show(ctx, |ui| {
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
        egui::CentralPanel::default().show(ctx, |ui| {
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

fn draw_network_body(app: &mut ComtoolApp, ui: &mut egui::Ui) -> bool {
    ui.add_space(8.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.add_sized(
                [90.0, 20.0],
                egui::Label::new("IP 地址范围:").halign(egui::Align::RIGHT),
            );
            let responses = [
                octet_box(ui, 0, &mut app.net_scan.o1),
                {
                    ui.label(".");
                    octet_box(ui, 1, &mut app.net_scan.o2)
                },
                {
                    ui.label(".");
                    octet_box(ui, 2, &mut app.net_scan.o3)
                },
                {
                    ui.label(".");
                    octet_box(ui, 3, &mut app.net_scan.from)
                },
                {
                    ui.label(" --> ");
                    octet_box(ui, 4, &mut app.net_scan.to)
                },
            ];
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
            ui.add_space(8.0);
            let start = ui.add_enabled(!app.net_scan.scanning, egui::Button::new("Start scan"));
            if start.clicked()
                && let Some(settings) = app.net_scan.start()
            {
                save_network(app, settings);
            }
            let stop = ui.add_enabled(app.net_scan.scanning, egui::Button::new("停止"));
            if stop.clicked() {
                app.net_scan.stop();
            }
        });
    });

    ui.horizontal(|ui| {
        if !app.net_scan.status.is_empty() {
            ui.label(
                egui::RichText::new(&app.net_scan.status)
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
            );
        }
        if !app.net_scan.error.is_empty() {
            ui.label(
                egui::RichText::new(&app.net_scan.error)
                    .size(12.0)
                    .color(ERROR_COLOR),
            );
        }
    });

    ui.add_space(4.0);
    let footer_h = 40.0;
    let table_h = (ui.available_height() - footer_h).max(120.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        if app.net_scan.rows.is_empty() {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), table_h),
                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| {
                    ui.label(egui::RichText::new("点击 Start scan 开始扫描").size(12.0));
                },
            );
            return;
        }
        egui::Grid::new("net_scan_header")
            .num_columns(9)
            .spacing([0.0, 3.0])
            .show(ui, |ui| {
                centered(ui, COL_W[0], "IP 地址", GRAY, 11.0);
                centered(ui, COL_W[1], "名称", GRAY, 11.0);
                for (index, column) in SERVICE_COLUMNS.iter().enumerate() {
                    centered(ui, COL_W[2 + index], column.label, GRAY, 11.0);
                }
                ui.end_row();
            });
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height((table_h - 30.0).max(80.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("net_scan_rows")
                    .num_columns(9)
                    .spacing([0.0, 4.0])
                    .show(ui, |ui| {
                        for row in &app.net_scan.rows {
                            centered(ui, COL_W[0], &row.ip.to_string(), GRAY, 12.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(COL_W[1], 18.0),
                                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                                |ui| {
                                    ui.add(egui::Label::new(&row.name).truncate());
                                },
                            );
                            for (cell, column) in row.cells.iter().zip(SERVICE_COLUMNS) {
                                let (glyph, color) = if cell.pending {
                                    ("…", GRAY)
                                } else if cell.open {
                                    ("✓", OPEN_COLOR)
                                } else {
                                    ("✗", GRAY)
                                };
                                ui.allocate_ui_with_layout(
                                    egui::vec2(COL_W[2], 18.0),
                                    egui::Layout::centered_and_justified(
                                        egui::Direction::LeftToRight,
                                    ),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(glyph).color(color).size(12.0),
                                        )
                                        .on_hover_text(column.label);
                                    },
                                );
                            }
                            ui.end_row();
                        }
                    });
            });
    });

    ui.add_space(6.0);
    let mut close = false;
    ui.vertical_centered(|ui| {
        if ui
            .add_sized([72.0, 26.0], egui::Button::new("关闭"))
            .clicked()
        {
            close = true;
        }
    });
    close
}

fn draw_port_body(app: &mut ComtoolApp, ui: &mut egui::Ui) -> bool {
    ui.add_space(8.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label("IP 地址:");
            ui.add_sized(
                [260.0, 22.0],
                egui::TextEdit::singleline(&mut app.port_scan.ip),
            );
        });
        ui.horizontal(|ui| {
            if radio_row(ui, !app.port_scan.range_mode, "仅扫描已知端口").clicked() {
                app.port_scan.range_mode = false;
            }
            if radio_row(ui, app.port_scan.range_mode, "扫描端口范围").clicked() {
                app.port_scan.range_mode = true;
            }
            ui.add_enabled(
                app.port_scan.range_mode,
                egui::TextEdit::singleline(&mut app.port_scan.from)
                    .desired_width(64.0)
                    .align(egui::Align2::CENTER_CENTER),
            );
            ui.label("-->");
            ui.add_enabled(
                app.port_scan.range_mode,
                egui::TextEdit::singleline(&mut app.port_scan.to)
                    .desired_width(64.0)
                    .align(egui::Align2::CENTER_CENTER),
            );
        });
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 26.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let stop = ui.add_enabled(app.port_scan.scanning, egui::Button::new("停止"));
                if stop.clicked() {
                    app.port_scan.stop();
                }
                let start =
                    ui.add_enabled(!app.port_scan.scanning, egui::Button::new("Start scan"));
                if start.clicked()
                    && let Some(settings) = app.port_scan.start()
                {
                    save_port(app, settings);
                }
            },
        );
    });

    ui.horizontal(|ui| {
        if !app.port_scan.status.is_empty() {
            ui.label(
                egui::RichText::new(&app.port_scan.status)
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
            );
        }
        if !app.port_scan.error.is_empty() {
            ui.label(
                egui::RichText::new(&app.port_scan.error)
                    .size(12.0)
                    .color(ERROR_COLOR),
            );
        }
    });

    ui.add_space(4.0);
    let footer_h = 40.0;
    let result_h = (ui.available_height() - footer_h).max(100.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.add_sized(
            [ui.available_width(), result_h],
            egui::TextEdit::multiline(&mut app.port_scan.result)
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY)
                .interactive(false),
        );
    });

    ui.add_space(6.0);
    let mut close = false;
    ui.vertical_centered(|ui| {
        if ui
            .add_sized([72.0, 26.0], egui::Button::new("关闭"))
            .clicked()
        {
            close = true;
        }
    });
    close
}

fn valid_octet(text: &str) -> bool {
    text.len() == 3 && text.parse::<u16>().is_ok_and(|value| value <= 255)
}

fn octet_box(ui: &mut egui::Ui, index: usize, text: &mut String) -> egui::Response {
    ui.add_sized(
        [40.0, 24.0],
        egui::TextEdit::singleline(text)
            .id_salt(("net_scan_octet", index))
            .char_limit(3)
            .align(egui::Align2::CENTER_CENTER),
    )
}

fn centered(ui: &mut egui::Ui, width: f32, text: &str, color: egui::Color32, size: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 18.0),
        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
        |ui| {
            ui.label(egui::RichText::new(text).color(color).size(size));
        },
    );
}
