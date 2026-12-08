//! `Servers management` 窗口（独立顶层 viewport）与五个服务器设置面板。
//!
//! 窗口只在 `app.servers_open` 时显示；标题栏关闭仅隐藏窗口并保存配置，
//! 不停止已启动的服务器（C# `ServersSession` 同语义）。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Align, Align2, Color32, FontId, Layout, RichText, Sense, Stroke, StrokeKind, pos2};

use crate::app::ComtoolApp;
use crate::field_style::{NumField, numeric_field};
use crate::servers_ui::{ServerKind, ftp_default_username, local_ip};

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

// ── 右侧设置面板：数值取自 C# `ServersManagementWindow.axaml` 各 Border ──
/// 右列 `RowDefinitions="43,*"`：Border 前的 43px 空白。
const PANEL_TOP: f32 = 43.0;
/// Border `Margin="0,0,20,0"`。
const PANEL_RIGHT_MARGIN: f32 = 20.0;
/// Border `BorderBrush="#a0a0a0"`。
const PANEL_BORDER_RGB: [u8; 3] = [0xa0, 0xa0, 0xa0];
/// 列表 `ListBox.ClassicLog BorderBrush="#808080"`。
const LOG_BORDER_RGB: [u8; 3] = [0x80, 0x80, 0x80];
/// 列表宽 `Width="376"`、左距 20。
const LOG_LEFT: f32 = 20.0;
const LOG_W: f32 = 376.0;
/// 列表行高（Consolas 11px）。
const LOG_ROW_H: f32 = 15.0;
/// `ClassicLog` 选中行底色（Win32 高亮）。
const SELECT_BLUE: [u8; 3] = [0x00, 0x78, 0xd7];
/// `TextBox.ClassicBox BorderBrush="#7a7a7a" Height="22"`。
const FIELD_BORDER_RGB: [u8; 3] = [0x7a, 0x7a, 0x7a];
const FIELD_H: f32 = 22.0;
/// `Button.FolderButton Width="17"`。
const FOLDER_BTN_W: f32 = 17.0;
/// `HyperlinkButton Foreground="#0078d7"`。
const LINK_RGB: [u8; 3] = [0x00, 0x78, 0xd7];
/// `ClassicDesc` / 窗口 `FontSize="12"`。
const TEXT_SIZE: f32 = 12.0;
/// `ToggleButton.ClassicCheck` 方框 13×13 + 间距 5。
const CHECK_BOX: f32 = 13.0;
const CHECK_GAP: f32 = 5.0;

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

    // C# 右列 `RowDefinitions="43,*"`：顶部 43px 留白，Border 从第二行开始，
    // 右距 20；面板内各设置项按 Margin 绝对定位。
    ui.add_space(PANEL_TOP);
    let (area, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let border = egui::Rect::from_min_max(
        area.min,
        pos2(area.max.x - PANEL_RIGHT_MARGIN, area.max.y),
    );
    paint_panel_frame(ui, border, kind.panel_title());

    match kind {
        ServerKind::Tftp => draw_tftp_settings(app, ui, border),
        ServerKind::Ftp => draw_ftp_settings(app, ui, border),
        ServerKind::Http => draw_http_settings(app, ui, border),
        ServerKind::Ssh => draw_ssh_settings(app, ui, border),
        ServerKind::Telnet => draw_telnet_settings(app, ui, border),
        ServerKind::Nfs => draw_nfs_settings(app, ui, border),
        ServerKind::Vnc => draw_vnc_settings(app, ui, border),
        ServerKind::Cron => draw_cron_settings(app, ui, border),
        ServerKind::Iperf => draw_iperf_settings(app, ui, border),
    }
}

