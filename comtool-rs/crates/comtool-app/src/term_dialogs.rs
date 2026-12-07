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
    let mut open = true;
    let mut refresh = false;
    let mut close = false;
    egui::Window::new("事件日志")
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        // egui 默认窗框另有约 7px 内边距；这里归零，让 780×480 客户区与
        // C# 一致（宽度全部给文本框与 10px 边距）。
        .frame(egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin::same(0)))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([780.0, 480.0])
        .show(ctx, |ui| {
            ui.spacing_mut().interact_size.y = 30.0;
            // C#：TextBox Margin=10,10,10,4；按钮行 Margin=0,0,10,10，按钮间距 8，
            // 客户区 780×480（文本框因此占 426 高）。
            egui::Frame::new()
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(426.0)
                        .min_scrolled_height(426.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut dialog.text)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .min_size(egui::vec2(0.0, 426.0))
                                    .interactive(false),
                            );
                        });
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space(4.0);
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_sized([88.0, 30.0], egui::Button::new("关闭"))
                            .clicked()
                        {
                            close = true;
                        }
                        ui.add_space(8.0);
                        if ui
                            .add_sized([88.0, 30.0], egui::Button::new("刷新"))
                            .clicked()
                        {
                            refresh = true;
                        }
                    });
                });
        });
    if refresh {
        dialog.text = crate::event_log::tail(200);
    }
    if open && !close {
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

/// C# `DialogButtonContent("确定", "\uf00c", "#16a34a")`（`MainWindow.axaml.cs:3404`，
/// 定义见 `5112-5140`）：Font Awesome 勾 12px、`#16a34a`，与 12px 文字间距 6px，
/// 整体在按钮内居中。文字不写死颜色，沿用主题前景色。
fn error_ok_label() -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    let mut job = LayoutJob::default();
    job.append(
        "\u{f00c}",
        0.0,
        TextFormat {
            font_id: egui::FontId::new(
                12.0,
                egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
            ),
            color: egui::Color32::from_rgb(0x16, 0xa3, 0x4a),
            ..Default::default()
        },
    );
    job.append(
        "确定",
        6.0,
        TextFormat {
            font_id: egui::FontId::new(12.0, egui::FontFamily::Proportional),
            // 占位色由按钮的前景色解析（主题 `override_text_color`）。
            color: egui::Color32::PLACEHOLDER,
            ..Default::default()
        },
    );
    job
}

/// 错误框内容区：C# `Grid Margin="16"` 后的正文区为 408×120；窗口外框
/// 高度由内容决定，这里把内容拉到 `fixed_size` 给出的可用高度，使外框
/// 保持 222（客户区 190 + 32 标题栏）。
fn error_dialog_content_size(ui: &mut egui::Ui) {
    ui.set_min_size(egui::vec2(408.0, 120.0));
    ui.set_min_height(ui.available_height().max(120.0));
}

