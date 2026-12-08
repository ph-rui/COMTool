//! `--selftest-lcd`：CPU 侧渲染 C# 探针行，与参照图逐格对比。
//!
//! 判据与原型一致：只取 ASCII 单元格，单元内在 ±2 px 搜索最优对齐，
//! 统计全通道 MAE、R−B 色度误差与强彩边符号一致率。

use comtool_term::{FontSet, compose, rasterize_mask};
use image::{Rgba, RgbaImage};

/// 探针文本的 ASCII 单元格与列号，与 C# 参照图一致（CJK 与空格留空）。
const ASCII_CELLS: &[(usize, char)] = &[
    (0, 'C'),
    (1, 'J'),
    (2, 'K'),
    (3, 'A'),
    (4, 'L'),
    (5, 'I'),
    (6, 'G'),
    (7, 'N'),
    (12, 'a'),
    (13, 'b'),
    (14, 'c'),
    (15, 'A'),
    (16, 'B'),
    (17, 'C'),
    (18, 'x'),
    (19, 'y'),
    (20, 'z'),
];

/// C# 参照图的字格步进与配色。
const REF_CHAR_W: f32 = 7.972;
const FG: u32 = 0xececec;
const BG: u32 = 0x1c1c1c;
/// 参照图首行的有效行数。
const COMPARE_ROWS: u32 = 18;
const REF_PNG: &[u8] = include_bytes!("../tests/fixtures/lcd-cjk-ref.png");

#[derive(Clone, Copy, Debug)]
pub struct LcdReport {
    pub mae: f64,
    pub chroma_mae: f64,
    pub fringe_sign: f64,
}

/// 用产品同一套掩码与合成函数渲染探针行，1× 设备像素。
pub fn render_probe(fonts: &FontSet) -> RgbaImage {
    let m = fonts.metrics(fonts.primary());
    let (char_w, size, baseline) = (m.char_width_px, m.size_px, m.baseline_px);
    let width = (21.0 * char_w).ceil().max(1.0) as u32;
    let height = (m.line_height_px.ceil() + 4.0).max(1.0) as u32;
    let bg = [
        ((BG >> 16) & 0xff) as u8,
        ((BG >> 8) & 0xff) as u8,
        (BG & 0xff) as u8,
    ];
    let mut img = RgbaImage::from_pixel(width, height, Rgba([bg[0], bg[1], bg[2], 255]));

    for &(col, ch) in ASCII_CELLS {
        let key = fonts.font_for(ch);
        let font = fonts.font_ref(key);
        let pen_x = col as f32 * char_w;
        let pen_y = baseline;
        let phase = (pen_x - pen_x.floor(), pen_y - pen_y.floor());
        let Some(mask) = rasterize_mask(font, ch, size, phase) else {
            continue;
        };
        let rgba = compose(&mask, FG, BG);
        let ox = pen_x.floor() as i32 + mask.left;
        let oy = pen_y.floor() as i32 + mask.top;
        for y in 0..mask.height as i32 {
            for x in 0..mask.width as i32 {
                let (px, py) = (ox + x, oy + y);
                if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
                    continue;
                }
                let i = (y as usize * mask.width as usize + x as usize) * 4;
                img.put_pixel(
                    px as u32,
                    py as u32,
                    Rgba([rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]),
                );
            }
        }
    }
    img
}

fn rgb(img: &RgbaImage, x: i32, y: i32) -> [f64; 3] {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return [28.0, 28.0, 28.0];
    }
    let p = img.get_pixel(x as u32, y as u32).0;
    [p[0] as f64, p[1] as f64, p[2] as f64]
}

/// 逐 ASCII 单元格取最优整数对齐后统计误差。
pub fn compare(ref_img: &RgbaImage, out: &RgbaImage) -> LcdReport {
    let rows = COMPARE_ROWS
        .min(ref_img.height())
        .min(out.height()) as i32;
    let (mut mae, mut chroma) = (0.0f64, 0.0f64);
    let (mut agree, mut fringe) = (0u64, 0u64);

    for &(col, _) in ASCII_CELLS {
        let x0 = (col as f32 * REF_CHAR_W).round() as i32;
        let x1 = ((col + 1) as f32 * REF_CHAR_W).round() as i32;

        let mut best = (f64::MAX, 0, 0);
        for dy in -2..=2 {
            for dx in -2..=2 {
                let mut sum = 0.0;
                let mut n = 0u64;
                for y in 0..rows {
                    for x in x0..x1 {
                        let a = rgb(ref_img, x, y);
                        let b = rgb(out, x + dx, y + dy);
                        sum += (0..3).map(|c| (a[c] - b[c]).abs()).sum::<f64>();
                        n += 3;
                    }
                }
                let v = sum / n as f64;
                if v < best.0 {
                    best = (v, dx, dy);
                }
            }
        }
        let (cell_mae, dx, dy) = best;
        mae += cell_mae;

        let mut csum = 0.0;
        let mut cn = 0u64;
        for y in 0..rows {
            for x in x0..x1 {
                let a = rgb(ref_img, x, y);
                let b = rgb(out, x + dx, y + dy);
                let (ar, br) = (a[0] - a[2], b[0] - b[2]);
                csum += (ar - br).abs();
                cn += 1;
                if ar.abs() > 40.0 {
                    fringe += 1;
                    if ar * br > 0.0 {
                        agree += 1;
                    }
                }
            }
        }
        chroma += csum / cn.max(1) as f64;
    }

    let n = ASCII_CELLS.len() as f64;
    LcdReport {
        mae: mae / n,
        chroma_mae: chroma / n,
        fringe_sign: if fringe == 0 {
            1.0
        } else {
            agree as f64 / fringe as f64
        },
    }
}