/// 设置面板外框：白底 + 1px `#a0a0a0`；标题居中、白底带压住上边框。
fn paint_panel_frame(ui: &mut egui::Ui, border: egui::Rect, title: &str) {
    let painter = ui.painter();
    painter.rect(
        border,
        0.0,
        Color32::WHITE,
        Stroke::new(1.0, rgb(PANEL_BORDER_RGB)),
        StrokeKind::Inside,
    );
    let font = FontId::new(
        TEXT_SIZE,
        egui::FontFamily::Name(crate::fonts::UI_BOLD_FAMILY.into()),
    );
    let galley = painter.layout_no_wrap(title.to_owned(), font, rgb(TEXT_RGB));
    let x = border.center().x - galley.size().x / 2.0;
    let y = border.top() + 15.0;
    // `Padding="8,0" Background="White"`：白底覆盖上边框，形成断口。
    painter.rect_filled(
        egui::Rect::from_min_size(
            pos2(x - 8.0, y - 1.0),
            egui::vec2(galley.size().x + 16.0, galley.size().y + 2.0),
        ),
        0.0,
        Color32::WHITE,
    );
    painter.galley(pos2(x, y), galley, rgb(TEXT_RGB));
}

/// 在绝对位置开一个子 `Ui`；子控件从 `min` 开始排布。
fn at<R>(
    ui: &mut egui::Ui,
    min: egui::Pos2,
    size: egui::Vec2,
    layout: egui::Layout,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_size(min, size))
            .layout(layout),
        add,
    )
    .inner
}

fn text_font() -> FontId {
    FontId::proportional(TEXT_SIZE)
}

fn text(text: &str) -> RichText {
    RichText::new(text).size(TEXT_SIZE).color(rgb(TEXT_RGB))
}

/// 经典分组框内的右对齐标签列（C# `TextAlignment="Right"` + 右内距）。
fn right_label(ui: &mut egui::Ui, cell_w: f32, pad_right: f32, label: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(cell_w, FIELD_H),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.add_space(pad_right);
            ui.label(text(label));
        },
    );
}

/// C# `TextBox.ClassicBox`：22 高、白底、1px `#7a7a7a`、直角、水平内距 4。
fn classic_text(ui: &mut egui::Ui, buf: &mut String, width: f32) {
    classic_text_hint(ui, buf, width, "");
}

fn classic_text_hint(ui: &mut egui::Ui, buf: &mut String, width: f32, hint: &str) {
    let saved = ui.visuals().clone();
    {
        let v = ui.visuals_mut();
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
        ] {
            w.weak_bg_fill = Color32::WHITE;
            w.bg_fill = Color32::WHITE;
            w.bg_stroke = Stroke::new(1.0, rgb(FIELD_BORDER_RGB));
            w.corner_radius = egui::CornerRadius::same(0);
        }
    }
    ui.add_sized(
        [width, FIELD_H],
        egui::TextEdit::singleline(buf)
            .font(text_font())
            .hint_text(hint.to_owned())
            .margin(egui::Margin::symmetric(4, 0))
            .align(egui::Align2::LEFT_CENTER),
    );
    *ui.visuals_mut() = saved;
}

/// C# `ToggleButton.ClassicCheck`：13×13 白框 + 黑色勾，文字在其右 5px。
fn classic_check(ui: &mut egui::Ui, checked: &mut bool, label: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        text_font(),
        rgb(TEXT_RGB),
    );
    let width = CHECK_BOX + CHECK_GAP + galley.size().x;
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(width, 18.0), Sense::click());
    if resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *checked, label)
    });
    let painter = ui.painter();
    let box_rect = egui::Rect::from_center_size(
        pos2(rect.left() + CHECK_BOX / 2.0, rect.center().y),
        egui::vec2(CHECK_BOX, CHECK_BOX),
    );
    painter.rect(
        box_rect,
        0.0,
        Color32::WHITE,
        Stroke::new(1.0, Color32::from_rgb(0x70, 0x70, 0x70)),
        StrokeKind::Inside,
    );
    if *checked {
        painter.text(
            box_rect.center(),
            Align2::CENTER_CENTER,
            '\u{f00c}'.to_string(),
            FontId::new(10.0, egui::FontFamily::Name(crate::fonts::FA_FAMILY.into())),
            Color32::BLACK,
        );
    }
    painter.galley(
        pos2(
            box_rect.right() + CHECK_GAP,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        rgb(TEXT_RGB),
    );
    resp
}

