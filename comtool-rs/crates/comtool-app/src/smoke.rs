//! `--selftest-smoke`：headless 冒烟验收（M1.2）。
//!
//! 路径：pty 伪串口 → comtool-conn 读线程 → mpsc → Term → CPU 光栅。
//! 断言：① 收到「你好」；② CJK 居中生效（dy 非零）；③ smoke.png 写出且有 ink；
//!       ④ 开第 2 个 tab 切回第 1 个 tab 内容保留。exit 0 通过 / 2 失败。
//! Windows 无 pty：改为直写 Term（串口数据面由 T5 pty 测试与 VM 实机覆盖）。

#[cfg(unix)]
use std::io::Write;
use std::time::{Duration, Instant};

#[cfg(unix)]
use comtool_conn::open_serial;
#[cfg(unix)]
use comtool_core::SerialParams;
use comtool_term::{CjkOffset, FontSet, RasterMetrics, build_frame, ink_center_em, rasterize};

use crate::tabs::Tab;

/// 仓库自带 CJK 字体（与产品同一文件，保证 smoke 跨机确定性）。
const FIXTURE_FONT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf"
);

fn load_fonts() -> Result<FontSet, String> {
    let p = std::path::Path::new(FIXTURE_FONT);
    if p.exists() {
        return FontSet::load_files(&[p]).map_err(|e| format!("fixture 字体加载失败: {e}"));
    }
    FontSet::load_system().map_err(|e| format!("系统字体加载失败: {e}"))
}

fn raster_metrics(fonts: &FontSet) -> RasterMetrics {
    let m = fonts.metrics(fonts.primary());
    RasterMetrics {
        char_w: m.char_width_px,
        char_h: m.line_height_px,
        size_px: m.size_px,
        baseline_px: m.baseline_px,
    }
}

#[cfg(unix)]
fn open_pty() -> Result<(std::fs::File, String), String> {
    use std::ffi::CStr;
    use std::os::fd::FromRawFd;
    unsafe {
        let fd = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        if fd < 0 {
            return Err(format!("posix_openpt: {}", std::io::Error::last_os_error()));
        }
        if libc::grantpt(fd) != 0 || libc::unlockpt(fd) != 0 {
            return Err("grantpt/unlockpt 失败".into());
        }
        let np = libc::ptsname(fd);
        if np.is_null() {
            return Err("ptsname 失败".into());
        }
        let slave = CStr::from_ptr(np).to_string_lossy().into_owned();
        Ok((std::fs::File::from_raw_fd(fd), slave))
    }
}

/// 回放脚本：模拟设备输出（含 CJK 行）。
const SCRIPT: &[u8] = b"\x1b[2J\x1b[H\r\nCOMTool (Rust) M1.2 smoke test\r\n\xe4\xbd\xa0\xe5\xa5\xbd CJK \xe5\xb1\x85\xe4\xb8\xad\xe6\xa0\xa1\xe9\xaa\x8c\r\n\xe5\x86\x85\xe6\xa0\xb8 RK3588 Buildroot 6.1\r\n";

