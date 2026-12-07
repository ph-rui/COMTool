//! alacritty_terminal 封装：单一路径数据面（write → grid → 可见区快照）。
//!
//! 不引入 C# 库那种「帧快照池 + 代际 + 行缓存共享」双数据源：
//! 渲染层每帧直接读当前 grid（见 visible_lines），无快照、无失效问题。

use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Config, Term as AlacTerm};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor};

use crate::highlight::{HighlightScheme, find_spans};

/// 视口尺寸（alacritty `term::test::TermSize` 属测试辅助模块，此处自建）。
#[derive(Clone, Copy)]
struct ViewSize {
    cols: usize,
    rows: usize,
}

impl Dimensions for ViewSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// 可见区单个格子。width：2=宽字符，1=窄字符，0=宽字符占位格（不绘制）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellInfo {
    pub ch: char,
    pub width: u8,
    pub fg: u32,
    pub bg: u32,
    pub underline: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CursorState {
    pub col: u16,
    pub row: u16,
    pub visible: bool,
}

/// 一次查找命中：`line` 为绝对行号（历史区为负），列区间为 `[start, end)`，单位 cell。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    pub line: i32,
    pub start: u16,
    pub end: u16,
}

/// 终端需要回报给 PTY 的应答（DSR 光标位置等）。
///
/// Windows ConPTY（Server 2019 / 1809-1909）在启动子进程前会发 `ESC[6n`，
/// 并阻塞等待 `ESC[{row};{col}R`；不应答则 `cmd.exe` 永远不产生输出。
/// alacritty_terminal 已按 xterm 语义解析 DSR，这里只把 `PtyWrite` 排队，
/// 由 UI 层回写给连接。
#[derive(Clone, Default)]
struct EventQueue {
    out: Arc<Mutex<Vec<u8>>>,
}

impl EventListener for EventQueue {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(text) = event {
            self.out.lock().unwrap().extend_from_slice(text.as_bytes());
        }
    }
}

/// 可见格子的字符区间与默认前景标记：`(cell_start, cell_end, col, width, default_fg)`。
type CellOffset = (usize, usize, u16, u16, bool);

/// 可见行文本及其格子偏移表。
type HighlightRow = (String, Vec<CellOffset>);

pub struct Term {
    term: AlacTerm<EventQueue>,
    parser: Processor,
    events: EventQueue,
    cols: u16,
    rows: u16,
    dirty: bool,
    highlight_scheme: HighlightScheme,
    /// 内容/视口版本：write、scroll、resize 时递增。
    highlight_rev: u64,
    /// 缓存对应的版本。
    highlight_cache_rev: u64,
    /// 可见区着色结果 `(row, start_col, end_col, rgb)`。
    highlight_cache: Vec<(u16, u16, u16, u32)>,
}

// ---- 颜色解析（MobaXterm 22.1 调色板，与 C# `TerminalTheme` 1:1） ----

/// 终端背景、前景与光标色（C# `TerminalTheme.Background/Foreground/Cursor`）。
const THEME_BG: u32 = 0x1c1c1c;
const THEME_FG: u32 = 0xececec;
const THEME_CURSOR: u32 = 0xb4b4c0;

/// 基础 16 色（C# `TerminalTheme.CreateMobaXtermTheme()`）。
/// 品红两档取用户 MobaXterm.ini 覆盖值 #ff4dff / #ff7dff。
const ANSI16: [u32; 16] = [
    0x000000, 0xff6060, 0x60ff60, 0xffff36, 0x6060ff, 0xff4dff, 0x36ffff, 0xececec, 0x363636,
    0xff8080, 0x80ff80, 0xffff80, 0x8080ff, 0xff7dff, 0x80ffff, 0xffffff,
];

fn xterm256(i: u8) -> u32 {
    let i = i as usize;
    if i < 16 {
        return ANSI16[i];
    }
    if i < 232 {
        let n = i - 16;
        let comp = |x: usize| if x == 0 { 0u32 } else { 55 + 40 * x as u32 };
        (comp(n / 36) << 16) | (comp((n / 6) % 6) << 8) | comp(n % 6)
    } else {
        let g = 8 + 10 * (i - 232);
        g as u32 * 0x010101
    }
}

