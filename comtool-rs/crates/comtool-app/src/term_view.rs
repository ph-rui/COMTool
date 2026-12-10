//! 终端视口：FrameDraw → egui 直绘（bg 填充 → glyph → 光标条 → 选区高亮）
//! + 键输入 / 滚轮回滚 / 拖拽选区 / Ctrl+C 中断 / Ctrl+Shift+C 复制。
//!
//! 几何约定与 CPU 光栅（comtool_term::rasterize）完全一致：
//! - 行高 = ascent + descent + lineGap（C# `FormattedText.Height`），字形按
//!   `size_px` 落字（egui 的 FontId 字号是 em 大小，不是行高）；
//! - 基线 = 行顶 + ascent + lineGap/2（C# `FormattedText.Baseline`），每个字形按
//!   各自 face 的 galley 基线回退到这条共享基线，因此中英混排同一行时拉丁与 CJK
//!   不再各按自身 ascent 落字；
//! - CJK 宽字符的 dy 由 CjkOffset（ab_glyph/ttf-parser 探针）给出，与 C# 同式；
//! - 字体族名取自 FontSet 加载时的系统族名（egui system_fonts 按需加载，
//!   与探针同一字体文件）；GPU 路径与 CPU 光栅的一致性由 T10/T11 截图对照。

use comtool_core::macros::MacroRecorder;
use comtool_term::{FontSet, Key, Modifiers, RasterMetrics, build_frame};

use crate::glyph_atlas::{AtlasEntry, GlyphKey};
use crate::macro_ui::{now_ms, record_key_name, text_is_recordable};
use crate::tabs::{SelAnchor, SelMode, Selection, Tab};

/// 由主字体度量推出单元几何（cell 宽 = '0' 前进宽度，行高含 lineGap，
/// 基线 = ascent + lineGap/2），与 C# 版的 `FormattedText` 同一约定。
pub fn raster_metrics(fonts: &FontSet) -> RasterMetrics {
    let m = fonts.metrics(fonts.primary());
    RasterMetrics {
        char_w: m.char_width_px,
        char_h: m.line_height_px,
        size_px: m.size_px,
        baseline_px: m.baseline_px,
    }
}

/// 共享基线落字：返回 galley 顶部绘制原点 y，使该字形的基线落在
/// `row_top + baseline_px + dy`。`galley_baseline` 取自 epaint 单行 galley 的
/// `Glyph::pos.y`（该 face 的 ascent，已按物理像素取整）。
///
/// 逐字 `Align2::LEFT_TOP` 会让每个字形按自身 face 的 ascent 落基线：
/// Consolas 14.5px 的 ascent 约 10.77（取整 11），Microsoft YaHei UI 约 14.73
/// （取整 15），同一行 CJK 因此比拉丁低约 4px。改为共享基线后，
/// CJK 只按 `CjkOffset` 的 dy 做单元格内居中。
fn glyph_origin_y(row_top: f32, baseline_px: f32, dy: f32, galley_baseline: f32) -> f32 {
    row_top + baseline_px + dy - galley_baseline
}

/// 把图集条目落成落在整数设备像素上的纹理四边形。
fn push_glyph_quad(mesh: &mut egui::Mesh, entry: &AtlasEntry, pen: egui::Pos2, ppp: f32) {
    let x = (pen.x * ppp).floor() + entry.offset_px[0] as f32;
    let y = (pen.y * ppp).floor() + entry.offset_px[1] as f32;
    let rect = egui::Rect::from_min_size(
        egui::pos2(x / ppp, y / ppp),
        egui::vec2(
            entry.size_px[0] as f32 / ppp,
            entry.size_px[1] as f32 / ppp,
        ),
    );
    mesh.add_rect_with_uv(rect, entry.uv, egui::Color32::WHITE);
}

/// 字形所在查找命中行的底色；无命中返回 `None`（用单元格底色）。
fn find_highlight_bg(
    row: u16,
    col: u16,
    rows: &[(u16, u16, u16, bool)],
    hit: egui::Color32,
    current: egui::Color32,
) -> Option<u32> {
    rows.iter()
        .find(|(r, start, end, _)| *r == row && col >= *start && col < *end)
        .map(|(_, _, _, is_current)| {
            let c = if *is_current { current } else { hit };
            ((c.r() as u32) << 16) | ((c.g() as u32) << 8) | c.b() as u32
        })
}

fn egui_mods(m: &egui::Modifiers) -> Modifiers {
    Modifiers {
        ctrl: m.ctrl,
        alt: m.alt,
        shift: m.shift,
    }
}

fn egui_special_key(k: egui::Key) -> Option<Key> {
    Some(match k {
        egui::Key::ArrowLeft => Key::Left,
        egui::Key::ArrowRight => Key::Right,
        egui::Key::ArrowUp => Key::Up,
        egui::Key::ArrowDown => Key::Down,
        egui::Key::Home => Key::Home,
        egui::Key::End => Key::End,
        egui::Key::PageUp => Key::PageUp,
        egui::Key::PageDown => Key::PageDown,
        egui::Key::Backspace => Key::Backspace,
        egui::Key::Delete => Key::Delete,
        egui::Key::Insert => Key::Insert,
        egui::Key::Enter => Key::Enter,
        egui::Key::Escape => Key::Esc,
        egui::Key::Tab => Key::Tab,
        egui::Key::F1 => Key::F(1),
        egui::Key::F2 => Key::F(2),
        egui::Key::F3 => Key::F(3),
        egui::Key::F4 => Key::F(4),
        egui::Key::F5 => Key::F(5),
        egui::Key::F6 => Key::F(6),
        egui::Key::F7 => Key::F(7),
        egui::Key::F8 => Key::F(8),
        egui::Key::F9 => Key::F(9),
        egui::Key::F10 => Key::F(10),
        egui::Key::F11 => Key::F(11),
        egui::Key::F12 => Key::F(12),
        _ => return None,
    })
}

fn egui_letter(k: egui::Key) -> Option<char> {
    match k {
        egui::Key::A => Some('a'),
        egui::Key::B => Some('b'),
        egui::Key::C => Some('c'),
        egui::Key::D => Some('d'),
        egui::Key::E => Some('e'),
        egui::Key::F => Some('f'),
        egui::Key::G => Some('g'),
        egui::Key::H => Some('h'),
        egui::Key::I => Some('i'),
        egui::Key::J => Some('j'),
        egui::Key::K => Some('k'),
        egui::Key::L => Some('l'),
        egui::Key::M => Some('m'),
        egui::Key::N => Some('n'),
        egui::Key::O => Some('o'),
        egui::Key::P => Some('p'),
        egui::Key::Q => Some('q'),
        egui::Key::R => Some('r'),
        egui::Key::S => Some('s'),
        egui::Key::T => Some('t'),
        egui::Key::U => Some('u'),
        egui::Key::V => Some('v'),
        egui::Key::W => Some('w'),
        egui::Key::X => Some('x'),
        egui::Key::Y => Some('y'),
        egui::Key::Z => Some('z'),
        egui::Key::Num0 => Some('0'),
        egui::Key::Num1 => Some('1'),
        egui::Key::Num2 => Some('2'),
        egui::Key::Num3 => Some('3'),
        egui::Key::Num4 => Some('4'),
        egui::Key::Num5 => Some('5'),
        egui::Key::Num6 => Some('6'),
        egui::Key::Num7 => Some('7'),
        egui::Key::Num8 => Some('8'),
        egui::Key::Num9 => Some('9'),
        egui::Key::Space => Some(' '),
        _ => None,
    }
}

fn pos_to_cell(pos: egui::Pos2, rect: egui::Rect, m: &RasterMetrics) -> Option<(u16, u16)> {
    let x = (pos.x - rect.min.x) / m.char_w;
    let y = (pos.y - rect.min.y) / m.char_h;
    if x < 0.0 || y < 0.0 {
        return None;
    }
    Some((x as u16, y as u16))
}

/// 词字符：Unicode 字母数字，加上终端里常见于路径/URL 的符号。
///
/// 双击时连续的同组字符算一个词；空格、引号、括号、`| ; * ? # $ % + = [ ] { } < > !`
/// 等都是分隔符。这样 `/home/zlgmcu/tftp_dir`、`root@imx95evk:/tmp`、
/// `192.168.1.10:8080`、`ser128k.bin` 都能整段选中（对齐 MobaXterm）。
fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | '~' | ':' | '@' | '\\')
}

/// 行内某列所在的词，返回闭区间列号；该列不是词字符或落在行尾之外时返回 `None`。
///
/// 列宽规则与 `Tab::selection_text` 一致：ASCII 占 1 列，其余字符占 2 列。
fn word_span(line: &str, col: u16) -> Option<(u16, u16)> {
    let mut spans: Vec<(u16, u16, char)> = Vec::new();
    let mut start = 0u16;
    for ch in line.chars() {
        let width = if ch.is_ascii() { 1 } else { 2 };
        spans.push((start, start + width - 1, ch));
        start += width;
    }
    let hit = spans.iter().position(|(a, b, _)| *a <= col && col <= *b)?;
    if !is_word_char(spans[hit].2) {
        return None;
    }
    let mut first = hit;
    let mut last = hit;
    while first > 0 && is_word_char(spans[first - 1].2) {
        first -= 1;
    }
    while last + 1 < spans.len() && is_word_char(spans[last + 1].2) {
        last += 1;
    }
    Some((spans[first].0, spans[last].1))
}

/// 选区落定（拖拽松开或双击选词）后直接写剪贴板；空选区不覆盖剪贴板内容。
fn copy_selection(ctx: &egui::Context, tab: &Tab) {
    if let Some(text) = tab.selection_text()
        && !text.is_empty()
    {
        ctx.copy_text(text);
    }
}

/// 某格是否落在当前选区内（用于判断双击/三击后的拖动是否按词/按行继续）。
fn selection_contains(sel: Selection, cell: (u16, u16)) -> bool {
    sel.cols(cell.1)
        .is_some_and(|(c0, c1)| cell.0 >= c0 && cell.0 <= c1)
}

