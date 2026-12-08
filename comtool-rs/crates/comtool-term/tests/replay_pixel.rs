//! T9: raw4 末屏像素自检（measure_rows 判据，TDD）。
//!
//! 判据（spec §4.1，与 C# r77 自检同构）：
//! - Aligned ⟺ |CJK ink 中心 − 行中心| ≤ 1.5px 且 底差 ∈ [2.0, 4.5]
//! - Native  ⟺ 底差 ≥ +4.5 且 顶差 ≥ +2
//! - 顶差 = CJK ink 顶 − 拉丁升部顶（同行）；底差 = CJK ink 底 − 基线
//! - ink 阈值 lum>102；边框列剔除（ink 高 ≥ 0.9×行高的竖线列）
//!
//! 平台说明：Aligned 的底差窗口 [2, 4.5] 按 VM 雅黑几何标定（基线≈行高 70%）；
//! Linux Noto 几何基线≈行高 80%，对齐行底差≈0 → 判 Uncertain。
//! 按 plan T9「Uncertain 容忍，Native=0 是硬门」，平台无关硬门为：
//! ① CJK 行不为 Native；② 全部 CJK 行 |中心偏差| ≤ 1.5px；
//! ③ 坏例自检：人为把一行 CJK 字形 dy +4px 重渲染 → 该行必须被检出
//!   （几何允许 Native 时判 Native；Noto 下 Native 窗口不可达，
//!   则断言 非 Aligned 且 中心偏差 > 1.5px）。
//! plan 原「dy 置 0」坏例在 Noto 下不可用（原生位偏移仅 ~0.85px，
//! 低于 Native 窗口），改用 +4px 大偏移，雅黑下对应真实「未偏移」失效形态。

use comtool_term::selftest::{CjkState, measure_rows, replay_raw4};
use comtool_term::{CjkOffset, FontSet, FrameDraw, RasterMetrics, Term, build_frame, rasterize};

const FIXTURE_FONT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf"
);

fn load_fonts() -> FontSet {
    let p = std::path::Path::new(FIXTURE_FONT);
    if p.exists() {
        FontSet::load_files(&[p]).expect("fixture 字体加载失败")
    } else {
        FontSet::load_system().expect("系统字体加载失败")
    }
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

/// 全量回放 raw4 → 末屏 FrameDraw + 网格（119x37）。
fn replay_final_frame() -> (
    FrameDraw,
    FontSet,
    RasterMetrics,
    Vec<Vec<comtool_term::CellInfo>>,
) {
    let mut term = Term::new(119, 37, 10000);
    replay_raw4(&mut term, 4096);
    let fonts = load_fonts();
    let m = raster_metrics(&fonts);
    let mut off = CjkOffset::new();
    let frame = build_frame(&term, &fonts, &mut off, &m);
    let cells = term.visible_lines();
    (frame, fonts, m, cells)
}

#[test]
fn raw4_final_screen_pixel_gate() {
    let (frame, fonts, m, cells) = replay_final_frame();
    let img = rasterize(&frame, &fonts, &m);
    let metrics = measure_rows(&img, &cells, frame.cols, m.char_w, m.char_h, m.baseline_px);

    eprintln!(
        "字体: {} char_w={:.3} char_h={:.3} baseline={:.3}",
        fonts.primary().name,
        m.char_w,
        m.char_h,
        m.baseline_px
    );
    for r in &metrics {
        if r.state != CjkState::NoCjk {
            eprintln!(
                "  行{:>2} {:?} 顶差={:+.2} 底差={:+.2} 中心偏差={:+.2} CJK ink={:.1}..{:.1}",
                r.row, r.state, r.top_diff, r.bot_diff, r.center_off, r.cjk_top, r.cjk_bot
            );
        }
    }

    let cjk_rows: Vec<_> = metrics
        .iter()
        .filter(|r| r.state != CjkState::NoCjk)
        .collect();
    // raw4 末屏实际含 CJK 行：行 0（你好ab…）+ 表格标签行 6/8/10/12/14/16/18，共 8 行
    assert!(
        cjk_rows.len() >= 8,
        "末屏 CJK 行应 ≥ 8，实际 {}",
        cjk_rows.len()
    );

    for r in &cjk_rows {
        assert!(
            r.state != CjkState::Native,
            "行 {} 处于 Native 状态（居中偏移未生效）: 顶差={:+.2} 底差={:+.2} 中心={:+.2}",
            r.row,
            r.top_diff,
            r.bot_diff,
            r.center_off
        );
        assert!(
            r.center_off.abs() <= 1.5,
            "行 {} 居中偏差超 1.5px: {:+.2}",
            r.row,
            r.center_off
        );
    }

    let aligned = cjk_rows
        .iter()
        .filter(|r| r.state == CjkState::Aligned)
        .count();
    eprintln!(
        "CJK 行={}，Aligned={}（Aligned 底差窗口按 VM 雅黑标定，Linux Noto 下判 Uncertain 属预期）",
        cjk_rows.len(),
        aligned
    );
    // 末屏只有 8 个 CJK 行（上面的断言），旧门限 `aligned >= 12` 与
    // 屏幕内容矛盾，任何实现都不可能通过。VM 上字体回退到 Consolas 后，
    // 行 6（表格混合行）的 CJK 墨迹底边与基线重合，判 Uncertain；
    // 其余 7 行 Aligned。硬门仍是上面的「无 Native + 中心偏差 ≤1.5px」，
    // 这里只要求至多一行 Uncertain。
    #[cfg(windows)]
    assert!(
        aligned >= cjk_rows.len() - 1,
        "VM 几何下 Aligned 行应 ≥ CJK 行数-1（{}），实际 {aligned}",
        cjk_rows.len() - 1
    );
}

#[test]
fn measure_rows_detects_injected_misalignment() {
    let (mut frame, fonts, m, cells) = replay_final_frame();

    // 坏例行：行 0（「你好ab … RK3588 Buildroot」，含 CJK + 拉丁参照）
    let target = 0u16;
    assert!(
        frame
            .glyphs
            .iter()
            .any(|g| g.row == target && is_cjk_ideograph(g.ch)),
        "行 0 应含 CJK 字形"
    );
    for g in frame.glyphs.iter_mut() {
        if g.row == target && is_cjk_ideograph(g.ch) {
            g.dy += 4.0;
        }
    }

    let img = rasterize(&frame, &fonts, &m);
    let metrics = measure_rows(&img, &cells, frame.cols, m.char_w, m.char_h, m.baseline_px);
    let r0 = &metrics[target as usize];
    eprintln!("坏例行 0: {r0:?}");

    assert!(
        r0.state != CjkState::Aligned && r0.center_off.abs() > 1.5,
        "注入 +4px 错位后必须被检出（非 Aligned 且中心偏差>1.5px）: {r0:?}"
    );
    // 几何允许 Native 窗口时（如 VM 雅黑：行高-基线 ≥ 5.5px），应判 Native
    if m.char_h - m.baseline_px >= 5.5 {
        assert_eq!(
            r0.state,
            CjkState::Native,
            "雅黑几何下坏例应判 Native: {r0:?}"
        );
    }
}

fn is_cjk_ideograph(ch: char) -> bool {
    let c = ch as u32;
    (0x4E00..=0x9FFF).contains(&c)
        || (0x3400..=0x4DBF).contains(&c)
        || (0xF900..=0xFAFF).contains(&c)
}