/// 复选框行：C# `Margin="20,y,0,0" VerticalAlignment="Top"`。
fn checkbox_at(ui: &mut egui::Ui, border: egui::Rect, y: f32, checked: &mut bool, label: &str) {
    at(
        ui,
        pos2(border.left() + 20.0, border.top() + y),
        egui::vec2(border.width() - 40.0, 18.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            classic_check(ui, checked, label);
        },
    );
}

/// 说明文字：C# `ClassicDesc` 12px，`Margin="x,y,0,0"`，按面板宽度换行。
fn desc_at(ui: &mut egui::Ui, border: egui::Rect, x: f32, y: f32, label: &str) {
    let wrap = (border.width() - x - 6.0).max(60.0);
    let galley = ui
        .painter()
        .layout(label.to_owned(), text_font(), rgb(TEXT_RGB), wrap);
    ui.painter().galley(
        pos2(border.left() + x, border.top() + y),
        galley,
        rgb(TEXT_RGB),
    );
}

fn link_at(ui: &mut egui::Ui, border: egui::Rect, x: f32, y: f32, label: &str, url: &str) {
    at(
        ui,
        pos2(border.left() + x, border.top() + y),
        egui::vec2(border.width() - x, 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.hyperlink_to(
                RichText::new(label).size(TEXT_SIZE).color(rgb(LINK_RGB)),
                url,
            );
        },
    );
}

/// `Margin="0,y,0,0" ColumnDefinitions="92,60,*"` 的端口行。
fn port_row_at(ui: &mut egui::Ui, border: egui::Rect, y: f32, right: f32, port: &mut u16) {
    at(
        ui,
        pos2(border.left(), border.top() + y),
        egui::vec2(border.width() - right, FIELD_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            right_label(ui, 92.0, 6.0, "监听端口");
            numeric_field(ui, port, NumField::classic(60.0, 1, 65535, 1));
        },
    );
}

/// `Margin="0,y,44,0" HorizontalAlignment="Right"`：复选框 + 秒数 + 秒。
fn runtime_at(
    ui: &mut egui::Ui,
    border: egui::Rect,
    y: f32,
    enabled: &mut bool,
    seconds: &mut u32,
) {
    at(
        ui,
        pos2(border.left(), border.top() + y),
        egui::vec2(border.width() - 44.0, FIELD_H),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(text("秒"));
            ui.add_space(6.0);
            ui.add_enabled_ui(*enabled, |ui| {
                numeric_field(ui, seconds, NumField::classic(60.0, 1, 86400, 1));
            });
            ui.add_space(8.0);
            classic_check(ui, enabled, "服务器运行时间");
        },
    );
}

/// 根目录行：`ColumnDefinitions="97,*"` + 右侧 17px 文件夹按钮。
fn root_row_at(ui: &mut egui::Ui, border: egui::Rect, y: f32, root: &mut String, title: &str) {
    at(
        ui,
        pos2(border.left(), border.top() + y),
        egui::vec2(border.width() - 1.0, FIELD_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            right_label(ui, 97.0, 5.0, "根目录");
            let text_w = (ui.available_width() - FOLDER_BTN_W).max(60.0);
            classic_text(ui, root, text_w);
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(FOLDER_BTN_W, FIELD_H), Sense::click());
            let painter = ui.painter();
            let face = if resp.hovered() {
                Color32::from_rgb(0xea, 0xea, 0xea)
            } else {
                rgb(BTN_FACE_RGB)
            };
            painter.rect(
                rect,
                0.0,
                face,
                Stroke::new(1.0, rgb(BTN_BORDER_RGB)),
                StrokeKind::Inside,
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                '\u{f07b}'.to_string(),
                FontId::new(11.0, egui::FontFamily::Name(crate::fonts::FA_FAMILY.into())),
                Color32::from_rgb(0xf9, 0xa8, 0x25),
            );
            if resp.clicked()
                && let Some(dir) = pick_folder(title, root)
            {
                *root = dir.to_string_lossy().into_owned();
            }
        },
    );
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