/// 按双击（词）/三击（行）建立的锚点，把选区扩展到指针所在格。
///
/// 词模式跨行时首行从锚点词首到行尾、末行从行首到指针词尾，中间整行；
/// 行模式整行选取（行内容由 `visible_text` 去尾空格）。列宽规则与
/// `Tab::selection_text` 一致：ASCII 1 列、其余 2 列。
fn extend_selection(tab: &Tab, anchor: SelAnchor, cell: (u16, u16)) -> Selection {
    let (col, row) = cell;
    let (cols, _) = tab.term.size();
    match anchor.mode {
        SelMode::Char => Selection {
            anchor: (col, row),
            end: (col, row),
        },
        SelMode::Word => {
            let (aw0, aw1) = anchor.word;
            let pointer = tab
                .term
                .visible_text()
                .get(row as usize)
                .and_then(|line| word_span(line, col))
                .unwrap_or((col, col));
            if row == anchor.row {
                Selection {
                    anchor: (aw0.min(pointer.0), row),
                    end: (aw1.max(pointer.1), row),
                }
            } else if row > anchor.row {
                Selection {
                    anchor: (aw0, anchor.row),
                    end: (pointer.1, row),
                }
            } else {
                Selection {
                    anchor: (aw1, anchor.row),
                    end: (pointer.0, row),
                }
            }
        }
        SelMode::Line => {
            let last = cols.saturating_sub(1);
            if row >= anchor.row {
                Selection {
                    anchor: (0, anchor.row),
                    end: (last, row),
                }
            } else {
                Selection {
                    anchor: (last, anchor.row),
                    end: (0, row),
                }
            }
        }
    }
}

fn u32_to_color32(c: u32) -> egui::Color32 {
    egui::Color32::from_rgb(
        ((c >> 16) & 0xff) as u8,
        ((c >> 8) & 0xff) as u8,
        (c & 0xff) as u8,
    )
}

/// Ctrl+C 的中断路径。egui-winit 把 Ctrl+C（以及 Windows 的 Ctrl+Insert）
/// 转成 `Event::Copy` 并直接返回，不会产生 `Event::Key`，所以中断键只能在这个
/// 事件上还原。MobaXterm 里 Ctrl+C 始终是中断，复制走选中即复制、
/// Ctrl+Shift+C 或右键菜单。只读终端不下发任何输入。
fn interrupt_from_copy(tab: &mut Tab) {
    if !tab.read_only && !tab.stop_screen {
        tab.send_key(Key::Ctrl('c'), Modifiers::default());
    }
}

fn handle_key(ctx: &egui::Context, tab: &mut Tab, key: egui::Key, modifiers: &egui::Modifiers) {
    let mods = egui_mods(modifiers);
    // Ctrl+Shift+C：复制选区（MobaXterm/PuTTY 的复制键）。MobaXterm 选中文本即
    // 复制，Ctrl+C 始终是中断，因此这里无选区时也不回落到 ^C。
    if key == egui::Key::C && modifiers.ctrl && modifiers.shift && !modifiers.alt {
        if let Some(text) = tab.selection_text() {
            ctx.copy_text(text);
        }
        return;
    }
    // 停止屏（MobaXterm `SessionStoppedBehavior`）：只认 Enter / R / S，
    // 允许 Shift（大写），Ctrl/Alt 组合一律丢弃，不再往已断开的连接里写。
    if tab.stop_screen {
        if modifiers.ctrl || modifiers.alt {
            return;
        }
        match key {
            egui::Key::Enter => tab.stop_action = Some(crate::tabs::StopAction::Close),
            egui::Key::R => tab.stop_action = Some(crate::tabs::StopAction::Restart),
            egui::Key::S => tab.stop_action = Some(crate::tabs::StopAction::Save),
            _ => {}
        }
        return;
    }
    if key == egui::Key::Escape {
        tab.sel = None;
        tab.sel_anchor = None;
        return;
    }
    if let Some(sk) = egui_special_key(key) {
        tab.send_key(sk, mods);
        return;
    }
    // 字母/数字：Ctrl/Alt 组合发控制序列；无修饰的普通击键由 Event::Text
    // 携带（含 IME 中文），此处跳过避免重复发送
    if (modifiers.ctrl || modifiers.alt)
        && let Some(c) = egui_letter(key)
    {
        if modifiers.ctrl && !modifiers.alt {
            tab.send_key(Key::Ctrl(c), mods);
        } else {
            tab.send_key(Key::Char(c), mods);
        }
    }
}

/// 绘制活动 tab 的终端。input_enabled=false（对话框打开时）不消费输入事件。
/// 查找命中绘制参数：可见行命中 + 普通/当前底色。
pub struct Highlights<'a> {
    pub rows: &'a [(u16, u16, u16, bool)],
    pub hit: egui::Color32,
    pub current: egui::Color32,
}

/// 终端滚动条（C# `ApplyTerminalScrollBar`：宽 16、上下 16px 箭头按钮、
/// 轨道 `#ededed`、滑块 `#bdbdbd`）。颜色随明暗主题由调用方给出。
#[derive(Clone, Copy)]
pub struct ScrollStyle {
    pub track: egui::Color32,
    pub thumb: egui::Color32,
    pub arrow: egui::Color32,
}

/// 滚轮增量折算为滚动行数（C# `TerminalView.TakeWheelSteps`）。
///
/// 每单位滚 3 行；不足一行的余量记在 `residual` 里跨事件累积，换向时清零。
/// `unit_line` 为真表示 `delta_y` 已经是行数（winit 的 `LineDelta`），否则是
/// 逻辑像素，需按行高折算。行高非正或非有限时按下限 1px 处理。
fn wheel_lines(delta_y: f32, unit_line: bool, char_h: f32, residual: &mut f32) -> i32 {
    let char_h = if char_h.is_finite() { char_h.max(1.0) } else { 1.0 };
    let step = if unit_line { delta_y } else { delta_y / char_h } * 3.0;
    if *residual != 0.0 && step.signum() != residual.signum() {
        *residual = 0.0;
    }
    *residual += step;
    let n = residual.trunc();
    *residual -= n;
    n as i32
}

/// 滚动条宽度（C# `TerminalScrollBarWidth`）。
pub const SCROLLBAR_W: f32 = 16.0;

/// 终端网格左侧内边距：第 0 列字形（如 `C`、`W`、`l`）的字面本来就贴着
/// 单元格左缘，面板裁剪会把笔画切掉几个像素（Windows 全屏截图可见首字母缺半）。
pub const PAD_X: f32 = 4.0;

/// 终端光标颜色（C# `TerminalTheme.Cursor` = `#b4b4c0`）。
pub const CURSOR_COLOR: egui::Color32 = egui::Color32::from_rgb(0xb4, 0xb4, 0xc0);

/// 光标闪烁半周期（C# `TerminalView.CursorBlinkRate` 默认 530ms）。
pub const CURSOR_BLINK_MS: i64 = 530;

/// 终端持焦时独占的按键：Tab、方向键、Esc 不再驱动 egui 焦点导航。
///
/// 终端里这些都是远端输入（Tab 补全、方向键、Esc），不能用来在控件间移动焦点；
/// 焦点一旦移出终端，后续 Space/Enter 会被 egui 当作按钮点击。
const TERM_FOCUS_FILTER: egui::EventFilter = egui::EventFilter {
    tab: true,
    horizontal_arrows: true,
    vertical_arrows: true,
    escape: true,
};

/// 光标在 `time_ms` 时刻是否可见。
///
/// C# `TerminalView` 用 `DispatcherTimer` 每 `CursorBlinkRate` 翻转一次
/// `_cursorBlinkOn`；`OnLostFocus` 停止定时器并把 `_cursorBlinkOn` 置回 true，
/// 因此失焦（以及对话框占用键盘）时保持常亮。`blinking` 即“有焦点且可输入”。
fn cursor_blink_on(time_ms: i64, blinking: bool) -> bool {
    !blinking || (time_ms / CURSOR_BLINK_MS) % 2 == 0
}

