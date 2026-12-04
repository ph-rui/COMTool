//! 标签栏左侧应用菜单（FontAwesome `bars`）与右键标签栏共用的菜单内容。
//!
//! 顺序按 spec §3.3：`Light theme`、`Dark theme`、分隔线、`查找`、
//! 分隔线、`About COMTool`。`查找` 在 WP2 Task 4 接入，之前为禁用占位。

use comtool_term::HighlightScheme;

use crate::app::ComtoolApp;
use crate::theme::Skin;

/// 标签栏最左侧的菜单按钮。
///
/// 用 FontAwesome `bars` 而不是 U+2630：图标字体已随应用注册，
/// 不依赖系统字体对 `☰` 的回退，字形在各 Windows 版本上一致。
pub fn menu_button(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let icon = egui::RichText::new("\u{f0c9}").font(egui::FontId::new(
        14.0,
        egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
    ));
    ui.menu_button(icon, |ui| menu_body(app, ui))
        .response
        .on_hover_text("应用菜单");
}

/// 菜单正文；`bars` 按钮与右键标签栏都调用此函数。
pub fn menu_body(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    if ui.button("Light theme").clicked() {
        app.set_skin(Skin::Light);
        ui.close();
    }
    if ui.button("Dark theme").clicked() {
        app.set_skin(Skin::Dark);
        ui.close();
    }
    ui.separator();
    // 查找条与 Ctrl+Shift+F 同一入口；无标签时禁用（无处可查）。
    if ui
        .add_enabled(!app.tabs.is_empty(), egui::Button::new("查找"))
        .clicked()
    {
        app.find.open();
        ui.close();
    }
    ui.menu_button("语法高亮", |ui| {
        for scheme in HighlightScheme::MENU {
            let selected = app.highlight_scheme == scheme;
            if ui.selectable_label(selected, scheme_label(scheme)).clicked() {
                app.set_highlight_scheme(scheme);
                ui.close();
            }
        }
    });
    ui.menu_button("宏", |ui| {
        if app.is_recording() {
            if ui.button("停止录制宏").clicked() {
                if let Some(steps) = app.stop_recording() {
                    app.macro_name_dialog = Some(crate::macro_ui::MacroNameDialog {
                        value: crate::macro_ui::default_recorded_name(&steps),
                        purpose: crate::macro_ui::NamePurpose::SaveRecording(steps),
                    });
                }
                ui.close();
            }
        } else if ui
            .add_enabled(!app.tabs.is_empty(), egui::Button::new("录制新宏"))
            .clicked()
        {
            app.start_recording();
            ui.close();
        }
        ui.separator();
        if app.macros.is_empty() {
            ui.add_enabled(false, egui::Button::new("（无宏）"));
        } else {
            for i in 0..app.macros.len() {
                if ui.button(app.macros[i].name.clone()).clicked() {
                    app.start_macro(i);
                    ui.close();
                }
            }
        }
        ui.separator();
        if ui.button("导入宏...").clicked() {
            app.start_import();
            ui.close();
        }
        if ui.button("导出宏...").clicked() {
            app.start_export();
            ui.close();
        }
    });
    ui.separator();
    if ui.button("About COMTool").clicked() {
        app.about_open = true;
        ui.close();
    }
}

/// 子菜单标签（对齐 C# `SyntaxHighlightMenuItems`）。
pub(crate) fn scheme_label(scheme: HighlightScheme) -> &'static str {
    match scheme {
        HighlightScheme::Default => "默认",
        HighlightScheme::ErrorWarning => "错误/警告/成功关键字",
        HighlightScheme::UnixShell => "Unix shell 脚本",
        HighlightScheme::Cisco => "Cisco（网络配置）",
        HighlightScheme::Sql => "SQL 语法",
        HighlightScheme::Standard => "标准关键字",
        HighlightScheme::PerLine => "逐行",
    }
}
