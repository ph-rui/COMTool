//! `Servers management` 窗口（独立顶层 viewport）与五个服务器设置面板。
//!
//! 窗口只在 `app.servers_open` 时显示；标题栏关闭仅隐藏窗口并保存配置，
//! 不停止已启动的服务器（C# `ServersSession` 同语义）。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Align, Align2, Color32, FontId, Layout, RichText, Sense, Stroke, StrokeKind, pos2};

use crate::app::ComtoolApp;
use crate::field_style::{checkbox_row, with_field_style};
use crate::servers_ui::{ServerKind, ftp_default_username, local_ip};

const LABEL_W: f32 = 92.0;
const FIELD_W: f32 = 300.0;

// ── 左侧服务器列表：数值取自 C# `ServersManagementWindow.axaml` ──
/// `Grid ColumnDefinitions="305,*"`。
const LEFT_COL_W: f32 = 305.0;
/// `Grid Height="40"`。
const ROW_HEIGHT: f32 = 40.0;
/// `Grid ColumnDefinitions="153,*"`。
const NAME_COL_W: f32 = 153.0;
/// 名称 `TextBlock Margin="25,0,0,0"`。
const NAME_LEFT: f32 = 25.0;
/// `Button.ServerButton Width/Height=22`。
const ROW_BTN: f32 = 22.0;
/// 按钮 `StackPanel Spacing="10"`。
const ROW_BTN_GAP: f32 = 10.0;
/// 底部按钮行：`Margin="0,34,0,33"` + `Height=27`。
const FOOTER_H: f32 = 94.0;
const OK_BTN_W: f32 = 70.0;
const OK_BTN_H: f32 = 27.0;

const GLYPH_PLAY: char = '\u{f04b}';
const GLYPH_STOP: char = '\u{f28d}';
const GLYPH_GEAR: char = '\u{f085}';
const GLYPH_OK: char = '\u{f058}';

const TEXT_RGB: [u8; 3] = [0x1a, 0x1a, 0x1a];
const PLAY_RGB: [u8; 3] = [0x1e, 0x95, 0xf3];
const STOP_RGB: [u8; 3] = [0x00, 0x81, 0x81];
const GEAR_RGB: [u8; 3] = [0x00, 0x78, 0xd7];
const PLAY_DISABLED_RGB: [u8; 3] = [0x75, 0xb0, 0xdf];
const STOP_DISABLED_RGB: [u8; 3] = [0xc0, 0xc0, 0xc0];
const BTN_FACE_RGB: [u8; 3] = [0xe1, 0xe1, 0xe1];
const BTN_BORDER_RGB: [u8; 3] = [0xa0, 0xa0, 0xa0];
const DISABLED_FACE_RGB: [u8; 3] = [0xcc, 0xcc, 0xcc];
const DISABLED_BORDER_RGB: [u8; 3] = [0xbf, 0xbf, 0xbf];
const GEAR_SELECTED_FACE_RGB: [u8; 3] = [0xff, 0xff, 0xff];
const GEAR_SELECTED_BORDER_RGB: [u8; 3] = [0x00, 0x78, 0xd4];
const GEAR_BORDER_RGB: [u8; 3] = [0xad, 0xad, 0xad];

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn draw_servers_window(app: &mut ComtoolApp, ctx: &egui::Context) {
    if !app.servers_open {
        return;
    }

    // 调试钩子：窗口打开后启动指定服务器（每项只执行一次）。
    let pending = std::mem::take(&mut app.servers_demo_start);
    for kind in pending {
        app.servers.start(kind, &app.cfg);
        app.save_servers_config();
        if app.servers_selected.is_none() && kind.is_implemented() {
            app.servers_selected = Some(kind);
        }
    }

    let id = egui::ViewportId::from_hash_of("comtool_servers");
    let builder = egui::ViewportBuilder::default()
        .with_title("Servers management")
        .with_inner_size([740.0, 472.0])
        .with_min_inner_size([740.0, 472.0])
        .with_resizable(true);

    let mut close_requested = false;
    ctx.show_viewport_immediate(id, builder, |ctx, _class| {
        if ctx.input(|i| i.viewport().close_requested()) {
            close_requested = true;
            return;
        }
        if app.servers.any_running() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        // C# 内容区从窗口客户区 (0,0) 开始；去掉 egui 中央面板默认 8px 内边距。
        let style = ctx.style_of(ctx.theme());
        let frame = egui::Frame::central_panel(&style).inner_margin(egui::Margin::same(0));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            draw_body(app, ui);
        });
    });

    if close_requested {
        app.servers_open = false;
        app.save_servers_config();
    }
}

