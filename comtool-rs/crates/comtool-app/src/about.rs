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
    let style = crate::dialog::Style::from_theme(&app.theme);
    let mut close = false;
    let closed = crate::dialog::show(
        ctx,
        style,
        "about_dialog",
        "About COMTool",
        egui::vec2(560.0, 320.0),
        egui::Margin::same(20),
        |ui, content| {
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
                    .color(style.text.gamma_multiply(0.8)),
            );
            ui.label(format!("{LICENSE_LINE}\n{DONATE_LINE}"));
            ui.horizontal_wrapped(|ui| {
                for (name, url) in LINKS {
                    ui.hyperlink_to(name, url);
                }
            });
            let buttons = [crate::dialog::Btn::text("about_ok", "OK")];
            if crate::dialog::row(
                ui,
                content,
                content.bottom() - 30.0,
                &buttons,
                8.0,
                crate::dialog::RowAlign::Right,
                &style,
            )
            .is_some()
            {
                close = true;
            }
            false
        },
    );
    if close || closed {
        app.about_open = false;
    }
}
