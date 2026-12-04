//! 终端内查找状态与底部查找条（C# `MainWindow.axaml.cs` 查找条语义）。
//!
//! 命中来自 `Term::search`：大小写不敏感、按行、跨回滚；当前命中通过
//! `scroll_to_line` 定位。命中高亮只影响绘制层，不改终端 ANSI 颜色。

use comtool_term::Term;

use crate::app::ComtoolApp;

/// C# `XTerm.Search.BufferSearch.MaxHits`（`XTerm.NET.dll` 常量 `0x2710`）。
pub const MAX_SEARCH_HITS: usize = 10_000;

#[derive(Default)]
pub struct FindState {
    pub open: bool,
    pub query: String,
    pub hits: Vec<comtool_term::SearchMatch>,
    pub current: Option<usize>,
    pub truncated: bool,
    /// 命中结果对应的 tab id；切换 tab 后重新查找，避免把上一个
    /// 终端的行号画到新终端上。
    pub tab_id: Option<u64>,
    focus_next: bool,
}

impl FindState {
    /// 打开查找条：清空上次查询，下一次绘制时聚焦输入框。
    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.hits.clear();
        self.current = None;
        self.truncated = false;
        self.tab_id = None;
        self.focus_next = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.hits.clear();
        self.current = None;
        self.truncated = false;
        self.tab_id = None;
    }

    /// 重新查找；空查询清空全部状态，否则选中首个命中并滚动到该行。
    pub fn refresh(&mut self, term: &mut Term) {
        if self.query.is_empty() {
            self.hits.clear();
            self.current = None;
            self.truncated = false;
            return;
        }
        let (hits, truncated) = term.search(&self.query, MAX_SEARCH_HITS);
        self.truncated = truncated;
        self.hits = hits;
        self.current = if self.hits.is_empty() { None } else { Some(0) };
        if let Some(hit) = self.hits.first() {
            term.scroll_to_line(hit.line);
        }
    }

    pub fn next(&mut self, term: &mut Term) {
        let Some(i) = self.step(1) else { return };
        self.current = Some(i);
        if let Some(hit) = self.hits.get(i) {
            term.scroll_to_line(hit.line);
        }
    }

    pub fn previous(&mut self, term: &mut Term) {
        let Some(i) = self.step(-1) else { return };
        self.current = Some(i);
        if let Some(hit) = self.hits.get(i) {
            term.scroll_to_line(hit.line);
        }
    }

    fn step(&self, delta: i32) -> Option<usize> {
        let len = self.hits.len();
        if len == 0 {
            return None;
        }
        let cur = self.current.unwrap_or(0) as i32;
        Some((cur + delta).rem_euclid(len as i32) as usize)
    }

    /// `{当前+1}/{命中数}`；空查询不显示，有查询无命中为 `0/0`。
    pub fn count_text(&self) -> String {
        if self.query.is_empty() {
            return String::new();
        }
        if self.hits.is_empty() {
            return "0/0".to_string();
        }
        let cur = self.current.unwrap_or(0) + 1;
        format!(
            "{cur}/{}{}",
            self.hits.len(),
            if self.truncated { "+" } else { "" }
        )
    }

    /// 可见行上的命中矩形：`(row, start_col, end_col, is_current)`。
    pub fn highlight_rows(&self, term: &Term) -> Vec<(u16, u16, u16, bool)> {
        let (_, rows) = term.size();
        let offset = term.display_offset() as i32;
        let mut out = Vec::new();
        for (i, hit) in self.hits.iter().enumerate() {
            let row = hit.line + offset;
            if (0..rows as i32).contains(&row) {
                out.push((row as u16, hit.start, hit.end, self.current == Some(i)));
            }
        }
        out
    }
}

/// 查找条外框高度（C# `SearchBar` Height=38，含 1px 边框与 8/4 内边距）。
pub const FIND_BAR_H: f32 = 38.0;
/// 查找条距终端区左右/下边缘的距离（C# `SearchBar` Margin="9,0,9,9"）。
pub const FIND_BAR_MARGIN: f32 = 9.0;
/// 查找条内边距：水平 8、垂直 4（C# `SearchBar` Padding="8,4"）。
pub const FIND_BAR_PAD_X: f32 = 8.0;
pub const FIND_BAR_PAD_Y: f32 = 4.0;

