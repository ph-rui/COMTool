//! 字体加载与按字符选字（主字体 + CJK 回退链）。
//!
//! 字体字节在加载时泄漏为 'static（进程启动一次性加载，与 C# 侧行为一致：
//! 字体文件存活整个进程）。ttf_parser::Face 与 ab_glyph::FontRef 共享同一
//! 份字节，分别用于度量（ink 探针/advance）与光栅化。

use ab_glyph::FontRef;

/// 与 C# 侧 terminal.fontSize 同义的默认字号（px）。
pub const DEFAULT_SIZE_PX: f32 = 14.5;

/// 主字体优先级（Windows 优先 Consolas，跨平台退到常见等宽字体）。
const PRIMARY_FAMILIES: &[&str] = &[
    "Consolas",
    "Cascadia Mono",
    "Menlo",
    "DejaVu Sans Mono",
    "Ubuntu Mono",
    "Noto Sans Mono",
];

/// CJK 回退优先级。
const CJK_FAMILIES: &[&str] = &[
    "Microsoft YaHei UI",
    "Microsoft YaHei",
    "Noto Sans Mono CJK SC",
    "Noto Sans CJK SC",
    "Source Han Sans SC",
    "WenQuanYi Micro Hei",
    "PingFang SC",
    "AR PL UKai CN",
    "AR PL UMing CN",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontKey {
    pub id: u64,
    pub name: &'static str,
}

/// 在 DEFAULT_SIZE_PX 下缓存的度量（px）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontMetrics {
    pub size_px: f32,
    pub ascent_px: f32,
    pub descent_px: f32, // 正数
    /// 行顶到基线的距离：ascent + lineGap/2（C# `FormattedText.Baseline`）。
    pub baseline_px: f32,
    /// 行高：ascent + descent + lineGap（C# `FormattedText.Height`）。
    pub line_height_px: f32,
    pub char_width_px: f32,
}

struct Entry {
    key: FontKey,
    face: ttf_parser::Face<'static>,
    font: FontRef<'static>,
    metrics: FontMetrics,
    /// 原始字体字节（'static 泄漏）与文件内 face index，供 egui 注册（egui_faces）。
    data: &'static [u8],
    index: u32,
}

/// 在给定字号下计算度量（px）：ascent/descent/行高/字宽。
/// 字号缩放是纯算术，无需重新解析字体（set_size 依赖此函数）。
///
/// 行高与基线按 Avalonia `FormattedText` 的口径：行高含 lineGap，基线加半个
/// lineGap。C# 版 `TerminalView.UpdateTextMetrics` 直接取 `Height` 与 `Baseline`，
/// 漏掉 lineGap 会让行距比 C# 短 14.6 %（Consolas 14.5 px：14.5 对 16.978）。
fn compute_metrics(face: &ttf_parser::Face<'static>, size: f32) -> FontMetrics {
    let upm = face.units_per_em() as f32;
    let ascent_px = (face.ascender() as f32 / upm) * size;
    let descent_px = (face.descender() as f32 / upm).abs() * size;
    let line_gap_px = (face.line_gap() as f32 / upm) * size;
    let (line_height_px, baseline_px) = line_metrics(ascent_px, descent_px, line_gap_px);
    let zero_gid = face.glyph_index('0');
    let char_width_px = zero_gid
        .and_then(|g| face.glyph_hor_advance(g))
        .map(|adv| (adv as f32 / upm) * size)
        .unwrap_or(size * 0.6);
    FontMetrics {
        size_px: size,
        ascent_px,
        descent_px,
        baseline_px,
        line_height_px,
        char_width_px,
    }
}

/// 行高与基线（px）。`line_gap_px` 可为负；行高保底 1 px，基线钳在行内，
/// 避免异常字体的 lineGap 让行高非正或基线越界。
fn line_metrics(ascent_px: f32, descent_px: f32, line_gap_px: f32) -> (f32, f32) {
    let line_height = (ascent_px + descent_px + line_gap_px).max(1.0);
    let baseline = (ascent_px + line_gap_px * 0.5).clamp(0.0, line_height);
    (line_height, baseline)
}

pub struct FontSet {
    entries: Vec<Entry>,
    next_id: u64,
}

impl Default for FontSet {
    fn default() -> Self {
        Self::new_empty()
    }
}

