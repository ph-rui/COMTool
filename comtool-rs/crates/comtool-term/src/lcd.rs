//! 3×1 子像素掩码：3× 超采样、横向 1-2-1 滤波、逐通道合成。
//!
//! 掩码坐标以笔位置（phase 所在设备像素原点）为基准；`left`/`top` 是位图
//! 左上角相对该原点的整数像素偏移。覆盖率按 R/G/B 三通道分别存 `u8`。

use ab_glyph::{Font, FontRef, point};

/// 单个字形的 3×1 覆盖率掩码。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LcdMask {
    /// 相对笔位置的整数像素偏移（可为负）。
    pub left: i32,
    pub top: i32,
    pub width: u16,
    pub height: u16,
    /// 每像素 3 字节：R/G/B 覆盖率 0..=255。
    pub cov: Vec<u8>,
}

/// `PxScale` 口径与 `draw::rasterize` 一致：1em 高 = `size_px`。
fn px_scale(font: &FontRef<'_>, size_px: f32) -> f32 {
    let upm = font.units_per_em().unwrap_or(1000.0);
    size_px * font.height_unscaled() / upm
}

/// 在 3× 尺度上光栅，3×3 分块降采样，R/G/B 取左/中/右列。
///
/// `phase` 为字形笔位置相对整数设备像素的小数部分，取值 `[0,1)`。
/// 无轮廓（空格、缺字、位图字体）返回 `None`。
pub fn rasterize_mask(
    font: &FontRef<'_>,
    ch: char,
    size_px: f32,
    phase: (f32, f32),
) -> Option<LcdMask> {
    if !(size_px.is_finite() && size_px > 0.0) {
        return None;
    }
    let glyph_id = font.glyph_id(ch);
    if glyph_id.0 == 0 {
        return None;
    }

    let scale = px_scale(font, size_px) * 3.0;
    let position = point(
        phase.0.clamp(0.0, 1.0) * 3.0,
        phase.1.clamp(0.0, 1.0) * 3.0,
    );
    let outlined = font.outline_glyph(glyph_id.with_scale_and_position(scale, position))?;
    let b = outlined.px_bounds();
    let (min_x, min_y) = (b.min.x as i32, b.min.y as i32);
    let (max_x, max_y) = (b.max.x as i32, b.max.y as i32);
    if max_x <= min_x || max_y <= min_y {
        return None;
    }

    // 输出像素网格：笔位置在 (0,0)，输出像素 x 覆盖 3× 列 [3x, 3x+3)。
    // 1-2-1 滤波会把墨迹向左右各扩散一列，这一列可能落在相邻设备像素里
    // （左缘蓝边、右缘红边正来自这里），因此网格左右各多带一个设备像素。
    let left = (min_x - 1).div_euclid(3);
    let right = max_x.div_euclid(3);
    let top = min_y.div_euclid(3);
    let width = right - left + 1;
    let height = (max_y - 1).div_euclid(3) - top + 1;

    // 高分辨率缓冲与输出网格一一对应，纵向从输出网格原点开始。
    let hi_left = left * 3;
    let hi_top = top * 3;
    let hi_w = width as usize * 3;
    let hi_h = height as usize * 3;
    let mut hi = vec![0.0f32; hi_w * hi_h];

    outlined.draw(|ox, oy, cov| {
        let x = min_x - hi_left + ox as i32;
        let y = min_y - hi_top + oy as i32;
        if x < 0 || y < 0 || x >= hi_w as i32 || y >= hi_h as i32 {
            return;
        }
        let cell = &mut hi[y as usize * hi_w + x as usize];
        *cell = cell.max(cov.clamp(0.0, 1.0));
    });

    // 横向 [1,2,1]/4；纵向保持原采样。缓冲两侧各多留出的列不含墨迹，
    // 边缘钳制等价于补零。
    let mut row = vec![0.0f32; hi_w];
    for y in 0..hi_h {
        let base = y * hi_w;
        row.copy_from_slice(&hi[base..base + hi_w]);
        for x in 0..hi_w {
            let l = row[x.saturating_sub(1)];
            let r = row[(x + 1).min(hi_w - 1)];
            hi[base + x] = (l + 2.0 * row[x] + r) * 0.25;
        }
    }

    let mut cov = vec![0u8; width as usize * height as usize * 3];
    for y in 0..height as usize {
        for x in 0..width as usize {
            for c in 0..3usize {
                let mut sum = 0.0;
                for dy in 0..3 {
                    sum += hi[(y * 3 + dy) * hi_w + x * 3 + c];
                }
                let c0 = (sum / 3.0).clamp(0.0, 1.0);
                let t = (2.0 * c0 - c0 * c0).clamp(0.0, 1.0);
                cov[(y * width as usize + x) * 3 + c] = (t * 255.0).round() as u8;
            }
        }
    }

    Some(LcdMask {
        left,
        top,
        width: width as u16,
        height: height as u16,
        cov,
    })
}

