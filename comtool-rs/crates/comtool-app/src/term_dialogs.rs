//! 终端「字体设置」与「实时终端重配置」对话框（C# `ShowTerminalFontDialogAsync` /
//! `ShowTerminalSettingsAsync`）。
//!
//! 与 about/宏窗口同样按模态绘制：调用方在 `keyboard_captured` 中登记，并在
//! 绘制前铺透明输入屏蔽。对话框只维护编辑中的副本，点「确定」才回写 config
//! 并立即应用到全部终端；「取消」直接丢弃副本（C# 同语义）。

use crate::app::ComtoolApp;
use crate::field_style::{checkbox_row, combo_chevron, with_field_style};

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
