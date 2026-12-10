//! C# 自绘标题栏（`MainWindow.axaml:65-141`）与无边框窗口的边缘缩放。
//!
//! C# 主窗口 `WindowDecorations="None"`，标题栏是一个 35px 高的 `Border`：
//! 左侧 19px logo（外边距 6/8）、12px 标题（起点 x=30）、40px pin、
//! 右侧三个 35×35 窗口按钮，底边 1px `TitleBarBorderBrush`。本模块按同一
//! 几何绘制，并保留拖拽移动、双击最大化、右键主题菜单与边缘缩放。

use egui::{
    Align2, Color32, FontFamily, FontId, Rect, Sense, ViewportCommand, pos2, vec2,
};

use crate::app::ComtoolApp;
use crate::theme::Skin;

/// 标题栏高度（C# `RootGrid RowDefinitions="35,*"`）。
pub const TITLEBAR_H: f32 = 35.0;
/// 标题栏 logo 尺寸与位置（C# `Width=19 Height=19 Margin="6,8,0,8"`）。
pub const LOGO_SIZE: f32 = 19.0;
pub const LOGO_LEFT: f32 = 6.0;
pub const LOGO_TOP: f32 = 8.0;
/// 标题文字起点（第 0 列 25px + `Margin="5,0,0,0"`）。
pub const TITLE_TEXT_LEFT: f32 = 30.0;
/// Pin 按钮起点与宽度（第 2 列，`ColumnDefinitions="25,119,40,..."`）。
pub const PIN_LEFT: f32 = 144.0;
pub const PIN_WIDTH: f32 = 40.0;
/// 最小化/最大化/关闭按钮边长（C# `Button.TitleBarButton Width=35 Height=35`）。
pub const WINDOW_BUTTON: f32 = 35.0;
/// 可拖拽缩放的热区宽度。
const RESIZE_EDGE: f32 = 5.0;

/// 标题栏按钮（pin/最小化/最大化/关闭）的指针感应：只认鼠标，不进键盘焦点序列。
///
/// `Sense::click()` 同时带 `FOCUSABLE`。一旦按钮持焦，egui 会把 Space/Enter
/// 当成点击（`Flags::FAKE_PRIMARY_CLICKED`），终端里按 Tab 补全后敲空格或回车
/// 就会误触 pin、最小化甚至关闭窗口。标题栏属于窗口装饰，不作为 Tab 停靠点。
pub(crate) const TITLEBAR_BUTTON_SENSE: Sense = Sense::CLICK;

/// 标题栏空白区（拖动移动/双击最大化）的指针感应：同样不进键盘焦点序列。
pub(crate) const TITLEBAR_BAR_SENSE: Sense = Sense::CLICK.union(Sense::DRAG);

const GLYPH_PIN: char = '\u{f670}';
const GLYPH_PIN_ACTIVE: char = '\u{f9f7}';
const GLYPH_MINIMIZE: char = '\u{f1639}';
const GLYPH_MAXIMIZE: char = '\u{f05af}';
const GLYPH_RESTORE: char = '\u{f05b2}';
const GLYPH_CLOSE: char = '\u{f05ad}';