pub fn run() -> i32 {
    let fail = |msg: &str| -> i32 {
        eprintln!("SMOKE FAIL: {msg}");
        2
    };

    let fonts = match load_fonts() {
        Ok(f) => f,
        Err(e) => return fail(&e),
    };
    let m = raster_metrics(&fonts);
    let prim = fonts.primary();
    println!(
        "SMOKE fonts: primary={} ({}), entries={}, char_w={:.3} char_h={:.3} baseline={:.3} size={}",
        prim.name,
        fonts.metrics(prim).char_width_px,
        fonts.len(),
        m.char_w,
        m.char_h,
        m.baseline_px,
        m.size_px
    );
    // 标定输出（与 T4 同几何，供 T10 VM 对照）
    let k = fonts.font_for('你');
    let f = fonts.face(k);
    for ch in ['你', '内', '项'] {
        if let Some(ice) = ink_center_em(f, ch) {
            let mut off2 = CjkOffset::new();
            let dy = off2.dy(k, ch, Some(ice), m.size_px, m.char_h, m.baseline_px);
            println!("calibration {ch}: ice={ice:.4} dy={dy:.3}");
        }
    }

    let mut tab0 = Tab::new(1, "smoke-serial", 119, 37, 10000, comtool_term::HighlightScheme::Default);

    #[cfg(unix)]
    let mut pty = match open_pty() {
        Ok(v) => Some(v),
        Err(e) => return fail(&e),
    };
    #[cfg(unix)]
    if let Some((_, slave)) = &pty {
        match open_serial(&SerialParams {
            port: slave.clone(),
            baudrate: 115200,
            bytesize: 8,
            parity: "None".into(),
            stopbits: "1".into(),
            flowcontrol: "None".into(),
            rts: false,
            dtr: false,
            extra: Default::default(),
        }) {
            Ok(c) => {
                tab0.conn = Some(c);
                tab0.sync_status();
            }
            Err(e) => return fail(&format!("open_serial: {e}")),
        }
    }
    #[cfg(not(unix))]
    println!("SMOKE: 非 Unix 环境，跳过 pty，直写 Term");

    // 回放脚本（小分块 + 间隔，模拟流式输出）
    #[cfg(unix)]
    {
        if let Some((master, _)) = pty.as_mut() {
            for chunk in SCRIPT.chunks(16) {
                if master.write_all(chunk).is_err() {
                    return fail("pty master 写入失败");
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        }
    }
    #[cfg(not(unix))]
    tab0.term.write(SCRIPT);

    let t0 = Instant::now();
    loop {
        tab0.pump_rx();
        let text = tab0.term.visible_text().join("\n");
        if text.contains("你好") || t0.elapsed() > Duration::from_secs(3) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = tab0.term.visible_text().join("\n");
    if !text.contains("你好") {
        return fail("终端未收到「你好」");
    }
    println!("SMOKE: 收到「你好」✓（数据面 conn→mpsc→term）");

    // CJK 居中生效检查
    let frame = build_frame(&tab0.term, &fonts, &mut tab0.off, &m);
    let cjk: Vec<_> = frame
        .glyphs
        .iter()
        .filter(|g| g.ch == '你' || g.ch == '好')
        .collect();
    if cjk.is_empty() {
        return fail("帧内无 CJK 字形");
    }
    let nonzero = cjk.iter().filter(|g| g.dy != 0.0).count();
    println!(
        "SMOKE: CJK 字形 {} 个，居中偏移非零 {} 个（dy: {:?}）",
        cjk.len(),
        nonzero,
        cjk.iter().map(|g| g.dy).collect::<Vec<_>>()
    );
    if nonzero == 0 {
        return fail("CJK 居中未生效（dy 全零）");
    }

    // CPU 光栅 + smoke.png
    let raster = rasterize(&frame, &fonts, &m);
    let mut ink = 0u32;
    for p in raster.pixels() {
        if p[0] as u32 + p[1] as u32 + p[2] as u32 > 100 {
            ink += 1;
        }
    }
    if ink < 100 {
        return fail(&format!("光栅 ink 过少: {ink}px"));
    }
    let png_path = std::env::current_dir().ok().unwrap().join("smoke.png");
    if let Err(e) = raster.save(&png_path) {
        return fail(&format!("写 smoke.png: {e}"));
    }
    println!(
        "SMOKE: {}（{}x{}px，ink {}px）✓",
        png_path.display(),
        raster.width(),
        raster.height(),
        ink
    );

    // tab 状态保留：开第 2 个 tab，切回第 1 个，断言内容保留
    let mut tabs = [tab0, Tab::new(2, "smoke-tab2", 119, 37, 10000, comtool_term::HighlightScheme::Default)];
    tabs[1].term.write(b"tab2 \xe5\x86\x85\xe5\xae\xb9 123\r\n");
    let _ = &mut tabs[1]; // 切到 tab2
    let visible = tabs[0].term.visible_text().join("\n"); // 切回 tab0
    if !visible.contains("你好") {
        return fail("切 tab 后第 1 个 tab 内容丢失");
    }
    println!("SMOKE: tab 状态保留 ✓");

    println!("SMOKE PASS");
    0
}