/// 终端取焦策略：点击文字区取焦；没有任何控件持焦时也默认取焦；持焦期间
/// 装上 [`TERM_FOCUS_FILTER`]，让 Tab、方向键与 Esc 留在终端里。
///
/// 若不这么做，终端里按 Tab 补全会触发 egui 的焦点导航（终端自身从不取焦），
/// 焦点依次落到标题栏拖拽区、pin、最小化、关闭；随后的空格或回车会被当成
/// 按钮点击，表现为“打字误触 pin / 窗口最小化甚至关闭”。
fn take_terminal_focus(ui: &egui::Ui, resp: &egui::Response) {
    if resp.clicked() || ui.memory(|m| m.focused()).is_none() {
        resp.request_focus();
    }
    if ui.memory(|m| m.has_focus(resp.id)) {
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, TERM_FOCUS_FILTER));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_term(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    tab: &mut Tab,
    fonts: &FontSet,
    input_enabled: bool,
    highlights: &Highlights<'_>,
    mut record: Option<&mut MacroRecorder>,
    zoom: &mut Option<i32>,
    menu_state: &crate::term_menu::State,
    menu_actions: &mut Vec<crate::term_menu::Action>,
    atlas: Option<&mut crate::glyph_atlas::GlyphAtlas>,
    scroll: ScrollStyle,
) {
    let m = raster_metrics(fonts);

    // 1) 随可用区域调整网格列/行（显示滚动条时右侧让出 16px）
    //
    // 左侧留 PAD_X：首列字形贴单元格左缘，面板裁剪会切掉笔画（见常量注释）。
    let bar_w = if tab.scrollbar_visible {
        SCROLLBAR_W
    } else {
        0.0
    };
    let full_avail = ui.available_size_before_wrap();
    let full_right = ui.max_rect().right();
    let avail = egui::vec2((full_avail.x - bar_w).max(1.0), full_avail.y);
    let cols = (((avail.x - PAD_X) / m.char_w).floor() as u16).clamp(10, 300);
    let rows = ((avail.y / m.char_h).floor() as u16).clamp(3, 150);
    if tab.term.size() != (cols, rows) {
        tab.term.resize(cols, rows);
        if let Some(c) = tab.conn.as_ref() {
            c.resize(cols, rows);
        }
    }

    // 2) 输入事件（只读终端不把键盘输入送给远端；选择/复制/滚动仍可用）
    if input_enabled {
        let events = ctx.input(|i| i.events.clone());
        let mods_now = ctx.input(|i| i.modifiers);
        for ev in events {
            match ev {
                egui::Event::Text(s) => {
                    if !tab.read_only && !tab.stop_screen && !mods_now.ctrl && !mods_now.alt {
                        tab.send_text(&s);
                        // 录制旁路：文本事件与按键事件都会送进 recorder，
                        // 过滤规则与 C# FeedText 一致（保留 \t/\r，丢弃 \n 等）。
                        if text_is_recordable(&s)
                            && let Some(r) = record.as_deref_mut()
                        {
                            r.feed_text(&s, now_ms());
                        }
                    }
                }
                egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => {
                    // 按住不放也照发：Enter、退格、方向键只产生 `Event::Key`，
                    // 丢弃 `repeat` 会让按住只生效一次。无修饰的普通字符由
                    // `Event::Text` 携带，`handle_key` 对它们不发送，不会双发。
                    if !tab.read_only && pressed {
                        // 录制旁路：先记特殊键，再照旧发送。
                        if let Some(name) = record_key_name(key)
                            && let Some(r) = record.as_deref_mut()
                        {
                            r.feed_key(name, now_ms());
                        }
                        handle_key(ctx, tab, key, &modifiers);
                    }
                }
                egui::Event::MouseWheel { delta, unit, .. } => {
                    // Ctrl+滚轮：终端字号 ±1（C# AdjustTerminalFontSize：按 deltaY 符号
                    // ±1、钳制 [8,48]、全局生效、立即写 config），本帧内不滚动。
                    if mods_now.ctrl {
                        if delta.y > 0.0 {
                            *zoom = Some(1);
                        } else if delta.y < 0.0 {
                            *zoom = Some(-1);
                        }
                    } else {
                        let n = wheel_lines(
                            delta.y,
                            unit == egui::MouseWheelUnit::Line,
                            m.char_h,
                            &mut tab.wheel_residual,
                        );
                        if n != 0 {
                            tab.term.scroll(n);
                        }
                    }
                }
                egui::Event::Copy => interrupt_from_copy(tab),
                egui::Event::Paste(s) if !tab.read_only && !tab.stop_screen => {
                    tab.send_text(&s);
                    // 录制旁路：Ctrl+V 只产生 Paste 事件，不产生 Text；
                    // 与 C# `FeedText` 一样按可录制字符过滤后入步骤。
                    if text_is_recordable(&s)
                        && let Some(r) = record.as_deref_mut()
                    {
                        r.feed_text(&s, now_ms());
                    }
                }
                _ => {}
            }
        }
    }

    // 3) 帧模型（宽字符 ink 居中 dy 在此缓存）；语法高亮只改默认前景色格子的字形色。
    let frame = build_frame(&tab.term, fonts, &mut tab.off, &m);
    let hl_cells = tab.term.highlight_cells();
    let default_fg = tab.term.default_fg();
    let (tc, tr) = tab.term.size();
    let w = ((tc as f32) * m.char_w).round() + PAD_X;
    let h = ((tr as f32) * m.char_h).round();
    let area = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click_and_drag());
    let (area_rect, resp) = area;

    // 3.1) 键盘焦点：终端是主输入目标（C# 选中标签即 `TerminalView.Focus()`）。
    //      点击文字区取焦；没有其他控件持焦时也默认取焦。持焦期间锁住 Tab、
    //      方向键与 Esc，阻止 egui 的焦点导航——终端里按 Tab 补全时若把焦点
    //      送到标题栏，随后的空格或回车会被当成按钮点击（pin、最小化、关闭）。
    //      有对话框或树内编辑框持焦时不抢：它们在 `keyboard_captured` 或
    //      `request_focus` 里自行管理焦点。
    if input_enabled {
        take_terminal_focus(ui, &resp);
    }

    let painter = ui.painter();
    let ox = area_rect.min.x + PAD_X;
    let oy = area_rect.min.y;

    // 3.2) 悬停终端文字区显示文本光标（C# r47：`view.Cursor = IBeam`）。
    //      滚动条不在其内，仍保持箭头。
    if input_enabled
        && let Some(pos) = ctx.pointer_hover_pos()
    {
        let text_right = (full_right - bar_w).max(area_rect.right());
        let text_area = egui::Rect::from_min_max(
            area_rect.min,
            egui::pos2(text_right, ui.max_rect().bottom()),
        );
        if text_area.contains(pos) {
            ctx.set_cursor_icon(egui::CursorIcon::Text);
        }
    }

    // 3.5) 右键行为（C# `OnTerminalPointerPressed`）：
    // 普通右键 = 有选区复制并清除选区，无选区粘贴；Shift+右键 = 终端菜单。
    let shift = ctx.input(|i| i.modifiers.shift);
    let secondary = input_enabled && resp.secondary_clicked();
    let shift_secondary = secondary && shift;
    let plain_secondary = secondary && !shift;
    if plain_secondary {
        if tab.sel.is_some() {
            ctx.copy_text(tab.selection_text().unwrap_or_default());
            tab.sel = None;
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
    }
    // 每帧都调用：内存中的打开状态让菜单跨帧保留，点击终端/普通右键则收起。
    let close = input_enabled && (resp.clicked() || plain_secondary);
    egui::Popup::menu(&resp)
        .frame(crate::term_menu::frame(&ctx.global_style()))
        .open_memory(if shift_secondary {
            Some(egui::SetOpenCommand::Bool(true))
        } else if close {
            Some(egui::SetOpenCommand::Bool(false))
        } else {
            None
        })
        .at_pointer_fixed()
        .show(|ui| crate::term_menu::show(ui, menu_state, menu_actions));

    // 4) 背景：整面底色 + 同色合并 fill
    painter.rect_filled(area_rect, 0.0, u32_to_color32(frame.default_bg));
    // 网格右侧到滚动条之间可能留不足一格的空隙；用终端底色补齐，
    // 避免出现面板底色竖条（C# 终端控件整面都是终端背景）。
    let bg_right = (full_right - bar_w).max(area_rect.right());
    if bg_right > area_rect.right() {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(area_rect.right(), area_rect.top()),
                egui::pos2(bg_right, area_rect.bottom()),
            ),
            0.0,
            u32_to_color32(frame.default_bg),
        );
    }
    for &(x, y, rw, rh, color) in &frame.fills {
        let r = egui::Rect::from_min_max(
            egui::pos2(ox + x as f32 * m.char_w, oy + y as f32 * m.char_h),
            egui::pos2(
                ox + (x + rw) as f32 * m.char_w,
                oy + (y + rh) as f32 * m.char_h,
            ),
        );
        painter.rect_filled(r, 0.0, u32_to_color32(color));
    }

    // 4.5) 查找命中底色（全部浅黄、当前橙色）；画在字形之下，不改 ANSI 颜色。
    for &(row, start, end, is_current) in highlights.rows {
        if row >= tr || start >= end || start >= tc {
            continue;
        }
        let rect = egui::Rect::from_min_max(
            egui::pos2(ox + start as f32 * m.char_w, oy + row as f32 * m.char_h),
            egui::pos2(
                ox + end.min(tc) as f32 * m.char_w,
                oy + (row as u32 + 1) as f32 * m.char_h,
            ),
        );
        painter.rect_filled(
            rect,
            0.0,
            if is_current {
                highlights.current
            } else {
                highlights.hit
            },
        );
    }

    // 5) 字形（字体族名与 CJK 回退由 FontSet 选定；行高=字号，基线对齐自检）
    //
    // 子像素路径：按设备像素整点落四边形，小数部分作为掩码相位；位图查图集。
    // 无轮廓字形、图集满或本帧预算用尽时进 overlay，走原有 galley 路径。
    let font_ids: Vec<(u64, egui::FontId)> = fonts
        .all_keys()
        .iter()
        .map(|k| {
            (
                k.id,
                egui::FontId::new(m.size_px, egui::FontFamily::Name(k.name.into())),
            )
        })
        .collect();
    let font_keys: Vec<(u64, comtool_term::FontKey)> =
        fonts.all_keys().iter().map(|k| (k.id, **k)).collect();
    let ppp = ctx.pixels_per_point();
    let mut atlas = atlas;
    if let Some(a) = atlas.as_deref_mut() {
        a.begin_frame(ppp);
    }
    let tex_id = atlas.as_deref().map(|a| a.texture_id());
    let mut mesh: Option<egui::Mesh> = None;

    enum Overlay {
        Text {
            fid: egui::FontId,
            ch: char,
            color: egui::Color32,
            row_top: egui::Pos2,
            dy: f32,
        },
        Underline {
            a: egui::Pos2,
            b: egui::Pos2,
            color: egui::Color32,
        },
    }
    let mut overlay: Vec<Overlay> = Vec::new();

    for g in &frame.glyphs {
        let fid = font_ids
            .iter()
            .find(|(id, _)| *id == g.font)
            .map(|(_, f)| f)
            .cloned();
        let Some(fid) = fid else { continue };
        let fg = if g.fg == default_fg {
            hl_cells
                .iter()
                .find(|(row, start, end, _)| *row == g.row && g.col >= *start && g.col < *end)
                .map(|c| c.3)
                .unwrap_or(g.fg)
        } else {
            g.fg
        };
        let color = u32_to_color32(fg);
        let bg = find_highlight_bg(
            g.row,
            g.col,
            highlights.rows,
            highlights.hit,
            highlights.current,
        )
        .unwrap_or(g.bg);
        let pen = egui::pos2(
            ox + g.col as f32 * m.char_w,
            oy + g.row as f32 * m.char_h + m.baseline_px + g.dy,
        );

        let mut placed = false;
        if let (Some(a), Some(tex)) = (atlas.as_deref_mut(), tex_id)
            && let Some((_, font_key)) = font_keys.iter().find(|(id, _)| *id == g.font)
        {
            let dev = egui::pos2(pen.x * ppp, pen.y * ppp);
            let phase = (dev.x - dev.x.floor(), dev.y - dev.y.floor());
            let gkey = GlyphKey::new(g.font, g.ch, m.size_px * ppp, phase);
            if let Some(entry) = a.entry(gkey, fonts.font_ref(font_key), fg, bg) {
                let m = mesh.get_or_insert_with(|| egui::Mesh::with_texture(tex));
                push_glyph_quad(m, &entry, pen, ppp);
                placed = true;
            }
        }
        if !placed {
            overlay.push(Overlay::Text {
                fid,
                ch: g.ch,
                color,
                row_top: egui::pos2(ox + g.col as f32 * m.char_w, oy + g.row as f32 * m.char_h),
                dy: g.dy,
            });
        }
        if g.underline {
            // 下划线贴近基线，宽度略小于格宽，与 CPU 光栅的 1px 线一致。
            let uy = oy + (g.row as f32 + 1.0) * m.char_h - 1.5;
            overlay.push(Overlay::Underline {
                a: egui::pos2(ox + g.col as f32 * m.char_w, uy),
                b: egui::pos2(ox + (g.col as f32 + 0.9) * m.char_w, uy),
                color,
            });
        }
    }

    // 先提交整张图集 Mesh，再按原顺序补回退字形与下划线。
    if let Some(mesh) = mesh {
        painter.add(egui::Shape::mesh(mesh));
    }
    for item in overlay {
        match item {
            Overlay::Text {
                fid,
                ch,
                color,
                row_top,
                dy,
            } => {
                // 先排版再落字：共享基线需要该 face 的 galley 基线（含 epaint 取整）。
                let galley = painter.layout_no_wrap(ch.to_string(), fid, color);
                let galley_baseline = galley
                    .rows
                    .first()
                    .and_then(|row| row.glyphs.first())
                    .map(|gl| gl.pos.y)
                    .unwrap_or(0.0);
                let pos = egui::pos2(
                    row_top.x,
                    glyph_origin_y(row_top.y, m.baseline_px, dy, galley_baseline),
                );
                painter.galley(pos, galley, color);
            }
            Overlay::Underline { a, b, color } => {
                painter.line_segment([a, b], egui::Stroke::new(1.0, color));
            }
        }
    }
    if let Some(a) = atlas.as_deref()
        && a.needs_repaint()
    {
        ctx.request_repaint();
    }

    // 6) 光标：C# `TerminalView.RenderCursor` 的 Bar 样式是单元格左缘的 2px
    //    实心竖条（`#b4b4c0`），聚焦时按 530ms 翻转，失焦时常亮。
    if let Some((cx, cy)) = frame.cursor {
        let blinking = input_enabled && ctx.input(|i| i.focused);
        let time_ms = (ctx.input(|i| i.time) * 1000.0) as i64;
        if blinking {
            // 定时器在下一个翻转点唤醒：闪烁本身不靠持续重绘驱动。
            let left = CURSOR_BLINK_MS - time_ms % CURSOR_BLINK_MS;
            ctx.request_repaint_after(std::time::Duration::from_millis(left as u64 + 1));
        }
        if cursor_blink_on(time_ms, blinking) {
            // 与字形一致，落在整数设备像素上，避免 2px 竖条被抗锯齿拉成 3px 灰边。
            let ppp = ctx.pixels_per_point();
            let snap = |v: f32| (v * ppp).round() / ppp;
            let x = ox + cx as f32 * m.char_w;
            let y = oy + cy as f32 * m.char_h;
            let x0 = snap(x);
            let y0 = snap(y);
            let bar = egui::Rect::from_min_max(
                egui::pos2(x0, y0),
                egui::pos2(
                    snap(x + m.char_w.min(2.0)).max(x0 + 1.0 / ppp),
                    snap(y + m.char_h).max(y0 + 1.0 / ppp),
                ),
            );
            painter.rect_filled(bar, 0.0, CURSOR_COLOR);
        }
    }

    // 7) 选区交互 + 高亮
    if input_enabled {
        // 命中测试用字形原点（含左内边距），与绘制坐标一致
        let grid = egui::Rect::from_min_size(egui::pos2(ox, oy), egui::vec2(w - PAD_X, h));
        let pointer_cell = || {
            ctx.input(|i| i.pointer.interact_pos())
                .and_then(|pos| pos_to_cell(pos, grid, &m))
        };
        let press_cell = || {
            ctx.input(|i| i.pointer.press_origin())
                .and_then(|pos| pos_to_cell(pos, grid, &m))
        };
        if resp.dragged_by(egui::PointerButton::Primary) {
            if let Some(cell) = pointer_cell() {
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    // 新区选的锚点取按下位置：拖拽被识别时指针已离开起点，直接用
                    // 当前格会丢掉开头几列（快速拖拽尤其明显）。
                    let start = press_cell().unwrap_or(cell);
                    // 双击/三击后在选区内按下并拖动：继续按词/按行扩展，
                    // 而不是退回按字符（MobaXterm 行为）。
                    if let Some(anchor) = tab
                        .sel_anchor
                        .filter(|_| tab.sel.is_some_and(|s| selection_contains(s, start)))
                    {
                        tab.sel = Some(extend_selection(tab, anchor, cell));
                    } else {
                        tab.sel_anchor = None;
                        tab.sel = Some(Selection {
                            anchor: start,
                            end: cell,
                        });
                    }
                } else if let Some(anchor) = tab.sel_anchor {
                    tab.sel = Some(extend_selection(tab, anchor, cell));
                } else {
                    let anchor = tab.sel.map(|s| s.anchor).unwrap_or(cell);
                    tab.sel = Some(Selection { anchor, end: cell });
                }
            }
        } else if resp.triple_clicked_by(egui::PointerButton::Primary) {
            // 三击选中整行并直接复制（MobaXterm 习惯）。
            if let Some((_, row)) = pointer_cell() {
                let last = tc.saturating_sub(1);
                tab.sel = Some(Selection {
                    anchor: (0, row),
                    end: (last, row),
                });
                tab.sel_anchor = Some(SelAnchor {
                    mode: SelMode::Line,
                    row,
                    word: (0, last),
                });
                copy_selection(ctx, tab);
            }
        } else if resp.double_clicked_by(egui::PointerButton::Primary) {
            // 双击选中整段词并直接复制（MobaXterm 习惯）；高亮保留，复制内容走
            // 与 Ctrl+Shift+C 相同的 `selection_text()`。
            let word = pointer_cell().and_then(|(col, row)| {
                let lines = tab.term.visible_text();
                let line = lines.get(row as usize)?;
                let (c0, c1) = word_span(line, col)?;
                Some((
                    Selection {
                        anchor: (c0, row),
                        end: (c1, row),
                    },
                    SelAnchor {
                        mode: SelMode::Word,
                        row,
                        word: (c0, c1),
                    },
                ))
            });
            tab.sel = word.map(|(sel, _)| sel);
            tab.sel_anchor = word.map(|(_, anchor)| anchor);
            copy_selection(ctx, tab);
        } else if resp.drag_stopped_by(egui::PointerButton::Primary) {
            // 拖拽选完即复制（MobaXterm 行为）：先把选区终点补到最终位置，再写剪贴板。
            if let Some(cell) = pointer_cell() {
                if let Some(anchor) = tab.sel_anchor {
                    tab.sel = Some(extend_selection(tab, anchor, cell));
                } else {
                    let anchor = tab.sel.map(|s| s.anchor).unwrap_or(cell);
                    tab.sel = Some(Selection { anchor, end: cell });
                }
            }
            copy_selection(ctx, tab);
        } else if resp.clicked_by(egui::PointerButton::Primary) {
            tab.sel = None;
            tab.sel_anchor = None;
        }
    }
    if let Some(sel) = tab.sel {
        let (mut r0, mut r1) = sel.rows();
        r0 = r0.min(tc.saturating_sub(1));
        r1 = r1.min(tr.saturating_sub(1));
        for r in r0..=r1 {
            if let Some((c0, c1)) = sel.cols(r) {
                let c1 = c1.min(tc.saturating_sub(1));
                let rect = egui::Rect::from_min_max(
                    egui::pos2(ox + c0 as f32 * m.char_w, oy + r as f32 * m.char_h),
                    egui::pos2(
                        ox + (c1 as u32 + 1) as f32 * m.char_w,
                        oy + (r as u32 + 1) as f32 * m.char_h,
                    ),
                );
                painter.rect_filled(
                    rect,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(70, 120, 255, 90),
                );
            }
        }
    }

    // 8) 滚动条（C# 终端模板常显 16px；「终端显示 → 切换终端滚动条」可隐藏）
    if bar_w > 0.0 {
        let bar = egui::Rect::from_min_max(
            egui::pos2(full_right - bar_w, area_rect.top()),
            egui::pos2(full_right, area_rect.bottom()),
        );
        draw_scrollbar(ui, tab, bar, scroll);
    } else {
        // 滚动条隐藏时清掉按住状态，重新显示后不会凭旧方向继续滚动。
        let state_id = scroll_state_id(ui, tab.id);
        ui.data_mut(|d| d.remove::<ScrollState>(state_id));
    }
}

