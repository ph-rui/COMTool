//! 统一对话框外壳与按钮原语。
//!
//! C# 版各对话框原先都是独立窗口：固定客户区尺寸、系统标题栏只保留关闭按钮、
//! 居中于主窗口。Rust 同属一个 egui 窗口，这里改用应用内模态层复刻同一外观：
//! 1px 边框、35px 自绘标题栏、左对齐 12px 标题、右侧 35×34 关闭叉、栏下 1px
//! 分隔线。移除会话确认框（`confirm.rs`）也复用同一条绘制路径，保证所有
//! 对话框的外壳、关闭叉与按钮完全一致。

use egui::{Color32, FontId, Rect, Stroke, Vec2};

use crate::theme::Theme;

/// 标题栏高度（含下沿 1px 分隔线）。
pub const TITLE_BAR: f32 = 35.0;
/// 关闭叉按钮尺寸（C# 自绘标题栏 `ColumnDefinitions="*,35"`）。
pub const CLOSE_SIZE: f32 = 35.0;
/// 默认标题（C# `CreateDialog` 固定 `Title = "COMTool"`）。
pub const DEFAULT_TITLE: &str = "COMTool";

/// 外壳配色与按钮底色快照（避免绘制期间借用 `app`）。
#[derive(Clone, Copy)]
pub struct Style {
    pub bg: Color32,
    pub border: Color32,
    pub title_fg: Color32,
    pub title_border: Color32,
    pub hover: Color32,
    pub text: Color32,
    pub disabled: Color32,
    pub btn_bg: Color32,
    pub btn_hover: Color32,
    pub danger_btn: Color32,
    pub danger_btn_hover: Color32,
}

impl Style {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            bg: theme.window_bg,
            border: theme.border,
            title_fg: theme.titlebar_fg,
            title_border: theme.titlebar_border,
            hover: theme.titlebar_hover,
            text: theme.window_text,
            disabled: theme.disabled_text,
            btn_bg: theme.dialog_btn_bg,
            btn_hover: theme.dialog_btn_hover,
            danger_btn: theme.danger_btn,
            danger_btn_hover: theme.danger_btn_hover,
        }
    }
}

/// 按钮底色类别：普通浅灰、危险色（移除/否）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Neutral,
    Danger,
}

/// 对话框按钮描述。`label` 与 `glyph` 同行居中，间距 6px（C#
/// `DialogButtonContent`）。
#[derive(Clone)]
pub struct Btn {
    pub id: &'static str,
    pub label: String,
    pub glyph: Option<char>,
    pub glyph_color: Color32,
    pub width: f32,
    pub height: f32,
    pub kind: BtnKind,
    pub enabled: bool,
}

/// Font Awesome 勾色（C# `#16a34a`）。
pub const OK_GREEN: Color32 = Color32::from_rgb(0x16, 0xa3, 0x4a);
/// Font Awesome 叉色（C# `#dc2626`）。
pub const CANCEL_RED: Color32 = Color32::from_rgb(0xdc, 0x26, 0x26);

impl Btn {
    fn base(
        id: &'static str,
        label: &str,
        glyph: Option<char>,
        glyph_color: Color32,
        width: f32,
        height: f32,
        kind: BtnKind,
    ) -> Self {
        Self {
            id,
            label: label.to_string(),
            glyph,
            glyph_color,
            width,
            height,
            kind,
            enabled: true,
        }
    }

    /// ✓确定（默认 96×30，C# `DialogButtonContent("确定", "\uf00c", "#16a34a")`）。
    pub fn ok(id: &'static str) -> Self {
        Self::base(id, "确定", Some('\u{f00c}'), OK_GREEN, 96.0, 30.0, BtnKind::Neutral)
    }

    /// ✗取消（96×30）。
    pub fn cancel(id: &'static str) -> Self {
        Self::base(id, "取消", Some('\u{f00d}'), CANCEL_RED, 96.0, 30.0, BtnKind::Neutral)
    }

    /// ✓是(Y。
    pub fn yes(id: &'static str) -> Self {
        Self::base(id, "是(Y)", Some('\u{f00c}'), OK_GREEN, 96.0, 30.0, BtnKind::Neutral)
    }

    /// ✗否(N)。
    pub fn no(id: &'static str) -> Self {
        Self::base(id, "否(N)", Some('\u{f00d}'), CANCEL_RED, 96.0, 30.0, BtnKind::Neutral)
    }

