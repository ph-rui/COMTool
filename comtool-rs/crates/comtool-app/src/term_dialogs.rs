//! 终端「字体设置」与「实时终端重配置」对话框（C# `ShowTerminalFontDialogAsync` /
//! `ShowTerminalSettingsAsync`）。
//!
//! 与 about/宏窗口同样按模态绘制：调用方在 `keyboard_captured` 中登记，并在
//! 绘制前铺透明输入屏蔽。对话框只维护编辑中的副本，点「确定」才回写 config
//! 并立即应用到全部终端；「取消」直接丢弃副本（C# 同语义）。

use crate::app::ComtoolApp;

/// 字体族列表（C# `TerminalFontFamilies`，顺序一致）。
pub const FONT_FAMILIES: [&str; 5] = [
    "Consolas",
    "Cascadia Mono",
    "Courier New",
    "Microsoft YaHei UI",
    "Noto Sans Mono CJK SC",
];

/// 字号范围（C# `TerminalFontSizeMin` / `TerminalFontSizeMax`，与 Ctrl+滚轮一致）。
pub const FONT_SIZE_MIN: f64 = 8.0;
pub const FONT_SIZE_MAX: f64 = 48.0;

/// 输入类控件（下拉框、数字框、复选框）边框色（C# Fluent 实测 `#666666`）。
const FIELD_BORDER: egui::Color32 = egui::Color32::from_rgb(0x66, 0x66, 0x66);
/// 复选框勾选色（C# `SystemAccentColor`）。
const CHECK_BLUE: egui::Color32 = egui::Color32::from_rgb(0x00, 0x78, 0xd7);

/// 在闭包内把按钮基样临时改为 C# 输入框外观：白底、1px `#666666` 描边、2px 圆角。
/// 仅影响闭包内绘制的控件；下拉框与数字框都复用 `Button` 样式，其余界面不受影响。
fn with_field_style<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let saved = ui.visuals().clone();
    {
        let v = ui.visuals_mut();
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
        ] {
            w.weak_bg_fill = egui::Color32::WHITE;
            w.bg_fill = egui::Color32::WHITE;
            w.bg_stroke = egui::Stroke::new(1.0, FIELD_BORDER);
            w.corner_radius = egui::CornerRadius::same(2);
        }
        v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(0xf7, 0xf7, 0xf7);
        v.widgets.active.weak_bg_fill = egui::Color32::from_rgb(0xef, 0xef, 0xef);
    }
    let out = add(ui);
    *ui.visuals_mut() = saved;
    out
}

/// 下拉框右侧的细折线箭头（C# 为 12×6、1px `∨`，egui 默认是实心三角）。
fn combo_chevron(
    ui: &egui::Ui,
    rect: egui::Rect,
    visuals: &egui::style::WidgetVisuals,
    _open: bool,
) {
    let c = rect.center();
    ui.painter().add(egui::Shape::line(
        vec![
            egui::pos2(c.x - 6.0, c.y - 3.0),
            egui::pos2(c.x, c.y + 3.0),
            egui::pos2(c.x + 6.0, c.y - 3.0),
        ],
        egui::Stroke::new(1.0, visuals.fg_stroke.color),
    ));
}

/// C# Fluent 复选框：18×18 白底、1px `#666666` 描边、2px 圆角，勾选为 2px `#0078d7`。
/// egui 默认复选框填充取自 `widgets.*.bg_fill`，且勾选线与文字同色，无法只改勾选色。
fn checkbox_row(ui: &mut egui::Ui, checked: &mut bool, text: &str) -> egui::Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, color);
    let width = (18.0 + 8.0 + galley.size().x + 2.0).min(ui.available_width());
    let (rect, mut resp) =
        ui.allocate_exact_size(egui::vec2(width, 32.0), egui::Sense::click());
    if resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
    }
    let box_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left(), rect.center().y - 9.0),
        egui::vec2(18.0, 18.0),
    );
    let painter = ui.painter();
    // C# Fluent：未勾选白底 `#666666` 描边；勾选整块填充 accent 蓝、白色勾。
    let (fill, stroke) = if *checked {
        (CHECK_BLUE, egui::Stroke::new(1.0, CHECK_BLUE))
    } else {
        (egui::Color32::WHITE, egui::Stroke::new(1.0, FIELD_BORDER))
    };
    painter.rect(box_rect, 2.0, fill, stroke, egui::StrokeKind::Inside);
    if *checked {
        let r = box_rect.shrink(3.5);
        painter.add(egui::Shape::line(
            vec![
                egui::pos2(r.left(), r.center().y),
                egui::pos2(r.center().x, r.bottom()),
                egui::pos2(r.right(), r.top()),
            ],
            egui::Stroke::new(2.0, egui::Color32::WHITE),
        ));
    }
    painter.galley(
        egui::pos2(box_rect.right() + 8.0, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    resp
}

/// 字体对话框的编辑副本。
#[derive(Clone, Debug, PartialEq)]
pub struct FontDialog {
    pub family: String,
    pub size: f64,
}

impl FontDialog {
    /// 从当前 config 打开对话框：族名不在列表内时选第一项（C# `SelectedIndex` 回落 0），
    /// 字号按 8–48 钳制。
    pub fn from_config(app: &ComtoolApp) -> Self {
        let family = app.cfg.terminal.font_family.trim();
        let family = FONT_FAMILIES
            .iter()
            .find(|name| name.eq_ignore_ascii_case(family))
            .copied()
            .unwrap_or(FONT_FAMILIES[0]);
        Self {
            family: family.to_string(),
            size: app.cfg.terminal.font_size.clamp(FONT_SIZE_MIN, FONT_SIZE_MAX),
        }
    }
}

/// 行尾仿真对话框的编辑副本。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsDialog {
    pub implicit_cr_in_lf: bool,
    pub implicit_lf_in_cr: bool,
}