fn rgb_u32(r: u8, g: u8, b: u8) -> u32 {
    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}

fn default_named(idx: usize) -> u32 {
    match idx {
        0..=15 => ANSI16[idx],
        256 => THEME_FG,                           // Foreground
        257 => THEME_BG,                           // Background
        258 => THEME_CURSOR,                       // Cursor
        259..=266 => ANSI16[idx - 259] & 0x7f7f7f, // dim 变体近似
        267 => 0xffffff,                           // BrightForeground
        268 => THEME_FG & 0x7f7f7f,                // DimForeground
        _ => THEME_BG,
    }
}

fn resolve_color(c: Color, colors: &Colors) -> u32 {
    match c {
        Color::Spec(rgb) => rgb_u32(rgb.r, rgb.g, rgb.b),
        Color::Indexed(i) => xterm256(i),
        Color::Named(n) => {
            let idx = n as usize;
            if let Some(rgb) = colors[idx] {
                rgb_u32(rgb.r, rgb.g, rgb.b)
            } else {
                default_named(idx)
            }
        }
    }
}

impl Term {
    pub fn new(cols: u16, rows: u16, scrollback: u32) -> Self {
        assert!(cols > 0 && rows > 0, "cols/rows must be > 0");
        let config = Config {
            scrolling_history: scrollback as usize,
            ..Default::default()
        };
        let size = ViewSize {
            cols: cols as usize,
            rows: rows as usize,
        };
        let events = EventQueue::default();
        let term = AlacTerm::new(config, &size, events.clone());
        let parser = Processor::new();
        Self {
            term,
            parser,
            events,
            cols,
            rows,
            dirty: false,
            highlight_scheme: HighlightScheme::Default,
            highlight_rev: 0,
            highlight_cache_rev: u64::MAX,
            highlight_cache: Vec::new(),
        }
    }

    /// 写入终端字节流（VTE 解析进 grid）。唯一数据入口。
    pub fn write(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        self.dirty = true;
        self.highlight_rev = self.highlight_rev.wrapping_add(1);
    }

    /// 取走待回写给 PTY 的应答字节（DSR 等）；无应答返回空。
    pub fn take_pty_writes(&self) -> Vec<u8> {
        std::mem::take(&mut *self.events.out.lock().unwrap())
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        if cols == 0 || rows == 0 {
            return;
        }
        if (cols, rows) == (self.cols, self.rows) {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        self.dirty = true;
        self.highlight_rev = self.highlight_rev.wrapping_add(1);
        self.term.resize(ViewSize {
            cols: cols as usize,
            rows: rows as usize,
        });
    }

    /// 滚动回滚：正值=向上（看历史），负值=向下，Scroll::Bottom 语义由库内钳位。
    pub fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
        self.dirty = true;
        self.highlight_rev = self.highlight_rev.wrapping_add(1);
    }

    /// 取走 dirty 标记（渲染缓存失效）。
    pub fn take_dirty(&mut self) -> bool {
        let d = self.dirty;
        self.dirty = false;
        d
    }

