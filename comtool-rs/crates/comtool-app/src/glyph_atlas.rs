//! 终端子像素位图的缓存与图集。
//!
//! 掩码只取决于字体、字形、物理字号与相位，按 [`GlyphKey`] 缓存；位图另外
//! 取决于前景/背景色。位图写进一张 2048×2048 的 RGBA 图集，终端视口用
//! 纹理四边形绘制。

use std::collections::HashMap;
use std::sync::Arc;

use comtool_term::{LcdMask, compose, rasterize_mask};
use egui::{
    Color32, ColorImage, Context, Rect, TextureHandle, TextureId, TextureOptions, pos2,
};

/// 图集边长（设备像素）。
pub const ATLAS_SIZE: usize = 2048;
/// 单帧新增位图上限；超出部分本帧回退，下一帧继续。
pub const FRAME_BUDGET: usize = 1024;
/// 掩码缓存条目上限；超过后整体清空，位图不受影响。
const MAX_MASKS: usize = 4096;

/// 位图与掩码的缓存键。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct GlyphKey {
    pub font_id: u64,
    pub ch: char,
    /// 物理字号，1/64 px 量化。
    pub px_q: u16,
    /// 亚像素相位，每轴 4 档。
    pub phase: [u8; 2],
}

impl GlyphKey {
    pub fn new(font_id: u64, ch: char, size_px: f32, phase: (f32, f32)) -> Self {
        let bucket = |v: f32| (v.clamp(0.0, 0.999_9) * 4.0).floor() as u8;
        Self {
            font_id,
            ch,
            px_q: (size_px.clamp(0.0, 1023.0) * 64.0).round() as u16,
            phase: [bucket(phase.0), bucket(phase.1)],
        }
    }

    fn size_px(self) -> f32 {
        self.px_q as f32 / 64.0
    }

    /// 相位取桶中心，保证同一键的光栅结果确定。
    fn phase_f(self) -> (f32, f32) {
        let center = |p: u8| (p as f32 + 0.5) / 4.0;
        (center(self.phase[0]), center(self.phase[1]))
    }
}

/// 图集中的一条位图记录。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtlasEntry {
    pub uv: Rect,
    /// 位图尺寸（设备像素）。
    pub size_px: [u16; 2],
    /// 位图左上角相对笔位置的整数像素偏移，可为负。
    pub offset_px: [i32; 2],
}

/// 位图图集与两级缓存。
pub struct GlyphAtlas {
    ctx: Context,
    texture: TextureHandle,
    bitmaps: HashMap<(GlyphKey, u32, u32), AtlasEntry>,
    masks: HashMap<GlyphKey, Option<Arc<LcdMask>>>,
    /// shelf 分配游标。
    next_x: usize,
    next_y: usize,
    row_h: usize,
    /// 已分配面积，用于 80% 阈值。
    used: usize,
    ppp: Option<f32>,
    frame_budget: usize,
    budget_left: usize,
    /// 分配失败，下一帧开头清空图集。
    need_clear: bool,
    needs_repaint: bool,
}

impl GlyphAtlas {
    pub fn new(ctx: &Context) -> Self {
        let texture = Self::build_texture(ctx);
        Self {
            ctx: ctx.clone(),
            texture,
            bitmaps: HashMap::new(),
            masks: HashMap::new(),
            next_x: 0,
            next_y: 0,
            row_h: 0,
            used: 0,
            ppp: None,
            frame_budget: FRAME_BUDGET,
            budget_left: FRAME_BUDGET,
            need_clear: false,
            needs_repaint: false,
        }
    }

    fn build_texture(ctx: &Context) -> TextureHandle {
        let pixels = vec![Color32::TRANSPARENT; ATLAS_SIZE * ATLAS_SIZE];
        ctx.load_texture(
            "comtool-term-lcd-atlas",
            ColorImage::new([ATLAS_SIZE, ATLAS_SIZE], pixels),
            TextureOptions::NEAREST,
        )
    }

    /// 每帧绘制前调用：重置单帧预算；`ppp` 变化时整体失效；
    /// 上一帧分配失败或占用超过 80% 时清空位图（保留掩码）。
    pub fn begin_frame(&mut self, ppp: f32) {
        self.budget_left = self.frame_budget;
        self.needs_repaint = false;
        match self.ppp {
            Some(old) if old != ppp => {
                self.reset();
                self.ppp = Some(ppp);
            }
            Some(_) => {
                if self.need_clear || self.used * 5 >= ATLAS_SIZE * ATLAS_SIZE * 4 {
                    self.clear_pixels();
                }
            }
            // 首帧只记录 ppp，不重建纹理。
            None => self.ppp = Some(ppp),
        }
    }

