//! COMTool (Rust) — M1.0 渲染冒烟：eframe 窗口 + 系统字体 CJK/拉丁/框线。
//!
//! M1.0 验收：本窗口在 VDI（Sangfor，虚拟 GPU）与 Linux Xvfb 上均可正常渲染，
//! 无黑屏/花屏/崩溃。CJK 对齐的像素验收在 M1.3（--selftest-replay-raw4）。

use eframe::egui;

pub struct HelloApp;

impl eframe::App for HelloApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let cjk = egui::FontId::new(22.0, egui::FontFamily::Name("Microsoft YaHei UI".into()));
        let mono = egui::FontId::new(18.0, egui::FontFamily::Name("Consolas".into()));
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("COMTool (Rust) — M1.0 渲染自检");
            ui.add_space(10.0);
            ui.label(egui::RichText::new("你好，世界 — CJK 渲染验证").font(cjk.clone()));
            ui.label(egui::RichText::new("abc ABC 123 — 拉丁基线验证").font(mono.clone()));
            ui.label(
                egui::RichText::new("┌─项目─┬─主机名─┐ │ 内核  架构  发行版  版本 │").font(mono),
            );
            ui.separator();
            ui.label("M1.0：窗口存活 + 系统字体加载（CJK/拉丁/框线）。持续重绘中。");
        });
    }
}

fn main() -> eframe::Result {
    // 渲染器选择：Linux 开发/CI 默认 glow（Xvfb+llvmpipe 下 wgpu 的
    // max_color_attachments 限制会触发 RequestDeviceError）；Windows 默认 wgpu
    // （DX12）。环境变量 COMTOOL_RS_RENDERER=glow|wgpu 可覆盖。
    let renderer = std::env::var("COMTOOL_RS_RENDERER")
        .ok()
        .and_then(|s| s.parse::<eframe::Renderer>().ok())
        .unwrap_or(if cfg!(target_os = "windows") {
            eframe::Renderer::Wgpu
        } else {
            eframe::Renderer::Glow
        });
    let opts = eframe::NativeOptions {
        renderer,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1024.0, 768.0])
            .with_title("COMTool (Rust)"),
        ..Default::default()
    };
    eframe::run_native(
        "comtool-rs",
        opts,
        Box::new(
            |_cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
                Ok(Box::new(HelloApp))
            },
        ),
    )
}