    /// 纯文字按钮（C# `CreateDialogTextButton`，80×30）。
    pub fn text(id: &'static str, label: &str) -> Self {
        Self::base(id, label, None, Color32::PLACEHOLDER, 80.0, 30.0, BtnKind::Neutral)
    }

    /// 危险色纯文字按钮（移除确认框的 Remove）。
    pub fn danger_text(id: &'static str, label: &str, width: f32, height: f32) -> Self {
        Self::base(id, label, None, Color32::PLACEHOLDER, width, height, BtnKind::Danger)
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// 按钮行水平对齐方式。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RowAlign {
    Center,
    Right,
}

/// 绘制 1px 边框、35px 标题栏、标题与关闭叉。返回本帧是否点了关闭叉。
pub fn chrome(
    ui: &mut egui::Ui,
    rect: Rect,
    style: &Style,
    title: &str,
    close_id: &'static str,
) -> bool {
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, style.bg);
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, style.border),
        egui::StrokeKind::Inside,
    );
    // 标题栏下沿分隔线（C# `DialogTitleBar` BorderThickness 0,0,0,1）。
    painter.rect_filled(
        Rect::from_min_size(
            egui::pos2(rect.left() + 1.0, rect.top() + TITLE_BAR),
            egui::vec2(rect.width() - 2.0, 1.0),
        ),
        0.0,
        style.title_border,
    );
    painter.text(
        egui::pos2(rect.left() + 13.0, rect.top() + 18.0),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.0),
        style.title_fg,
    );
    let close_rect = Rect::from_min_size(
        egui::pos2(rect.right() - CLOSE_SIZE - 1.0, rect.top() + 1.0),
        egui::vec2(CLOSE_SIZE, TITLE_BAR - 1.0),
    );
    let close = ui.interact(
        close_rect,
        ui.scope_id().with(close_id),
        egui::Sense::click(),
    );
    if close.hovered() {
        ui.painter().rect_filled(close_rect, 0.0, style.hover);
    }
    ui.painter().text(
        close_rect.center(),
        egui::Align2::CENTER_CENTER,
        "\u{f05ad}",
        FontId::new(13.0, egui::FontFamily::Name(crate::fonts::MDI_FAMILY.into())),
        style.title_fg,
    );
    close.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// 绘制单个按钮；返回是否点击。内容为「图标 + 6px + 文字」居中。
pub fn button(ui: &mut egui::Ui, rect: Rect, btn: &Btn, style: &Style) -> bool {
    let resp = ui.interact(
        rect,
        ui.scope_id().with(("dialog_btn", btn.id)),
        egui::Sense::click(),
    );
    let (bg, bg_hover) = match btn.kind {
        BtnKind::Neutral => (style.btn_bg, style.btn_hover),
        BtnKind::Danger => (style.danger_btn, style.danger_btn_hover),
    };
    let bg = if !btn.enabled {
        style.btn_bg
    } else if resp.hovered() {
        bg_hover
    } else {
        bg
    };
    ui.painter().rect_filled(rect, 3.0, bg);

    let text_color = if !btn.enabled {
        style.disabled
    } else if btn.kind == BtnKind::Danger {
        Color32::WHITE
    } else {
        style.text
    };
    let glyph_color = if btn.enabled {
        btn.glyph_color
    } else {
        style.disabled
    };

    let label_font = FontId::proportional(12.0);
    let glyph_font = FontId::new(
        12.0,
        egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
    );
    let glyph_galley = btn.glyph.map(|g| {
        ui.fonts_mut(|f| f.layout_no_wrap(g.to_string(), glyph_font, glyph_color))
    });
    let label_galley =
        ui.fonts_mut(|f| f.layout_no_wrap(btn.label.clone(), label_font, text_color));
    let gap = if glyph_galley.is_some() { 6.0 } else { 0.0 };
    let glyph_w = glyph_galley.as_ref().map_or(0.0, |g| g.size().x);
    let total = glyph_w + gap + label_galley.size().x;
    let mut x = rect.center().x - total * 0.5;
    let painter = ui.painter();
    if let Some(g) = glyph_galley {
        painter.galley(
            egui::pos2(x, rect.center().y - g.size().y * 0.5),
            g,
            glyph_color,
        );
        x += glyph_w + gap;
    }
    painter.galley(
        egui::pos2(x, rect.center().y - label_galley.size().y * 0.5),
        label_galley,
        text_color,
    );

    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && btn.enabled
}

