//! 终端视口：FrameDraw → egui 直绘（bg 填充 → glyph → 光标框 → 选区高亮）
//! + 键输入 / 滚轮回滚 / 拖拽选区 / Ctrl+C 复制 / Ctrl+V 粘贴。
//!
//! 几何约定与 CPU 光栅（comtool_term::rasterize）完全一致：
//! - 行高 = FontId 字号（egui 的字号即行高），基线 = 行顶 + ascent/line×行高
//!   == RasterMetrics.baseline_px，因此 UI 渲染与像素自检同一网格、同一公式；
//! - CJK 宽字符的 dy 由 CjkOffset（ab_glyph/ttf-parser 探针）给出，与 C# 同式；
//! - 字体族名取自 FontSet 加载时的系统族名（egui system_fonts 按需加载，
//!   与探针同一字体文件）；GPU 路径与 CPU 光栅的一致性由 T10/T11 截图对照。

use comtool_core::macros::MacroRecorder;
use comtool_term::{FontSet, Key, Modifiers, RasterMetrics, build_frame};

use crate::macro_ui::{now_ms, record_key_name, text_is_recordable};
use crate::tabs::{Selection, Tab};

/// 由主字体度量推出单元几何（cell 宽 = '0' 前进宽度，行高 = ascent+descent，
/// 基线 = ascent），与 C# 版同一约定。
pub fn raster_metrics(fonts: &FontSet) -> RasterMetrics {
    let m = fonts.metrics(fonts.primary());
    RasterMetrics {
        char_w: m.char_width_px,
        char_h: m.line_height_px,
        size_px: m.size_px,
        baseline_px: m.ascent_px,
    }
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

fn u32_to_color32(c: u32) -> egui::Color32 {
    egui::Color32::from_rgb(
        ((c >> 16) & 0xff) as u8,
        ((c >> 8) & 0xff) as u8,
        (c & 0xff) as u8,
    )
}

fn handle_key(ctx: &egui::Context, tab: &mut Tab, key: egui::Key, modifiers: &egui::Modifiers) {
    let mods = egui_mods(modifiers);
    // Ctrl+C：复制选区（无选区时复制空串，行为与 C# 一致）
    if key == egui::Key::C && modifiers.ctrl && !modifiers.shift {
        ctx.copy_text(tab.selection_text().unwrap_or_default());
        return;
    }
    if key == egui::Key::Escape {
        tab.sel = None;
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

/// 滚动条宽度（C# `TerminalScrollBarWidth`）。
pub const SCROLLBAR_W: f32 = 16.0;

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
    scroll: ScrollStyle,
) {
    let m = raster_metrics(fonts);

    // 1) 随可用区域调整网格列/行（显示滚动条时右侧让出 16px）
    //
    // 左侧留 PAD_X：第 0 列字形（如 `C`、`W`、`l`）的字面本来就贴着单元格
    // 左缘，面板裁剪会把笔画切掉几个像素（Windows 全屏截图可见首字母缺半）。
    const PAD_X: f32 = 4.0;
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
                    if !tab.read_only && !mods_now.ctrl && !mods_now.alt {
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
                    repeat,
                    modifiers,
                    ..
                } => {
                    if !tab.read_only && pressed && !repeat {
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
                        let lines = if unit == egui::MouseWheelUnit::Line {
                            delta.y
                        } else {
                            delta.y / m.char_h * 3.0
                        };
                        let n = lines.round() as i32;
                        if n != 0 {
                            tab.term.scroll(n);
                        }
                    }
                }
                egui::Event::Copy => {
                    ctx.copy_text(tab.selection_text().unwrap_or_default());
                }
                egui::Event::Paste(s) if !tab.read_only => {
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
    let painter = ui.painter();
    let ox = area_rect.min.x + PAD_X;
    let oy = area_rect.min.y;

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
    let font_ids: Vec<(u64, egui::FontId)> = fonts
        .all_keys()
        .iter()
        .map(|k| {
            (
                k.id,
                egui::FontId::new(m.char_h, egui::FontFamily::Name(k.name.into())),
            )
        })
        .collect();
    for g in &frame.glyphs {
        let fid = font_ids
            .iter()
            .find(|(id, _)| *id == g.font)
            .map(|(_, f)| f)
            .cloned();
        let Some(fid) = fid else { continue };
        let pos = egui::pos2(
            ox + g.col as f32 * m.char_w,
            oy + g.row as f32 * m.char_h + g.dy,
        );
        let fg = if g.fg == default_fg {
            hl_cells
                .iter()
                .find(|(row, start, end, _)| *row == g.row && g.col >= *start && g.col < *end)
                .map(|c| c.3)
                .unwrap_or(g.fg)
        } else {
            g.fg
        };
        painter.text(
            pos,
            egui::Align2::LEFT_TOP,
            g.ch.to_string(),
            fid,
            u32_to_color32(fg),
        );
        if g.underline {
            // 下划线贴近基线，宽度略小于格宽，与 CPU 光栅的 1px 线一致。
            let uy = oy + (g.row as f32 + 1.0) * m.char_h - 1.5;
            painter.line_segment(
                [
                    egui::pos2(ox + g.col as f32 * m.char_w, uy),
                    egui::pos2(ox + (g.col as f32 + 0.9) * m.char_w, uy),
                ],
                egui::Stroke::new(1.0, u32_to_color32(fg)),
            );
        }
    }

    // 6) 光标（1px 描边，与 CPU 光栅一致，避免块状光标污染测量）
    if let Some((cx, cy)) = frame.cursor {
        let r = egui::Rect::from_min_max(
            egui::pos2(ox + cx as f32 * m.char_w, oy + cy as f32 * m.char_h),
            egui::pos2(
                ox + (cx as u32 + 1) as f32 * m.char_w,
                oy + (cy as u32 + 1) as f32 * m.char_h,
            ),
        );
        painter.rect_stroke(
            r,
            0.0,
            egui::Stroke::new(1.0, egui::Color32::from_rgb(192, 192, 192)),
            egui::StrokeKind::Inside,
        );
    }

    // 7) 选区交互 + 高亮
    if input_enabled {
        if resp.dragged_by(egui::PointerButton::Primary) {
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                // 命中测试用字形原点（含左内边距），与绘制坐标一致
                let grid = egui::Rect::from_min_size(egui::pos2(ox, oy), egui::vec2(w - PAD_X, h));
                if let Some(cell) = pos_to_cell(pos, grid, &m) {
                    let anchor = tab.sel.map(|s| s.anchor).unwrap_or(cell);
                    tab.sel = Some(Selection { anchor, end: cell });
                }
            }
        } else if resp.clicked_by(egui::PointerButton::Primary) {
            tab.sel = None;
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
    }
}

/// 绘制并处理终端滚动条：上下箭头各走一行，轨道点击翻一屏，拖动滑块定位。
fn draw_scrollbar(ui: &mut egui::Ui, tab: &mut Tab, rect: egui::Rect, style: ScrollStyle) {
    if rect.width() < 2.0 || rect.height() < 4.0 {
        return;
    }
    let p = ui.painter();
    p.rect_filled(rect, 0.0, style.track);
    let rows = tab.term.size().1 as f32;
    let history = tab.term.history_size() as f32;
    let total = (rows + history).max(1.0);
    let btn = 16.0_f32.min(rect.height() / 3.0);
    let track = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.top() + btn),
        egui::pos2(rect.right(), rect.bottom() - btn),
    );
    let thumb_h = (track.height() * rows / total)
        .max(16.0)
        .min(track.height().max(1.0));
    let offset = tab.term.display_offset() as f32;
    let frac = if history > 0.0 {
        (history - offset) / history
    } else {
        0.0
    };
    let thumb_top = track.top() + (track.height() - thumb_h) * frac;
    let thumb = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 4.0, thumb_top),
        egui::vec2((rect.width() - 8.0).max(1.0), thumb_h),
    );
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
    let pointer = ui.ctx().input(|i| i.pointer.interact_pos());
    if resp.dragged_by(egui::PointerButton::Primary) || resp.drag_started() {
        if let Some(pos) = pointer {
            let span = (track.height() - thumb_h).max(1.0);
            let f = ((pos.y - track.top() - thumb_h * 0.5) / span).clamp(0.0, 1.0);
            tab.term
                .scroll_to_offset(((1.0 - f) * history).round() as usize);
        }
    } else if resp.clicked_by(egui::PointerButton::Primary)
        && let Some(pos) = pointer
    {
        if pos.y < track.top() {
            tab.term.scroll(1);
        } else if pos.y > track.bottom() {
            tab.term.scroll(-1);
        } else if !thumb.contains(pos) {
            let step = (rows as i32).max(1);
            if pos.y < thumb.top() {
                tab.term.scroll(step);
            } else {
                tab.term.scroll(-step);
            }
        }
    }
}