    pub fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    /// 当前视口可见区逐格快照（顶行起、逐行逐列）。
    pub fn visible_lines(&self) -> Vec<Vec<CellInfo>> {
        let grid = self.term.grid();
        let mut out: Vec<Vec<CellInfo>> = Vec::new();
        let mut cur: Vec<CellInfo> = Vec::new();
        for e in grid.display_iter() {
            if e.point.column.0 == 0 && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            let c = e.cell;
            let width = if c.flags.contains(Flags::WIDE_CHAR) {
                2
            } else if c.flags.contains(Flags::WIDE_CHAR_SPACER)
                || c.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
            {
                0
            } else {
                1
            };
            cur.push(CellInfo {
                ch: c.c,
                width,
                fg: resolve_color(c.fg, self.term.colors()),
                bg: resolve_color(c.bg, self.term.colors()),
                underline: c.flags.contains(Flags::UNDERLINE),
            });
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    /// 可见区文本（宽字符占位格跳过，行尾空白去掉）——golden 比对用。
    pub fn visible_text(&self) -> Vec<String> {
        self.visible_lines()
            .iter()
            .map(|row| {
                let mut s: String = row.iter().filter(|c| c.width > 0).map(|c| c.ch).collect();
                while s.ends_with(' ') {
                    s.pop();
                }
                s
            })
            .collect()
    }

    /// 回滚区 + 可见区的纯文本：行尾空格去掉、末尾空白行省略、`\n` 连接。
    /// 宏 Wait 步骤的输出匹配与回放捕获用（C# `TerminalControl` 文本导出对等）。
    pub fn transcript(&self) -> String {
        let grid = self.term.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let cols = grid.columns();
        let mut lines: Vec<String> = Vec::new();
        for line in top..=bottom {
            let mut s = String::new();
            for col in 0..cols {
                let cell = &grid[Line(line)][Column(col)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                    || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                s.push(cell.c);
            }
            while s.ends_with(' ') {
                s.pop();
            }
            lines.push(s);
        }
        while matches!(lines.last(), Some(l) if l.trim().is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }

    /// 空格子默认背景色（模板格 bg，随 OSC 11 等动态设置联动）。
    pub fn default_bg(&self) -> u32 {
        resolve_color(self.term.grid().cursor.template.bg, self.term.colors())
    }

    /// 默认前景色（高亮绘制时用于还原不参与着色的字符）。
    pub fn default_fg(&self) -> u32 {
        resolve_color(self.term.grid().cursor.template.fg, self.term.colors())
    }

    /// 当前语法高亮方案。
    pub fn highlight_scheme(&self) -> HighlightScheme {
        self.highlight_scheme
    }

    /// 切换高亮方案；清缓存并在下次读取时按当前可见区重算。
    pub fn set_highlight_scheme(&mut self, scheme: HighlightScheme) {
        self.highlight_scheme = scheme;
        self.highlight_cache.clear();
        self.highlight_cache_rev = u64::MAX;
        self.highlight_rev = self.highlight_rev.wrapping_add(1);
    }

    /// 可见区语法高亮格子：`(row, start_col, end_col, rgb)`。
    ///
    /// 只覆盖默认前景色的格子；显式 ANSI 前景、备用屏均不着色。
    /// 结果按 `highlight_rev` 缓存，视口或内容变化后按当前可见行重算。
    pub fn highlight_cells(&mut self) -> Vec<(u16, u16, u16, u32)> {
        let active = !matches!(
            self.highlight_scheme,
            HighlightScheme::Default | HighlightScheme::PerLine
        ) && !self.term.mode().contains(TermMode::ALT_SCREEN);
        if !active {
            self.highlight_cache.clear();
            self.highlight_cache_rev = self.highlight_rev;
            return Vec::new();
        }
        if self.highlight_cache_rev == self.highlight_rev {
            return self.highlight_cache.clone();
        }

        let scheme = self.highlight_scheme;
        let mut out: Vec<(u16, u16, u16, u32)> = Vec::new();
        for (row, (text, cells)) in self.visible_rows_with_offsets().iter().enumerate() {
            let spans = find_spans(text, scheme);
            if spans.is_empty() {
                continue;
            }
            for span in &spans {
                // 同一命中内相邻格子合并为一段，减少绘制条目。
                let mut run: Option<(u16, u16)> = None;
                for &(start, end, col, width, default_fg) in cells {
                    if !default_fg || start >= span.end || end <= span.start {
                        continue;
                    }
                    match run {
                        Some((s, e)) if e == col => run = Some((s, col + width)),
                        Some((s, e)) => {
                            out.push((row as u16, s, e, span.color));
                            run = Some((col, col + width));
                        }
                        None => run = Some((col, col + width)),
                    }
                }
                if let Some((s, e)) = run {
                    out.push((row as u16, s, e, span.color));
                }
            }
        }
        self.highlight_cache = out.clone();
        self.highlight_cache_rev = self.highlight_rev;
        out
    }

    /// 可见区逐行文本与格子字符偏移表：`(cell_start, cell_end, col, width, 默认前景)`。
    fn visible_rows_with_offsets(&self) -> Vec<HighlightRow> {
        let grid = self.term.grid();
        let mut rows: Vec<HighlightRow> = Vec::new();
        let mut text = String::new();
        let mut text_len = 0usize;
        let mut cells: Vec<CellOffset> = Vec::new();
        for e in grid.display_iter() {
            if e.point.column.0 == 0 && !cells.is_empty() {
                rows.push((std::mem::take(&mut text), std::mem::take(&mut cells)));
                text_len = 0;
            }
            let c = e.cell;
            let col = e.point.column.0 as u16;
            let start = text_len;
            let width = if c.flags.contains(Flags::WIDE_CHAR) {
                2
            } else if c.flags.contains(Flags::WIDE_CHAR_SPACER)
                || c.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
            {
                0
            } else {
                1
            };
            if width > 0 {
                text.push(c.c);
                text_len += 1;
            }
            cells.push((
                start,
                text_len,
                col,
                width,
                matches!(c.fg, Color::Named(NamedColor::Foreground)),
            ));
        }
        if !cells.is_empty() {
            rows.push((text, cells));
        }
        rows
    }

    pub fn cursor(&self) -> CursorState {
        let content = self.term.renderable_content();
        let off = self.term.grid().display_offset() as i32;
        let row = content.cursor.point.line.0 + off;
        let col = content.cursor.point.column.0 as i32;
        let visible = content.cursor.shape != CursorShape::Hidden
            && (0..self.rows as i32).contains(&row)
            && (0..self.cols as i32).contains(&col);
        CursorState {
            col: col.clamp(0, (self.cols - 1) as i32) as u16,
            row: row.clamp(0, (self.rows - 1) as i32) as u16,
            visible,
        }
    }

    /// 跨回滚区查找：大小写不敏感、按行匹配、不跨行拼接。
    ///
    /// 返回 `(hits, truncated)`；命中数达到 `limit` 后若仍有剩余命中，
    /// `truncated = true`（调用方在计数后追加 `+`）。
    pub fn search(&self, needle: &str, limit: usize) -> (Vec<SearchMatch>, bool) {
        let needle: Vec<char> = needle.chars().collect();
        if needle.is_empty() || limit == 0 {
            return (Vec::new(), false);
        }
        let grid = self.term.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let cols = grid.columns();
        let mut hits: Vec<SearchMatch> = Vec::new();
        let mut truncated = false;

        'outer: for line in top..=bottom {
            let mut cells: Vec<(char, u16, u16)> = Vec::with_capacity(cols);
            for col in 0..cols {
                let cell = &grid[Line(line)][Column(col)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                    || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let width = if cell.flags.contains(Flags::WIDE_CHAR) {
                    2
                } else {
                    1
                };
                cells.push((cell.c, col as u16, width));
            }
            // 行尾空格不参与匹配（终端 buffer 右侧以空格填充）。
            while matches!(cells.last(), Some((c, _, _)) if *c == ' ') {
                cells.pop();
            }
            if cells.len() < needle.len() {
                continue;
            }
            for i in 0..=(cells.len() - needle.len()) {
                if !needle
                    .iter()
                    .enumerate()
                    .all(|(k, want)| char_eq_fold(cells[i + k].0, *want))
                {
                    continue;
                }
                if hits.len() >= limit {
                    truncated = true;
                    break 'outer;
                }
                let last = cells[i + needle.len() - 1];
                hits.push(SearchMatch {
                    line,
                    start: cells[i].1,
                    end: last.1 + last.2,
                });
            }
        }
        (hits, truncated)
    }

    /// 把绝对行号滚到可见区中部；超出回滚范围时钳位。
    pub fn scroll_to_line(&mut self, line: i32) {
        let history = self.term.grid().history_size() as i32;
        let offset = (self.rows as i32 / 2) - line;
        let offset = offset.clamp(0, history);
        let current = self.term.grid().display_offset() as i32;
        self.scroll(offset - current);
    }

    pub fn display_offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    /// 回滚历史行数（不含可见区）。
    pub fn history_size(&self) -> usize {
        self.term.history_size()
    }

    /// 「重置终端输出」（C# `Terminal.Reset()`，RIS）：颜色/模式/光标与缓冲区
    /// 全部回到初始状态。通过写 RIS 控制序列触发，避免依赖 alacritty 的私有重置接口。
    pub fn reset_output(&mut self) {
        self.write(b"\x1bc");
    }

    /// 「清除终端回滚」（C#：`Buffer.ClearScrollback()` + `Terminal.Clear()`）：
    /// 丢弃回滚历史并清空当前屏，终端颜色/模式/光标不动。
    pub fn clear_scrollback_and_screen(&mut self) {
        // `Grid::reset` 清历史、把光标/显示偏移归零并重置可见行，等价于
        // ClearScrollback + Clear；写 ANSI 2J/H 会在重置后的网格上多留一行历史。
        self.term.grid_mut().reset::<Color>();
        self.dirty = true;
        self.highlight_rev = self.highlight_rev.wrapping_add(1);
    }

    /// 把回滚偏移设到 `offset`（0 = 跟随底部，`history_size()` = 最顶部）；超出会钳位。
    pub fn scroll_to_offset(&mut self, offset: usize) {
        let target = offset.min(self.history_size()) as i32;
        let current = self.display_offset() as i32;
        self.scroll(target - current);
    }
}

/// 单字符大小写折叠比较；多字符展开（如 `ß`）按不等处理。
fn char_eq_fold(a: char, b: char) -> bool {
    if a == b {
        return true;
    }
    let mut al = a.to_lowercase();
    let mut bl = b.to_lowercase();
    match (al.next(), bl.next(), al.next(), bl.next()) {
        (Some(x), Some(y), None, None) => x == y,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{Term, default_named};

    /// 调色板与 C# `TerminalTheme` 1:1：默认前景/背景/光标与基础 16 色。
    #[test]
    fn palette_matches_mobaxterm_theme() {
        assert_eq!(default_named(256), 0xececec, "Foreground");
        assert_eq!(default_named(257), 0x1c1c1c, "Background");
        assert_eq!(default_named(258), 0xb4b4c0, "Cursor");
        assert_eq!(default_named(0), 0x000000);
        assert_eq!(default_named(1), 0xff6060);
        assert_eq!(default_named(4), 0x6060ff);
        assert_eq!(default_named(5), 0xff4dff, "用户 ini 覆盖的品红");
        assert_eq!(default_named(8), 0x363636);
        assert_eq!(default_named(13), 0xff7dff, "用户 ini 覆盖的亮品红");
        assert_eq!(default_named(15), 0xffffff);
        let term = Term::new(4, 2, 0);
        assert_eq!(term.default_bg(), 0x1c1c1c);
        assert_eq!(term.default_fg(), 0xececec);
    }

    #[test]
    fn transcript_joins_history_and_drops_trailing_blanks() {
        let mut term = Term::new(20, 3, 100);
        for i in 0..6 {
            term.write(format!("line {i}\r\n").as_bytes());
        }
        let text = term.transcript();
        assert!(text.contains("line 0"), "回滚区仍应包含: {text}");
        assert!(text.contains("line 5"));
        assert!(!text.ends_with("\n\n"), "末尾空行应省略: {text:?}");
    }

    #[test]
    fn search_is_case_insensitive_and_keeps_scrollback() {
        let mut term = Term::new(20, 4, 100);
        term.write(b"first HELLO\r\nsecond hello\r\nthird\r\n");
        let (hits, truncated) = term.search("hello", 10_000);
        assert!(!truncated);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].line, 0);
        assert_eq!((hits[0].start, hits[0].end), (6, 11));
        assert_eq!(hits[1].line, 1);
    }

    #[test]
    fn search_reports_truncation_and_handles_cjk() {
        let mut term = Term::new(20, 4, 100);
        term.write("中文中文\r\n".as_bytes());
        let (hits, _) = term.search("中文", 1);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].start, hits[0].end), (0, 4), "两个宽字符覆盖 4 格");
        let (hits, truncated) = term.search("中文", 1);
        assert!(truncated, "命中数超过 limit 必须标记截断");
        let _ = hits;
    }