fn draw_body(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let body_h = (ui.available_height() - FOOTER_H).max(120.0);
    ui.horizontal_top(|ui| {
        // C# 两列直接相邻，不留额外间距。
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(
            egui::vec2(LEFT_COL_W, body_h),
            Layout::top_down(Align::Min),
            |ui| draw_rows(app, ui),
        );
        // C# `Grid ColumnDefinitions="305,*"` 两列之间没有分隔线。
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), body_h),
            Layout::top_down(Align::Min),
            |ui| draw_panel(app, ui),
        );
    });
    draw_confirm_bar(app, ui);
}

fn draw_rows(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let now = Instant::now();
    // C# `ItemsControl Margin="0,11,0,0"`，行高 40、行间无额外间距。
    ui.add_space(11.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    for kind in ServerKind::ALL {
        let running = app.servers.row(kind).running;
        let countdown = app.servers.countdown(kind, now);
        let selected = app.servers_selected == Some(kind);

        ui.allocate_ui_with_layout(
            egui::vec2(LEFT_COL_W, ROW_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                // 行rect 先算好，最后显式推进游标：否则父级按内容高度（22）推进。
                let row_rect =
                    egui::Rect::from_min_size(ui.cursor().min, egui::vec2(LEFT_COL_W, ROW_HEIGHT));
                ui.spacing_mut().item_spacing.x = 0.0;
                // 名称列：153px 列内左边距 25，纯文本（C# 同，不参与点击）。
                // `allocate_ui_with_layout` 只按内容推进游标，需占满 153px。
                ui.allocate_ui_with_layout(
                    egui::vec2(NAME_COL_W, ROW_HEIGHT),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add_space(NAME_LEFT);
                        ui.label(RichText::new(kind.label()).size(12.0).color(rgb(TEXT_RGB)));
                        let rem = ui.available_size();
                        if rem.x > 0.5 {
                            ui.allocate_response(egui::vec2(rem.x, ROW_HEIGHT), Sense::hover());
                        }
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(LEFT_COL_W - NAME_COL_W, ROW_HEIGHT),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = ROW_BTN_GAP;
                        let play = server_row_button(
                            ui,
                            GLYPH_PLAY,
                            if running { PLAY_DISABLED_RGB } else { PLAY_RGB },
                            if running {
                                DISABLED_FACE_RGB
                            } else {
                                BTN_FACE_RGB
                            },
                            if running {
                                DISABLED_BORDER_RGB
                            } else {
                                BTN_BORDER_RGB
                            },
                            1.0,
                            !running,
                            "启动",
                        );
                        if play.clicked() {
                            app.servers.start(kind, &app.cfg);
                            app.save_servers_config();
                        }
                        let stop = server_row_button(
                            ui,
                            GLYPH_STOP,
                            if running { STOP_RGB } else { STOP_DISABLED_RGB },
                            if running {
                                BTN_FACE_RGB
                            } else {
                                DISABLED_FACE_RGB
                            },
                            if running {
                                BTN_BORDER_RGB
                            } else {
                                DISABLED_BORDER_RGB
                            },
                            1.0,
                            running,
                            "停止",
                        );
                        if stop.clicked() {
                            app.servers.stop(kind);
                        }
                        let gear = server_row_button(
                            ui,
                            GLYPH_GEAR,
                            GEAR_RGB,
                            if selected {
                                GEAR_SELECTED_FACE_RGB
                            } else {
                                BTN_FACE_RGB
                            },
                            if selected {
                                GEAR_SELECTED_BORDER_RGB
                            } else {
                                GEAR_BORDER_RGB
                            },
                            if selected { 2.0 } else { 1.0 },
                            true,
                            "设置",
                        );
                        if gear.clicked() {
                            app.servers_selected = Some(kind);
                        }
                        // 倒计时：C# `HorizontalAlignment=Right Margin="0,0,10,0"`，
                        // 与 40px 行垂直居中。用 painter 定位，避免嵌套布局偏移。
                        if let Some(seconds) = countdown {
                            ui.painter().text(
                                pos2(row_rect.right() - 10.0, row_rect.center().y),
                                Align2::RIGHT_CENTER,
                                format!("({seconds})"),
                                FontId::proportional(11.0),
                                rgb(TEXT_RGB),
                            );
                        }
                    },
                );
                ui.advance_cursor_after_rect(row_rect);
            },
        );
    }
}

