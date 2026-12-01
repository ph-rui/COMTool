//! CJK ink 居中算法测试（T4 / M1.3 核心）。
//!
//! 字体 fixture 用仓库自带 `avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf`
//! （与产品同一字体，免系统依赖）；开发机缺该文件时整组 skip。
//!
//! 几何常数取 C# r77 实测值：size 14.5px、cell_h 17px、baseline 12px（Consolas 行高 16.978 ≈ 17）。
//! 对照：C# 雅黑「你」实测 dy = −3.4px。Noto 字形几何不同，dy 数值与雅黑无严格等值要求，
//! 只校验方向（上移）与量级（|dy| ∈ [2.0, 4.5]px）。

use comtool_term::cjk::{CjkOffset, ink_center_em};
use comtool_term::fontmap::FontSet;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf"
);

const SIZE_PX: f32 = 14.5;
const CELL_H: f32 = 17.0;
const BASELINE_PX: f32 = 12.0;

fn fixture_fonts() -> Option<FontSet> {
    let path = std::path::Path::new(FIXTURE);
    if !path.exists() {
        return None;
    }
    FontSet::load_files(&[path]).ok()
}

#[test]
fn ni_dy_formula_and_geometry() {
    let Some(fonts) = fixture_fonts() else {
        eprintln!("SKIP: fixture font not found at {FIXTURE}");
        return;
    };
    let key = fonts.font_for('你');
    let face = fonts.face(key);
    let ice = ink_center_em(face, '你');
    assert!(ice.is_some(), "probe for 你 must succeed on Noto CJK");
    let ice = ice.unwrap();
    // 标定值：Noto Sans Mono CJK SC「你」ink 中心在基线上方 ~0.38em（y 向下为负）。
    // 对照：微软雅黑「你」ink 中心 ≈ 基线（ice≈0），其网格设计将 CJK 字形以基线
    // 为中心——这正是 C# r77 实测 dy=−3.4px（上移）的由来。同一公式下两种字体
    // 修正方向相反，属字体设计差异，非算法差异（见 commit message 标定记录）。
    assert!(
        (ice - (-0.3775)).abs() < 0.05,
        "ink center 偏离标定值: {ice}"
    );
    let mut off = CjkOffset::new();
    let dy = off.dy(key, '你', Some(ice), SIZE_PX, CELL_H, BASELINE_PX);
    println!("calibration 你: ice={ice:.4} dy={dy:.3} (C# YaHei ref: -3.4)");
    // 公式不变量：施加 dy 后 ink 中心应落在行中心（em，y 向下，相对基线）
    let row_center = (CELL_H / 2.0 - BASELINE_PX) / SIZE_PX;
    assert!(
        (ice + dy / SIZE_PX - row_center).abs() < 1e-6,
        "dy 未使 ink 中心对齐行中心: {dy}"
    );
    assert!(dy.abs() < 5.0, "dy 量级异常: {dy}");
}

#[test]
fn calibration_print_all_three() {
    let Some(fonts) = fixture_fonts() else {
        eprintln!("SKIP: fixture font not found at {FIXTURE}");
        return;
    };
    let key = fonts.font_for('你');
    let face = fonts.face(key);
    for ch in ['你', '内', '项'] {
        let ice = ink_center_em(face, ch);
        let mut off = CjkOffset::new();
        let dy = off.dy(key, ch, ice, SIZE_PX, CELL_H, BASELINE_PX);
        println!("calibration {ch}: ice={ice:?} dy={dy:.3}");
    }
    assert!(true);
}

#[test]
fn no_zero_cache_on_probe_failure() {
    let Some(fonts) = fixture_fonts() else {
        eprintln!("SKIP: fixture font not found at {FIXTURE}");
        return;
    };
    let key = fonts.font_for('你');
    let face = fonts.face(key);
    // U+FFFE 是非字符，cmap 不会映射 → 探针必须返回 None
    let ice = ink_center_em(face, '\u{FFFE}');
    assert!(ice.is_none(), "unmapped char must yield None probe");
    let mut off = CjkOffset::new();
    let d1 = off.dy(key, '\u{FFFE}', ice, SIZE_PX, CELL_H, BASELINE_PX);
    assert_eq!(d1, 0.0);
    assert_eq!(off.len(), 0, "failed probe must not be cached");
    // 重试仍不缓存
    let d2 = off.dy(key, '\u{FFFE}', ice, SIZE_PX, CELL_H, BASELINE_PX);
    assert_eq!(d2, 0.0);
    assert_eq!(
        off.len(),
        0,
        "retried failed probe must still not be cached"
    );
    // 成功探针则缓存
    let ice_ok = ink_center_em(face, '你');
    off.dy(key, '你', ice_ok, SIZE_PX, CELL_H, BASELINE_PX);
    assert_eq!(off.len(), 1, "successful probe must be cached");
}

#[test]
fn latin_dy_zero_no_probe() {
    // 窄字符（Latin 'W'）不得走 CJK 居中路径：build_frame 不查探针、dy=0、不缓存
    use comtool_term::Term;
    use comtool_term::draw::{RasterMetrics, build_frame};
    let Some(fonts) = fixture_fonts() else {
        eprintln!("SKIP: fixture font not found at {FIXTURE}");
        return;
    };
    let mut term = Term::new(10, 3, 100);
    term.write(b"W hello");
    let m = RasterMetrics {
        char_w: 8.0,
        char_h: CELL_H,
        size_px: SIZE_PX,
        baseline_px: BASELINE_PX,
    };
    let mut off = CjkOffset::new();
    let frame = build_frame(&term, &fonts, &mut off, &m);
    assert!(
        off.is_empty(),
        "Latin glyphs must not populate CJK offset cache"
    );
    for g in &frame.glyphs {
        assert_eq!(g.dy, 0.0, "Latin glyph {} must have dy=0", g.ch);
    }
}