impl FontSet {
    fn new_empty() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 0,
        }
    }

    /// 从显式文件路径加载：第一个为主字体，其余为 CJK 回退链（测试用，
    /// fixture 字体与产品同文件，免系统字体依赖）。
    pub fn load_files(paths: &[&std::path::Path]) -> Result<Self, String> {
        let mut set = Self::new_empty();
        for (i, p) in paths.iter().enumerate() {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown")
                .to_string();
            let static_name: &'static str = Box::leak(name.into_boxed_str());
            set.load_from_data(
                std::fs::read(p).map_err(|e| format!("read {}: {e}", p.display()))?,
                static_name,
                i == 0,
            )?;
        }
        if set.entries.is_empty() {
            return Err("load_files: empty path list".into());
        }
        Ok(set)
    }

    /// 从系统字体库加载（默认字号）：主字体按 PRIMARY_FAMILIES 优先级，CJK 按 CJK_FAMILIES。
    /// 找不到主字体时回退到任意等宽字体；两者皆无 → Err。
    pub fn load_system() -> Result<Self, String> {
        Self::load_system_size(DEFAULT_SIZE_PX)
    }

    /// 按指定字号加载系统字体；度量按该字号缓存，供从 config 恢复终端字号。
    pub fn load_system_size(size: f32) -> Result<Self, String> {
        Self::load_system_family_size("", size)
    }

    /// 按首选族 + 字号加载系统字体（C# `TerminalFontPrimary` 对等）。
    /// 首选族不存在/为空时按 `PRIMARY_FAMILIES` 回退；CJK 回退链始终保留。
    pub fn load_system_family_size(primary: &str, size: f32) -> Result<Self, String> {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();

        let pick = |priorities: &[&str]| -> Option<(fontdb::FaceInfo, String)> {
            let mut fallback: Option<(fontdb::FaceInfo, String)> = None;
            for want in priorities {
                if want.trim().is_empty() {
                    continue;
                }
                for info in db.faces() {
                    if !info
                        .families
                        .iter()
                        .any(|(fam, _)| fam.eq_ignore_ascii_case(want))
                    {
                        continue;
                    }
                    let name = info
                        .families
                        .first()
                        .map(|(f, _)| f.clone())
                        .unwrap_or_else(|| want.to_string());
                    if info.weight == fontdb::Weight::NORMAL {
                        return Some((info.clone(), name));
                    }
                    fallback.get_or_insert_with(|| (info.clone(), name));
                }
            }
            fallback
        };

        let chosen = if primary.trim().is_empty() {
            pick(PRIMARY_FAMILIES)
        } else {
            pick(&[primary]).or_else(|| pick(PRIMARY_FAMILIES))
        };
        let Some((info, name)) = chosen else {
            return Err("load_system: no monospace primary font found".into());
        };

        let mut set = Self::new_empty();
        let static_name: &'static str = Box::leak(name.into_boxed_str());
        set.load_face_info(&db, &info, static_name, size)?;

        if let Some((cjk_info, cjk_name)) = pick(CJK_FAMILIES) {
            let static_name: &'static str = Box::leak(cjk_name.into_boxed_str());
            // 主字体本身含 CJK 时（如 Noto CJK 同时被选为主），跳过重复加载
            if cjk_info.id != info.id && !set.entries.iter().any(|e| e.key.name == static_name) {
                let _ = set.load_face_info(&db, &cjk_info, static_name, size);
            }
        }
        Ok(set)
    }

    /// 当前字号（px），取主 face 度量；空集合返回默认值。
    pub fn size_px(&self) -> f32 {
        self.entries
            .first()
            .map(|e| e.metrics.size_px)
            .unwrap_or(DEFAULT_SIZE_PX)
    }

    /// 按新字号重算全部 face 度量（advance/ascender 纯算术，无需重新解析字体）。
    pub fn set_size(&mut self, size: f32) {
        for e in self.entries.iter_mut() {
            e.metrics = compute_metrics(&e.face, size);
        }
    }

    fn load_face_info(
        &mut self,
        db: &fontdb::Database,
        info: &fontdb::FaceInfo,
        name: &'static str,
        size: f32,
    ) -> Result<(), String> {
        let (source, index) = db.face_source(info.id).ok_or("face_source: no source")?;
        match &source {
            fontdb::Source::File(path) => {
                let data =
                    std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
                self.load_from_data_index(data, name, index, size)
            }
            fontdb::Source::Binary(b) => {
                self.load_from_data_index(b.as_ref().as_ref().to_vec(), name, index, size)
            }
            _ => Err("fontdb source: shared file mapping unsupported".into()),
        }
    }

    fn load_from_data(
        &mut self,
        data: Vec<u8>,
        name: &'static str,
        primary: bool,
    ) -> Result<(), String> {
        let _ = primary;
        self.load_from_data_index(data, name, 0, DEFAULT_SIZE_PX)
    }

    fn load_from_data_index(
        &mut self,
        data: Vec<u8>,
        name: &'static str,
        face_index: u32,
        size: f32,
    ) -> Result<(), String> {
        // 字体字节泄漏为 'static：进程启动一次性加载，Face 与 FontRef 共享同一份
        let data: &'static [u8] = Box::leak(data.into_boxed_slice());
        let face = ttf_parser::Face::parse(data, face_index)
            .map_err(|e| format!("parse font {name}: {e:?}"))?;
        let font = FontRef::try_from_slice_and_index(data, face_index)
            .map_err(|e| format!("fontref {name}: {e:?}"))?;

        let metrics = compute_metrics(&face, size);

        let key = FontKey {
            id: self.next_id,
            name,
        };
        self.next_id += 1;
        self.entries.push(Entry {
            key,
            face,
            font,
            metrics,
            data,
            index: face_index,
        });
        Ok(())
    }

    pub fn primary(&self) -> &FontKey {
        &self.entries[0].key
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 主字体含字形 → 主；否则按回退链顺序取第一个含该字形的；都无 → 主字体（渲染方决定兜底）。
    pub fn font_for(&self, c: char) -> &FontKey {
        for e in self.entries.iter() {
            // Some(0) = 映射到 .notdef，视为不含该字形
            if matches!(e.face.glyph_index(c), Some(g) if g.0 != 0) {
                return &e.key;
            }
        }
        self.primary()
    }

    pub fn key_by_id(&self, id: u64) -> Option<&FontKey> {
        self.entries.iter().find(|e| e.key.id == id).map(|e| &e.key)
    }

    pub fn all_keys(&self) -> Vec<&FontKey> {
        self.entries.iter().map(|e| &e.key).collect()
    }

    pub fn face(&self, key: &FontKey) -> &ttf_parser::Face<'static> {
        &self
            .entries
            .iter()
            .find(|e| e.key.id == key.id)
            .expect("font key not in FontSet")
            .face
    }

    pub fn font_ref(&self, key: &FontKey) -> &FontRef<'static> {
        &self
            .entries
            .iter()
            .find(|e| e.key.id == key.id)
            .expect("font key not in FontSet")
            .font
    }

    pub fn metrics(&self, key: &FontKey) -> &FontMetrics {
        &self
            .entries
            .iter()
            .find(|e| e.key.id == key.id)
            .expect("font key not in FontSet")
            .metrics
    }

    /// 导出每个已加载 face 的字节/文件内索引/字重，供 egui 字体注册
    /// （UI 与终端用同一份字体源，族名确定性命中）。
    pub fn egui_faces(&self) -> Vec<EguiFace> {
        self
            .entries
            .iter()
            .map(|e| EguiFace {
                name: e.key.name.to_string(),
                data: e.data,
                index: e.index,
                bold: e.face.is_bold(),
            })
            .collect()
    }
}