/// C# `TerminalSmoothPager.HoldDelayMs`：按住轨道空白区多久后从翻一屏
/// 切到逐行连续滚动。
const HOLD_DELAY_MS: f32 = 350.0;
/// C# `TerminalSmoothPager.StepIntervalMs`：连续滚动的时间步长。
const HOLD_STEP_MS: f32 = 16.0;
/// C# `TerminalSmoothPager.LinesPerStep`：每个时间步滚动的行数。
const HOLD_LINES_PER_STEP: i32 = 1;

/// 单帧最多补发的步数。15 fps 时 4 个 16 ms 步长仍是 60 行/秒；更慢的帧说明
/// UI 线程曾卡住，此时丢弃积压比一次跳几十行更接近 C# 的定时器行为。
const HOLD_MAX_STEPS_PER_FRAME: f32 = 4.0;

/// 按住轨道空白区的连续翻页状态（C# `TerminalSmoothPager`）。
/// 按下立即翻一屏由调用方完成；这里只负责「满 350ms 后每 16ms 一行」的
/// 时间累计，跨帧余量保留，与 C# `Advance` 的算法一致。
#[derive(Clone, Copy, Default)]
struct ScrollHold {
    dir: i8,
    hold_ms: f32,
    step_ms: f32,
}

impl ScrollHold {
    fn press(&mut self, dir: i8) {
        if dir == 0 {
            return;
        }
        self.dir = dir;
        self.hold_ms = 0.0;
        self.step_ms = 0.0;
    }

    fn release(&mut self) {
        *self = Self::default();
    }

