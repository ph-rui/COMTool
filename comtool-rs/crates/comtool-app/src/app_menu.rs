//! 标签栏左侧应用菜单（`☰`）与右键标签栏共用的菜单内容。
//!
//! 顺序按 spec §3.3：`Light theme`、`Dark theme`、分隔线、`查找`、
//! 分隔线、`About COMTool`。`查找` 在 WP2 Task 4 接入，之前为禁用占位。

use crate::app::ComtoolApp;
use crate::theme::Skin;

/// 标签栏最左侧的菜单按钮。
pub fn menu_button(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    ui.menu_button("☰", |ui| menu_body(app, ui))
        .response
        .on_hover_text("应用菜单");
}

/// 菜单正文；`☰` 按钮与右键标签栏都调用此函数。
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
    ui.separator();
    if ui.button("About COMTool").clicked() {
        app.about_open = true;
        ui.close();
    }
}