/// 绘制标题栏。必须在侧栏与内容面板之前调用，后续面板从 y=35 开始布局。
pub fn draw_titlebar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let bg = app.theme.titlebar_bg;
    let fg = app.theme.titlebar_fg;
    let border = app.theme.titlebar_border;
    let hover = app.theme.titlebar_hover;
    let min_hover = app.theme.minimize_hover;
    let max_hover = app.theme.maximize_hover;
    let close_hover = app.theme.close_hover;
    let frame = egui::Frame::default()
        .fill(bg)
        .inner_margin(egui::Margin::ZERO);
    egui::Panel::top("comtool_titlebar")
        .frame(frame)
        .show_separator_line(false)
        .exact_size(TITLEBAR_H)
        .show(ui, |ui| {
            let rect = ui.max_rect();
            // 底边 1px 分隔线（C# `BorderThickness="0,0,0,1"`，占第 34 行）。
            // 用矩形而非 `hline`：egui 的线段抗锯齿会把半像素坐标摊到两行，
            // 这里必须只覆盖 1 行，否则内容整体下移 1px。
            ui.painter().rect_filled(
                Rect::from_min_max(
                    pos2(rect.left(), rect.bottom() - 1.0),
                    pos2(rect.right(), rect.bottom()),
                ),
                0.0,
                border,
            );

            // 标题栏空白区域：拖拽移动、双击最大化、右键菜单。按钮后绘制，
            // 命中优先级更高，不会触发这里的手势。
            let bar = ui.interact(
                rect,
                ui.scope_id().with("titlebar_drag_area"),
                TITLEBAR_BAR_SENSE,
            );
            if bar.drag_started() {
                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if bar.double_clicked() {
                let maximized = ui
                    .ctx()
                    .input(|i| i.viewport().maximized.unwrap_or(false));
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
            bar.context_menu(|ui| titlebar_menu(app, ui));

            // logo：C# `Assets/logo.png`，19×19，Skia 双线性缩放；这里用同一
            // 素材上传纹理后按 LINEAR 采样。
            if let Some(tex) = logo_texture(app, ui.ctx()) {
                let logo = Rect::from_min_size(
                    pos2(rect.left() + LOGO_LEFT, rect.top() + LOGO_TOP),
                    vec2(LOGO_SIZE, LOGO_SIZE),
                );
                ui.painter().image(
                    tex.id(),
                    logo,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }

            ui.painter().text(
                pos2(rect.left() + TITLE_TEXT_LEFT, rect.center().y),
                Align2::LEFT_CENTER,
                "COMTool v0.01",
                FontId::new(12.0, FontFamily::Proportional),
                fg,
            );

            // Pin：C# `Button.PinButton` 40px 宽、内容 16px Phosphor 字形，
            // 点击切换置顶，图标 f670 ↔ f9f7。
            let pin_rect = Rect::from_min_size(
                pos2(rect.left() + PIN_LEFT, rect.top()),
                vec2(PIN_WIDTH, TITLEBAR_H),
            );
            let pin = paint_button(
                ui,
                pin_rect,
                "titlebar_pin",
                if app.pinned { GLYPH_PIN_ACTIVE } else { GLYPH_PIN },
                crate::fonts::PH_FAMILY,
                16.0,
                fg,
                hover,
                fg,
                1.0,
            )
            .on_hover_text("Always on top");
            if pin.clicked() {
                app.pinned = !app.pinned;
                let level = if app.pinned {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                };
                ui.ctx().send_viewport_cmd(ViewportCommand::WindowLevel(level));
            }

            // 三个窗口按钮贴右边缘：关闭 / 最大化 / 最小化（从左到右）。
            let close_rect = Rect::from_min_size(
                pos2(rect.right() - WINDOW_BUTTON, rect.top()),
                vec2(WINDOW_BUTTON, WINDOW_BUTTON),
            );
            let max_rect = close_rect.translate(vec2(-WINDOW_BUTTON, 0.0));
            let min_rect = max_rect.translate(vec2(-WINDOW_BUTTON, 0.0));
            let maximized = ui
                .ctx()
                .input(|i| i.viewport().maximized.unwrap_or(false));

            let min = paint_button(
                ui,
                min_rect,
                "titlebar_min",
                GLYPH_MINIMIZE,
                crate::fonts::MDI_FAMILY,
                13.0,
                fg,
                min_hover,
                fg,
                0.0,
            )
            .on_hover_text("Minimize");
            if min.clicked() {
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::Minimized(true));
            }

            let max = paint_button(
                ui,
                max_rect,
                "titlebar_max",
                if maximized {
                    GLYPH_RESTORE
                } else {
                    GLYPH_MAXIMIZE
                },
                crate::fonts::MDI_FAMILY,
                13.0,
                fg,
                max_hover,
                fg,
                0.0,
            )
            .on_hover_text(if maximized { "Restore" } else { "Maximize" });
            if max.clicked() {
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }

            let close = paint_button(
                ui,
                close_rect,
                "titlebar_close",
                GLYPH_CLOSE,
                crate::fonts::MDI_FAMILY,
                13.0,
                fg,
                close_hover,
                Color32::WHITE,
                0.0,
            )
            .on_hover_text("Close");
            if close.clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
}

/// 标题栏右键菜单（C# `TitleBar.ContextMenu`：浅色/深色/分隔线/关于）。
fn titlebar_menu(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    if ui.button("Light theme").clicked() {
        app.set_skin(Skin::Light);
        ui.close();
    }
    if ui.button("Dark theme").clicked() {
        app.set_skin(Skin::Dark);
        ui.close();
    }
    ui.separator();
    if ui.button("About COMTool").clicked() {
        app.about_open = true;
        ui.close();
    }
}

/// 无边框窗口的八向缩放热区。`WindowDecorations=None` 后系统不再提供
/// NC 命中测试，需要按指针位置主动发送 `BeginResize`。
pub fn handle_window_edges(ctx: &egui::Context, window: Rect) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let left = p.x <= window.left() + RESIZE_EDGE;
    let right = p.x >= window.right() - RESIZE_EDGE;
    let top = p.y <= window.top() + RESIZE_EDGE;
    let bottom = p.y >= window.bottom() - RESIZE_EDGE;
    let dir = match (left, right, top, bottom) {
        (true, _, true, _) => egui::ResizeDirection::NorthWest,
        (_, true, true, _) => egui::ResizeDirection::NorthEast,
        (true, _, _, true) => egui::ResizeDirection::SouthWest,
        (_, true, _, true) => egui::ResizeDirection::SouthEast,
        (true, _, _, _) => egui::ResizeDirection::West,
        (_, true, _, _) => egui::ResizeDirection::East,
        (_, _, true, _) => egui::ResizeDirection::North,
        (_, _, _, true) => egui::ResizeDirection::South,
        _ => return,
    };
    ctx.set_cursor_icon(match dir {
        egui::ResizeDirection::North | egui::ResizeDirection::South => {
            egui::CursorIcon::ResizeVertical
        }
        egui::ResizeDirection::East | egui::ResizeDirection::West => {
            egui::CursorIcon::ResizeHorizontal
        }
        egui::ResizeDirection::NorthWest | egui::ResizeDirection::SouthEast => {
            egui::CursorIcon::ResizeNwSe
        }
        egui::ResizeDirection::NorthEast | egui::ResizeDirection::SouthWest => {
            egui::CursorIcon::ResizeNeSw
        }
    });
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}

/// 自绘图标按钮：透明底，悬停时填 `hover_fill` 并把字形换成 `hover_fg`。
#[allow(clippy::too_many_arguments)]
fn paint_button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: &str,
    glyph: char,
    family: &str,
    size: f32,
    fg: Color32,
    hover_fill: Color32,
    hover_fg: Color32,
    nudge_y: f32,
) -> egui::Response {
    let resp = ui.interact(rect, ui.scope_id().with(id), TITLEBAR_BUTTON_SENSE);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, hover_fill);
    }
    ui.painter().text(
        rect.center() - vec2(0.0, nudge_y),
        Align2::CENTER_CENTER,
        glyph.to_string(),
        FontId::new(size, FontFamily::Name(family.into())),
        if resp.hovered() { hover_fg } else { fg },
    );
    resp
}