    #[test]
    fn highlighted_keyword_bytes_keep_text() {
        let mut h = comtool_zmodem::KeywordHighlighter::new();
        let bytes = h.transform(b"success connected allowed\n");
        let mut term = Term::new(60, 4, 100);
        term.write(&bytes);
        assert_eq!(term.visible_text()[0], "success connected allowed");
    }

    #[test]
    fn keyword_sgr_does_not_change_text() {
        let mut term = Term::new(60, 4, 100);
        let bytes = b"\x1b[38;2;126;231;135msuccess\x1b[39m \x1b[38;2;255;255;102mwarning\x1b[39m\r\n";
        term.write(bytes);
        assert_eq!(term.visible_text()[0], "success warning");
    }

    #[test]
    fn url_underline_flag_survives_to_cells() {
        let mut h = comtool_zmodem::KeywordHighlighter::new();
        let bytes = h.transform(b"see https://example.com/a b\r\n");
        let mut term = Term::new(60, 4, 100);
        term.write(&bytes);
        let line = &term.visible_lines()[0];
        let underlined: Vec<char> = line.iter().filter(|c| c.underline).map(|c| c.ch).collect();
        assert_eq!(
            underlined.iter().collect::<String>(),
            "https://example.com/a",
            "只有 URL 段带下划线: {underlined:?}"
        );
    }