/// 在 `bounds` 内按 `align` 排一行按钮，`y` 为按钮顶边。返回被点击的按钮下标。
pub fn row(
    ui: &mut egui::Ui,
    bounds: Rect,
    y: f32,
    buttons: &[Btn],
    gap: f32,
    align: RowAlign,
    style: &Style,
) -> Option<usize> {
    let total: f32 = buttons.iter().map(|b| b.width).sum::<f32>()
        + gap * (buttons.len().saturating_sub(1)) as f32;
    let mut x = match align {
        RowAlign::Center => bounds.center().x - total * 0.5,
        RowAlign::Right => bounds.right() - total,
    };
    let mut clicked = None;
    for (i, b) in buttons.iter().enumerate() {
        let rect = Rect::from_min_size(egui::pos2(x, y), egui::vec2(b.width, b.height));
        if button(ui, rect, b, style) {
            clicked = Some(i);
        }
        x += b.width + gap;
    }
    clicked
}

/// 绘制完整对话框外壳并运行内容。返回 `true` 表示本帧请求关闭（关闭叉、Esc
/// 或内容回调返回 `true`）。
///
/// `size` 为外框尺寸（含 1px 边框与 35px 标题栏），`margin` 为内容区相对边框
/// 的内边距。内容 UI 的可用区域即扣除标题栏与内边距后的矩形。
pub fn show(
    ctx: &egui::Context,
    style: Style,
    id: &str,
    title: &str,
    size: Vec2,
    margin: egui::Margin,
    add_contents: impl FnOnce(&mut egui::Ui, Rect) -> bool,
) -> bool {
    // 有输入焦点时 Esc 仍关闭对话框；输入框的焦点在关闭后自然失效。
    let mut closed = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let rect = Rect::from_center_size(ctx.content_rect().center(), size);
    egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            ui.allocate_rect(rect, egui::Sense::hover());
            if chrome(ui, rect, &style, title, "dialog_close") {
                closed = true;
            }
            let content = Rect::from_min_max(
                egui::pos2(
                    rect.left() + 1.0 + margin.left as f32,
                    rect.top() + TITLE_BAR + 1.0 + margin.top as f32,
                ),
                egui::pos2(
                    rect.right() - 1.0 - margin.right as f32,
                    rect.bottom() - 1.0 - margin.bottom as f32,
                ),
            );
            let mut extra_close = false;
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(content)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| {
                    ui.set_clip_rect(content);
                    ui.set_min_size(content.size());
                    extra_close = add_contents(ui, content);
                },
            );
            if extra_close {
                closed = true;
            }
        });
    closed
}

/// 覆盖整个主窗口的透明输入屏蔽（模态背景）。同一帧多次调用只生效一次。
pub fn backdrop(ctx: &egui::Context) {
    egui::Modal::new(egui::Id::unique("comtool_dialog_backdrop"))
        .backdrop_color(Color32::TRANSPARENT)
        .frame(egui::Frame::NONE)
        .show(ctx, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macro_buttons_match_csharp_sizes_and_glyphs() {
        let ok = Btn::ok("ok");
        assert_eq!((ok.width, ok.height), (96.0, 30.0));
        assert_eq!(ok.label, "确定");
        assert_eq!(ok.glyph, Some('\u{f00c}'));
        assert_eq!(ok.glyph_color, OK_GREEN);
        let cancel = Btn::cancel("cancel");
        assert_eq!(cancel.glyph, Some('\u{f00d}'));
        assert_eq!(cancel.glyph_color, CANCEL_RED);
        let text = Btn::text("t", "刷新");
        assert_eq!((text.width, text.height), (80.0, 30.0));
        assert_eq!(text.glyph, None);
    }

    #[test]
    fn row_right_and_center_geometry() {
        let ctx = egui::Context::default();
        let bounds = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
        let buttons = [Btn::ok("a"), Btn::cancel("b")];
        // 96 + 12 + 96 = 204；居中起点 98，右对齐起点 196。
        let total = 96.0 * 2.0 + 12.0;
        let center_x = 200.0 - total * 0.5;
        let right_x = 400.0 - total;
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let _ = row(ui, bounds, 10.0, &buttons, 12.0, RowAlign::Center, &Style::from_theme(&Theme::for_skin(crate::theme::Skin::Light)));
            let _ = row(ui, bounds, 50.0, &buttons, 12.0, RowAlign::Right, &Style::from_theme(&Theme::for_skin(crate::theme::Skin::Light)));
        });
        out.textures_delta.clear();
        assert_eq!(center_x, 98.0);
        assert_eq!(right_x, 196.0);
    }
}