/// 列表行按钮：自绘 22×22，便于精确复现 C# 的禁用面/边与齿轮选中态。
#[allow(clippy::too_many_arguments)]
fn server_row_button(
    ui: &mut egui::Ui,
    glyph: char,
    icon: [u8; 3],
    face: [u8; 3],
    border: [u8; 3],
    border_w: f32,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ROW_BTN, ROW_BTN), sense);
    let face = if enabled && resp.hovered() {
        let f = rgb(face);
        Color32::from_rgb(
            f.r().saturating_add(8),
            f.g().saturating_add(8),
            f.b().saturating_add(8),
        )
    } else {
        rgb(face)
    };
    ui.painter().rect(
        rect,
        2.0,
        face,
        Stroke::new(border_w, rgb(border)),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph.to_string(),
        FontId::new(10.0, egui::FontFamily::Name(crate::fonts::FA_FAMILY.into())),
        rgb(icon),
    );
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.on_hover_text(tooltip)
}

fn draw_panel(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let Some(kind) = app.servers_selected else {
        draw_welcome(ui);
        return;
    };

    ui.add_space(4.0);
    ui.heading(kind.panel_title());
    ui.separator();

    match kind {
        ServerKind::Tftp => draw_tftp_settings(app, ui),
        ServerKind::Ftp => draw_ftp_settings(app, ui),
        ServerKind::Http => draw_http_settings(app, ui),
        ServerKind::Ssh => draw_ssh_settings(app, ui),
        ServerKind::Telnet => draw_telnet_settings(app, ui),
        ServerKind::Nfs => draw_nfs_settings(app, ui),
        ServerKind::Vnc => draw_vnc_settings(app, ui),
        ServerKind::Cron => draw_cron_settings(app, ui),
        ServerKind::Iperf => draw_iperf_settings(app, ui),
    }

    ui.add_space(6.0);
    ui.label("服务器输出");
    draw_log(app, ui, kind);
}

fn draw_welcome(ui: &mut egui::Ui) {
    // C# 右列 `Grid RowDefinitions="43,*"`：首行 43px 留白，
    // 欢迎块在剩余区域垂直居中。
    ui.add_space(43.0);
    let height = ui.available_height().max(100.0);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // `StackPanel Width="292"`，两行 13px 文案居中。
            ui.allocate_ui_with_layout(
                egui::vec2(292.0, 40.0),
                Layout::top_down(Align::Center),
                |ui| {
                    ui.label(RichText::new("欢迎使用").size(13.0).color(rgb(TEXT_RGB)));
                    ui.label(
                        RichText::new("COMTool 网络服务器")
                            .size(13.0)
                            .color(rgb(TEXT_RGB)),
                    );
                },
            );
            // `Canvas 120x100` 右对齐，右边距 52（外层 Grid 另有 20）。
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width().max(0.0), height),
                Layout::right_to_left(Align::Center),
                |ui| {
                    ui.add_space(72.0);
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(120.0, 100.0), Sense::hover());
                    paint_network_icon(ui, rect);
                },
            );
        },
    );
}

/// C# 欢迎页网络图标：5 条 `#d5d9d9` 2.5px 连线 + 1 个 19px 中心圆
/// `#3f4fa5` + 5 个 14px `#1fc3d8` 圆点。
fn paint_network_icon(ui: &egui::Ui, rect: egui::Rect) {
    let p = |x: f32, y: f32| pos2(rect.left() + x, rect.top() + y);
    let line = Stroke::new(2.5, Color32::from_rgb(0xd5, 0xd9, 0xd9));
    for (a, b) in [
        ((60.0, 50.0), (60.0, 25.0)),
        ((60.0, 50.0), (36.0, 33.0)),
        ((60.0, 50.0), (81.0, 45.0)),
        ((60.0, 50.0), (41.0, 73.0)),
        ((60.0, 50.0), (75.0, 71.0)),
    ] {
        ui.painter().line_segment([p(a.0, a.1), p(b.0, b.1)], line);
    }
    ui.painter()
        .circle_filled(p(60.0, 50.0), 9.5, Color32::from_rgb(0x3f, 0x4f, 0xa5));
    for (x, y) in [
        (60.0, 25.0),
        (36.0, 33.0),
        (81.0, 45.0),
        (41.0, 73.0),
        (75.0, 71.0),
    ] {
        ui.painter()
            .circle_filled(p(x, y), 7.0, Color32::from_rgb(0x1f, 0xc3, 0xd8));
    }
}