/// 查找条外框：终端区底部内联叠加条，左右与下边距均为 9、高 38。
pub fn bar_rect(area: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(
            area.left() + FIND_BAR_MARGIN,
            area.bottom() - FIND_BAR_MARGIN - FIND_BAR_H,
        ),
        egui::vec2(
            (area.width() - FIND_BAR_MARGIN * 2.0).max(0.0),
            FIND_BAR_H,
        ),
    )
}

/// 底部浮条：`查找`、输入框、计数、上一个、下一个、关闭。
/// 用屏幕坐标定位，不占终端布局；粘贴/输入不进入 PTY。
///
/// 背景与边框按 `bar_rect` 固定绘制，内容超宽时按内边距裁剪，
/// 避免 egui 的 `Area` 自动收缩后整条被挤到窗口左侧（C# 为拉伸宽度）。
pub fn draw_find_bar(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    if !app.find.open {
        return;
    }
    let Some(tab) = app.tabs.get_mut(app.active) else {
        app.find.close();
        return;
    };
    let find = &mut app.find;
    let term = &mut tab.term;
    let frame_fill = app.theme.panel_bg;
    let border = app.theme.border;

    let outer = bar_rect(ui.max_rect());
    let inner = egui::Rect::from_min_max(
        outer.min + egui::vec2(FIND_BAR_PAD_X + 1.0, FIND_BAR_PAD_Y + 1.0),
        outer.max - egui::vec2(FIND_BAR_PAD_X + 1.0, FIND_BAR_PAD_Y + 1.0),
    );
    ui.painter().rect(
        outer,
        3,
        frame_fill,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let clip = ui.clip_rect().intersect(inner);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.set_clip_rect(clip);
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(egui::RichText::new("查找").size(13.0));
            let response = ui.add(
                egui::TextEdit::singleline(&mut find.query)
                    .hint_text("输入查找文本，Enter 下一个")
                    .font(egui::FontId::proportional(13.0))
                    .desired_width(220.0),
            );
            if std::mem::take(&mut find.focus_next) {
                response.request_focus();
            }
            if response.changed() {
                find.refresh(term);
            }
            // egui 在帧首处理 Escape 时会先清除控件焦点，
            // 因此不能以 has_focus 为前提；查找条打开时 Esc 一律关闭。
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                find.close();
                return;
            }
            if response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let back = ui.input(|i| i.modifiers.shift);
                if back {
                    find.previous(term);
                } else {
                    find.next(term);
                }
            }
            let count = find.count_text();
            if !count.is_empty() {
                ui.label(
                    egui::RichText::new(count)
                        .size(12.0)
                        .color(egui::Color32::from_rgb(0xe6, 0x51, 0x00)),
                );
            }
            if find.open && ui.add_sized([60.0, 26.0], egui::Button::new("上一个")).clicked() {
                find.previous(term);
            }
            if find.open && ui.add_sized([60.0, 26.0], egui::Button::new("下一个")).clicked() {
                find.next(term);
            }
            if find.open && ui.add_sized([56.0, 26.0], egui::Button::new("关闭")).clicked() {
                find.close();
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{FIND_BAR_H, FIND_BAR_MARGIN, bar_rect};

    #[test]
    fn bar_rect_matches_search_bar_geometry() {
        let area = egui::Rect::from_min_size(egui::pos2(32.0, 36.0), egui::vec2(500.0, 400.0));
        let bar = bar_rect(area);
        assert_eq!(bar.left(), 32.0 + FIND_BAR_MARGIN);
        assert_eq!(bar.right(), 532.0 - FIND_BAR_MARGIN);
        assert_eq!(bar.bottom(), 436.0 - FIND_BAR_MARGIN);
        assert_eq!(bar.height(), FIND_BAR_H);
        assert_eq!(bar.width(), 500.0 - FIND_BAR_MARGIN * 2.0);
    }

    #[test]
    fn bar_rect_clamps_negative_width() {
        let area = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(10.0, 100.0));
        assert_eq!(bar_rect(area).width(), 0.0);
    }
}