    /// 取位图条目；首次生成时写入图集。
    ///
    /// 返回 `None` 表示本帧无法生成（预算用尽、图集满、字形无轮廓），
    /// 调用方应回退到灰度路径。
    pub fn entry(
        &mut self,
        key: GlyphKey,
        font: &ab_glyph::FontRef<'_>,
        fg: u32,
        bg: u32,
    ) -> Option<AtlasEntry> {
        let bitmap_key = (key, fg, bg);
        if let Some(entry) = self.bitmaps.get(&bitmap_key) {
            return Some(*entry);
        }

        let mask = match self.masks.get(&key) {
            Some(mask) => mask.clone(),
            None => {
                if self.masks.len() >= MAX_MASKS {
                    self.masks.clear();
                }
                let mask =
                    rasterize_mask(font, key.ch, key.size_px(), key.phase_f()).map(Arc::new);
                self.masks.insert(key, mask.clone());
                mask
            }
        };
        let mask = mask?;

        if self.budget_left == 0 || self.need_clear {
            self.needs_repaint = true;
            return None;
        }
        self.budget_left -= 1;

        let (w, h) = (mask.width as usize, mask.height as usize);
        if w == 0 || h == 0 {
            return None;
        }
        let Some(pos) = self.alloc(w, h) else {
            self.needs_repaint = true;
            return None;
        };

        let rgba = compose(&mask, fg, bg);
        let image = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        self.texture
            .set_partial(pos, image, TextureOptions::NEAREST);

        let s = ATLAS_SIZE as f32;
        let entry = AtlasEntry {
            uv: Rect::from_min_max(
                pos2(pos[0] as f32 / s, pos[1] as f32 / s),
                pos2((pos[0] + w) as f32 / s, (pos[1] + h) as f32 / s),
            ),
            size_px: [w as u16, h as u16],
            offset_px: [mask.left, mask.top],
        };
        self.bitmaps.insert(bitmap_key, entry);
        Some(entry)
    }

    /// shelf 分配：行内右移；放不下换行；整页放不下标记下一帧清空。
    fn alloc(&mut self, w: usize, h: usize) -> Option<[usize; 2]> {
        if w > ATLAS_SIZE || h > ATLAS_SIZE {
            self.need_clear = true;
            return None;
        }
        if self.next_x + w > ATLAS_SIZE {
            self.next_x = 0;
            self.next_y += self.row_h + 1;
            self.row_h = 0;
        }
        if self.next_y + h > ATLAS_SIZE {
            self.need_clear = true;
            return None;
        }
        let pos = [self.next_x, self.next_y];
        self.next_x += w + 1;
        self.row_h = self.row_h.max(h);
        self.used += w * h;
        Some(pos)
    }

    pub fn texture_id(&self) -> TextureId {
        self.texture.id()
    }

    /// 本帧有字形因预算或分配失败未能生成，需要下一帧重绘补齐。
    pub fn needs_repaint(&self) -> bool {
        self.needs_repaint
    }

    /// 主字体、字号或 `ppp` 变化时清空全部缓存并重建纹理。
    pub fn reset(&mut self) {
        self.masks.clear();
        self.clear_pixels();
        self.ppp = None;
        self.budget_left = self.frame_budget;
        self.needs_repaint = false;
    }

    /// 清空位图与图集，保留掩码缓存。
    fn clear_pixels(&mut self) {
        self.bitmaps.clear();
        self.texture = Self::build_texture(&self.ctx);
        self.next_x = 0;
        self.next_y = 0;
        self.row_h = 0;
        self.used = 0;
        self.need_clear = false;
    }
}

#[cfg(test)]
impl GlyphAtlas {
    pub fn bitmap_count(&self) -> usize {
        self.bitmaps.len()
    }

    pub fn mask_count(&self) -> usize {
        self.masks.len()
    }

    pub fn set_frame_budget(&mut self, n: usize) {
        self.frame_budget = n;
        self.budget_left = n;
    }

    pub fn force_used(&mut self, n: usize) {
        self.used = n;
    }
}

#[cfg(test)]
mod tests {
    use super::{ATLAS_SIZE, GlyphAtlas, GlyphKey};

    fn test_context() -> egui::Context {
        egui::Context::default()
    }