/// 供 egui 注册的单个 face（字节泄漏为 'static，与加载路径一致）。
pub struct EguiFace {
    pub name: String,
    pub data: &'static [u8],
    pub index: u32,
    pub bold: bool,
}

/// 在系统字体库中按族名（忽略大小写）+ 字重选一个 face；
/// 返回显示族名、字节（泄漏 'static）与文件内 face index。找不到返回 None。
/// bold=true 取 weight >= BOLD(700) 的 face，false 只取 NORMAL(400)。
pub fn pick_system_face(family: &str, bold: bool) -> Option<(String, &'static [u8], u32)> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let info = db.faces().find(|info| {
        info.families
            .iter()
            .any(|(fam, _)| fam.eq_ignore_ascii_case(family))
            && if bold {
                info.weight >= fontdb::Weight::BOLD
            } else {
                info.weight == fontdb::Weight::NORMAL
            }
    })?;
    let (source, index) = db.face_source(info.id)?;
    let data = match &source {
        fontdb::Source::File(path) => std::fs::read(path).ok()?,
        fontdb::Source::Binary(b) => b.as_ref().as_ref().to_vec(),
        _ => return None,
    };
    let name = info
        .families
        .iter()
        .find(|(fam, _)| fam.eq_ignore_ascii_case(family))
        .map(|(f, _)| f.clone())
        .unwrap_or_else(|| family.to_string());
    let static_data: &'static [u8] = Box::leak(data.into_boxed_slice());
    Some((name, static_data, index))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn egui_faces_expose_bytes_and_index() {
        let Some(set) = fixture_fonts() else {
            eprintln!("SKIP: fixture font not found at {FIXTURE}");
            return;
        };
        let faces = set.egui_faces();
        assert_eq!(faces.len(), set.len());
        for f in &faces {
            assert!(!f.data.is_empty());
            assert!(!f.bold);
            ttf_parser::Face::parse(f.data, f.index).expect("face 可解析");
        }
    }

    #[test]
    fn set_size_scales_metrics() {
        let Some(mut set) = fixture_fonts() else {
            eprintln!("SKIP: fixture font not found at {FIXTURE}");
            return;
        };
        let before = set.metrics(set.primary()).char_width_px;
        set.set_size(29.0); // 2×14.5
        assert!((set.size_px() - 29.0).abs() < 1e-6);
        assert!((set.metrics(set.primary()).char_width_px - before * 29.0 / 14.5).abs() < 1e-2);
    }

    #[cfg(windows)]
    #[test]
    fn pick_yahei_ui_faces_on_windows() {
        let (name, data, index) =
            pick_system_face("Microsoft YaHei UI", false).expect("Windows 应有 Microsoft YaHei UI");
        assert!(name.eq_ignore_ascii_case("Microsoft YaHei UI"));
        let face = ttf_parser::Face::parse(data, index).expect("可解析");
        // 非粗体变体：weight 不应落在 Bold 及以上（ttf_parser 0.25 无 post_script_name()）
        assert!(
            !matches!(
                face.weight(),
                ttf_parser::Weight::Bold | ttf_parser::Weight::ExtraBold | ttf_parser::Weight::Black
            ),
            "selected face should not be a Bold variant, got {:?}",
            face.weight()
        );
        // index 相同可能来自不同文件（msyh.ttf / msyhbd.ttf），故以 data 指针身份判定是否同一 face。
        match pick_system_face("Microsoft YaHei UI", true) {
            Some((_, bold_data, bold_index)) => {
                // `ptr::eq` 显式比较地址与长度，避免新版 rustc 的
                // `ambiguous_wide_pointer_comparisons` 告警。
                let same_face = bold_index == index && std::ptr::eq(bold_data, data);
                if same_face {
                    eprintln!(
                        "WARNING: bold 与 regular 解析到同一 face（file+index {index}）； \
                         渲染时由 Windows 字体替换兜底粗体"
                    );
                } else {
                    let bf = ttf_parser::Face::parse(bold_data, bold_index).expect("bold 可解析");
                    assert!(
                        matches!(
                            bf.weight(),
                            ttf_parser::Weight::Bold
                                | ttf_parser::Weight::ExtraBold
                                | ttf_parser::Weight::Black
                        ),
                        "bold face 应为 Bold 及以上，实际 {:?}",
                        bf.weight()
                    );
                    eprintln!("INFO: 独立的 bold face（index {bold_index}，weight {:?}）", bf.weight());
                }
            }
            None => eprintln!("WARNING: 未找到独立的 Microsoft YaHei UI Bold face"),
        }
    }

    #[test]
    fn requested_missing_family_falls_back_to_primary_list() {
        let Ok(set) = FontSet::load_system_family_size("Definitely Missing Family 12345", 14.5)
        else {
            eprintln!("SKIP: 系统字体库不可用");
            return;
        };
        assert!(
            PRIMARY_FAMILIES
                .iter()
                .any(|f| set.primary().name.eq_ignore_ascii_case(f)),
            "缺失首选族时必须回落到 PRIMARY_FAMILIES，实际 {}",
            set.primary().name
        );
    }

    #[test]
    fn requested_installed_family_is_primary() {
        let Some((name, _, _)) = pick_system_face("DejaVu Sans Mono", false) else {
            eprintln!("SKIP: 未安装 DejaVu Sans Mono");
            return;
        };
        let set = FontSet::load_system_family_size("DejaVu Sans Mono", 14.5)
            .expect("已安装字体必须可加载");
        assert!(set.primary().name.eq_ignore_ascii_case(&name));
    }

    #[test]
    fn consolas_metrics_match_csharp_formatted_text() {
        // consola.ttf：upm 2048，hhea ascent 1521、descent −527、lineGap 350，字号 14.5。
        // C# `FormattedText.Height` 实测 16.978（cs-r72.log），基线落在行内第 11 行。
        let (line_h, baseline) = line_metrics(10.7688, 3.7312, 2.4780);
        assert!((line_h - 16.978).abs() < 0.01, "line_h={line_h}");
        assert!((baseline - 12.008).abs() < 0.01, "baseline={baseline}");
        // CJK 居中偏移取 (cell_h/2 − baseline)；半行距同时进入两项，结果不变。
        let old_center_offset = 14.5 / 2.0 - 10.7688;
        assert!(
            (line_h / 2.0 - baseline - old_center_offset).abs() < 1e-3,
            "CJK 居中基准不得随行高变化"
        );
    }
}