    /// 推进 `dt_ms`，返回本次应滚动的行数（正数向上、负数向下）。
    fn advance(&mut self, dt_ms: f32) -> i32 {
        if self.dir == 0 || dt_ms <= 0.0 {
            return 0;
        }
        let mut remaining = dt_ms;
        if self.hold_ms < HOLD_DELAY_MS {
            let consumed = remaining.min(HOLD_DELAY_MS - self.hold_ms);
            self.hold_ms += consumed;
            remaining -= consumed;
            if remaining <= 0.0 {
                return 0;
            }
        }
        self.step_ms += remaining;
        let steps = (self.step_ms / HOLD_STEP_MS).floor();
        if steps <= 0.0 {
            return 0;
        }
        if steps >= HOLD_MAX_STEPS_PER_FRAME {
            self.step_ms = 0.0;
            return self.dir as i32 * HOLD_LINES_PER_STEP * HOLD_MAX_STEPS_PER_FRAME as i32;
        }
        self.step_ms -= steps * HOLD_STEP_MS;
        self.dir as i32 * steps as i32 * HOLD_LINES_PER_STEP
    }
}

/// 滚动条按下位置的分区。C# 只接管轨道空白区（`PART_PageUp/DownButton`），
/// 箭头与滑块保持原有手势。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ScrollZone {
    ArrowUp,
    ArrowDown,
    TrackUp,
    TrackDown,
    Thumb,
    None,
}

impl ScrollZone {
    fn hit(pos: egui::Pos2, rect: egui::Rect, track: egui::Rect, thumb: egui::Rect) -> Self {
        if !rect.contains(pos) {
            return Self::None;
        }
        if thumb.contains(pos) {
            return Self::Thumb;
        }
        if pos.y < track.top() {
            return Self::ArrowUp;
        }
        if pos.y > track.bottom() {
            return Self::ArrowDown;
        }
        if pos.y < thumb.top() {
            return Self::TrackUp;
        }
        Self::TrackDown
    }
}

/// 滚动条的手势状态：按住翻页与滑块拖动互斥，按下起点决定本次手势。
#[derive(Clone, Copy, Default)]
struct ScrollState {
    hold: ScrollHold,
    dragging: bool,
    /// 轨道按下的 y（窗口坐标）。滑块追上这个点就停止连续滚动。
    press_y: f32,
}

/// 滑块矩形：高度按可见行占「可见行 + 历史行」的比例，位置按回滚偏移
/// （0 = 底部、`history` = 顶部）线性映射到轨道。
fn scrollbar_thumb(
    rect: egui::Rect,
    track: egui::Rect,
    rows: f32,
    history: f32,
    offset: f32,
) -> egui::Rect {
    let total = (rows + history).max(1.0);
    let thumb_h = (track.height() * rows / total)
        .max(16.0)
        .min(track.height().max(1.0));
    let frac = if history > 0.0 {
        ((history - offset) / history).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let thumb_top = track.top() + (track.height() - thumb_h) * frac;
    egui::Rect::from_min_size(
        egui::pos2(rect.left() + 4.0, thumb_top),
        egui::vec2((rect.width() - 8.0).max(1.0), thumb_h),
    )
}

/// 轨道按住滚动的停止条件：滑块已经到达或越过按下点。Windows/MobaXterm 的
/// 滚动条在滑块跟上指针后就停住，不会把滑块推过鼠标位置。
fn reached_press_point(thumb: egui::Rect, press_y: f32, dir: i8) -> bool {
    if dir > 0 {
        thumb.top() <= press_y
    } else if dir < 0 {
        thumb.bottom() >= press_y
    } else {
        false
    }
}

fn scroll_state_id(ui: &egui::Ui, tab_id: u64) -> egui::Id {
    ui.scope_id().with(("term_scroll_hold", tab_id))
}

/// 绘制并处理终端滚动条：上下箭头各走一行，轨道按下翻一屏并支持按住连续
/// 滚动，拖动滑块定位（C# `TerminalSmoothPager`）。
fn draw_scrollbar(ui: &mut egui::Ui, tab: &mut Tab, rect: egui::Rect, style: ScrollStyle) {
    if rect.width() < 2.0 || rect.height() < 4.0 {
        return;
    }
    let p = ui.painter();
    p.rect_filled(rect, 0.0, style.track);
    let rows = tab.term.size().1 as f32;
    let history = tab.term.history_size() as f32;
    let btn = 16.0_f32.min(rect.height() / 3.0);
    let track = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.top() + btn),
        egui::pos2(rect.right(), rect.bottom() - btn),
    );
    let thumb = scrollbar_thumb(rect, track, rows, history, tab.term.display_offset() as f32);
    p.rect_filled(thumb, 3.0, style.thumb);

    let cx = rect.center().x;
    let stroke = egui::Stroke::new(1.0, style.arrow);
    let up_cy = rect.top() + btn * 0.5;
    let down_cy = rect.bottom() - btn * 0.5;
    for (cy, flip) in [(up_cy, -1.0_f32), (down_cy, 1.0_f32)] {
        p.line_segment(
            [egui::pos2(cx - 3.0, cy + 2.0 * flip), egui::pos2(cx, cy - 2.0 * flip)],
            stroke,
        );
        p.line_segment(
            [egui::pos2(cx, cy - 2.0 * flip), egui::pos2(cx + 3.0, cy + 2.0 * flip)],
            stroke,
        );
    }

    let resp = ui.interact(
        rect,
        ui.scope_id().with(("term_scrollbar", tab.id)),
        egui::Sense::click_and_drag(),
    );
    let state_id = scroll_state_id(ui, tab.id);
    let mut state = ui
        .data(|d| d.get_temp::<ScrollState>(state_id))
        .unwrap_or_default();
    let (pointer, primary_down, pressed, released, dt_ms, focused) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.pointer.primary_down(),
            i.pointer.primary_pressed(),
            i.pointer.primary_released(),
            i.stable_dt * 1000.0,
            i.focused,
        )
    });

    // 按下起点决定本次手势：滑块拖动、轨道按住翻页或箭头单击。
    if pressed
        && let Some(pos) = pointer
        && rect.contains(pos)
    {
        match ScrollZone::hit(pos, rect, track, thumb) {
            ScrollZone::Thumb => {
                state.hold.release();
                state.dragging = true;
            }
            ScrollZone::TrackUp | ScrollZone::TrackDown => {
                state.dragging = false;
                let dir: i8 = if pos.y < thumb.top() { 1 } else { -1 };
                state.hold.press(dir);
                state.press_y = pos.y;
                // C# 按下立即翻一屏，之后才进入连续逐行。
                tab.term.scroll(dir as i32 * (rows as i32).max(1));
            }
            _ => {
                state.hold.release();
                state.dragging = false;
            }
        }
    }

    if released || !primary_down || !focused {
        state.hold.release();
        state.dragging = false;
    }

    // 连续翻页：满 350ms 后每 16ms 一行，方向在按下时固定。按下那一帧
    // 只翻一屏，不把「距上一帧」的空闲时间算进按住时长（C# 定时器在
    // Press 之后才起第一拍）。滑块追上按下点（向上：顶边、向下：底边）
    // 即停——Windows/MobaXterm 语义，滑块不会越过鼠标位置。
    if state.hold.dir != 0 && !pressed {
        let dir = state.hold.dir;
        let press_y = state.press_y;
        let thumb_now =
            scrollbar_thumb(rect, track, rows, history, tab.term.display_offset() as f32);
        if reached_press_point(thumb_now, press_y, dir) {
            state.hold.release();
        } else {
            ui.ctx().request_repaint();
            let lines = state.hold.advance(dt_ms);
            if lines != 0 {
                tab.term.scroll(lines);
                let thumb_after =
                    scrollbar_thumb(rect, track, rows, history, tab.term.display_offset() as f32);
                if reached_press_point(thumb_after, press_y, dir) {
                    state.hold.release();
                }
            }
        }
    }

    if state.dragging
        && (resp.dragged_by(egui::PointerButton::Primary) || resp.drag_started())
        && let Some(pos) = pointer
    {
        let span = (track.height() - thumb.height()).max(1.0);
        let f = ((pos.y - track.top() - thumb.height() * 0.5) / span).clamp(0.0, 1.0);
        tab.term
            .scroll_to_offset(((1.0 - f) * history).round() as usize);
    } else if resp.clicked_by(egui::PointerButton::Primary)
        && let Some(pos) = pointer
        && matches!(
            ScrollZone::hit(pos, rect, track, thumb),
            ScrollZone::ArrowUp | ScrollZone::ArrowDown
        )
    {
        tab.term.scroll(if pos.y < track.top() { 1 } else { -1 });
    }

    ui.data_mut(|d| d.insert_temp(state_id, state));
}

#[cfg(test)]
mod tests {
    use super::{
        Highlights, ScrollHold, ScrollStyle, ScrollZone, SelAnchor, SelMode, cursor_blink_on,
        draw_term, extend_selection, find_highlight_bg, glyph_origin_y, handle_key,
        interrupt_from_copy, push_glyph_quad, reached_press_point, scrollbar_thumb,
        selection_contains, wheel_lines, word_span,
    };
    use comtool_term::HighlightScheme;

    fn run_draw(
        ctx: &egui::Context,
        atlas: Option<&mut crate::glyph_atlas::GlyphAtlas>,
    ) -> egui::FullOutput {
        run_draw_events(ctx, atlas, Vec::new())
    }

