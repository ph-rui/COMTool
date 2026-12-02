//! COMTool (Rust) — M1 入口。
//!
//! 默认启动 eframe 窗口（tab 化终端：串口/SSH + CJK 居中 + 键输入/滚动/选区）。
//! `--selftest-smoke`：headless 冒烟（pty 伪串口 → conn → term → CPU 光栅 →
//! smoke.png + tab 状态保留断言），exit 0 通过 / 2 失败，不开窗口。

// GUI 程序按窗口子系统链接，否则启动时 Windows 会给进程分配一个控制台窗口
// （标题为 exe 路径），与 C# 版观感不一致，也会挡住截图。
#![cfg_attr(windows, windows_subsystem = "windows")]

use comtool_app::app;

use eframe::egui;

fn main() {
    if std::env::args().any(|a| a == "--selftest-smoke") {
        std::process::exit(comtool_app::smoke::run());
    }
    if std::env::args().any(|a| a == "--selftest-replay-raw4") {
        std::process::exit(comtool_app::selftest_raw4::run());
    }

    // T8：--config <path> 指定配置文件（默认 ~/.config/comtool-avalonia/config.json）。
    let args: Vec<String> = std::env::args().collect();
    let config_path = args
        .iter()
        .position(|a| a == "--config")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from);

    // 渲染器选择：Linux 开发/CI 默认 glow（Xvfb+llvmpipe 下 wgpu 的
    // max_color_attachments 限制会触发 RequestDeviceError）；Windows 默认 wgpu（DX12）。
    // 环境变量 COMTOOL_RS_RENDERER=glow|wgpu 可覆盖。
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
            .with_inner_size([1280.0, 800.0])
            .with_title("COMTool (Rust)"),
        ..Default::default()
    };
    let result = eframe::run_native(
        "comtool-rs",
        opts,
        Box::new(
            move |_cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
                app::create_app(config_path.clone())
                    .map(|a| Box::new(a) as Box<dyn eframe::App>)
                    .map_err(|e| Box::new(std::io::Error::new(std::io::ErrorKind::Other, e))
                        as Box<dyn std::error::Error + Send + Sync>)
            },
        ),
    );
    if let Err(e) = result {
        eprintln!("eframe error: {e}");
        std::process::exit(1);
    }
}