/// 逐通道合成不透明 RGBA8：`out = bg + (fg - bg) * cov`。
pub fn compose(mask: &LcdMask, fg: u32, bg: u32) -> Vec<u8> {
    let fg = [(fg >> 16) as u8, (fg >> 8) as u8, fg as u8];
    let bg = [(bg >> 16) as u8, (bg >> 8) as u8, bg as u8];
    let mix = |f: u8, b: u8, a: f32| {
        (b as f32 + (f as f32 - b as f32) * a)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    let mut out = vec![0u8; mask.cov.len() / 3 * 4];
    for (px, dst) in mask.cov.as_chunks::<3>().0.iter().zip(out.chunks_mut(4)) {
        dst[0] = mix(fg[0], bg[0], px[0] as f32 / 255.0);
        dst[1] = mix(fg[1], bg[1], px[1] as f32 / 255.0);
        dst[2] = mix(fg[2], bg[2], px[2] as f32 / 255.0);
        dst[3] = 255;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{LcdMask, compose, rasterize_mask};
    use ab_glyph::Font;

    const FIXTURE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf"
    );

    fn fixture_bytes() -> Option<Vec<u8>> {
        std::fs::read(FIXTURE).ok()
    }

    #[test]
    fn lcd_mask_has_blue_left_edge_and_red_right_edge() {
        let Some(data) = fixture_bytes() else {
            eprintln!("SKIP: fixture font");
            return;
        };
        let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
        let m = rasterize_mask(&font, 'l', 14.5, (0.0, 0.0)).expect("'l' 应有轮廓");
        assert_eq!(m.cov.len(), m.width as usize * m.height as usize * 3);
        let g = |x: u16, y: u16| m.cov[(y as usize * m.width as usize + x as usize) * 3 + 1];
        let cols: Vec<u16> = (0..m.width)
            .filter(|&x| (0..m.height).any(|y| g(x, y) > 64))
            .collect();
        let (first, last) = (*cols.first().unwrap(), *cols.last().unwrap());
        let edge = |x: u16| {
            let (mut r, mut b, mut n) = (0u32, 0u32, 0u32);
            for y in 0..m.height {
                if g(x, y) > 64 {
                    let i = (y as usize * m.width as usize + x as usize) * 3;
                    r += m.cov[i] as u32;
                    b += m.cov[i + 2] as u32;
                    n += 1;
                }
            }
            (r / n, b / n)
        };
        let (r0, b0) = edge(first);
        assert!(b0 > r0 + 10, "左缘应偏蓝: R={r0} B={b0}");
        let (r1, b1) = edge(last);
        assert!(r1 > b1 + 10, "右缘应偏红: R={r1} B={b1}");
    }

    #[test]
    fn phase_moves_ink_by_about_half_a_pixel() {
        let Some(data) = fixture_bytes() else {
            eprintln!("SKIP: fixture font");
            return;
        };
        let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
        let centroid = |phase: f32| {
            let m = rasterize_mask(&font, 'l', 14.5, (phase, 0.0)).unwrap();
            let (mut sum, mut w) = (0.0f32, 0.0f32);
            for y in 0..m.height {
                for x in 0..m.width {
                    let c = m.cov[(y as usize * m.width as usize + x as usize) * 3 + 1] as f32;
                    sum += (m.left as f32 + x as f32 + 0.5) * c;
                    w += c;
                }
            }
            sum / w
        };
        let d = centroid(0.5) - centroid(0.0);
        assert!(d > 0.25 && d < 0.75, "0.5px 相位应右移约半像素，实际 {d}");
    }

    #[test]
    fn mask_keeps_the_raw_ink_mass() {
        // 1-2-1 滤波和 3×3 降采样保持总覆盖率。若输出网格漏掉滤波溢出的
        // 左右列（左缘蓝边、右缘红边所在的像素），墨量会明显偏小。
        let Some(data) = fixture_bytes() else {
            eprintln!("SKIP: fixture font");
            return;
        };
        let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
        for (ch, phase) in [('K', (0.944, 0.0)), ('l', (0.0, 0.0)), ('m', (0.5, 0.25))] {
            let m = rasterize_mask(&font, ch, 14.5, phase).unwrap();
            // 反解 transfer t = 2c - c²，得到原始覆盖率 c。
            let mut mask_mass = 0.0f64;
            for px in m.cov.as_chunks::<3>().0 {
                for &v in px {
                    let t = v as f64 / 255.0;
                    mask_mass += (1.0 - (1.0 - t).max(0.0).sqrt()) / 3.0;
                }
            }
            // 原始 3× 采样总量 / 9 等于上面的掩码总量。
            let scale = font.height_unscaled() / font.units_per_em().unwrap_or(1000.0) * 14.5 * 3.0;
            let position = ab_glyph::point(phase.0 * 3.0, phase.1 * 3.0);
            let outlined = font
                .outline_glyph(font.glyph_id(ch).with_scale_and_position(scale, position))
                .unwrap();
            let mut raw = 0.0f64;
            outlined.draw(|_, _, cov| raw += cov.clamp(0.0, 1.0) as f64);
            let expect = raw / 9.0;
            assert!(
                (mask_mass - expect).abs() <= expect * 0.02,
                "{ch} 墨量 {mask_mass:.4} 应接近 {expect:.4}"
            );
        }
    }

    #[test]
    fn compose_maps_coverage_endpoints() {
        let mask = LcdMask {
            left: 0,
            top: 0,
            width: 2,
            height: 1,
            cov: vec![0, 0, 0, 255, 255, 255],
        };
        let out = compose(&mask, 0xececec, 0x1c1c1c);
        assert_eq!(&out[0..4], &[28, 28, 28, 255]);
        assert_eq!(&out[4..8], &[236, 236, 236, 255]);
    }

    #[test]
    fn compose_midpoint_stays_between_exact_endpoints() {
        let mask = LcdMask {
            left: 0,
            top: 0,
            width: 1,
            height: 1,
            cov: vec![128, 128, 128],
        };
        let out = compose(&mask, 0xececec, 0x1c1c1c);
        for (c, got) in out[..3].iter().enumerate() {
            assert!(*got > 28 && *got < 236, "通道 {c} = {got}");
            assert!(
                (*got as i32 - 132).abs() <= 3,
                "128 覆盖率应接近中点，得 {got}"
            );
        }
        assert_eq!(out[3], 255);
    }

    #[test]
    fn space_and_unknown_glyph_return_none() {
        let Some(data) = fixture_bytes() else {
            eprintln!("SKIP: fixture font");
            return;
        };
        let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
        assert!(rasterize_mask(&font, ' ', 14.5, (0.0, 0.0)).is_none());
        assert!(rasterize_mask(&font, '\u{10ffff}', 14.5, (0.0, 0.0)).is_none());
    }
}