/// 懒加载标题栏 logo 纹理（与窗口图标同一素材）。
fn logo_texture<'a>(
    app: &'a mut ComtoolApp,
    ctx: &egui::Context,
) -> Option<&'a egui::TextureHandle> {
    if app.logo_texture.is_none() {
        let img = image::load_from_memory(include_bytes!("../assets/logo.png")).ok()?;
        let rgba = img.into_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        app.logo_texture = Some(ctx.load_texture(
            "comtool_titlebar_logo",
            color,
            egui::TextureOptions::LINEAR,
        ));
    }
    app.logo_texture.as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_matches_csharp_titlebar() {
        // C# `RootGrid RowDefinitions="35,*"` 与 `TitleBar` 网格。
        assert_eq!(TITLEBAR_H, 35.0);
        assert_eq!(LOGO_SIZE, 19.0);
        assert_eq!((LOGO_LEFT, LOGO_TOP), (6.0, 8.0));
        assert_eq!(TITLE_TEXT_LEFT, 30.0);
        assert_eq!((PIN_LEFT, PIN_WIDTH), (144.0, 40.0));
        assert_eq!(WINDOW_BUTTON, 35.0);
    }

    /// 标题栏按钮与拖拽区不能进键盘焦点序列：持焦后 egui 会把 Space/Enter
    /// 当成点击，终端里 Tab 补全后敲空格会误触 pin、最小化或关闭窗口。
    #[test]
    fn titlebar_widgets_never_take_keyboard_focus() {
        assert!(TITLEBAR_BUTTON_SENSE.senses_click());
        assert!(!TITLEBAR_BUTTON_SENSE.is_focusable());
        assert!(TITLEBAR_BAR_SENSE.senses_click());
        assert!(TITLEBAR_BAR_SENSE.senses_drag());
        assert!(!TITLEBAR_BAR_SENSE.is_focusable());
    }
}