fn draw_tftp_settings(app: &mut ComtoolApp, ui: &mut egui::Ui, border: egui::Rect) {
    let settings = &mut app.cfg.servers.tftp;
    root_row_at(
        ui,
        border,
        46.0,
        &mut settings.root_directory,
        "选择 TFTP 服务器根目录",
    );
    checkbox_at(
        ui,
        border,
        75.0,
        &mut settings.show_download_info,
        "下载成功后显示信息",
    );
    checkbox_at(
        ui,
        border,
        95.0,
        &mut settings.show_upload_info,
        "上传成功后显示信息",
    );
    port_row_at(ui, border, 113.0, 0.0, &mut settings.port);
    runtime_at(
        ui,
        border,
        145.0,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
    output_at(app, ui, border, 167.0, 182.0, 24.0, ServerKind::Tftp);
}

fn draw_ftp_settings(app: &mut ComtoolApp, ui: &mut egui::Ui, border: egui::Rect) {
    if !app.ftp_username_prefilled {
        app.ftp_username_prefilled = true;
        if app.cfg.servers.ftp.username.trim().is_empty() {
            app.cfg.servers.ftp.username = ftp_default_username();
        }
    }
    let settings = &mut app.cfg.servers.ftp;
    root_row_at(
        ui,
        border,
        34.0,
        &mut settings.root_directory,
        "选择 FTP 服务器根目录",
    );
    // C# `StackPanel Margin="21,57,0,0"`：用户 / 密码 / 端口同行。
    at(
        ui,
        pos2(border.left() + 21.0, border.top() + 57.0),
        egui::vec2(border.width() - 27.0, FIELD_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(text("用户"));
            ui.add_space(6.0);
            classic_text(ui, &mut settings.username, 100.0);
            ui.add_space(12.0);
            ui.label(text("密码"));
            ui.add_space(6.0);
            classic_text(ui, &mut settings.password, 90.0);
            ui.add_space(12.0);
            ui.label(text("端口"));
            ui.add_space(6.0);
            numeric_field(ui, &mut settings.port, NumField::classic(60.0, 1, 65535, 1));
        },
    );
    checkbox_at(ui, border, 85.0, &mut settings.allow_anonymous, "允许匿名连接");
    checkbox_at(ui, border, 104.0, &mut settings.use_utf8, "使用 UTF-8 字节集");
    checkbox_at(
        ui,
        border,
        123.0,
        &mut settings.prompt_on_connect,
        "在接受任何传入的连接前提示我",
    );
    runtime_at(
        ui,
        border,
        145.0,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
    output_at(app, ui, border, 167.0, 182.0, 24.0, ServerKind::Ftp);
}

fn draw_http_settings(app: &mut ComtoolApp, ui: &mut egui::Ui, border: egui::Rect) {
    let settings = &mut app.cfg.servers.http;
    root_row_at(
        ui,
        border,
        46.0,
        &mut settings.root_directory,
        "选择 HTTP 服务器根目录",
    );
    checkbox_at(
        ui,
        border,
        75.0,
        &mut settings.allow_directory_listing,
        "允许用户列出文件夹内容",
    );
    port_row_at(ui, border, 113.0, 0.0, &mut settings.port);
    runtime_at(
        ui,
        border,
        145.0,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
    output_at(app, ui, border, 167.0, 182.0, 24.0, ServerKind::Http);
}

fn draw_ssh_settings(app: &mut ComtoolApp, ui: &mut egui::Ui, border: egui::Rect) {
    let user = crate::servers_ui::current_username();
    let desc = format!(
        "This is a simple SSH/SFTP server: you can only log on using your current Windows login (\"{user}\") and the associated password.\n如需完整的 Windows SSH 服务器，请下载 MobaSSH。"
    );
    desc_at(ui, border, 21.0, 43.0, &desc);
    link_at(
        ui,
        border,
        102.0,
        98.0,
        "https://mobash.mobatek.net",
        "https://mobash.mobatek.net",
    );
    let settings = &mut app.cfg.servers.ssh;
    port_row_at(ui, border, 129.0, 0.0, &mut settings.port);
    runtime_at(
        ui,
        border,
        161.0,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
    output_at(app, ui, border, 183.0, 198.0, 24.0, ServerKind::Ssh);
}

fn draw_telnet_settings(app: &mut ComtoolApp, ui: &mut egui::Ui, border: egui::Rect) {
    desc_at(
        ui,
        border,
        20.0,
        41.0,
        "这是一个简单的 Telnet 服务器。\n- 远程用户只能登录当前的 COMTool 会话\n- 没有可用的高级选项",
    );
    let settings = &mut app.cfg.servers.telnet;
    // C# `ColumnDefinitions="92,60,57,Auto,6,62,*"`。
    at(
        ui,
        pos2(border.left(), border.top() + 95.0),
        egui::vec2(border.width() - 1.0, FIELD_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            right_label(ui, 92.0, 6.0, "监听端口");
            numeric_field(ui, &mut settings.port, NumField::classic(60.0, 1, 65535, 1));
            ui.add_space(57.0);
            ui.label(text("密码"));
            ui.add_space(6.0);
            classic_text(ui, &mut settings.password, 62.0);
        },
    );
    checkbox_at(
        ui,
        border,
        121.0,
        &mut settings.prompt_on_connect,
        "在接受任何传入的连接前提示我",
    );
    runtime_at(
        ui,
        border,
        145.0,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
    output_at(app, ui, border, 167.0, 182.0, 24.0, ServerKind::Telnet);
}

fn draw_nfs_settings(app: &mut ComtoolApp, ui: &mut egui::Ui, border: egui::Rect) {
    desc_at(
        ui,
        border,
        20.0,
        41.0,
        "这是一个基础的 NFS 服务器。\n- 整个 \" 目录将被共享和导出\n- 登录时无需提供用户或密码信息\n- 远程用户将拥有与当前本地用户相同的权限\n- 没有可用的高级选项",
    );
    let settings = &mut app.cfg.servers.nfs;
    runtime_at(
        ui,
        border,
        145.0,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
    output_at(app, ui, border, 167.0, 182.0, 24.0, ServerKind::Nfs);
}

fn draw_vnc_settings(app: &mut ComtoolApp, ui: &mut egui::Ui, border: egui::Rect) {
    let url = format!("http://{}:{}", local_ip(), app.cfg.servers.vnc.http_port);
    let settings = &mut app.cfg.servers.vnc;
    let head = format!(
        "这是一个基于 TightVNC 服务器的简单 VNC 服务器。\n- VNC 请求可被发送到 {} 端口",
        settings.port
    );
    desc_at(ui, border, 20.0, 39.0, &head);
    at(
        ui,
        pos2(border.left() + 20.0, border.top() + 76.0),
        egui::vec2(border.width() - 20.0, 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(RichText::new("- 您可以使用浏览器打开地址浏览: ").size(TEXT_SIZE));
            ui.hyperlink_to(
                RichText::new(url.clone()).size(TEXT_SIZE).color(rgb(LINK_RGB)),
                url.clone(),
            );
        },
    );
    // C# `Grid Margin="45,97,0,0"`：密码 / 端口 / HTTP 端口。
    at(
        ui,
        pos2(border.left() + 45.0, border.top() + 97.0),
        egui::vec2(border.width() - 45.0, FIELD_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(text("密码"));
            ui.add_space(6.0);
            classic_text(ui, &mut settings.password, 64.0);
            ui.add_space(24.0);
            ui.label(text("端口"));
            ui.add_space(6.0);
            numeric_field(ui, &mut settings.port, NumField::classic(60.0, 1, 65535, 1));
            ui.add_space(26.0);
            ui.label(text("HTTP 端口"));
            ui.add_space(6.0);
            numeric_field(
                ui,
                &mut settings.http_port,
                NumField::classic(60.0, 1, 65535, 1),
            );
        },
    );
    runtime_at(
        ui,
        border,
        145.0,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
    output_at(app, ui, border, 168.0, 183.0, 23.0, ServerKind::Vnc);
}

fn draw_cron_settings(app: &mut ComtoolApp, ui: &mut egui::Ui, border: egui::Rect) {
    desc_at(
        ui,
        border,
        20.0,
        42.0,
        "这是一个用于 COMTool 的简单 Cron 服务器。\n- COMTool 停止时，该服务器无法运行\n- 定时表达式与执行命令在下方编辑",
    );
    let settings = &mut app.cfg.servers.cron;
    checkbox_at(
        ui,
        border,
        106.0,
        &mut settings.start_with_app,
        "COMTool 启动时启动 Cron 服务器",
    );
    // C# `Grid Margin="0,130,17,0" ColumnDefinitions="97,*"`，两行同宽。
    for (y, label, buf, hint) in [
        (
            130.0,
            "定时表达式",
            &mut settings.cron_expression,
            "*/5 * * * *",
        ),
        (154.0, "执行命令", &mut settings.command, ""),
    ] {
        at(
            ui,
            pos2(border.left(), border.top() + y),
            egui::vec2(border.width() - 17.0, FIELD_H),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                right_label(ui, 97.0, 5.0, label);
                let w = ui.available_width().max(60.0);
                classic_text_hint(ui, buf, w, hint);
            },
        );
    }
    runtime_at(
        ui,
        border,
        182.0,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
    output_at(app, ui, border, 210.0, 225.0, 23.0, ServerKind::Cron);
}

fn draw_iperf_settings(app: &mut ComtoolApp, ui: &mut egui::Ui, border: egui::Rect) {
    desc_at(
        ui,
        border,
        20.0,
        42.0,
        "这是一个用于 COMTool 的简单 Iperf 服务器。\n您可通过运行以下命令来测试另一台电脑和此电脑之间的带宽:\niperf -c <MyComputerIpAddress>",
    );
    let settings = &mut app.cfg.servers.iperf;
    runtime_at(
        ui,
        border,
        145.0,
        &mut settings.enable_runtime_limit,
        &mut settings.runtime_seconds,
    );
    output_at(app, ui, border, 167.0, 182.0, 24.0, ServerKind::Iperf);
}

/// “服务器输出”标签与 `ClassicLog` 列表：1px `#808080`、11px Consolas、蓝底选中。
fn output_at(
    app: &mut ComtoolApp,
    ui: &mut egui::Ui,
    border: egui::Rect,
    label_y: f32,
    list_y: f32,
    bottom: f32,
    kind: ServerKind,
) {
    ui.painter().text(
        pos2(border.left() + LOG_LEFT, border.top() + label_y),
        Align2::LEFT_TOP,
        "服务器输出",
        text_font(),
        rgb(TEXT_RGB),
    );
    let rect = egui::Rect::from_min_max(
        pos2(border.left() + LOG_LEFT, border.top() + list_y),
        pos2(
            border.left() + LOG_LEFT + LOG_W,
            (border.bottom() - bottom).max(border.top() + list_y + 20.0),
        ),
    );
    ui.painter().rect(
        rect,
        0.0,
        Color32::WHITE,
        Stroke::new(1.0, rgb(LOG_BORDER_RGB)),
        StrokeKind::Inside,
    );
    let inner = rect.shrink(1.0);
    let lines: Vec<String> = app.servers.row(kind).lines.iter().cloned().collect();
    let id = ui.make_persistent_id(("comtool-servers-log", kind.label()));
    let mut selected: Option<usize> = ui
        .data(|d| d.get_temp::<Option<usize>>(id))
        .flatten();
    at(
        ui,
        inner.min,
        inner.size(),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(inner));
            egui::ScrollArea::vertical()
                .id_salt(id)
                .auto_shrink([false, false])
                .max_height(inner.height())
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                    ui.set_min_width(inner.width());
                    let painter = ui.painter().clone();
                    for (i, line) in lines.iter().enumerate() {
                        let (row, resp) = ui.allocate_exact_size(
                            egui::vec2(inner.width(), LOG_ROW_H),
                            Sense::click(),
                        );
                        let is_sel = selected == Some(i);
                        if is_sel {
                            painter.rect_filled(row, 0.0, rgb(SELECT_BLUE));
                        }
                        painter.text(
                            pos2(row.left() + 2.0, row.center().y),
                            Align2::LEFT_CENTER,
                            line,
                            FontId::new(
                                11.0,
                                egui::FontFamily::Name(crate::fonts::MONO_FAMILY.into()),
                            ),
                            if is_sel {
                                Color32::WHITE
                            } else {
                                rgb(TEXT_RGB)
                            },
                        );
                        if resp.clicked() {
                            selected = Some(i);
                        }
                    }
                });
        },
    );
    ui.data_mut(|d| d.insert_temp(id, selected));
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