fn draw_confirm_bar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    // C# 底栏：`Margin="0,34,0,33"`，70×27，水平居中，含 f058 勾图标。
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), FOOTER_H),
        Layout::top_down(Align::Center),
        |ui| {
            ui.add_space(34.0);
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(OK_BTN_W, OK_BTN_H), Sense::click());
            let face = if resp.hovered() {
                Color32::from_rgb(0xea, 0xea, 0xea)
            } else {
                rgb(BTN_FACE_RGB)
            };
            ui.painter().rect(
                rect,
                0.0,
                face,
                Stroke::new(1.0, rgb(BTN_BORDER_RGB)),
                StrokeKind::Inside,
            );
            let cy = rect.center().y;
            let icon_w = 11.0;
            let gap = 6.0;
            let text_font = FontId::proportional(12.0);
            let galley = ui
                .painter()
                .layout_no_wrap("确定".to_owned(), text_font, rgb(TEXT_RGB));
            let total = icon_w + gap + galley.size().x;
            let start = rect.center().x - total / 2.0;
            ui.painter().text(
                pos2(start, cy),
                Align2::LEFT_CENTER,
                GLYPH_OK.to_string(),
                FontId::new(11.0, egui::FontFamily::Name(crate::fonts::FA_FAMILY.into())),
                Color32::from_rgb(0x2e, 0x7d, 0x32),
            );
            ui.painter().galley(
                pos2(start + icon_w + gap, cy - galley.size().y / 2.0),
                galley,
                rgb(TEXT_RGB),
            );
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                app.servers_open = false;
                app.save_servers_config();
            }
        },
    );
}

fn draw_root_row(ui: &mut egui::Ui, root: &mut String, browse_title: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("根目录").halign(egui::Align::RIGHT),
        );
        with_field_style(ui, |ui| {
            ui.add_sized(
                [FIELD_W, 20.0],
                egui::TextEdit::singleline(root).hint_text("服务器根目录"),
            );
        });
        let button = ui.add_enabled(cfg!(windows), egui::Button::new("浏览…"));
        if button.clicked()
            && let Some(dir) = pick_folder(browse_title, root)
        {
            *root = dir.to_string_lossy().into_owned();
        }
    });
}

fn draw_port_row(ui: &mut egui::Ui, label: &str, port: &mut u16) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new(label).halign(egui::Align::RIGHT),
        );
        with_field_style(ui, |ui| {
            ui.add(egui::DragValue::new(port).range(1..=65535).speed(1.0));
        });
    });
}

fn draw_runtime_row(ui: &mut egui::Ui, enabled: &mut bool, seconds: &mut u32) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("服务器运行时间").halign(egui::Align::RIGHT),
        );
        checkbox_row(ui, enabled, "");
        with_field_style(ui, |ui| {
            ui.add_enabled(
                *enabled,
                egui::DragValue::new(seconds).range(1..=86400).speed(1.0),
            );
        });
        ui.label("秒");
    });
}

