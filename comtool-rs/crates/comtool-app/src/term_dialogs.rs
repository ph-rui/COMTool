//! 终端「字体设置」与「实时终端重配置」对话框（C# `ShowTerminalFontDialogAsync` /
//! `ShowTerminalSettingsAsync`）。
//!
//! 与 about/宏窗口同样按模态绘制：调用方在 `keyboard_captured` 中登记，并在
//! 绘制前铺透明输入屏蔽。对话框只维护编辑中的副本，点「确定」才回写 config
//! 并立即应用到全部终端；「取消」直接丢弃副本（C# 同语义）。

use crate::app::ComtoolApp;
use crate::field_style::{NumField, checkbox_row, combo_chevron, numeric_field, with_field_style};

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

/// 「事件日志」对话框（C# `ShowEventLogDialogAsync`：780×480、只读多行文本、
/// 等宽 12pt、「刷新」「关闭」两个 88×30 按钮）。日志尾部 200 行由打开/刷新时
/// 读取，不在每帧重读文件。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventLogDialog {
    pub text: String,
}

impl EventLogDialog {
    pub fn new() -> Self {
        Self {
            text: crate::event_log::tail(200),
        }
    }
}

/// 绘制事件日志对话框；关闭（含右上角 ×）即丢弃状态。
pub fn draw_event_log_dialog(app: &mut ComtoolApp, ctx: &egui::Context) {
    let Some(mut dialog) = app.event_log_dialog.take() else {
        return;
    };
    let style = crate::dialog::Style::from_theme(&app.theme);
    let mut refresh = false;
    let mut close = false;
    let closed = crate::dialog::show(
        ctx,
        style,
        "event_log_dialog",
        "事件日志",
        // C# `SetClientSize(780, 480)`；外壳补 35px 标题栏与下边框。
        egui::vec2(780.0, 516.0),
        egui::Margin::ZERO,
        |ui, content| {
            // C# TextBox Margin=10,10,10,4；按钮行 Margin=0,0,10,10。
            let box_rect = egui::Rect::from_min_max(
                egui::pos2(content.left() + 10.0, content.top() + 10.0),
                egui::pos2(
                    content.right() - 10.0,
                    content.bottom() - 10.0 - 30.0 - 4.0,
                ),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(box_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| {
                    ui.set_width(box_rect.width());
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut dialog.text)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .min_size(egui::vec2(0.0, box_rect.height()))
                                    .interactive(false),
                            );
                        });
                },
            );
            let button_y = content.bottom() - 10.0 - 30.0;
            let buttons = [
                crate::dialog::Btn::text("event_refresh", "刷新").width(88.0),
                crate::dialog::Btn::text("event_close", "关闭").width(88.0),
            ];
            let bounds = egui::Rect::from_min_max(
                egui::pos2(content.left() + 10.0, button_y),
                egui::pos2(content.right() - 10.0, button_y + 30.0),
            );
            if let Some(i) = crate::dialog::row(
                ui,
                bounds,
                button_y,
                &buttons,
                8.0,
                crate::dialog::RowAlign::Right,
                &style,
            ) {
                if i == 0 {
                    refresh = true;
                } else {
                    close = true;
                }
            }
            false
        },
    );
    if refresh {
        dialog.text = crate::event_log::tail(200);
    }
    if !(close || closed) {
        app.event_log_dialog = Some(dialog);
    }
}
/// 通用错误提示框（C# `ShowErrorAsync`：客户区 440×190、红色 28px 图标、
/// 12px 自动换行正文、底部居中「确定」96×30）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorDialog {
    pub message: String,
}

/// C# `CreateDialog(440, 190)` 的客户区尺寸（`MainWindow.axaml.cs:3401`）。
pub const ERROR_DIALOG_CLIENT: egui::Vec2 = egui::vec2(440.0, 190.0);
/// C# 窗口在 Windows 上的系统标题栏高度；实测外框 442×222（190 + 32）。
pub const ERROR_DIALOG_TITLE_H: f32 = 32.0;
/// egui `fixed_size` 指定含自绘标题栏的外框，因此要加上 C# 的标题栏高度。
pub const ERROR_DIALOG_SIZE: egui::Vec2 =
    egui::vec2(ERROR_DIALOG_CLIENT.x, ERROR_DIALOG_CLIENT.y + ERROR_DIALOG_TITLE_H);

impl ErrorDialog {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}