/// 绘制错误提示框；关闭（含右上角 ×）即丢弃状态。
pub fn draw_error_dialog(app: &mut ComtoolApp, ctx: &egui::Context) {
    let Some(dialog) = app.error_dialog.as_ref() else {
        return;
    };
    let message = dialog.message.clone();
    let mut open = true;
    let mut close = false;
    egui::Window::new("COMTool")
        .id(egui::Id::unique("error_dialog"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        // C# `CreateDialog(440, 190)` 的 `Height` 是客户区；Windows 系统标题栏
        // 32px，实测外框 442×222。egui 的 `fixed_size` 含自绘标题栏，因此用
        // `ERROR_DIALOG_SIZE`（客户区高度加标题栏）才能对齐 C# 外框与按钮绝对位置。
        .fixed_size(ERROR_DIALOG_SIZE)
        .show(ctx, |ui| {
            // C# Grid `Margin="16"`；egui 窗框自带约 6px 内边距，这里再补 10px，
            // 使正文与按钮相对外框的缩进与 C# 相同。
            egui::Frame::NONE
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    error_dialog_content_size(ui);
                    ui.horizontal_top(|ui| {
                        ui.add(egui::Label::new(
                            egui::RichText::new("\u{f05e}")
                                .font(egui::FontId::new(
                                    28.0,
                                    egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
                                ))
                                .color(egui::Color32::from_rgb(0xdc, 0x26, 0x26)),
                        ));
                        ui.add_space(14.0);
                        ui.add(
                            egui::Label::new(egui::RichText::new(message).size(12.0))
                                .wrap_mode(egui::TextWrapMode::Wrap),
                        );
                    });
                    // C# `BottomButtonRow`（`MainWindow.axaml.cs:5140-5157`）：
                    // 按钮行贴内容区底边，并在整行内水平居中。
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                        if ui
                            .add_sized([96.0, 30.0], egui::Button::new(error_ok_label()))
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
        });
    if close || !open {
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
                        numeric_field(
                            ui,
                            &mut dialog.size,
                            NumField::fluent(120.0, FONT_SIZE_MIN, FONT_SIZE_MAX, 0.5),
                        );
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

/// 绘制「设置终端标题」对话框；返回 (tab id, 新标题)。
pub fn draw_title_dialog(
    app: &mut ComtoolApp,
    ctx: &egui::Context,
) -> Outcome<(u64, String)> {
    let Some(mut dialog) = app.title_dialog.take() else {
        return Outcome::None;
    };
    let mut open = true;
    let mut outcome = Outcome::None;
    egui::Window::new("设置终端标题")
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(340.0)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.spacing_mut().interact_size.y = 32.0;
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(20, 20))
                .show(ui, |ui| {
                    ui.label("终端标题：");
                    let resp = ui.add_sized(
                        [280.0, 32.0],
                        egui::TextEdit::singleline(&mut dialog.value),
                    );
                    if !dialog.focused {
                        resp.request_focus();
                        dialog.focused = true;
                    }
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 30.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui
                                .add_sized([80.0, 30.0], egui::Button::new("确定"))
                                .clicked()
                            {
                                let value = dialog.value.trim();
                                if !value.is_empty() {
                                    outcome = Outcome::Apply((dialog.tab_id, value.to_string()));
                                }
                            }
                            if ui
                                .add_sized([80.0, 30.0], egui::Button::new("取消"))
                                .clicked()
                            {
                                outcome = Outcome::Cancel;
                            }
                        },
                    );
                });
        });
    if matches!(outcome, Outcome::None) && open {
        app.title_dialog = Some(dialog);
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

    /// C# `DialogButtonContent`：FA 勾 12px `#16a34a` + `Spacing=6` + 12px 文字。
    #[test]
    fn error_ok_button_matches_csharp_dialog_button_content() {
        let job = super::error_ok_label();
        assert_eq!(job.sections.len(), 2, "勾与文字各一段，不得被合并");
        let icon = &job.sections[0];
        assert_eq!(&job.text[icon.byte_range.start.0..icon.byte_range.end.0], "\u{f00c}");
        assert_eq!(icon.leading_space, 0.0);
        assert_eq!(icon.format.font_id.size, 12.0);
        assert_eq!(
            icon.format.font_id.family,
            egui::FontFamily::Name(crate::fonts::FA_FAMILY.into())
        );
        assert_eq!(
            icon.format.color,
            egui::Color32::from_rgb(0x16, 0xa3, 0x4a),
            "C# 勾色 #16a34a"
        );
        let label = &job.sections[1];
        assert_eq!(&job.text[label.byte_range.start.0..label.byte_range.end.0], "确定");
        assert_eq!(label.leading_space, 6.0, "C# StackPanel Spacing=6");
        assert_eq!(label.format.font_id.size, 12.0);
        assert_eq!(label.format.font_id.family, egui::FontFamily::Proportional);
        assert_eq!(
            label.format.color,
            egui::Color32::PLACEHOLDER,
            "文字沿用按钮前景色"
        );
    }

    /// 勾 + 6px + 文字要能放进 C# 的 96×30 按钮。
    #[test]
    fn error_ok_button_content_fits_csharp_button() {
        let ctx = egui::Context::default();
        crate::fonts::install_ui_fonts(&ctx, &comtool_term::FontSet::default());
        let mut size = egui::Vec2::ZERO;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            size = ui
                .fonts_mut(|f| f.layout_job(super::error_ok_label()))
                .size();
        });
        output.textures_delta.clear();
        assert!(size.x <= 88.0, "内容宽 {}", size.x);
        assert!(size.y <= 26.0, "内容高 {}", size.y);
    }

    /// C# `CreateDialog(440, 190)`：客户区 190 + 32px 系统标题栏 = 外框 222。
    #[test]
    fn error_dialog_frame_matches_csharp() {
        assert_eq!(ERROR_DIALOG_CLIENT, egui::vec2(440.0, 190.0));
        assert_eq!(ERROR_DIALOG_TITLE_H, 32.0);
        assert_eq!(ERROR_DIALOG_SIZE, egui::vec2(440.0, 222.0));
        let ctx = egui::Context::default();
        let mut rect = egui::Rect::NOTHING;
        // 无头运行默认屏幕极小会把窗口钳到内容高度，显式给足屏幕。
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024.0, 768.0),
            )),
            ..Default::default()
        };
        // 窗口尺寸经 `Resize` 在两三帧内收敛，连续跑几帧取稳定值。
        for _ in 0..3 {
            let mut output = ctx.run_ui(input.clone(), |ui| {
                if let Some(r) = egui::Window::new("COMTool")
                    .id(egui::Id::unique("error_dialog_test"))
                    .fixed_size(ERROR_DIALOG_SIZE)
                    .show(ui.ctx(), |ui| {
                        error_dialog_content_size(ui);
                    })
                {
                    rect = r.response.rect;
                }
            });
            output.textures_delta.clear();
        }
        assert_eq!(
            rect.size(),
            ERROR_DIALOG_SIZE,
            "egui 外框应与 C# 同为 440×222"
        );
    }
}
