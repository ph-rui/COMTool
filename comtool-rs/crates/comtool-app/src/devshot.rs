//! 验收截图钩子（仅用于自动化验证，默认关闭）。
//!
//! 会话桌面断开或锁屏时，系统层抓屏（`CopyFromScreen`/`PrintWindow`）得到的是
//! 黑帧。这里改为直接取 egui 的渲染结果：每 `COMTOOL_RS_SHOT_EVERY_MS`
//! （默认 500）请求一次当前帧，按 `shot-0001.png` 递增写入 `COMTOOL_RS_SHOT_DIR`。
//!
//! 两个环境变量都未设置时不创建本结构，运行时无额外开销。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// 截图请求节流状态；回调完成后才允许下一次请求，避免回调堆积。
pub struct DevShot {
    dir: PathBuf,
    every: Duration,
    last: Option<Instant>,
    next: u32,
    in_flight: Arc<AtomicBool>,
}

impl DevShot {
    /// `COMTOOL_RS_SHOT_DIR` 未设置时返回 `None`。
    pub fn from_env() -> Option<Self> {
        let dir = std::env::var_os("COMTOOL_RS_SHOT_DIR")?;
        if dir.is_empty() {
            return None;
        }
        let dir = PathBuf::from(dir);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("COMTOOL_RS_SHOT_DIR 创建失败: {e}");
            return None;
        }
        let every = std::env::var("COMTOOL_RS_SHOT_EVERY_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(500);
        Some(Self {
            dir,
            every: Duration::from_millis(every),
            last: None,
            next: 0,
            in_flight: Arc::new(AtomicBool::new(false)),
        })
    }

    /// 每帧调用：到点则请求一次截图并写盘。
    pub fn pump(&mut self, ctx: &egui::Context) {
        // 上一张未回传：等待回调清除标记，不重复请求。窗口隐藏时 eframe 只跑
        // `App::logic`、不绘制，在途截图要等下一次绘制才送达；这里主动请求
        // 一次绘制（egui 明确建议用 `RequestPaintWhileHidden` 驱动后台截图）。
        if self.in_flight.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint_after(self.every);
            return;
        }
        let now = Instant::now();
        if let Some(last) = self.last
            && now.duration_since(last) < self.every
        {
            ctx.request_repaint_after(self.every);
            return;
        }
        self.last = Some(now);
        let path = self.dir.join(format!("shot-{:04}.png", self.next));
        self.next += 1;
        self.in_flight.store(true, Ordering::Relaxed);
        let flag = self.in_flight.clone();
        ctx.request_screenshot(move |image: Arc<egui::ColorImage>| {
            match image::save_buffer(
                &path,
                image.as_raw(),
                image.size[0] as u32,
                image.size[1] as u32,
                image::ColorType::Rgba8,
            ) {
                Ok(()) => println!("DEVSHOT {}", path.display()),
                Err(e) => eprintln!("DEVSHOT 写入失败 {}: {e}", path.display()),
            }
            flag.store(false, Ordering::Relaxed);
        });
        // 回调到达时不触发重绘，自己安排下一次。
        ctx.request_repaint_after(self.every);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_without_env() {
        // 环境变量缺失时不启用（测试进程不设该变量）。
        assert!(DevShot::from_env().is_none());
    }
}