/// CLI 入口：渲染并写盘；Consolas 环境下与参照图对比，MAE 超限返回 2。
pub fn run() -> i32 {
    let fonts = match std::env::var("COMTOOL_RS_LCD_TEST_FONT") {
        Ok(path) => {
            let p = std::path::PathBuf::from(&path);
            match FontSet::load_files(&[p.as_path()]) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("SELFTEST-LCD FAIL: 加载 {path} 失败: {e}");
                    return 2;
                }
            }
        }
        Err(_) => match FontSet::load_system_family_size("Consolas", 14.5) {
            Ok(f) => f,
            Err(_) => match FontSet::load_system_family_size("", 14.5) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("SELFTEST-LCD FAIL: 字体加载失败: {e}");
                    return 2;
                }
            },
        },
    };
    let m = fonts.metrics(fonts.primary());
    println!(
        "LCD font={} size={} char_w={:.3} char_h={:.3} baseline={:.3}",
        fonts.primary().name,
        m.size_px,
        m.char_width_px,
        m.line_height_px,
        m.baseline_px
    );

    let out = render_probe(&fonts);
    let path = std::env::var("COMTOOL_RS_LCD_OUT").unwrap_or_else(|_| "lcd-cjk.png".into());
    if let Err(e) = out.save(&path) {
        eprintln!("SELFTEST-LCD FAIL: 写盘 {path} 失败: {e}");
        return 2;
    }
    println!("LCD image={path}");

    if !(fonts.primary().name.contains("Consolas")
        || std::env::var_os("COMTOOL_RS_LCD_TEST_FONT").is_some())
    {
        println!("LCD 跳过数值门禁：当前主字体不是 Consolas");
        return 0;
    }
    let Ok(ref_img) = image::load_from_memory(REF_PNG) else {
        eprintln!("SELFTEST-LCD FAIL: 参照图解码失败");
        return 2;
    };
    let rep = compare(&ref_img.to_rgba8(), &out);
    println!(
        "LCD MAE={:.2} chroma={:.2} sign={:.3}",
        rep.mae, rep.chroma_mae, rep.fringe_sign
    );
    if rep.mae > 18.0 || rep.fringe_sign < 0.85 {
        eprintln!("SELFTEST-LCD FAIL: 数值超出阈值");
        return 2;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::{compare, render_probe};

    const REF: &[u8] = include_bytes!("../tests/fixtures/lcd-cjk-ref.png");

    fn consolas_fonts() -> Option<comtool_term::FontSet> {
        // 无系统 Consolas 的开发机可用 COMTOOL_RS_LCD_TEST_FONT 指向 consola.ttf。
        if let Ok(path) = std::env::var("COMTOOL_RS_LCD_TEST_FONT") {
            let path = std::path::PathBuf::from(path);
            return comtool_term::FontSet::load_files(&[path.as_path()]).ok();
        }
        let fonts = comtool_term::FontSet::load_system_family_size("Consolas", 14.5).ok()?;
        if !fonts.primary().name.contains("Consolas") {
            return None;
        }
        Some(fonts)
    }

    #[test]
    fn probe_line_matches_csharp_reference() {
        let Some(fonts) = consolas_fonts() else {
            eprintln!("SKIP: 无 Consolas");
            return;
        };
        let out = render_probe(&fonts);
        let r = image::load_from_memory(REF).unwrap().to_rgba8();
        let rep = compare(&r, &out);
        eprintln!(
            "LCD MAE={:.2} chroma={:.2} sign={:.3}",
            rep.mae, rep.chroma_mae, rep.fringe_sign
        );
        assert!(rep.mae <= 18.0, "MAE {:.2} 应 <= 18", rep.mae);
        assert!(
            rep.fringe_sign >= 0.85,
            "彩边符号一致率 {:.3} 应 >= 0.85",
            rep.fringe_sign
        );
    }

    #[test]
    fn identical_images_have_zero_error() {
        let Some(fonts) = consolas_fonts() else {
            eprintln!("SKIP: 无 Consolas");
            return;
        };
        let out = render_probe(&fonts);
        let rep = compare(&out, &out);
        assert_eq!(rep.mae, 0.0);
        assert_eq!(rep.chroma_mae, 0.0);
    }
}