    /// 宽字符的起始/结束偏移以 `char` 计，占位格宽度 0 且不推进文本偏移：
    /// 你(0..1, 列 0, 宽 2)、占位(1..1, 列 1, 宽 0)、好(1..2, 列 2, 宽 2)、
    /// 占位(2..2, 列 3, 宽 0)、a(2..3, 列 4, 宽 1)。
    /// 固定 `visible_rows_with_offsets` 的不变量，供递增计数重构回归。
    #[test]
    fn visible_rows_offsets_advance_with_wide_chars() {
        let mut term = Term::new(6, 3, 100);
        term.write("你好a\r\n".as_bytes());
        let rows = term.visible_rows_with_offsets();
        let cells = &rows[0].1;
        let cell = |i: usize| (cells[i].0, cells[i].1, cells[i].2, cells[i].3);
        assert_eq!(cell(0), (0, 1, 0, 2), "你：偏移 0..1，列 0，宽 2");
        assert_eq!(cell(1), (1, 1, 1, 0), "你 的占位格：偏移不前进");
        assert_eq!(cell(2), (1, 2, 2, 2), "好：偏移 1..2，列 2，宽 2");
        assert_eq!(cell(3), (2, 2, 3, 0), "好 的占位格：偏移不前进");
        assert_eq!(cell(4), (2, 3, 4, 1), "a：偏移 2..3，列 4，宽 1");
    }

