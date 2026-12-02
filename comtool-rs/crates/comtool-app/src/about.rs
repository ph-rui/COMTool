//! About COMTool 对话框（C# `MainWindow.axaml.cs` `ShowAboutAsync`）。

use egui::Color32;

use crate::app::ComtoolApp;

pub const TAGLINE_LINES: [&str; 3] = [
    "A cross-platform serial port and SSH terminal.",
    "Open source, created by Neucrack and contributors.",
    "Welcome to improve it together and add plugins.",
];
pub const CONFIG_PATH_PREFIX: &str = "Config path:";
pub const LICENSE_LINE: &str = "License: LGPL-3.0";
pub const DONATE_LINE: &str = "You can buy me half a cup of coffee if this software helps.";
pub const LINKS: [(&str, &str); 5] = [
    ("GitHub", "https://github.com/Neutree/COMTool"),
    ("Releases", "https://github.com/Neutree/COMTool/releases"),
    ("Issues", "https://github.com/Neutree/COMTool/issues"),
    ("LGPL-3.0", "https://github.com/Neutree/COMTool#license"),
    ("Donate", "https://neucrack.com/donate"),
];

const BRAND: Color32 = Color32::from_rgb(0x00, 0x96, 0x88);

pub fn draw_about(app: &mut ComtoolApp, ctx: &egui::Context) {
    if !app.about_open {
        return;
    }
    let config_path = app.cfg_path.display().to_string();
    let mut open = app.about_open;
    egui::Window::new("About COMTool")
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(560.0)
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new("COMTool")
                    .size(26.0)
                    .strong()
                    .color(BRAND),
            );
            ui.label(egui::RichText::new("v0.01").strong().color(BRAND));
            for line in TAGLINE_LINES {
                ui.label(line);
            }
            let path = if config_path.is_empty() {
                "(not loaded)".to_string()
            } else {
                config_path.clone()
            };
            ui.label(
                egui::RichText::new(format!("{CONFIG_PATH_PREFIX}\n{path}"))
                    .color(app.theme.window_text.gamma_multiply(0.8)),
            );
            ui.label(format!("{LICENSE_LINE}\n{DONATE_LINE}"));
            ui.horizontal_wrapped(|ui| {
                for (name, url) in LINKS {
                    ui.hyperlink_to(name, url);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_sized([80.0, 26.0], egui::Button::new("OK"))
                    .clicked()
                {
                    app.about_open = false;
                }
            });
        });
    if !open {
        app.about_open = false;
    }
}
