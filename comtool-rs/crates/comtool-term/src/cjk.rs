//! CJK 宽字符行内垂直居中（与 C# `WideGlyphVerticalOffset` r67.12/r77 同公式）。
//!
//! 公式：dy = (cell_h/2 − baseline_px) − ink_center_em × size_px
//! 其中 ink_center_em 为字形 ink 包围盒中心，相对主字体基线，y 向下为正，单位 em。
//! 仅对 width==2 的格子生效（调用方负责），探针失败返回 0 且不缓存（r77 教训：
//! 冷启动字体未就绪时建立的零偏移缓存会把整屏 CJK 永久钉在原生位）。

use std::collections::HashMap;

use crate::fontmap::FontKey;

/// 字形 ink 中心（em，相对基线，y 向下为正）。
///
/// 不可测（无字形 / .notdef / 无轮廓 bbox / upm 非法）返回 None。
pub fn ink_center_em(face: &ttf_parser::Face<'static>, ch: char) -> Option<f32> {
    let gid = face.glyph_index(ch)?;
    if gid.0 == 0 {
        return None;
    }
    let bbox = face.glyph_bounding_box(gid)?;
    let upm = face.units_per_em() as f32;
    if upm <= 0.0 {
        return None;
    }
    // 字体坐标 y 向上；换算为 y 向下
    let y_center_up = (bbox.y_min as f32 + bbox.y_max as f32) / 2.0;
    let em = -y_center_up / upm;
    if !em.is_finite() {
        return None;
    }
    Some(em)
}

/// 按 (face_id, char) 缓存成功求得的 dy（px）。
///
/// 探针失败（ice = None）→ 返回 0.0 且不写入缓存，下次行重建重试探针。
pub struct CjkOffset {
    cache: HashMap<(u64, u32), f32>,
}

impl CjkOffset {
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.cache.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    /// ice：`ink_center_em` 的结果；None = 探针失败。
    pub fn dy(
        &mut self,
        font: &FontKey,
        ch: char,
        ice: Option<f32>,
        size_px: f32,
        cell_h: f32,
        baseline_px: f32,
    ) -> f32 {
        let key = (font.id, ch as u32);
        if let Some(v) = self.cache.get(&key) {
            return *v;
        }
        let Some(ice) = ice else {
            // 不缓存零值
            return 0.0;
        };
        if self.cache.len() >= 8192 {
            self.cache.clear();
        }
        let v = (cell_h / 2.0 - baseline_px) - ice * size_px;
        self.cache.insert(key, v);
        v
    }
}

impl Default for CjkOffset {
    fn default() -> Self {
        Self::new()
    }
}
