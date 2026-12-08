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
/// 由 `titlebar` 模块绘制同结构标题栏。窗口尺寸与最大化状态按 C# 的
/// `ApplyWindowSizeConfig` 从 `config.json` 的 `window` 恢复；保存由
/// `ComtoolApp::on_exit` 与最大化状态变化负责（C# `PersistWindowSize`）。
fn base_viewport(window: &comtool_core::config::WindowConfig) -> egui::ViewportBuilder {
    let width = (window.width as f32).max(MIN_INNER_WIDTH);
    let height = (window.height as f32).max(MIN_INNER_HEIGHT);
    let mut b = egui::ViewportBuilder::default()
        .with_inner_size([width, height])
        .with_min_inner_size([MIN_INNER_WIDTH, MIN_INNER_HEIGHT])
        .with_title("COMTool v0.01")
        .with_decorations(false);
    if window.maximized {
        b = b.with_maximized(true);
    }
    if let Some(icon) = window_icon() {
        b = b.with_icon(icon);
    }
    b
}

/// C# `MainWindow.MinimumWindowWidth/Height`。
const MIN_INNER_WIDTH: f32 = 500.0;
const MIN_INNER_HEIGHT: f32 = 320.0;

/// 验收钩子：`COMTOOL_RS_DEMO_SCALE=1.25` 设定 egui 缩放因子，用于在
/// 96 DPI 的验收机上检查 125%/150% 缩放下的四边形落点。只接受有限正数。
fn demo_scale() -> Option<f32> {
    let raw = std::env::var("COMTOOL_RS_DEMO_SCALE").ok()?;
    parse_demo_scale(&raw)
}

fn parse_demo_scale(raw: &str) -> Option<f32> {
    let v: f32 = raw.trim().parse().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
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
    if std::env::args().any(|a| a == "--selftest-lcd") {
        std::process::exit(comtool_app::selftest_lcd::run());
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

    // 窗口尺寸/最大化在创建 eframe 窗口前就要确定，因此先读一次配置；
    // `create_app` 随后按同一路径完整加载（配置很小，重复解析可忽略）。
    let window_cfg = {
        let path = config_path
            .clone()
            .unwrap_or_else(comtool_core::config::config_file);
        comtool_core::config::AppConfig::load(&path)
            .map(|cfg| cfg.window)
            .unwrap_or_default()
    };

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
        viewport: base_viewport(&window_cfg),
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        "comtool-rs",
        opts,
        Box::new(
            move |cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
                if let Some(scale) = demo_scale() {
                    cc.egui_ctx.set_zoom_factor(scale);
                }
                app::create_app(&cc.egui_ctx, config_path.clone())
                    .map(|a| {
                        Box::new(RootApp {
                            app: a,
                            shot: comtool_app::devshot::DevShot::from_env(),
                        }) as Box<dyn eframe::App>
                    })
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

/// eframe 入口包装：转发到 [`app::ComtoolApp`]，并按需运行验收截图钩子
/// （`COMTOOL_RS_SHOT_DIR`；未设置时无行为）。
struct RootApp {
    app: app::ComtoolApp,
    shot: Option<comtool_app::devshot::DevShot>,
}

impl eframe::App for RootApp {
    /// 截图调度放在 `logic`：窗口不可见（会话断开/锁屏）时 eframe 只调用
    /// `logic` 不调用 `ui`，放在 `ui` 里会停摆（实测每 3.4s 才一帧）。
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(shot) = &mut self.shot {
            shot.pump(ctx);
        }
        self.app.logic(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.app.on_exit(gl);
    }
}

#[cfg(test)]
mod viewport_tests {
    use super::*;
    use comtool_core::config::WindowConfig;

    #[test]
    fn base_viewport_matches_csharp_defaults() {
        let v = base_viewport(&WindowConfig::default());
        assert_eq!(v.inner_size, Some(egui::emath::Vec2::new(850.0, 500.0)));
        assert_eq!(v.min_inner_size, Some(egui::emath::Vec2::new(500.0, 320.0)));
        assert_eq!(v.title.as_deref(), Some("COMTool v0.01"));
        assert_eq!(v.decorations, Some(false));
        assert_eq!(v.maximized, None);
        assert!(v.icon.is_some());
    }

    #[test]
    fn base_viewport_restores_saved_size_and_maximized() {
        let cfg = WindowConfig {
            width: 1052,
            height: 742,
            maximized: true,
            ..Default::default()
        };
        let v = base_viewport(&cfg);
        assert_eq!(v.inner_size, Some(egui::emath::Vec2::new(1052.0, 742.0)));
        assert_eq!(v.maximized, Some(true));
    }

    #[test]
    fn demo_scale_accepts_only_positive_finite() {
        assert_eq!(super::parse_demo_scale("1.25"), Some(1.25));
        assert_eq!(super::parse_demo_scale(" 1.5 "), Some(1.5));
        assert_eq!(super::parse_demo_scale("0"), None);
        assert_eq!(super::parse_demo_scale("-2"), None);
        assert_eq!(super::parse_demo_scale("nan"), None);
        assert_eq!(super::parse_demo_scale("inf"), None);
        assert_eq!(super::parse_demo_scale("abc"), None);
    }

    #[test]
    fn base_viewport_clamps_to_minimum_size() {
        // 旧配置/异常值小于 C# 最小窗口时取最小值，避免创建不可用窗口。
        let cfg = WindowConfig {
            width: 120,
            height: 80,
            ..Default::default()
        };
        let v = base_viewport(&cfg);
        assert_eq!(v.inner_size, Some(egui::emath::Vec2::new(500.0, 320.0)));
    }
}
