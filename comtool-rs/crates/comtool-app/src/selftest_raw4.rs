//! `--selftest-replay-raw4`：headless 像素自检（T9）。
//!
//! 全量回放 raw4 → CPU 光栅 → measure_rows 逐行判据 → 写 raw4-cjk.png。
//! 输出字体几何供 VM GPU 路径对照。有 Native 行 exit 2，否则 0。

use comtool_term::{
    CjkOffset, CjkState, FontSet, RasterMetrics, Term, build_frame, measure_rows, rasterize,
    replay_raw4,
};

/// 仓库自带 CJK 字体（跨机确定性）。
const FIXTURE_FONT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf"
);

fn load_fonts() -> Result<FontSet, String> {
    let p = std::path::Path::new(FIXTURE_FONT);
    if p.exists() {
        FontSet::load_files(&[p]).map_err(|e| format!("fixture 字体加载失败: {e}"))
    } else {
        FontSet::load_system().map_err(|e| format!("系统字体加载失败: {e}"))
    }
}

pub fn run() -> i32 {
    let fail = |msg: &str| -> i32 {
        eprintln!("REPLAY-RAW4 FAIL: {msg}");
        2
    };

    let fonts = match load_fonts() {
        Ok(f) => f,
        Err(e) => return fail(&e),
    };
    let m = {
        let fm = fonts.metrics(fonts.primary());
        RasterMetrics {
            char_w: fm.char_width_px,
            char_h: fm.line_height_px,
            size_px: fm.size_px,
            baseline_px: fm.baseline_px,
        }
    };

    let prim = fonts.primary();
    println!(
        "REPLAY fonts: primary={} char_w={:.3} char_h={:.3} baseline={:.3} size={}",
        prim.name, m.char_w, m.char_h, m.baseline_px, m.size_px
    );

    // 回放
    let mut term = Term::new(119, 37, 10000);
    replay_raw4(&mut term, 4096);
    let (tc, tr) = term.size();
    println!("REPLAY grid: {tc}x{tr}");

    let mut off = CjkOffset::new();
    let frame = build_frame(&term, &fonts, &mut off, &m);
    let cells = term.visible_lines();
    let img = rasterize(&frame, &fonts, &m);
    let metrics = measure_rows(&img, &cells, tc, m.char_w, m.char_h, m.baseline_px);

    // 打印逐行指标
    println!("row  state      top_diff bot_diff center_off cjk_top cjk_bot lat_top");
    let mut has_native = false;
    for r in &metrics {
        if r.state == CjkState::NoCjk {
            continue;
        }
        if r.state == CjkState::Native {
            has_native = true;
        }
        println!(
            "{:>3}  {:<10}  {:+6.2}    {:+6.2}   {:+6.2}     {:5.1}   {:5.1}   {:5.1}",
            r.row,
            format!("{:?}", r.state),
            r.top_diff,
            r.bot_diff,
            r.center_off,
            r.cjk_top,
            r.cjk_bot,
            r.lat_top,
        );
    }

    // 写 PNG
    let png_path = "raw4-cjk.png";
    if let Err(e) = image::save_buffer(
        png_path,
        img.as_raw(),
        img.width(),
        img.height(),
        image::ColorType::Rgba8,
    ) {
        return fail(&format!("PNG 写入失败: {e}"));
    }
    println!("REPLAY: {png_path} ({}x{}px)", img.width(), img.height());

    if has_native {
        return fail("存在 Native 行（CJK 未居中）");
    }
    println!("REPLAY PASS: 无 Native 行");
    0
}
