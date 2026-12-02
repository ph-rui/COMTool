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

/// 底部浮条：`查找`、输入框、计数、上一个、下一个、关闭。
/// 用屏幕坐标定位，不占终端布局；粘贴/输入不进入 PTY。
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

    let rect = ui.max_rect();
    let pos = egui::pos2(rect.left() + 9.0, rect.bottom() - 38.0 - 9.0);
    egui::Area::new(egui::Id::unique("comtool_find_bar"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(frame_fill)
                .stroke(egui::Stroke::new(1.0, border))
                .corner_radius(3)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.set_width(rect.width() - 18.0);
                    ui.set_min_height(30.0);
                    ui.horizontal(|ui| {
                        ui.label("查找");
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut find.query)
                                .hint_text("输入查找文本，Enter 下一个")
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
                                    .color(egui::Color32::from_rgb(0xe6, 0x51, 0x00)),
                            );
                        }
                        if find.open
                            && ui
                                .add_sized([60.0, 26.0], egui::Button::new("上一个"))
                                .clicked()
                        {
                            find.previous(term);
                        }
                        if find.open
                            && ui
                                .add_sized([60.0, 26.0], egui::Button::new("下一个"))
                                .clicked()
                        {
                            find.next(term);
                        }
                        if find.open
                            && ui
                                .add_sized([56.0, 26.0], egui::Button::new("关闭"))
                                .clicked()
                        {
                            find.close();
                        }
                    });
                });
        });
}