    #[test]
    fn highlight_recolors_only_default_foreground() {
        let mut term = Term::new(40, 6, 100);
        term.set_highlight_scheme(crate::HighlightScheme::ErrorWarning);
        term.write(b"error occurred\r\n");
        term.write(b"\x1b[31mred error\x1b[0m\r\n");
        term.write(b"plain line\r\n");

        let cells = term.highlight_cells();
        let row0: Vec<_> = cells.iter().filter(|c| c.0 == 0).collect();
        assert!(!row0.is_empty(), "第一行 error 必须着色");
        let row1: Vec<_> = cells.iter().filter(|c| c.0 == 1).collect();
        assert!(row1.is_empty(), "显式 ANSI 前景不得覆盖: {row1:?}");
    }

    #[test]
    fn switching_scheme_recolors_existing_lines() {
        let mut term = Term::new(40, 6, 100);
        term.write(b"error: failed\r\n# shell comment\r\n");
        assert!(term.highlight_cells().is_empty(), "默认方案不着色");

        term.set_highlight_scheme(crate::HighlightScheme::UnixShell);
        assert!(
            term.highlight_cells().iter().any(|c| c.3 == 0x60ff60),
            "注释整行变绿"
        );

        term.set_highlight_scheme(crate::HighlightScheme::Default);
        assert!(term.highlight_cells().is_empty(), "切回默认清空");
    }

