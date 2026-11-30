//! raw4 真实字节流（C# 版 r76 自检同一数据源：?2026 剥离后 127489B，zlib+base64 内嵌）。
//! SplitAt = 92227 = frame138 结束（剥离后坐标），其后为表格帧 #139 起。

const RAW4_ZLIB_B64: &str = concat!(
    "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",
    "/F2S+H8EEA9U"
);
pub const SPLIT_AT: usize = 92227;
pub const EXPECTED_LEN: usize = 127489;

/// 解码内嵌 raw4 流（zlib → base64 逆操作）。
pub fn raw4_bytes() -> Vec<u8> {
    use base64::Engine;
    use std::io::Read;
    let z = base64::engine::general_purpose::STANDARD
        .decode(RAW4_ZLIB_B64)
        .expect("raw4 b64 decode");
    let mut dec = flate2::read::ZlibDecoder::new(z.as_slice());
    let mut out = Vec::with_capacity(EXPECTED_LEN);
    dec.read_to_end(&mut out).expect("raw4 zlib decompress");
    out
}

/// 全量回放 raw4 流到终端（T9）。按 chunk 分片写入，节奏由调用方控制。
pub fn replay_raw4(term: &mut crate::term::Term, chunk: usize) {
    let d = raw4_bytes();
    for c in d.chunks(chunk.max(1)) {
        term.write(c);
    }
}

// ─────────────────────────── 像素判据（T9，spec §4.1） ───────────────────────────
//
// 逐行测量（网格分类 + ink 法，与 C# r77 自检同构）：
// - 列分类由终端网格判定（宽字符/宽字符续位格 = CJK 列，制表线/块元素 = 边框列
//   剔除，空格跳过，其余窄字符 = 拉丁列）——纯像素高度法在真实 TUI 屏上会误判
//   （带 descender 的 Q/p/g 墨高可达 CJK 档，细制表线墨高不足 0.9×行高），
//   故偏离 plan 的纯像素分类，ink 顶/底位置仍逐列取像素；
// - ink 阈值 lum > 102；
// - CJK 顶/底、拉丁升部顶取各列中位数（单列异常被滤掉）；
// - 顶差 = CJK 顶 − 拉丁升部顶；底差 = CJK 底 − 基线；中心偏差 = CJK ink 中心 − 行中心；
// - Aligned ⟺ |中心偏差| ≤ 1.5px 且 底差 ∈ [2.0, 4.5]（底差窗口按 VM 雅黑几何标定）；
// - Native  ⟺ 底差 ≥ +4.5 且 顶差 ≥ +2；
// - 无 CJK 列 = NoCjk；有 CJK 但无拉丁参照（纯表格标签行）= Uncertain（判据不可评）。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CjkState {
    NoCjk,
    Aligned,
    Native,
    Uncertain,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowMetric {
    pub row: u16,
    pub cjk_top: f32,
    pub cjk_bot: f32,
    pub lat_top: f32,
    pub lat_base: f32,
    pub top_diff: f32,
    pub bot_diff: f32,
    pub center_off: f32,
    pub state: CjkState,
}

const INK_LUM: f32 = 102.0;
const CENTER_TOL: f32 = 1.5;
const BOT_LO: f32 = 2.0;
const BOT_HI: f32 = 4.5;
const NATIVE_BOT: f32 = 4.5;
const NATIVE_TOP: f32 = 2.0;

/// 制表线（Box Drawing U+2500-257F）与块元素（Block Elements U+2580-259F，▀ 等）。
fn is_box_or_block(ch: char) -> bool {
    (0x2500..=0x259F).contains(&(ch as u32))
}

fn luma(r: u8, g: u8, b: u8) -> f32 {
    0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32
}

fn median(v: &[f32]) -> f32 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    s[s.len() / 2]
}

/// 逐行测量末屏图像，返回每行 CJK 对齐指标（T9 像素门）。
/// cells = Term::visible_lines()，用于列类型判定；ink 位置仍取像素。
pub fn measure_rows(
    img: &image::RgbaImage,
    cells: &[Vec<crate::term::CellInfo>],
    cols: u16,
    char_w: f32,
    char_h: f32,
    baseline_px: f32,
) -> Vec<RowMetric> {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let rows = ((h as f32) / char_h).floor() as u16;
    let mut out: Vec<RowMetric> = Vec::with_capacity(rows as usize);
    for r in 0..rows {
        let y0 = (r as f32 * char_h).floor() as i64;
        let y1 = (((r + 1) as f32) * char_h).ceil().min(h as f32) as i64;
        let mut cjk_tops: Vec<f32> = Vec::new();
        let mut cjk_bots: Vec<f32> = Vec::new();
        let mut lat_tops: Vec<f32> = Vec::new();
        for c in 0..cols {
            let cell = cells.get(r as usize).and_then(|row| row.get(c as usize));
            let kind = match cell {
                None => None,
                Some(cl) if cl.ch == ' ' => None,
                Some(cl) if is_box_or_block(cl.ch) => None,
                Some(cl) if cl.width == 2 || cl.width == 0 => Some("cjk"),
                Some(_) => Some("lat"),
            };
            let Some(kind) = kind else { continue };
            let x0 = (c as f32 * char_w).floor().max(0f32) as i64;
            let x1 = (((c + 1) as f32) * char_w).ceil().min(w as f32) as i64;
            let (mut top, mut bot) = (i64::MAX, i64::MIN);
            for y in y0..y1 {
                for x in x0..x1 {
                    let px = img.get_pixel(x as u32, y as u32);
                    if luma(px[0], px[1], px[2]) > INK_LUM {
                        if y < top {
                            top = y;
                        }
                        if y > bot {
                            bot = y;
                        }
                    }
                }
            }
            if bot < top {
                continue;
            }
            if kind == "cjk" {
                cjk_tops.push((top - y0) as f32);
                cjk_bots.push((bot - y0) as f32);
            } else {
                lat_tops.push((top - y0) as f32);
            }
        }
        let row_center = char_h / 2.0;
        if cjk_tops.is_empty() {
            out.push(RowMetric {
                row: r,
                cjk_top: -1.0,
                cjk_bot: -1.0,
                lat_top: -1.0,
                lat_base: baseline_px,
                top_diff: 0.0,
                bot_diff: 0.0,
                center_off: 0.0,
                state: CjkState::NoCjk,
            });
            continue;
        }
        let cjk_top = median(&cjk_tops);
        let cjk_bot = median(&cjk_bots);
        let center_off = (cjk_top + cjk_bot) / 2.0 - row_center;
        if lat_tops.is_empty() {
            // 无拉丁参照（纯 CJK/边框行）：判据不可评，仅报告居中偏差
            out.push(RowMetric {
                row: r,
                cjk_top,
                cjk_bot,
                lat_top: -1.0,
                lat_base: baseline_px,
                top_diff: 0.0,
                bot_diff: 0.0,
                center_off,
                state: CjkState::Uncertain,
            });
            continue;
        }
        let lat_top = median(&lat_tops);
        let top_diff = cjk_top - lat_top;
        let bot_diff = cjk_bot - baseline_px;
        let state = if bot_diff >= NATIVE_BOT && top_diff >= NATIVE_TOP {
            CjkState::Native
        } else if center_off.abs() <= CENTER_TOL && (BOT_LO..=BOT_HI).contains(&bot_diff) {
            CjkState::Aligned
        } else {
            CjkState::Uncertain
        };
        out.push(RowMetric {
            row: r,
            cjk_top,
            cjk_bot,
            lat_top,
            lat_base: baseline_px,
            top_diff,
            bot_diff,
            center_off,
            state,
        });
    }
    out
}