    fn run_draw_events(
        ctx: &egui::Context,
        mut atlas: Option<&mut crate::glyph_atlas::GlyphAtlas>,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        use crate::tabs::Tab;
        use egui::{Pos2, RawInput, Rect, vec2};

        let fonts = comtool_term::FontSet::load_system().expect("字体加载失败");
        let mut tab = Tab::new(
            1,
            "t",
            40,
            10,
            1000,
            comtool_term::HighlightScheme::Default,
        );
        tab.term.write(b"ABC");
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0))),
            events,
            ..Default::default()
        };
        let highlights = Highlights {
            rows: &[],
            hit: egui::Color32::YELLOW,
            current: egui::Color32::RED,
        };
        let menu = crate::term_menu::State {
            has_selection: false,
            live: true,
            zmodem_active: false,
            macro_count: 0,
            can_record: false,
            session_kind: None,
            has_tab: true,
            recording_output: false,
            scheme: comtool_term::HighlightScheme::Default,
            encoding: "UTF-8".into(),
            read_only: false,
        };
        let mut actions = Vec::new();
        let mut zoom = None;
        let style = ScrollStyle {
            track: egui::Color32::LIGHT_GRAY,
            thumb: egui::Color32::GRAY,
            arrow: egui::Color32::BLACK,
        };
        let mut output = ctx.run_ui(input, |ui| {
            draw_term(
                ctx,
                ui,
                &mut tab,
                &fonts,
                true,
                &highlights,
                None,
                &mut zoom,
                &menu,
                &mut actions,
                atlas.as_deref_mut(),
                style,
            );
            // 桩：标题栏上的可点控件（按旧实现的 `Sense::click()`，可被 Tab 聚焦）。
            // 终端若丢失焦点，egui 的 Tab 导航会把它交给这个控件，随后的
            // Space/Enter 就变成点击——即“打字误触 pin/最小化”的根因。
            let _ = ui.interact(
                egui::Rect::from_min_size(egui::pos2(700.0, 0.0), egui::vec2(40.0, 35.0)),
                ui.scope_id().with("stub_titlebar_button"),
                egui::Sense::click(),
            );
        });
        output.textures_delta.clear();
        output
    }

    #[test]
    fn word_span_selects_whole_path() {
        let line = "/home/zlgmcu/tftp_dir";
        let end = line.len() as u16 - 1;
        assert_eq!(word_span(line, 0), Some((0, end)));
        assert_eq!(word_span(line, 9), Some((0, end)));
        assert_eq!(word_span(line, end), Some((0, end)));
        // 行尾之外的空白格不算词
        assert_eq!(word_span(line, end + 1), None);
    }

    #[test]
    fn word_span_keeps_host_and_port_in_one_word() {
        for (line, col, end) in [
            ("root@imx95evk:/tmp# ", 0u16, 17u16),
            ("192.168.1.10:8080 ", 4, 16),
            ("zlgmcu@zhangrui2:~/tftp_dir ", 12, 26),
        ] {
            assert_eq!(word_span(line, col), Some((0, end)), "line={line}");
        }
    }

    #[test]
    fn word_span_stops_at_delimiters() {
        assert_eq!(word_span("ls -l /tmp", 3), Some((3, 4)));
        assert_eq!(word_span("echo (foo) bar", 6), Some((6, 8)));
        assert_eq!(word_span("a b", 1), None);
        assert_eq!(word_span("abc", 3), None);
        assert_eq!(word_span("", 0), None);
    }

    #[test]
    fn word_span_counts_wide_chars_as_two_columns() {
        // 「你好ab」：你好各占两列，a=4，b=5
        assert_eq!(word_span("你好ab", 0), Some((0, 5)));
        assert_eq!(word_span("你好ab", 3), Some((0, 5)));
        assert_eq!(word_span("你好 ab", 4), None);
    }

    /// 造一个带记录连接的 tab，返回 (tab, 回写字节)。
    fn key_tab() -> (
        crate::tabs::Tab,
        std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    ) {
        let (conn, _rx, sent) = crate::tabs::test_support::loop_conn();
        let mut tab = crate::tabs::Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
        tab.conn = Some(Box::new(conn));
        tab.term.write(b"$ sleep 100\r\n");
        (tab, sent)
    }

    fn wrote_clipboard(ctx: &egui::Context) -> bool {
        ctx.output_mut(|o| {
            o.commands
                .iter()
                .any(|c| matches!(c, egui::OutputCommand::CopyText(_)))
        })
    }

    #[test]
    fn copy_event_is_interrupt_even_with_selection() {
        let (mut tab, sent) = key_tab();
        tab.sel = Some(crate::tabs::Selection {
            anchor: (0, 0),
            end: (8, 0),
        });

        interrupt_from_copy(&mut tab);
        assert_eq!(
            sent.lock().unwrap().as_slice(),
            [0x03],
            "有选区时 Ctrl+C 仍发 ^C（MobaXterm 语义）"
        );
    }

    #[test]
    fn copy_event_is_ignored_on_read_only_tab() {
        let (mut tab, sent) = key_tab();
        tab.read_only = true;

        interrupt_from_copy(&mut tab);
        assert!(sent.lock().unwrap().is_empty(), "只读终端不下发输入");
    }

    #[test]
    fn copy_event_does_not_interrupt_a_stopped_session() {
        let (mut tab, sent) = key_tab();
        tab.stop_screen = true;

        interrupt_from_copy(&mut tab);
        assert!(sent.lock().unwrap().is_empty(), "停止屏不再向死连接发 ^C");
    }

    #[test]
    fn stopped_screen_maps_enter_r_s_and_ignores_other_keys() {
        use crate::tabs::StopAction;
        let ctx = egui::Context::default();
        let (mut tab, sent) = key_tab();
        tab.stop_screen = true;

        handle_key(&ctx, &mut tab, egui::Key::Enter, &egui::Modifiers::default());
        assert_eq!(tab.stop_action, Some(StopAction::Close));

        tab.stop_action = None;
        let shift = egui::Modifiers {
            shift: true,
            ..Default::default()
        };
        handle_key(&ctx, &mut tab, egui::Key::R, &shift);
        assert_eq!(tab.stop_action, Some(StopAction::Restart), "Shift+R 同样重连");

        tab.stop_action = None;
        handle_key(&ctx, &mut tab, egui::Key::S, &egui::Modifiers::default());
        assert_eq!(tab.stop_action, Some(StopAction::Save));

        tab.stop_action = None;
        handle_key(&ctx, &mut tab, egui::Key::A, &egui::Modifiers::default());
        assert_eq!(tab.stop_action, None, "停止屏不发送普通按键");

        let ctrl = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        handle_key(&ctx, &mut tab, egui::Key::Enter, &ctrl);
        assert_eq!(tab.stop_action, None, "Ctrl+Enter 不触发关闭");
        assert!(sent.lock().unwrap().is_empty(), "停止屏不向连接写字节");
    }

    #[test]
    fn ctrl_shift_c_copies_without_sending() {
        let ctx = egui::Context::default();
        let (mut tab, sent) = key_tab();
        tab.sel = Some(crate::tabs::Selection {
            anchor: (2, 0),
            end: (8, 0),
        });

        let mods = egui::Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        handle_key(&ctx, &mut tab, egui::Key::C, &mods);
        assert!(sent.lock().unwrap().is_empty(), "复制键不发字节");
        assert!(wrote_clipboard(&ctx), "有选区时写剪贴板");
    }

    #[test]
    fn ctrl_shift_c_without_selection_does_nothing() {
        let ctx = egui::Context::default();
        let (mut tab, sent) = key_tab();

        let mods = egui::Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        handle_key(&ctx, &mut tab, egui::Key::C, &mods);
        assert!(sent.lock().unwrap().is_empty(), "无选区时也不回落到 ^C");
        assert!(!wrote_clipboard(&ctx), "无选区时不写剪贴板");
    }

    #[test]
    fn word_selection_extends_by_word_and_spans_rows() {
        use crate::tabs::Tab;
        let mut tab = Tab::new(1, "t", 20, 4, 1000, HighlightScheme::Default);
        tab.term.write(b"ls /tmp\r\ncd /home\r\n");
        let anchor = SelAnchor {
            mode: SelMode::Word,
            row: 0,
            word: (3, 7), // `/tmp`
        };
        // 同一行向右扩到 `/home` 时两段词一起选中。
        let sel = extend_selection(&tab, anchor, (5, 1));
        assert_eq!(sel.rows(), (0, 1));
        assert_eq!(sel.cols(0), Some((3, u16::MAX)));
        assert_eq!(sel.cols(1), Some((0, 7)));
        assert!(selection_contains(sel, (4, 0)));
        assert!(!selection_contains(sel, (1, 0)), "词首之前不属于选区");

        // 向上拖动（锚点在下）仍按首行/末行展开。
        let anchor = SelAnchor {
            mode: SelMode::Word,
            row: 1,
            word: (3, 7),
        };
        let sel = extend_selection(&tab, anchor, (0, 0));
        assert_eq!(sel.cols(0), Some((0, u16::MAX)));
        assert_eq!(sel.cols(1), Some((0, 7)));
    }

    #[test]
    fn line_selection_covers_whole_rows_in_both_directions() {
        use crate::tabs::Tab;
        let tab = Tab::new(1, "t", 20, 4, 1000, HighlightScheme::Default);
        let anchor = SelAnchor {
            mode: SelMode::Line,
            row: 1,
            word: (0, 19),
        };
        let down = extend_selection(&tab, anchor, (7, 2));
        assert_eq!(down.cols(1), Some((0, u16::MAX)));
        assert_eq!(down.cols(2), Some((0, 19)));
        let up = extend_selection(&tab, anchor, (7, 0));
        assert_eq!(up.cols(0), Some((0, u16::MAX)));
        assert_eq!(up.cols(1), Some((0, 19)));
    }

    #[test]
    fn quad_lands_on_integer_device_pixels() {
        let mut mesh = egui::Mesh::with_texture(egui::TextureId::User(0));
        let entry = crate::glyph_atlas::AtlasEntry {
            uv: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(0.5, 0.5)),
            size_px: [8, 12],
            offset_px: [-1, 3],
        };
        push_glyph_quad(&mut mesh, &entry, egui::pos2(10.4, 20.7), 1.0);
        let r = egui::Rect::from_min_max(egui::pos2(9.0, 23.0), egui::pos2(17.0, 35.0));
        for v in &mesh.vertices {
            assert!(r.expand(1e-4).contains(v.pos), "顶点 {:?} 应在 {r:?}", v.pos);
        }
        assert_eq!(mesh.vertices[0].uv, egui::pos2(0.0, 0.0));
    }

    #[test]
    fn quad_maps_device_pixels_to_logical_points() {
        let mut mesh = egui::Mesh::with_texture(egui::TextureId::User(0));
        let entry = crate::glyph_atlas::AtlasEntry {
            uv: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            size_px: [8, 12],
            offset_px: [-1, 3],
        };
        push_glyph_quad(&mut mesh, &entry, egui::pos2(10.4, 20.7), 1.25);
        let r = egui::Rect::from_min_max(egui::pos2(9.6, 22.4), egui::pos2(16.0, 32.0));
        for v in &mesh.vertices {
            assert!(r.expand(1e-4).contains(v.pos), "顶点 {:?} 应在 {r:?}", v.pos);
        }
    }

    #[test]
    fn quad_keeps_overhanging_ink() {
        let mut mesh = egui::Mesh::with_texture(egui::TextureId::User(0));
        let entry = crate::glyph_atlas::AtlasEntry {
            uv: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            size_px: [10, 12],
            offset_px: [-3, 0],
        };
        push_glyph_quad(&mut mesh, &entry, egui::pos2(10.0, 20.0), 1.0);
        let min_x = mesh.vertices.iter().map(|v| v.pos.x).fold(f32::INFINITY, f32::min);
        let max_x = mesh
            .vertices
            .iter()
            .map(|v| v.pos.x)
            .fold(f32::NEG_INFINITY, f32::max);
        assert_eq!(min_x, 7.0, "负偏移不得被裁剪");
        assert_eq!(max_x, 17.0);
    }

    #[test]
    fn find_highlight_bg_wins_over_cell_bg() {
        let rows = [(3u16, 4u16, 8u16, false), (5, 0, 2, true)];
        let hit = egui::Color32::from_rgb(0xff, 0xf3, 0xb0);
        let cur = egui::Color32::from_rgb(0xff, 0xb7, 0x4d);
        assert_eq!(find_highlight_bg(3, 5, &rows, hit, cur), Some(0xfff3b0));
        assert_eq!(find_highlight_bg(3, 9, &rows, hit, cur), None);
        assert_eq!(find_highlight_bg(5, 1, &rows, hit, cur), Some(0xffb74d));
        assert_eq!(find_highlight_bg(4, 1, &rows, hit, cur), None);
    }

    #[test]
    fn lcd_on_emits_a_textured_mesh() {
        let ctx = egui::Context::default();
        let mut atlas = crate::glyph_atlas::GlyphAtlas::new(&ctx);
        let id = atlas.texture_id();
        let output = run_draw(&ctx, Some(&mut atlas));
        let found = output.shapes.iter().any(|cs| {
            matches!(&cs.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == id)
        });
        assert!(found, "子像素路径应提交一张图集 Mesh");
    }

    #[test]
    fn lcd_off_emits_no_lcd_mesh() {
        let ctx = egui::Context::default();
        let atlas = crate::glyph_atlas::GlyphAtlas::new(&ctx);
        let id = atlas.texture_id();
        let output = run_draw(&ctx, None);
        let found = output.shapes.iter().any(|cs| {
            matches!(&cs.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == id)
        });
        assert!(!found, "关闭开关时不得出现图集 Mesh");
    }

    /// 中英混排同一行：拉丁与 CJK 必须落到同一条基线
    /// `row_top + baseline_px + dy`，而不是各自 face 的 ascent。
    #[test]
    fn glyph_origin_uses_shared_baseline_across_faces() {
        let row_top = 100.0;
        let baseline_px = 10.77; // Consolas 14.5px 的 ascent
        // epaint 单行 galley 的基线取整：Consolas 11、YaHei UI 15。
        let latin = glyph_origin_y(row_top, baseline_px, 0.0, 11.0);
        let cjk_dy = 1.99; // CjkOffset 对 CJK ink 的居中偏移
        let cjk = glyph_origin_y(row_top, baseline_px, cjk_dy, 15.0);
        assert!(
            (latin + 11.0 - (row_top + baseline_px)).abs() < 1e-4,
            "拉丁基线应落在 row_top + baseline_px"
        );
        assert!(
            (cjk + 15.0 - (row_top + baseline_px + cjk_dy)).abs() < 1e-4,
            "CJK 基线应落在同一条共享基线上"
        );
        // 旧实现 LEFT_TOP 时 CJK 比拉丁低 15−11=4px；新原点低 dy−4px，
        // 即字形整体上移，抵消 face ascent 差。
        assert!((cjk - latin - (cjk_dy - 4.0)).abs() < 1e-4);
    }

    /// C# `TakeWheelSteps(ref residual, y * 3.0)`：滚轮一格 3 行，余量跨事件累积。
    #[test]
    fn wheel_line_unit_is_three_lines_per_notch() {
        let mut r = 0.0;
        assert_eq!(wheel_lines(1.0, true, 20.0, &mut r), 3);
        assert_eq!(r, 0.0);
    }

    /// 触控板给出像素增量：按行高折行后同样乘 3。
    #[test]
    fn wheel_point_unit_converts_pixels_by_char_height() {
        let mut r = 0.0;
        assert_eq!(wheel_lines(20.0, false, 20.0, &mut r), 3);
    }

    /// 不足一行的增量不丢：余量累积到下一事件。
    #[test]
    fn wheel_accumulates_sub_line_residual() {
        let mut r = 0.0;
        assert_eq!(wheel_lines(10.0, false, 20.0, &mut r), 1, "1.5 行先走 1 行");
        assert_eq!(wheel_lines(10.0, false, 20.0, &mut r), 2, "余 0.5 + 1.5 = 2 行");
        assert_eq!(r, 0.0);
    }

    /// 换向时清零余量（C# 同），避免反向第一格被旧余量吃掉。
    #[test]
    fn wheel_direction_change_clears_residual() {
        let mut r = 0.0;
        assert_eq!(wheel_lines(10.0, false, 20.0, &mut r), 1);
        assert_eq!(wheel_lines(-10.0, false, 20.0, &mut r), -1);
        assert_eq!(r, -0.5);
    }

    /// 行高为 0 或非有限值时按下限 1px 处理，不得除零得到饱和值。
    #[test]
    fn wheel_degenerate_char_height_stays_finite() {
        let mut r = 0.0;
        assert_eq!(wheel_lines(1.0, false, 0.0, &mut r), 3);
        assert!(r.is_finite());
        let mut r = 0.0;
        assert_eq!(wheel_lines(1.0, false, f32::NAN, &mut r), 3);
        assert!(r.is_finite());
    }

    /// C# `TerminalSmoothPager`：按下立即翻一屏，满 350ms 后每 16ms 一行。
    #[test]
    fn scroll_hold_waits_350ms_then_steps_one_line_per_16ms() {
        let mut hold = ScrollHold::default();
        hold.press(1);
        assert_eq!(hold.advance(300.0), 0, "350ms 前不滚");
        assert_eq!(hold.advance(49.0), 0, "349ms 仍不滚");
        assert_eq!(hold.advance(1.0), 0, "刚到 350ms 且余量为 0");
        assert_eq!(hold.advance(15.0), 0, "不足一个 16ms 步长");
        assert_eq!(hold.advance(1.0), 1, "满 16ms 滚一行");
        assert_eq!(hold.advance(31.0), 1, "多帧累计，余量保留");
        assert_eq!(hold.advance(1.0), 1, "余量在下一帧补足");
    }

    #[test]
    fn scroll_hold_advances_multiple_steps_in_one_frame() {
        // 一帧 510 ms（10 个步长）只补到上限 4 行：多出的时间属于卡顿，不再补发。
        let mut hold = ScrollHold::default();
        hold.press(1);
        assert_eq!(hold.advance(350.0 + 160.0), 4);
    }

    #[test]
    fn scroll_hold_honours_direction() {
        let mut hold = ScrollHold::default();
        hold.press(-1);
        assert_eq!(hold.advance(400.0), -3);
    }

    #[test]
    fn scroll_hold_release_resets_timeline() {
        let mut hold = ScrollHold::default();
        hold.press(1);
        assert_eq!(hold.advance(400.0), 3);
        hold.release();
        assert_eq!(hold.advance(1000.0), 0);
        hold.press(1);
        assert_eq!(hold.advance(349.0), 0, "释放后重新计时");
    }

    #[test]
    fn scrollbar_zones_match_press_origins() {
        let rect = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(116.0, 500.0));
        let track =
            egui::Rect::from_min_max(egui::pos2(100.0, 116.0), egui::pos2(116.0, 484.0));
        let thumb =
            egui::Rect::from_min_max(egui::pos2(104.0, 300.0), egui::pos2(112.0, 340.0));
        let hit = |x, y| ScrollZone::hit(egui::pos2(x, y), rect, track, thumb);
        assert_eq!(hit(108.0, 105.0), ScrollZone::ArrowUp);
        assert_eq!(hit(108.0, 490.0), ScrollZone::ArrowDown);
        assert_eq!(hit(108.0, 200.0), ScrollZone::TrackUp);
        assert_eq!(hit(108.0, 400.0), ScrollZone::TrackDown);
        assert_eq!(hit(108.0, 320.0), ScrollZone::Thumb);
        assert_eq!(hit(50.0, 320.0), ScrollZone::None);
        assert_eq!(hit(108.0, 600.0), ScrollZone::None);
    }

    /// 轨道按住滚动的停止条件：向上时滑块顶边、向下时滑块底边到达按下点即停，
    /// 越过同样的位置也停（Windows/MobaXterm 语义）。
    #[test]
    fn hold_stops_when_thumb_reaches_press_point() {
        let thumb =
            |top: f32| egui::Rect::from_min_size(egui::pos2(104.0, top), egui::vec2(8.0, 40.0));
        // 向上：按下点在滑块上方 100，滑块顶边从 140 升到 100 以下。
        assert!(!reached_press_point(thumb(140.0), 100.0, 1), "滑块还在按下点下方");
        assert!(reached_press_point(thumb(100.0), 100.0, 1), "顶边与按下点重合");
        assert!(reached_press_point(thumb(80.0), 100.0, 1), "顶边已越过按下点");
        // 向下：按下点在滑块下方 240，滑块底边从 200 降到 240 以下。
        assert!(!reached_press_point(thumb(160.0), 240.0, -1), "底边 200 未到按下点");
        assert!(reached_press_point(thumb(200.0), 240.0, -1), "底边与按下点重合");
        assert!(reached_press_point(thumb(240.0), 240.0, -1), "底边已越过按下点");
        assert!(!reached_press_point(thumb(140.0), 240.0, 0), "无方向不判停");
    }

    /// 滑块几何：到底部贴轨道底、到顶部贴轨道顶、偏移一半时居中，高度按
    /// 「可见行 /（可见行 + 历史行）」缩放。
    #[test]
    fn scrollbar_thumb_tracks_offset_and_size() {
        let rect = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(116.0, 500.0));
        let track = egui::Rect::from_min_max(egui::pos2(100.0, 116.0), egui::pos2(116.0, 484.0));
        let bottom = scrollbar_thumb(rect, track, 10.0, 10.0, 0.0);
        assert!((bottom.height() - track.height() / 2.0).abs() < 0.01, "10 行可见 + 10 行历史 → 半高");
        assert!((bottom.bottom() - track.bottom()).abs() < 0.01, "到底部时滑块贴轨道底");
        let middle = scrollbar_thumb(rect, track, 10.0, 10.0, 5.0);
        assert!((middle.center().y - track.center().y).abs() < 0.01, "偏移一半时滑块居中");
        let top = scrollbar_thumb(rect, track, 10.0, 10.0, 10.0);
        assert!((top.top() - track.top()).abs() < 0.01, "到顶部时滑块贴轨道顶");
        let full = scrollbar_thumb(rect, track, 10.0, 0.0, 0.0);
        assert!((full.height() - track.height()).abs() < 0.01, "无历史时滑块占满轨道");
    }

    /// 卡顿帧不补发积压：500 ms 的慢帧最多补 4 行，丢掉的节拍不在下一帧继续消费
    /// （C# 的 `DispatcherTimer` 会合并迟到节拍）。
    #[test]
    fn scroll_hold_caps_catch_up_after_a_stalled_frame() {
        let mut hold = ScrollHold::default();
        hold.press(1);
        assert_eq!(hold.advance(350.0), 0, "先走完按住延迟");
        assert_eq!(hold.advance(500.0), 4, "慢帧最多补 4 行");
        assert_eq!(hold.advance(16.0), 1, "丢弃的时间不再回补");
    }

    /// 回归：egui 把按住不放的键作为 `repeat: true` 重复投递，终端必须逐次发送。
    /// 修复前按键分支带 `!repeat`，按住 Enter 只发一次（Enter 不产生 `Event::Text`）。
    #[test]
    fn repeated_key_events_are_each_sent() {
        use crate::tabs::Tab;
        use egui::{Context, Event, Modifiers, Pos2, RawInput, Rect, vec2};

        let fonts = comtool_term::FontSet::load_system().expect("字体加载失败");
        let mut tab = Tab::new(
            1,
            "t",
            40,
            10,
            1000,
            comtool_term::HighlightScheme::Default,
        );
        let (conn, _tx, sent) = crate::tabs::test_support::loop_conn();
        tab.conn = Some(Box::new(conn));

        let ctx = Context::default();
        let enter = || Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::default(),
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0))),
            events: vec![enter(), enter(), enter()],
            ..Default::default()
        };
        let highlights = Highlights {
            rows: &[],
            hit: egui::Color32::YELLOW,
            current: egui::Color32::RED,
        };
        let menu = crate::term_menu::State {
            has_selection: false,
            live: true,
            zmodem_active: false,
            macro_count: 0,
            can_record: false,
            session_kind: None,
            has_tab: true,
            recording_output: false,
            scheme: comtool_term::HighlightScheme::Default,
            encoding: "UTF-8".into(),
            read_only: false,
        };
        let mut actions = Vec::new();
        let mut zoom = None;
        let style = ScrollStyle {
            track: egui::Color32::LIGHT_GRAY,
            thumb: egui::Color32::GRAY,
            arrow: egui::Color32::BLACK,
        };
        let mut output = ctx.run_ui(input, |ui| {
            draw_term(
                &ctx,
                ui,
                &mut tab,
                &fonts,
                true,
                &highlights,
                None,
                &mut zoom,
                &menu,
                &mut actions,
                None,
                style,
            );
        });
        output.textures_delta.clear();
        assert_eq!(
            sent.lock().unwrap().as_slice(),
            b"\r\r\r",
            "三次重复的 Enter 事件应各发送一个 CR"
        );
    }

    /// 用真实 egui 指针事件驱动 `draw_term`：三击选行后拖动应按行扩展，
    /// 向上、向下两个方向都要包含跨过的所有行。
    #[test]
    fn triple_click_drag_expands_by_line_in_both_directions() {
        use crate::tabs::Tab;
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};

        #[allow(clippy::too_many_arguments)]
        fn frame(
            ctx: &egui::Context,
            fonts: &comtool_term::FontSet,
            tab: &mut Tab,
            origin: &mut Pos2,
            time: f64,
            events: Vec<Event>,
        ) {
            let highlights = Highlights {
                rows: &[],
                hit: egui::Color32::YELLOW,
                current: egui::Color32::RED,
            };
            let menu = crate::term_menu::State {
                has_selection: false,
                live: true,
                zmodem_active: false,
                macro_count: 0,
                can_record: false,
                session_kind: None,
                has_tab: true,
                recording_output: false,
                scheme: comtool_term::HighlightScheme::Default,
                encoding: "UTF-8".into(),
                read_only: false,
            };
            let mut actions = Vec::new();
            let mut zoom = None;
            let style = ScrollStyle {
                track: egui::Color32::LIGHT_GRAY,
                thumb: egui::Color32::GRAY,
                arrow: egui::Color32::BLACK,
            };
            let input = RawInput {
                time: Some(time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                *origin = ui.min_rect().min;
                draw_term(
                    ctx, ui, tab, fonts, true, &highlights, None, &mut zoom, &menu, &mut actions,
                    None, style,
                );
            });
            output.textures_delta.clear();
        }

        fn press(pos: Pos2, pressed: bool) -> Event {
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }
        }

        fn multi_click(
            ctx: &egui::Context,
            fonts: &comtool_term::FontSet,
            tab: &mut Tab,
            origin: &mut Pos2,
            t: &mut f64,
            p: Pos2,
            times: usize,
        ) {
            for _ in 0..times {
                *t += 0.03;
                frame(ctx, fonts, tab, origin, *t, vec![Event::PointerMoved(p)]);
                frame(ctx, fonts, tab, origin, *t, vec![press(p, true)]);
                *t += 0.02;
                frame(ctx, fonts, tab, origin, *t, vec![press(p, false)]);
                *t += 0.05;
            }
            frame(ctx, fonts, tab, origin, *t, Vec::new());
        }

        fn drag(
            ctx: &egui::Context,
            fonts: &comtool_term::FontSet,
            tab: &mut Tab,
            origin: &mut Pos2,
            t: &mut f64,
            from: Pos2,
            to: Pos2,
        ) {
            *t += 0.05;
            frame(ctx, fonts, tab, origin, *t, vec![Event::PointerMoved(from)]);
            frame(ctx, fonts, tab, origin, *t, vec![press(from, true)]);
            for i in 1..=10 {
                *t += 0.02;
                let p = from + (to - from) * (i as f32 / 10.0);
                frame(ctx, fonts, tab, origin, *t, vec![Event::PointerMoved(p)]);
            }
            *t += 0.05;
            frame(ctx, fonts, tab, origin, *t, vec![press(to, false)]);
            frame(ctx, fonts, tab, origin, *t, Vec::new());
        }

        let ctx = egui::Context::default();
        let fonts = comtool_term::FontSet::load_system().expect("字体加载失败");
        let m = super::raster_metrics(&fonts);
        let mut tab = Tab::new(
            1,
            "t",
            40,
            12,
            1000,
            comtool_term::HighlightScheme::Default,
        );
        tab.term.write(b"alpha beta gamma\r\nbeta gamma");
        let mut origin = Pos2::ZERO;
        let mut t = 0.0_f64;

        // 先渲染一帧，拿到终端网格原点。
        frame(&ctx, &fonts, &mut tab, &mut origin, t, Vec::new());
        t += 0.1;
        frame(&ctx, &fonts, &mut tab, &mut origin, t, Vec::new());
        let cell = |col: f32, row: f32| {
            Pos2::new(
                origin.x + super::PAD_X + (col + 0.5) * m.char_w,
                origin.y + (row + 0.5) * m.char_h,
            )
        };
        let row0_beta = cell(7.0, 0.0);
        let row1_mid = cell(7.0, 1.0);
        let row0_alpha = cell(2.0, 0.0);

        // 向下：三击第一行，再拖到第二行。
        multi_click(&ctx, &fonts, &mut tab, &mut origin, &mut t, row0_beta, 3);
        assert_eq!(tab.selection_text().as_deref(), Some("alpha beta gamma"));
        t += 0.7;
        drag(&ctx, &fonts, &mut tab, &mut origin, &mut t, row0_beta, row1_mid);
        assert_eq!(
            tab.selection_text().as_deref(),
            Some("alpha beta gamma\nbeta gamma"),
            "向下按行扩展应包含两行"
        );

        // 向上：三击第二行，再拖回第一行。
        multi_click(&ctx, &fonts, &mut tab, &mut origin, &mut t, row1_mid, 3);
        assert_eq!(tab.selection_text().as_deref(), Some("beta gamma"));
        t += 0.7;
        drag(&ctx, &fonts, &mut tab, &mut origin, &mut t, row1_mid, row0_alpha);
        assert_eq!(
            tab.selection_text().as_deref(),
            Some("alpha beta gamma\nbeta gamma"),
            "向上按行扩展应包含两行"
        );
    }

    /// C# `TerminalView`：`CursorBlinkRate` 默认 530ms，聚焦时每 530ms 翻转；
    /// 失焦后 `OnLostFocus` 把 `_cursorBlinkOn` 置回 true，光标常亮。
    #[test]
    fn cursor_blinks_every_530ms_and_stays_lit_without_focus() {
        assert!(cursor_blink_on(0, true), "起始相位可见");
        assert!(cursor_blink_on(529, true), "半周期内保持可见");
        assert!(!cursor_blink_on(530, true), "到达半周期后翻转");
        assert!(!cursor_blink_on(1059, true));
        assert!(cursor_blink_on(1060, true), "一个完整周期后恢复");
        // 失焦：定时器停止，光标不再闪烁。
        assert!(cursor_blink_on(530, false));
        assert!(cursor_blink_on(1059, false));
    }

    /// 回归：终端里按 Tab（shell 补全）不得把键盘焦点交给标题栏控件。
    ///
    /// 旧实现中终端从不取焦，Tab 触发 egui 的焦点导航，焦点依次落到标题栏
    /// 拖拽区、pin、最小化、关闭；随后敲空格或回车就被当成按钮点击——表现为
    /// “打字误触置顶按钮”，重则窗口最小化或关闭。
    #[test]
    fn tab_keeps_keyboard_focus_in_terminal() {
        let ctx = egui::Context::default();
        // 第一帧取焦，第二帧装上焦点锁过滤器。
        run_draw(&ctx, None);
        run_draw(&ctx, None);
        let term_focus = ctx.memory(|m| m.focused());
        assert!(term_focus.is_some(), "终端应持有键盘焦点");

        run_draw_events(
            &ctx,
            None,
            vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        assert_eq!(
            ctx.memory(|m| m.focused()),
            term_focus,
            "Tab 不得把焦点移到标题栏控件"
        );
    }

}
