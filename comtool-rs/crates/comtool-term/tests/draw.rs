//! FrameDraw 构建与 CPU 光栅化测试（T4）。

use comtool_term::Term;
use comtool_term::cjk::CjkOffset;
use comtool_term::draw::{RasterMetrics, build_frame, rasterize};
use comtool_term::fontmap::FontSet;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf"
);

fn fixture_fonts() -> Option<FontSet> {
    let path = std::path::Path::new(FIXTURE);
    if !path.exists() {
        return None;
    }
    FontSet::load_files(&[path]).ok()
}

fn test_metrics() -> RasterMetrics {
    RasterMetrics {
        char_w: 8.0,
        char_h: 17.0,
        size_px: 14.5,
        baseline_px: 12.0,
    }
}

#[test]
fn build_frame_wide_char_spacer_skipped() {
    let Some(fonts) = fixture_fonts() else {
        eprintln!("SKIP: fixture font not found at {FIXTURE}");
        return;
    };
    let mut term = Term::new(10, 3, 100);
    term.write(b"ab\xe4\xb8\xadcd\r\n"); // "ab中cd"
    let m = test_metrics();
    let mut off = CjkOffset::new();
    let frame = build_frame(&term, &fonts, &mut off, &m);
    assert_eq!(
        frame.glyphs.len(),
        5,
        "a b 中 c d 共 5 个字形，占位格不产生字形"
    );
    let mid = frame
        .glyphs
        .iter()
        .find(|g| g.ch == '中')
        .expect("中 glyph");
    assert_eq!(mid.col, 2);
    assert_eq!(mid.row, 0);
    assert_ne!(mid.dy, 0.0, "CJK 宽字符 dy 应非零（Noto 下符号可正可负）");
    let cg = frame.glyphs.iter().find(|g| g.ch == 'c').expect("c glyph");
    assert_eq!(cg.col, 4, "宽字符占 2 格，c 应在第 4 列");
    assert!(cg.dy == 0.0);
    assert!(frame.fills.is_empty(), "全默认背景不应有 fill");
    assert_eq!(frame.cursor, Some((0, 1)), "\r\n 后光标在下一行行首");
}

#[test]
fn build_frame_bg_run_merged() {
    let Some(fonts) = fixture_fonts() else {
        eprintln!("SKIP: fixture font not found at {FIXTURE}");
        return;
    };
    let mut term = Term::new(10, 3, 100);
    term.write(b"\x1b[41mxy\x1b[0mz");
    let m = test_metrics();
    let mut off = CjkOffset::new();
    let frame = build_frame(&term, &fonts, &mut off, &m);
    let red = frame.fills.iter().find(|(_, _, _, _, c)| *c == 0xff6060);
    assert!(
        red.is_some(),
        "应有 MobaXterm 红(0xff6060, SGR 41) bg fill，实际 {:?})",
        frame.fills
    );
    let &(x, y, w, h, _) = red.unwrap();
    assert_eq!((x, y, w, h), (0u16, 0, 2, 1), "同行同色应合并为一个矩形");
    let xg = frame.glyphs.iter().find(|g| g.ch == 'x').unwrap();
    assert_eq!(xg.bg, 0xff6060, "SGR 41 = ANSI 红 0xff6060");
    let zg = frame.glyphs.iter().find(|g| g.ch == 'z').unwrap();
    assert_eq!(zg.bg, 0x1c1c1c, "默认背景 = 主题 #1c1c1c");
}

#[test]
fn build_frame_wide_wrap_to_next_row() {
    let Some(fonts) = fixture_fonts() else {
        eprintln!("SKIP: fixture font not found at {FIXTURE}");
        return;
    };
    let mut term = Term::new(10, 3, 10);
    term.write(b"123456789\xe4\xb8\xad"); // 第 10 列放不下「中」→ 换行
    let m = test_metrics();
    let mut off = CjkOffset::new();
    let frame = build_frame(&term, &fonts, &mut off, &m);
    let mid = frame.glyphs.iter().find(|g| g.ch == '中').unwrap();
    assert_eq!(
        (mid.col, mid.row),
        (0, 1),
        "宽字符应整体换行到下一行第 0 列"
    );
}

#[test]
fn rasterize_produces_ink_and_cursor_outline() {
    let Some(fonts) = fixture_fonts() else {
        eprintln!("SKIP: fixture font not found at {FIXTURE}");
        return;
    };
    let mut term = Term::new(4, 2, 100);
    term.write(b"AB");
    let m = test_metrics();
    let mut off = CjkOffset::new();
    let frame = build_frame(&term, &fonts, &mut off, &m);
    let img = rasterize(&frame, &fonts, &m);
    assert_eq!(img.dimensions(), (32u32, 34u32), "4 列 × 8px，2 行 × 17px");
    let mut ink = 0u32;
    for p in img.pixels() {
        let l = p[0] as u32 + p[1] as u32 + p[2] as u32;
        if l > 100 {
            ink += 1;
        }
    }
    assert!(ink > 20, "A/B 字形应有可见 ink，实际 {ink}px");
    // 光标在第 2 列第 0 行：顶边（y=0 的该格上沿）应被主题光标色描边覆盖
    let cx0 = (2.0 * m.char_w) as u32;
    let top = img.get_pixel(cx0 + 1, 0);
    assert_eq!(top[0], 180, "光标格顶边应为 #b4b4c0 的 R 通道");
}

#[test]
fn rasterize_cjk_dy_applied() {
    let Some(fonts) = fixture_fonts() else {
        eprintln!("SKIP: fixture font not found at {FIXTURE}");
        return;
    };
    // 两帧：一帧强制 dy=0，一帧用算法 dy；ink 质心 y 应随 dy 平移
    let mut term = Term::new(2, 1, 10);
    term.write(b"\xe4\xbd\xa0"); // 「你」
    let m = test_metrics();
    let mut off = CjkOffset::new();
    let frame = build_frame(&term, &fonts, &mut off, &m);
    let dy = frame.glyphs[0].dy;
    assert_ne!(dy, 0.0);

    let img_dy = rasterize(&frame, &fonts, &m); // dy 已应用
    let mut frame0 = frame.clone();
    for g in &mut frame0.glyphs {
        g.dy = 0.0;
    }
    let img0 = rasterize(&frame0, &fonts, &m); // 对照：dy=0

    let centroid_y = |img: &image::RgbaImage| -> f64 {
        let mut sy = 0f64;
        let mut n = 0f64;
        for (_, y, p) in img.enumerate_pixels() {
            let l = (p[0] as u32 + p[1] as u32 + p[2] as u32) as f64;
            if l > 150.0 {
                sy += y as f64;
                n += 1.0;
            }
        }
        sy / n
    };
    let diff = centroid_y(&img_dy) - centroid_y(&img0);
    println!("rasterize 你: dy={dy:.3}, 质心 y 差={diff:.3}");
    assert!(
        (diff - dy as f64).abs() < 1.0,
        "dy 应使 ink 质心平移约 dy px：diff={diff}, dy={dy}"
    );
}