    #[test]
    fn cjk_span_covers_two_cells() {
        let mut term = Term::new(40, 6, 100);
        term.set_highlight_scheme(crate::HighlightScheme::ErrorWarning);
        term.write("错误 error\r\n".as_bytes());
        let cells = term.highlight_cells();
        let error = cells.iter().find(|c| c.1 == 5).expect("error 起点第 5 格");
        assert_eq!((error.1, error.2), (5, 10), "宽字符占 4 格 + 空格");
    }

    #[test]
    fn cache_invalidates_after_scroll() {
        let mut term = Term::new(20, 3, 100);
        term.set_highlight_scheme(crate::HighlightScheme::ErrorWarning);
        term.write(b"error a\r\nerror b\r\nerror c\r\n");
        term.write(b"plain\r\nplain\r\nplain\r\n");
        assert!(term.highlight_cells().is_empty(), "底部三行无错误");

        term.scroll_to_line(-1);
        assert!(
            !term.highlight_cells().is_empty(),
            "滚动后必须按新的可见行重算，不能返回旧缓存"
        );
    }

    #[test]
    fn alt_screen_is_not_colored() {
        let mut term = Term::new(40, 6, 100);
        term.set_highlight_scheme(crate::HighlightScheme::ErrorWarning);
        term.write(b"\x1b[?1049h");
        term.write(b"error in vim\r\n");
        assert!(term.highlight_cells().is_empty());
        term.write(b"\x1b[?1049l");
    }

    #[test]
    fn reset_output_returns_to_initial_screen() {
        let mut term = Term::new(20, 3, 100);
        term.write(b"hello\r\nworld\r\n");
        assert!(term.visible_text()[0].contains("hello"));
        term.reset_output();
        assert!(
            term.visible_text().iter().all(|line| line.trim().is_empty()),
            "RIS 后可见区应为空: {:?}",
            term.visible_text()
        );
    }

    #[test]
    fn clear_scrollback_and_screen_drops_history() {
        let mut term = Term::new(20, 3, 100);
        for i in 0..20 {
            term.write(format!("line {i}\r\n").as_bytes());
        }
        assert!(term.history_size() > 0);
        term.clear_scrollback_and_screen();
        assert_eq!(term.history_size(), 0, "回滚历史必须清空");
        assert!(
            term.visible_text().iter().all(|line| line.trim().is_empty()),
            "当前屏必须清空: {:?}",
            term.visible_text()
        );
    }

    #[test]
    fn scroll_to_offset_clamps_to_history() {
        let mut term = Term::new(20, 4, 100);
        for i in 0..40 {
            term.write(format!("line {i}\r\n").as_bytes());
        }
        let history = term.history_size();
        assert!(history > 0);
        term.scroll_to_offset(2);
        assert_eq!(term.display_offset(), 2);
        term.scroll_to_offset(history + 50);
        assert_eq!(term.display_offset(), history);
        term.scroll_to_offset(0);
        assert_eq!(term.display_offset(), 0);
    }

    #[test]
    fn scroll_to_line_moves_history_into_view() {
        let mut term = Term::new(20, 4, 100);
        for i in 0..40 {
            term.write(format!("line {i}\r\n").as_bytes());
        }
        let (hits, _) = term.search("line 5", 10);
        let target = hits[0].line;
        assert!(target < 0, "该行应已滚入历史: {target}");
        term.scroll_to_line(target);
        let offset = term.display_offset();
        assert!(offset > 0, "必须滚入历史区");
        assert!(
            (0..4).any(|row| term.visible_text()[row].contains("line 5")),
            "目标行必须可见: {:?}",
            term.visible_text()
        );
    }
}
