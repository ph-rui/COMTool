//! 终端选区 → RTF（C# `TerminalRtf.BuildRtf`）。
//!
//! 逐格读取前景/背景色，相邻同色格合并为 run，颜色表按出现顺序去重。
//! 输出为纯 ASCII：非 ASCII 字符用 `\uNNNN` 转义，因此可直接以 ANSI
//! 字节写入 Windows 剪贴板 `CF_RTF`（见 [`crate::term_clipboard`]）。
//!
//! 与 C# 的差异：C# 跳过 `CodePoint==0` 的空格格，Rust 侧保留空格以维持
//! 选区内的列对齐；两者都不输出下划线属性（C# 原实现未包含）。

use comtool_term::CellInfo;

use crate::tabs::Selection;

/// 一段同色文本。
type Run = (u32, u32, String);

/// 按选区构建 RTF；无有效行时返回 `None`。
///
/// `lines` 为可见区逐格快照（`Term::visible_lines`），`sel` 的行列均为可见区坐标。
pub fn build_rtf(
    lines: &[Vec<CellInfo>],
    sel: &Selection,
    default_fg: u32,
    default_bg: u32,
    font_px: f32,
    font_family: &str,
) -> Option<String> {
    let (r0, r1) = sel.rows();
    let mut rows: Vec<Vec<Run>> = Vec::new();

    for row in r0..=r1 {
        let Some(line) = lines.get(row as usize) else {
            continue;
        };
        let Some((c0, c1)) = sel.cols(row) else {
            continue;
        };

        let mut runs: Vec<Run> = Vec::new();
        let mut run_fg = default_fg;
        let mut run_bg = default_bg;
        let mut run_text = String::new();
        for (col, cell) in line.iter().enumerate() {
            let col = col as u16;
            let in_span = col >= c0 && col <= c1;
            if in_span && cell.width > 0 {
                if !run_text.is_empty() && (cell.fg != run_fg || cell.bg != run_bg) {
                    runs.push((run_fg, run_bg, std::mem::take(&mut run_text)));
                }
                run_fg = cell.fg;
                run_bg = cell.bg;
                run_text.push(cell.ch);
            }
        }
        if !run_text.is_empty() {
            runs.push((run_fg, run_bg, run_text));
        }
        rows.push(runs);
    }

    if rows.is_empty() {
        return None;
    }

    // 颜色表：默认前景/背景占前两位，其余按出现顺序去重。
    let mut ordered: Vec<u32> = vec![default_fg, default_bg];
    for runs in &rows {
        for (fg, bg, _) in runs {
            if !ordered.contains(fg) {
                ordered.push(*fg);
            }
            if !ordered.contains(bg) {
                ordered.push(*bg);
            }
        }
    }
    let index = |rgb: u32| ordered.iter().position(|&c| c == rgb).unwrap() + 1;

    let mut out = String::new();
    out.push_str("{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0\\fmodern ");
    append_escaped(&mut out, font_family);
    out.push_str(";}}{\\colortbl ;");
    for rgb in &ordered {
        out.push_str(&format!(
            "\\red{}\\green{}\\blue{};",
            (rgb >> 16) & 0xFF,
            (rgb >> 8) & 0xFF,
            rgb & 0xFF
        ));
    }
    // 字号：px → pt（×72/96）→ 半点（×2），即 px×1.5。
    let half_points = ((font_px * 1.5).round() as i32).max(2);
    out.push_str(&format!("}}\\f0\\fs{half_points} "));

    for runs in &rows {
        for (fg, bg, text) in runs {
            out.push_str(&format!("\\cf{}\\cb{}", index(*fg), index(*bg)));
            append_escaped(&mut out, text);
        }
        out.push_str("\\par");
    }
    out.push('}');
    Some(out)
}

/// RTF 转义：`\ { }` 转义；可打印 ASCII 原样；其余用 `\uNNNN `（有符号 UTF-16）。
fn append_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            c if (' '..='~').contains(&c) => out.push(c),
            '\0' => {}
            c => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let n = i32::from(*unit);
                    let signed = if n > 0x7FFF { n - 0x1_0000 } else { n };
                    out.push_str(&format!("\\u{signed} "));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(ch: char, width: u8, fg: u32, bg: u32) -> CellInfo {
        CellInfo {
            ch,
            width,
            fg,
            bg,
            underline: false,
        }
    }

    fn row(text: &str, fg: u32, bg: u32) -> Vec<CellInfo> {
        text.chars().map(|c| cell(c, 1, fg, bg)).collect()
    }

    fn sel(anchor: (u16, u16), end: (u16, u16)) -> Selection {
        Selection { anchor, end }
    }

    #[test]
    fn empty_row_range_returns_none() {
        let lines: Vec<Vec<CellInfo>> = Vec::new();
        let s = sel((0, 0), (2, 0));
        assert_eq!(build_rtf(&lines, &s, 0, 0, 14.5, "Consolas"), None);
    }

    #[test]
    fn colors_are_deduplicated_and_runs_merged() {
        let lines = vec![vec![
            cell('A', 1, 0xff0000, 0x000000),
            cell('B', 1, 0xff0000, 0x000000),
            cell('C', 1, 0x00ff00, 0x000000),
        ]];
        let rtf = build_rtf(
            &lines,
            &sel((0, 0), (2, 0)),
            0xcccccc,
            0x000000,
            14.5,
            "Consolas",
        )
        .unwrap();
        // 颜色表：默认前景、默认背景、红、绿。
        assert!(rtf.contains("\\red204\\green204\\blue204;"));
        assert!(rtf.contains("\\red255\\green0\\blue0;"));
        assert!(rtf.contains("\\red0\\green255\\blue0;"));
        // AB 同色合并为一个 run，C 另起。
        assert!(rtf.contains("\\cf3\\cb2AB\\cf4\\cb2C\\par"));
        // 14.5px × 1.5 = 21.75 → \fs22
        assert!(rtf.contains("\\fs22 "));
    }

    #[test]
    fn escapes_braces_backslash_and_non_ascii() {
        let lines = vec![row("a{\\}你", 1, 2)];
        let rtf = build_rtf(&lines, &sel((0, 0), (4, 0)), 1, 2, 12.0, "Consolas").unwrap();
        assert!(rtf.contains("a\\{\\\\\\}\\u20320 "));
        assert!(!rtf.contains("你"));
    }

    #[test]
    fn wide_char_spacer_is_skipped() {
        let lines = vec![vec![
            cell('中', 2, 1, 2),
            cell(' ', 0, 1, 2),
            cell('x', 1, 1, 2),
        ]];
        let rtf = build_rtf(&lines, &sel((0, 0), (2, 0)), 1, 2, 12.0, "Consolas").unwrap();
        assert!(rtf.contains("\\u20013 x\\par"), "{rtf}");
    }

    #[test]
    fn only_selected_columns_are_copied() {
        let lines = vec![row("abcdef", 1, 2)];
        let rtf = build_rtf(&lines, &sel((1, 0), (3, 0)), 1, 2, 12.0, "Consolas").unwrap();
        assert!(rtf.contains("bcd\\par"));
        assert!(!rtf.contains("abc"));
    }

    #[test]
    fn multi_row_selection_separates_with_par() {
        let lines = vec![row("ab", 1, 2), row("cd", 1, 2)];
        let rtf = build_rtf(&lines, &sel((0, 0), (1, 1)), 1, 2, 12.0, "Consolas").unwrap();
        assert!(rtf.contains("ab\\par"));
        assert!(rtf.contains("cd\\par"));
        assert!(rtf.contains("\\par\\cf"), "{rtf}");
    }
}
