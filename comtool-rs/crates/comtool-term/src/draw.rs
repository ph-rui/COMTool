//! 帧绘制模型与 CPU 光栅化。
//!
//! `build_frame` 把 Term 可见区转成逐字格的绘制指令（宽字符 ink 居中 dy 由
//! `CjkOffset` 提供）；`rasterize` 用 ab_glyph 对每个字格软件光栅，与 UI
//! （egui）共用同一模型，作为像素级自检（T9）的基准。
//!
//! 与 C# 版差异说明：
//! - 签名多出 `fonts` 参数（光栅化需要字形数据）。
//! - `RasterMetrics` 增加 `size_px`（CJK dy 公式需要字号；C# 的 dy 在行重建时
//!   直接取 FontSize，此处随指标一起传入）。

use ab_glyph::{Font, Point};

use crate::cjk::{self, CjkOffset};
use crate::fontmap::FontSet;
use crate::term::Term;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphDraw {
    pub ch: char,
    pub col: u16,
    pub row: u16,
    pub font: u64, // FontKey.id
    /// 行内垂直偏移（px，y 向下为正；仅 CJK 宽字符非零）
    pub dy: f32,
    pub fg: u32,
    pub bg: u32,
    /// SGR 4：URL 等下划线标记（C# 关键字着色输出）。
    pub underline: bool,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub struct FrameDraw {
    pub cols: u16,
    pub rows: u16,
    pub glyphs: Vec<GlyphDraw>,
    /// 背景矩形 (x, y, w, h, color)，同一行同色连续格合并，h 单位为行
    pub fills: Vec<(u16, u16, u16, u16, u32)>,
    /// (col, row)，不可见时 None
    pub cursor: Option<(u16, u16)>,
    /// 左上格背景色，作为整帧底色
    pub default_bg: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RasterMetrics {
    pub char_w: f32,
    pub char_h: f32,
    pub size_px: f32,
    pub baseline_px: f32,
}

fn color_rgba(c: u32) -> [u8; 4] {
    [
        ((c >> 16) & 0xff) as u8,
        ((c >> 8) & 0xff) as u8,
        (c & 0xff) as u8,
        255,
    ]
}

/// 遍历可见区生成绘制指令。
///
/// - 宽字符（width==2）占两格，占位格（width==0）跳过不产生字形；
/// - 宽字符 dy 取自 CjkOffset（探针失败为 0，不缓存）；
/// - 背景：同一行同色连续格合并为一个 fill 矩形。
pub fn build_frame(
    term: &Term,
    fonts: &FontSet,
    off: &mut CjkOffset,
    m: &RasterMetrics,
) -> FrameDraw {
    let lines = term.visible_lines();
    let default_bg = term.default_bg();
    let mut glyphs = Vec::new();
    let mut fills = Vec::new();

    for (r, row) in lines.iter().enumerate() {
        let row16 = r as u16;
        let mut c = 0usize;
        while c < row.len() {
            // bg 合并：同色连续格（含宽字符占位格）推一个 fill
            let mut end = c + 1;
            while end < row.len() && row[end].bg == row[c].bg {
                end += 1;
            }
            if row[c].bg != default_bg {
                fills.push((c as u16, row16, (end - c) as u16, 1, row[c].bg));
            }
            // 逐格产生字形（空格无 ink，跳过；宽字符占位格跳过）
            let mut k = c;
            while k < end {
                let kcell = &row[k];
                if kcell.ch != ' ' {
                    let key = fonts.font_for(kcell.ch);
                    let dy = if kcell.width == 2 {
                        let ice = cjk::ink_center_em(fonts.face(key), kcell.ch);
                        off.dy(key, kcell.ch, ice, m.size_px, m.char_h, m.baseline_px)
                    } else {
                        0.0
                    };
                    glyphs.push(GlyphDraw {
                        ch: kcell.ch,
                        col: k as u16,
                        row: row16,
                        font: key.id,
                        dy,
                        fg: kcell.fg,
                        bg: kcell.bg,
                        underline: kcell.underline,
                    });
                    if kcell.width == 2 && k + 1 < end && row[k + 1].width == 0 {
                        k += 1;
                    }
                }
                k += 1;
            }
            c = end;
        }
    }

    let cur = term.cursor();
    let cursor = if cur.visible {
        Some((cur.col, cur.row))
    } else {
        None
    };
    FrameDraw {
        cols: term.size().0,
        rows: term.size().1,
        glyphs,
        fills,
        cursor,
        default_bg,
    }
}

/// CPU 光栅化：bg 填色 + 逐字形 ab_glyph 轮廓光栅按 fg 色 alpha 合成。
///
/// 光标绘为 1px 描边框（主题光标色 0xb4b4c0），避免块状光标污染像素自检的 ink 测量。
pub fn rasterize(frame: &FrameDraw, fonts: &FontSet, m: &RasterMetrics) -> image::RgbaImage {
    let w = ((frame.cols as f32) * m.char_w).round().max(1.0) as u32;
    let h = ((frame.rows as f32) * m.char_h).round().max(1.0) as u32;
    let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba(color_rgba(frame.default_bg)));

    for &(x, y, rw, rh, color) in &frame.fills {
        let px0 = (x as f32 * m.char_w).round() as i64;
        let py0 = (y as f32 * m.char_h).round() as i64;
        let px1 = (((x + rw) as f32) * m.char_w).round() as i64;
        let py1 = (((y + rh) as f32) * m.char_h).round() as i64;
        let rgba = color_rgba(color);
        for py in py0.max(0)..py1.min(h as i64) {
            for px in px0.max(0)..px1.min(w as i64) {
                img.put_pixel(px as u32, py as u32, image::Rgba(rgba));
            }
        }
    }

    for g in &frame.glyphs {
        let key = match fonts.key_by_id(g.font) {
            Some(k) => k,
            None => continue,
        };
        let font = fonts.font_ref(key);
        // PxScale = 文本高度(px)；使 1em == size_px：PxScale = size * height/upm
        let upm = font.units_per_em().unwrap_or(1000.0);
        let px_scale = m.size_px * font.height_unscaled() / upm;
        let pos = Point {
            x: g.col as f32 * m.char_w,
            y: g.row as f32 * m.char_h + m.baseline_px + g.dy,
        };
        let glyph_id = font.glyph_id(g.ch);
        if glyph_id.0 == 0 {
            continue;
        }
        let glyph = glyph_id.with_scale_and_position(px_scale, pos);
        let Some(outlined) = font.outline_glyph(glyph) else {
            continue;
        };
        let bounds = outlined.px_bounds();
        let fg = color_rgba(g.fg);
        outlined.draw(|ox, oy, cov| {
            let a = cov.clamp(0.0, 1.0);
            if a <= 0.0 {
                return;
            }
            let px = (bounds.min.x + ox as f32).round() as i64;
            let py = (bounds.min.y + oy as f32).round() as i64;
            if px < 0 || py < 0 || px >= w as i64 || py >= h as i64 {
                return;
            }
            let p = img.get_pixel_mut(px as u32, py as u32);
            for i in 0..3 {
                p.0[i] = (fg[i] as f32 * a + p.0[i] as f32 * (1.0 - a)) as u8;
            }
        });
    }

    if let Some((cx, cy)) = frame.cursor {
        // 光标：1px 描边矩形（主题光标色 0xb4b4c0），避免块状光标污染像素自检的 ink 测量
        let x0 = (cx as f32 * m.char_w).round().clamp(0.0, w as f32 - 1.0) as i64;
        let y0 = (cy as f32 * m.char_h).round().clamp(0.0, h as f32 - 1.0) as i64;
        let x1 = (((cx as u32 + 1) as f32) * m.char_w)
            .round()
            .clamp(0.0, w as f32) as i64
            - 1;
        let y1 = (((cy as u32 + 1) as f32) * m.char_h)
            .round()
            .clamp(0.0, h as f32) as i64
            - 1;
        let c = image::Rgba([180, 180, 192, 255]);
        for py in [y0, y1] {
            for px in x0..=x1 {
                img.put_pixel(px as u32, py as u32, c);
            }
        }
        for px in [x0, x1] {
            for py in y0..=y1 {
                img.put_pixel(px as u32, py as u32, c);
            }
        }
    }

    img
}