impl SettingsDialog {
    pub fn from_config(app: &ComtoolApp) -> Self {
        Self {
            implicit_cr_in_lf: app.cfg.terminal.implicit_cr_in_lf,
            implicit_lf_in_cr: app.cfg.terminal.implicit_lf_in_cr,
        }
    }
}

/// 对话框本帧的确认结果。
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome<T> {
    None,
    Cancel,
    Apply(T),
}

/// 绘制字体对话框；返回确认结果。窗口右上角关闭等同于取消。
pub fn draw_font_dialog(
    app: &mut ComtoolApp,
    ctx: &egui::Context,
) -> Outcome<(String, f64)> {
    let Some(mut dialog) = app.term_font_dialog.take() else {
        return Outcome::None;
    };
    let mut open = true;
    let mut outcome = Outcome::None;
    egui::Window::new("字体设置")
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .show(ctx, |ui| {
            // C# 字体对话框客户区 420×202：控件高 32、行距 44（32 + 12）、
            // 左右内边距 20，按钮 80×30；上下留白按内容补齐到 202px。
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.spacing_mut().interact_size.y = 32.0;
            ui.add_space(12.0);
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(20, 0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("字体：");
                        with_field_style(ui, |ui| {
                            egui::ComboBox::from_id_salt("term_font_family")
                                .width(218.0)
                                .icon(combo_chevron)
                                .selected_text(dialog.family.clone())
                                .show_ui(ui, |ui| {
                                    for name in FONT_FAMILIES {
                                        ui.selectable_value(
                                            &mut dialog.family,
                                            name.to_string(),
                                            name,
                                        );
                                    }
                                });
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("字号：");
                        with_field_style(ui, |ui| {
                            ui.add_sized(
                                [118.0, 32.0],
                                egui::DragValue::new(&mut dialog.size)
                                    .range(FONT_SIZE_MIN..=FONT_SIZE_MAX)
                                    .speed(0.5)
                                    .fixed_decimals(1),
                            );
                        });
                    });
                    ui.label(
                        egui::RichText::new(
                            "对全部终端即时生效，并保存后重启保持。字号范围 8–48（与 Ctrl+滚轮 一致）。",
                        )
                        .size(12.0)
                        .color(app.theme.window_text.gamma_multiply(0.7)),
                    );
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 30.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui
                                .add_sized([80.0, 30.0], egui::Button::new("确定"))
                                .clicked()
                            {
                                outcome = Outcome::Apply((
                                    dialog.family.clone(),
                                    dialog.size.clamp(FONT_SIZE_MIN, FONT_SIZE_MAX),
                                ));
                            }
                            if ui
                                .add_sized([80.0, 30.0], egui::Button::new("取消"))
                                .clicked()
                            {
                                outcome = Outcome::Cancel;
                            }
                        },
                    );
                    ui.add_space(1.0);
                });
        });
    if matches!(outcome, Outcome::None) && open {
        app.term_font_dialog = Some(dialog);
    } else if matches!(outcome, Outcome::None) {
        outcome = Outcome::Cancel;
    }
    outcome
}

/// 绘制「实时终端重配置」对话框；返回确认结果。
pub fn draw_settings_dialog(
    app: &mut ComtoolApp,
    ctx: &egui::Context,
) -> Outcome<SettingsDialog> {
    let Some(mut dialog) = app.term_settings_dialog.take() else {
        return Outcome::None;
    };
    let mut open = true;
    let mut outcome = Outcome::None;
    egui::Window::new("实时终端重配置")
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(560.0)
        .show(ctx, |ui| {
            // C# 重配置对话框客户区 560×280：标题 14px，复选项行高 32、
            // 行距 44，按钮 80×30；上下留白按内容补齐到 280px。
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.spacing_mut().interact_size.y = 32.0;
            ui.add_space(15.0);
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(12, 0))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("终端仿真选项").size(14.0).strong());
                    checkbox_row(
                        ui,
                        &mut dialog.implicit_cr_in_lf,
                        "每个 LF 隐式携带 CR（Implicit CR in every LF）",
                    );
                    checkbox_row(
                        ui,
                        &mut dialog.implicit_lf_in_cr,
                        "每个 CR 隐式携带 LF（Implicit LF in every CR）",
                    );
                    ui.label(
                        egui::RichText::new(
                            "隐式 CR：收到 LF 时先把光标移回行首再换行。\n\
                             隐式 LF：收到 CR 时移到行首后再额外换一行。\n\
                             默认均关闭（与 MobaXterm 一致），仅对接按老式行尾约定输出的设备时使用。",
                        )
                        .size(12.0)
                        .color(app.theme.window_text.gamma_multiply(0.7)),
                    );
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 30.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui
                                .add_sized([80.0, 30.0], egui::Button::new("取消"))
                                .clicked()
                            {
                                outcome = Outcome::Cancel;
                            }
                            if ui
                                .add_sized([80.0, 30.0], egui::Button::new("确定"))
                                .clicked()
                            {
                                outcome = Outcome::Apply(dialog);
                            }
                        },
                    );
                    ui.add_space(31.0);
                });
        });
    if matches!(outcome, Outcome::None) && open {
        app.term_settings_dialog = Some(dialog);
    } else if matches!(outcome, Outcome::None) {
        outcome = Outcome::Cancel;
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_families_match_csharp_order() {
        assert_eq!(
            FONT_FAMILIES,
            [
                "Consolas",
                "Cascadia Mono",
                "Courier New",
                "Microsoft YaHei UI",
                "Noto Sans Mono CJK SC",
            ]
        );
    }
}