fn draw_tftp_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.tftp;
    draw_root_row(ui, &mut settings.root_directory, "选择 TFTP 服务器根目录");
    checkbox_row(ui, &mut settings.show_download_info, "下载成功后显示信息");
    checkbox_row(ui, &mut settings.show_upload_info, "上传成功后显示信息");
    draw_port_row(ui, "监听端口", &mut settings.port);
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_ftp_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    if !app.ftp_username_prefilled {
        app.ftp_username_prefilled = true;
        if app.cfg.servers.ftp.username.trim().is_empty() {
            app.cfg.servers.ftp.username = ftp_default_username();
        }
    }
    let settings = &mut app.cfg.servers.ftp;
    draw_root_row(ui, &mut settings.root_directory, "选择 FTP 服务器根目录");
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("用户").halign(egui::Align::RIGHT),
        );
        with_field_style(ui, |ui| {
            ui.add_sized(
                [110.0, 20.0],
                egui::TextEdit::singleline(&mut settings.username),
            );
        });
        ui.label("密码");
        with_field_style(ui, |ui| {
            ui.add_sized(
                [90.0, 20.0],
                egui::TextEdit::singleline(&mut settings.password),
            );
        });
        ui.label("端口");
        with_field_style(ui, |ui| {
            ui.add(
                egui::DragValue::new(&mut settings.port)
                    .range(1..=65535)
                    .speed(1.0),
            );
        });
    });
    checkbox_row(ui, &mut settings.allow_anonymous, "允许匿名连接");
    checkbox_row(ui, &mut settings.use_utf8, "使用 UTF-8 字节集");
    checkbox_row(
        ui,
        &mut settings.prompt_on_connect,
        "在接受任何传入的连接前提示我",
    );
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_http_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.http;
    draw_root_row(ui, &mut settings.root_directory, "选择 HTTP 服务器根目录");
    checkbox_row(
        ui,
        &mut settings.allow_directory_listing,
        "允许用户列出文件夹内容",
    );
    draw_port_row(ui, "监听端口", &mut settings.port);
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_ssh_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let user = crate::servers_ui::current_username();
    let settings = &mut app.cfg.servers.ssh;
    ui.label(format!(
        "This is a simple SSH/SFTP server: you can only log on using your current Windows login (\"{user}\") and the associated password.\n如需完整的 Windows SSH 服务器，请下载 MobaSSH。"
    ));
    ui.hyperlink_to("https://mobash.mobatek.net", "https://mobash.mobatek.net");
    ui.add_space(4.0);
    draw_port_row(ui, "监听端口", &mut settings.port);
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_telnet_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.telnet;
    ui.label("这是一个简单的 Telnet 服务器。");
    ui.label("- 远程用户只能登录当前的 COMTool 会话");
    ui.label("- 没有可用的高级选项");
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("监听端口").halign(egui::Align::RIGHT),
        );
        with_field_style(ui, |ui| {
            ui.add(egui::DragValue::new(&mut settings.port).range(1..=65535).speed(1.0));
        });
        ui.add_space(16.0);
        ui.label("密码");
        with_field_style(ui, |ui| {
            ui.add_sized(
                [120.0, 20.0],
                egui::TextEdit::singleline(&mut settings.password),
            );
        });
    });
    checkbox_row(ui, &mut settings.prompt_on_connect, "在接受任何传入的连接前提示我");
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_nfs_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.nfs;
    ui.label("这是一个基础的 NFS 服务器。");
    ui.label("- 整个 \" 目录将被共享和导出");
    ui.label("- 登录时无需提供用户或密码信息");
    ui.label("- 远程用户将拥有与当前本地用户相同的权限");
    ui.label("- 没有可用的高级选项");
    ui.add_space(4.0);
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_vnc_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.vnc;
    ui.label("这是一个基于 TightVNC 服务器的简单 VNC 服务器。");
    ui.label(format!(
        "- VNC 请求可被发送到 {} 端口",
        settings.port
    ));
    let url = format!("http://{}:{}", local_ip(), settings.http_port);
    ui.horizontal(|ui| {
        ui.label("- 您可以使用浏览器打开地址浏览: ");
        ui.hyperlink_to(url.clone(), url);
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("密码");
        with_field_style(ui, |ui| {
            ui.add_sized(
                [90.0, 20.0],
                egui::TextEdit::singleline(&mut settings.password),
            );
        });
        ui.add_space(8.0);
        ui.label("端口");
        with_field_style(ui, |ui| {
            ui.add(
                egui::DragValue::new(&mut settings.port)
                    .range(1..=65535)
                    .speed(1.0),
            );
        });
        ui.add_space(8.0);
        ui.label("HTTP 端口");
        with_field_style(ui, |ui| {
            ui.add(
                egui::DragValue::new(&mut settings.http_port)
                    .range(1..=65535)
                    .speed(1.0),
            );
        });
    });
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_cron_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.cron;
    ui.label("这是一个用于 COMTool 的简单 Cron 服务器。");
    ui.label("- COMTool 停止时，该服务器无法运行");
    ui.label("- 定时表达式与执行命令在下方编辑");
    checkbox_row(
        ui,
        &mut settings.start_with_app,
        "COMTool 启动时启动 Cron 服务器",
    );
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("定时表达式").halign(egui::Align::RIGHT),
        );
        with_field_style(ui, |ui| {
            ui.add_sized(
                [FIELD_W, 20.0],
                egui::TextEdit::singleline(&mut settings.cron_expression)
                    .hint_text("*/5 * * * *"),
            );
        });
    });
    ui.horizontal(|ui| {
        ui.add_sized(
            [LABEL_W, 20.0],
            egui::Label::new("执行命令").halign(egui::Align::RIGHT),
        );
        with_field_style(ui, |ui| {
            ui.add_sized(
                [FIELD_W, 20.0],
                egui::TextEdit::singleline(&mut settings.command),
            );
        });
    });
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_iperf_settings(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let settings = &mut app.cfg.servers.iperf;
    ui.label("这是一个用于 COMTool 的简单 Iperf 服务器。");
    ui.label("您可通过运行以下命令来测试另一台电脑和此电脑之间的带宽:");
    ui.label("iperf -c <MyComputerIpAddress>");
    ui.add_space(4.0);
    draw_runtime_row(
        ui,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
}

fn draw_log(app: &mut ComtoolApp, ui: &mut egui::Ui, kind: ServerKind) {
    let lines: Vec<String> = app.servers.row(kind).lines.iter().cloned().collect();
    let height = (ui.available_height() - 40.0).max(120.0);
    egui::ScrollArea::vertical()
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .max_height(height)
        .show(ui, |ui| {
            ui.set_min_height(height);
            for line in &lines {
                ui.add(egui::Label::new(
                    egui::RichText::new(line).monospace().size(11.0),
                ));
            }
        });
}

#[cfg(windows)]
fn pick_folder(title: &str, current: &str) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if !current.trim().is_empty() {
        dialog = dialog.set_directory(current);
    }
    dialog.pick_folder()
}