/// 绘制错误提示框；关闭（含右上角 ×）即丢弃状态。
pub fn draw_error_dialog(app: &mut ComtoolApp, ctx: &egui::Context) {
    let Some(dialog) = app.error_dialog.as_ref() else {
        return;
    };
    let message = dialog.message.clone();
    let style = crate::dialog::Style::from_theme(&app.theme);
    let red = egui::Color32::from_rgb(0xdc, 0x26, 0x26);
    let closed = crate::dialog::show(
        ctx,
        style,
        "error_dialog",
        crate::dialog::DEFAULT_TITLE,
        ERROR_DIALOG_SIZE,
        egui::Margin::same(16),
        |ui, content| {
            // C#：红色 28px `f05e` 图标（上距 2、右距 14），正文 12px 自动换行。
            ui.painter().text(
                egui::pos2(content.left(), content.top() + 2.0),
                egui::Align2::LEFT_TOP,
                '\u{f05e}',
                egui::FontId::new(
                    28.0,
                    egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
                ),
                red,
            );
            let galley = ui.fonts_mut(|f| {
                f.layout(
                    message.clone(),
                    egui::FontId::proportional(12.0),
                    style.text,
                    content.width() - 42.0,
                )
            });
            ui.painter().galley(
                egui::pos2(content.left() + 42.0, content.top() + 2.0),
                galley,
                style.text,
            );
            // C# `BottomButtonRow`：按钮沉底、整行水平居中。
            let buttons = [crate::dialog::Btn::ok("error_ok")];
            let _ = crate::dialog::row(
                ui,
                content,
                content.bottom() - 30.0,
                &buttons,
                12.0,
                crate::dialog::RowAlign::Center,
                &style,
            );
            false
        },
    );
    if closed {
        app.error_dialog = None;
    }
}
/// 「设置终端标题」对话框的编辑副本（C# `SetTerminalTitleAsync`：340 宽、
/// 内容外边距 20、行距 12、输入框 280 宽、按钮 80×30）。
#[derive(Clone, Debug, PartialEq)]
pub struct TitleDialog {
    pub tab_id: u64,
    pub value: String,
    /// 首次绘制时把焦点放到输入框（之后不再抢占焦点）。
    focused: bool,
}

