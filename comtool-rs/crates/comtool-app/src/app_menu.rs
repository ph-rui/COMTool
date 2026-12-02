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
    // Task 4 接入查找状态后改为可点击；当前保留占位以固定菜单顺序。
    ui.add_enabled(false, egui::Button::new("查找"));
    ui.separator();
    if ui.button("About COMTool").clicked() {
        app.about_open = true;
        ui.close();
    }
}