#[cfg(not(windows))]
fn pick_folder(_title: &str, _current: &str) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_row_metrics_match_csharp() {
        // C# `ServersManagementWindow.axaml`: 305 + 153 + 40 + 22/10 + 70x27 footer.
        assert_eq!(LEFT_COL_W, 305.0);
        assert_eq!(ROW_HEIGHT, 40.0);
        assert_eq!(NAME_COL_W, 153.0);
        assert_eq!(NAME_LEFT, 25.0);
        assert_eq!(ROW_BTN, 22.0);
        assert_eq!(ROW_BTN_GAP, 10.0);
        assert_eq!(FOOTER_H, 34.0 + OK_BTN_H + 33.0);
        assert_eq!((OK_BTN_W, OK_BTN_H), (70.0, 27.0));
    }

    #[test]
    fn server_row_icons_and_colors_match_csharp() {
        assert_eq!(GLYPH_PLAY, '\u{f04b}');
        assert_eq!(GLYPH_STOP, '\u{f28d}');
        assert_eq!(GLYPH_GEAR, '\u{f085}');
        assert_eq!(GLYPH_OK, '\u{f058}');
        assert_eq!(PLAY_RGB, [0x1e, 0x95, 0xf3]);
        assert_eq!(STOP_RGB, [0x00, 0x81, 0x81]);
        assert_eq!(GEAR_RGB, [0x00, 0x78, 0xd7]);
        assert_eq!(PLAY_DISABLED_RGB, [0x75, 0xb0, 0xdf]);
        assert_eq!(STOP_DISABLED_RGB, [0xc0, 0xc0, 0xc0]);
        assert_eq!(DISABLED_FACE_RGB, [0xcc, 0xcc, 0xcc]);
        assert_eq!(DISABLED_BORDER_RGB, [0xbf, 0xbf, 0xbf]);
        assert_eq!(GEAR_SELECTED_FACE_RGB, [0xff, 0xff, 0xff]);
        assert_eq!(GEAR_SELECTED_BORDER_RGB, [0x00, 0x78, 0xd4]);
        assert_eq!(GEAR_BORDER_RGB, [0xad, 0xad, 0xad]);
    }
}