impl TitleDialog {
    pub fn new(tab_id: u64, value: String) -> Self {
        Self {
            tab_id,
            value,
            focused: false,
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
    let style = crate::dialog::Style::from_theme(&app.theme);
    let mut outcome = Outcome::None;
    let closed = crate::dialog::show(
        ctx,
        style,
        "term_font_dialog",
        "字体设置",
        // C#：内容 420 宽、外边距 20、控件 32、行距 12、按钮 80×30。
        egui::vec2(420.0, 240.0),
        egui::Margin::same(20),
        |ui, content| {
            ui.spacing_mut().interact_size.y = 32.0;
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
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label("字号：");
                numeric_field(
                    ui,
                    &mut dialog.size,
                    NumField::fluent(120.0, FONT_SIZE_MIN, FONT_SIZE_MAX, 0.5),
                );
            });
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(
                    "对全部终端即时生效，并保存后重启保持。字号范围 8–48（与 Ctrl+滚轮 一致）。",
                )
                .size(12.0)
                .color(style.text.gamma_multiply(0.7)),
            );
            let buttons = [
                crate::dialog::Btn::text("font_ok", "确定"),
                crate::dialog::Btn::text("font_cancel", "取消"),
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
                    outcome = Outcome::Apply((
                        dialog.family.clone(),
                        dialog.size.clamp(FONT_SIZE_MIN, FONT_SIZE_MAX),
                    ));
                } else {
                    outcome = Outcome::Cancel;
                }
            }
            false
        },
    );
    if matches!(outcome, Outcome::None) {
        if closed {
            outcome = Outcome::Cancel;
        } else {
            app.term_font_dialog = Some(dialog);
        }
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
    let style = crate::dialog::Style::from_theme(&app.theme);
    let mut outcome = Outcome::None;
    let closed = crate::dialog::show(
        ctx,
        style,
        "term_settings_dialog",
        "实时终端重配置",
        // C#：客户区 560×280、外边距 20、控件 32、行距 12、按钮 80×30。
        egui::vec2(560.0, 300.0),
        egui::Margin::same(20),
        |ui, content| {
            ui.spacing_mut().interact_size.y = 32.0;
            ui.label(egui::RichText::new("终端仿真选项").size(14.0).strong());
            ui.add_space(12.0);
            checkbox_row(
                ui,
                &mut dialog.implicit_cr_in_lf,
                "每个 LF 隐式携带 CR（Implicit CR in every LF）",
            );
            ui.add_space(8.0);
            checkbox_row(
                ui,
                &mut dialog.implicit_lf_in_cr,
                "每个 CR 隐式携带 LF（Implicit LF in every CR）",
            );
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(
                    "隐式 CR：收到 LF 时先把光标移回行首再换行。\n\
                     隐式 LF：收到 CR 时移到行首后再额外换一行。\n\
                     默认均关闭（与 MobaXterm 一致），仅对接按老式行尾约定输出的设备时使用。",
                )
                .size(12.0)
                .color(style.text.gamma_multiply(0.7)),
            );
            let buttons = [
                crate::dialog::Btn::text("settings_ok", "确定"),
                crate::dialog::Btn::text("settings_cancel", "取消"),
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
                    outcome = Outcome::Apply(dialog);
                } else {
                    outcome = Outcome::Cancel;
                }
            }
            false
        },
    );
    if matches!(outcome, Outcome::None) {
        if closed {
            outcome = Outcome::Cancel;
        } else {
            app.term_settings_dialog = Some(dialog);
        }
    }
    outcome
}
/// 绘制「设置终端标题」对话框；返回 (tab id, 新标题)。
pub fn draw_title_dialog(
    app: &mut ComtoolApp,
    ctx: &egui::Context,
) -> Outcome<(u64, String)> {
    let Some(mut dialog) = app.title_dialog.take() else {
        return Outcome::None;
    };
    let style = crate::dialog::Style::from_theme(&app.theme);
    let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let mut outcome = Outcome::None;
    let closed = crate::dialog::show(
        ctx,
        style,
        "title_dialog",
        "设置终端标题",
        // C#：客户区 340 宽、外边距 20、输入框 280×32、按钮 80×30。
        egui::vec2(340.0, 190.0),
        egui::Margin::same(20),
        |ui, content| {
            ui.label("终端标题：");
            ui.add_space(8.0);
            let resp = ui.add_sized(
                [280.0, 32.0],
                egui::TextEdit::singleline(&mut dialog.value),
            );
            if !dialog.focused {
                resp.request_focus();
                dialog.focused = true;
            }
            let valid = !dialog.value.trim().is_empty();
            let buttons = [
                crate::dialog::Btn::text("title_ok", "确定").enabled(valid),
                crate::dialog::Btn::text("title_cancel", "取消"),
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
                if i == 0 && valid {
                    outcome = Outcome::Apply((dialog.tab_id, dialog.value.trim().to_string()));
                } else if i != 0 {
                    outcome = Outcome::Cancel;
                }
            }
            if enter && valid {
                outcome = Outcome::Apply((dialog.tab_id, dialog.value.trim().to_string()));
            }
            false
        },
    );
    if matches!(outcome, Outcome::None) {
        if closed {
            outcome = Outcome::Cancel;
        } else {
            app.title_dialog = Some(dialog);
        }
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

    /// C# `CreateDialog(440, 190)`：客户区 190 + 32px 系统标题栏 = 外框 222。
    /// 统一外壳扣除 1px 边框、35px 标题栏与 16px 内容边距后，内容区应为 406×154。
    #[test]
    fn error_dialog_uses_shared_shell_geometry() {
        assert_eq!(ERROR_DIALOG_CLIENT, egui::vec2(440.0, 190.0));
        assert_eq!(ERROR_DIALOG_TITLE_H, 32.0);
        assert_eq!(ERROR_DIALOG_SIZE, egui::vec2(440.0, 222.0));
        let ctx = egui::Context::default();
        crate::fonts::install_ui_fonts(&ctx, &comtool_term::FontSet::default());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024.0, 768.0),
            )),
            ..Default::default()
        };
        let mut content = egui::Rect::NOTHING;
        let mut output = ctx.run_ui(input, |ui| {
            let style =
                crate::dialog::Style::from_theme(&crate::theme::Theme::for_skin(crate::theme::Skin::Light));
            let _ = crate::dialog::show(
                ui.ctx(),
                style,
                "error_dialog_test",
                crate::dialog::DEFAULT_TITLE,
                ERROR_DIALOG_SIZE,
                egui::Margin::same(16),
                |_, rect| {
                    content = rect;
                    false
                },
            );
        });
        output.textures_delta.clear();
        assert_eq!(content.size(), egui::vec2(406.0, 153.0));
    }
}
