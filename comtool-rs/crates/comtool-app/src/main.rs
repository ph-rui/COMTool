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

/// C# 基准窗口（MainWindow.axaml:11-19）：默认 850×500、最小 500×320、
/// 标题 "COMTool v0.01"、图标用 C# logo。
///
/// `WindowDecorations="None"`：C# 自绘 35px 标题栏，因此这里也关闭系统标题栏，
/// 由 `titlebar` 模块绘制同结构标题栏。C# 同样不持久化窗口几何，每次启动
/// 都是该尺寸。
fn base_viewport() -> egui::ViewportBuilder {
    let mut b = egui::ViewportBuilder::default()
        .with_inner_size([850.0, 500.0])
        .with_min_inner_size([500.0, 320.0])
        .with_title("COMTool v0.01")
        .with_decorations(false);
    if let Some(icon) = window_icon() {
        b = b.with_icon(icon);
    }
    b
}

/// 解析内嵌 logo；失败时返回 None（退回 egui 默认图标）。
fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/logo.png")).ok()?;
    let rgba = img.into_rgba8();
    let (w, h) = (rgba.width() as u32, rgba.height() as u32);
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width: w,
        height: h,
    })
}

fn main() {
    if std::env::args().any(|a| a == "--selftest-smoke") {
        std::process::exit(comtool_app::smoke::run());
    }
    if std::env::args().any(|a| a == "--selftest-replay-raw4") {
        std::process::exit(comtool_app::selftest_raw4::run());
    }
    if std::env::args().any(|a| a == "--selftest-rtf") {
        std::process::exit(comtool_app::selftest_rtf::run());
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
        viewport: base_viewport(),
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        "comtool-rs",
        opts,
        Box::new(
            move |cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
                app::create_app(&cc.egui_ctx, config_path.clone())
                    .map(|a| Box::new(a) as Box<dyn eframe::App>)
                    .map_err(|e| Box::new(std::io::Error::other(e))
                        as Box<dyn std::error::Error + Send + Sync>)
            },
        ),
    );
    if let Err(e) = result {
        eprintln!("eframe error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod viewport_tests {
    use super::*;

    #[test]
    fn base_viewport_matches_csharp() {
        let v = base_viewport();
        assert_eq!(v.inner_size, Some(egui::emath::Vec2::new(850.0, 500.0)));
        assert_eq!(v.min_inner_size, Some(egui::emath::Vec2::new(500.0, 320.0)));
        assert_eq!(v.title.as_deref(), Some("COMTool v0.01"));
        assert_eq!(v.decorations, Some(false));
        assert!(v.icon.is_some());
    }
}