    fn fixture_font() -> Option<Vec<u8>> {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf"
        ))
        .ok()
    }

    const FG: u32 = 0xececec;
    const BG: u32 = 0x1c1c1c;

    #[test]
    fn key_quantizes_phase_and_size() {
        let key = GlyphKey::new(7, 'A', 14.5, (0.0, 0.24));
        assert_eq!(key.font_id, 7);
        assert_eq!(key.px_q, (14.5 * 64.0) as u16);
        assert_eq!(key.phase, [0, 0]);
        assert_eq!(GlyphKey::new(7, 'A', 14.5, (0.26, 0.99)).phase, [1, 3]);
        assert_eq!(GlyphKey::new(7, 'A', 14.5, (1.5, 0.0)).phase, [3, 0]);
        assert_eq!(key.size_px(), 14.5);
    }

    #[test]
    fn second_lookup_reuses_the_bitmap() {
        let Some(data) = fixture_font() else {
            eprintln!("SKIP: fixture font");
            return;
        };
        let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
        let ctx = test_context();
        let mut atlas = GlyphAtlas::new(&ctx);
        let key = GlyphKey::new(1, 'A', 14.5, (0.0, 0.0));
        let a = atlas.entry(key, &font, FG, BG).expect("应有位图");
        let b = atlas.entry(key, &font, FG, BG).expect("应命中缓存");
        assert_eq!(a.uv, b.uv);
        assert_eq!(atlas.bitmap_count(), 1);
    }

    #[test]
    fn frame_budget_returns_none_then_recovers() {
        let Some(data) = fixture_font() else {
            eprintln!("SKIP: fixture font");
            return;
        };
        let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
        let ctx = test_context();
        let mut atlas = GlyphAtlas::new(&ctx);
        atlas.set_frame_budget(1);
        let a = GlyphKey::new(1, 'A', 14.5, (0.0, 0.0));
        let b = GlyphKey::new(1, 'B', 14.5, (0.0, 0.0));
        assert!(atlas.entry(a, &font, FG, BG).is_some());
        assert!(atlas.entry(b, &font, FG, BG).is_none());
        assert!(atlas.needs_repaint(), "预算用尽后应请求下一帧重绘");
        atlas.begin_frame(1.0);
        assert!(!atlas.needs_repaint(), "新一帧应清零重绘标志");
        assert!(atlas.entry(b, &font, FG, BG).is_some());
    }

    #[test]
    fn begin_frame_clears_a_full_atlas() {
        let Some(data) = fixture_font() else {
            eprintln!("SKIP: fixture font");
            return;
        };
        let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
        let ctx = test_context();
        let mut atlas = GlyphAtlas::new(&ctx);
        atlas.begin_frame(1.0);
        let key = GlyphKey::new(1, 'A', 14.5, (0.0, 0.0));
        assert!(atlas.entry(key, &font, FG, BG).is_some());
        atlas.force_used(ATLAS_SIZE * ATLAS_SIZE * 81 / 100);
        atlas.begin_frame(1.0);
        assert_eq!(atlas.bitmap_count(), 0, "超过 80% 应清空位图");
        assert_eq!(atlas.mask_count(), 1, "掩码应保留");
        assert!(
            atlas.entry(key, &font, FG, BG).is_some(),
            "清空后应能重新分配"
        );
        assert_eq!(atlas.mask_count(), 1);
    }

    #[test]
    fn reset_drops_masks_and_bitmaps() {
        let Some(data) = fixture_font() else {
            eprintln!("SKIP: fixture font");
            return;
        };
        let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
        let ctx = test_context();
        let mut atlas = GlyphAtlas::new(&ctx);
        atlas.entry(GlyphKey::new(1, 'A', 14.5, (0.0, 0.0)), &font, FG, BG);
        atlas.reset();
        assert_eq!(atlas.bitmap_count(), 0);
        assert_eq!(atlas.mask_count(), 0);
    }

    #[test]
    fn missing_outline_is_negatively_cached() {
        let Some(data) = fixture_font() else {
            eprintln!("SKIP: fixture font");
            return;
        };
        let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
        let ctx = test_context();
        let mut atlas = GlyphAtlas::new(&ctx);
        let key = GlyphKey::new(1, ' ', 14.5, (0.0, 0.0));
        assert!(atlas.entry(key, &font, FG, BG).is_none());
        assert!(atlas.entry(key, &font, FG, BG).is_none());
        assert_eq!(atlas.mask_count(), 1);
        assert_eq!(atlas.bitmap_count(), 0);
    }
}
