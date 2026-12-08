//! 宏界面状态与对话框（M4-WP5）。
//!
//! 纯逻辑部分（默认名、时间、步骤编辑）可直接单测；绘制函数
//! （`draw_*`）在后续任务接入 `ComtoolApp`。

use std::time::{SystemTime, UNIX_EPOCH};

use comtool_core::macros::{MacroRecorder, MacroRun, MacroStep};

use crate::field_style::{NumField, combo_chevron, numeric_field, radio_row, with_field_style};

/// 录制横幅固定文案（照 C#）。
pub const RECORDING_BANNER_TEXT: &str = "● 正在录制新宏: 您在当前终端中键入的所有内容都将被保存。";
/// 横幅右侧停止按钮。
pub const RECORDING_STOP_LABEL: &str = "停止";

/// 导出前的明文警告（照 C#）。
pub const EXPORT_WARNING: &str =
    "警告：宏将在不加密的情况下导出。如果宏包含机密信息，这可能是危险的。您确定要继续吗？";

/// 透明输入屏蔽层：让普通 `egui::Window` 具备 C# `ShowDialog` 的模态性。
///
/// `egui::Window` 不阻止背景控件接收点击；`Modal` 会把全屏背景层设为模态层，
/// 下层的侧栏、菜单与终端都不再响应指针。背景色设为透明，窗口本身提升到
/// `Order::Foreground` 后保持原有外观。同一时刻只需调用一次。
pub fn block_background(ctx: &egui::Context, id: &str) {
    egui::Modal::new(egui::Id::unique(id))
        .backdrop_color(egui::Color32::TRANSPARENT)
        .frame(egui::Frame::NONE)
        .show(ctx, |_| {});
}

/// Unix 纪元毫秒；宏回放/录制的逻辑时钟。
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 录制合成出的宏的默认名：首个非空 Text 步骤的首行（trim）；
/// 没有文本步骤时取首步摘要；空列表 `Macro`。
pub fn default_recorded_name(steps: &[MacroStep]) -> String {
    for s in steps {
        if let MacroStep::Text { text, .. } = s
            && !text.trim().is_empty()
        {
            return text.lines().next().unwrap_or_default().trim().to_string();
        }
    }
    match steps.first() {
        Some(step) => step.summary(),
        None => "Macro".into(),
    }
}

/// egui 按键 → 26 键表内的按键名；不可录制的键返回 `None`。
pub fn record_key_name(key: egui::Key) -> Option<&'static str> {
    Some(match key {
        egui::Key::Enter => "RETURN",
        egui::Key::Tab => "TAB",
        egui::Key::Backspace => "BACKSPACE",
        egui::Key::Escape => "ESC",
        egui::Key::ArrowUp => "UP",
        egui::Key::ArrowDown => "DOWN",
        egui::Key::ArrowLeft => "LEFT",
        egui::Key::ArrowRight => "RIGHT",
        egui::Key::Home => "HOME",
        egui::Key::End => "END",
        egui::Key::PageUp => "PAGEUP",
        egui::Key::PageDown => "PAGEDOWN",
        egui::Key::Insert => "INSERT",
        egui::Key::Delete => "DELETE",
        egui::Key::F1 => "F1",
        egui::Key::F2 => "F2",
        egui::Key::F3 => "F3",
        egui::Key::F4 => "F4",
        egui::Key::F5 => "F5",
        egui::Key::F6 => "F6",
        egui::Key::F7 => "F7",
        egui::Key::F8 => "F8",
        egui::Key::F9 => "F9",
        egui::Key::F10 => "F10",
        egui::Key::F11 => "F11",
        egui::Key::F12 => "F12",
        _ => return None,
    })
}

/// 文本事件里是否有会被录进步骤的字符：与 `MacroRecorder::feed_text` 的
/// 过滤一致（保留可打印字符与 `\t`、`\r`，丢弃其余控制字符如 `\n`）。
/// 粘贴多行文本时 `\r` 保留、`\n` 丢弃，与 C# `FeedText` 相同。
pub fn text_is_recordable(s: &str) -> bool {
    s.chars().any(|c| !c.is_control() || c == '\t' || c == '\r')
}

/// 一次录制：目标是开始时的活动 tab，中途切 tab 不改变目标（Review Focus 1）。
pub struct MacroRecording {
    pub target_tab_id: u64,
    pub recorder: MacroRecorder,
}

/// 一次回放：开始时固定目标 tab，关闭即取消（Review Focus 6）。
pub struct MacroExecution {
    pub target_tab_id: u64,
    pub run: MacroRun,
}

/// `Ctrl+Space` 宏弹层的选中状态。
#[derive(Debug, Default)]
pub struct MacroPopup {
    pub selected: usize,
}

/// 步骤编辑对话框的四种类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Text,
    Key,
    Sleep,
    Wait,
}

/// 单个步骤的编辑状态（对话框工作副本）。
pub struct StepEditor {
    pub kind: StepKind,
    /// 「要发送的文本」。
    pub text: String,
    /// 「按键之间的延迟 (ms)」，0–5000。
    pub key_delay_ms: u32,
    /// 按键名（`MacroKeys::ALL` 之一）。
    pub key: String,
    /// 「睡眠」毫秒，0–600000。
    pub sleep_ms: u32,
    /// 「模式（可用 * / ? 通配符）」；步骤对话框不提供超时输入，回默认 30 s。
    pub pattern: String,
    /// `Some(i)` = 编辑第 i 步；`None` = 在 `insert_at` 插入新行。
    pub editing: Option<usize>,
    pub insert_at: usize,
}

impl StepEditor {
    fn base(insert_at: usize) -> Self {
        StepEditor {
            kind: StepKind::Text,
            text: String::new(),
            key_delay_ms: 0,
            key: "RETURN".into(),
            sleep_ms: 1000,
            pattern: String::new(),
            editing: None,
            insert_at,
        }
    }

    /// 新建行（`None`）默认文本型；编辑已有步骤时按 kind 回填（C# `SetStep`）。
    /// 第二个参数：编辑时的行号 / 新建时的插入位置。
    pub fn new(step: Option<&MacroStep>, at: usize) -> Self {
        let mut e = Self::base(at);
        if let Some(s) = step {
            e.editing = Some(at);
            match s {
                MacroStep::Text { text, key_delay_ms } => {
                    e.kind = StepKind::Text;
                    e.text = text.clone();
                    e.key_delay_ms = *key_delay_ms;
                }
                MacroStep::Key { key } => {
                    e.kind = StepKind::Key;
                    e.key = key.clone();
                }
                MacroStep::Sleep { ms } => {
                    e.kind = StepKind::Sleep;
                    e.sleep_ms = *ms;
                }
                MacroStep::Wait { pattern, .. } => {
                    e.kind = StepKind::Wait;
                    e.pattern = pattern.clone();
                }
            }
        }
        e
    }

    /// 合成步骤（C# `OnOkClick`）：文本延迟钳制 0–5000、睡眠钳制 0–600000；
    /// Wait 超时对话框不可见，确定时回默认 30 s（C# `WaitStep` 同）。
    pub fn to_step(&self) -> MacroStep {
        match self.kind {
            StepKind::Text => MacroStep::Text {
                text: self.text.clone(),
                key_delay_ms: self.key_delay_ms.min(5000),
            },
            StepKind::Key => MacroStep::Key {
                key: self.key.clone(),
            },
            StepKind::Sleep => MacroStep::Sleep {
                ms: self.sleep_ms.min(600_000),
            },
            StepKind::Wait => MacroStep::Wait {
                pattern: self.pattern.clone(),
                timeout_ms: 30_000,
            },
        }
    }
}

/// 宏编辑窗口（在副本上操作，取消不改原宏；Review Focus 4）。
pub struct MacroEditor {
    /// 目标宏的稳定 id。用 id 而非列表下标，避免对话框打开期间列表
    /// 增删（复制/删除/导入）后写回错误的宏。
    pub macro_id: String,
    pub name: String,
    pub steps: Vec<MacroStep>,
    pub hotkey: Option<String>,
    pub selected: Option<usize>,
    pub step_editor: Option<StepEditor>,
}

impl MacroEditor {
    /// 打开编辑副本（C# `LoadFrom`）：有步骤时选中第 0 行。
    pub fn open(m: &comtool_core::macros::Macro) -> Self {
        MacroEditor {
            macro_id: m.id.clone(),
            name: m.name.clone(),
            steps: m.steps.clone(),
            hotkey: m.hotkey.clone(),
            selected: (!m.steps.is_empty()).then_some(0),
            step_editor: None,
        }
    }

    /// 删除选行；选中钳制到末行（C# `OnDeleteStep`）。
    pub fn delete_selected(&mut self) {
        let Some(i) = self.selected else {
            return;
        };
        if i >= self.steps.len() {
            self.selected = None;
            return;
        }
        self.steps.remove(i);
        self.selected = (!self.steps.is_empty()).then_some(i.min(self.steps.len() - 1));
    }

    /// 替换选行（编辑对话框「确定」）。
    pub fn replace_selected(&mut self, step: MacroStep) {
        if let Some(i) = self.selected
            && i < self.steps.len()
        {
            self.steps[i] = step;
        }
    }

    /// 步骤对话框「确定」：按对话框记录的 `editing` 行写回，行号越界时按插入处理。
    pub fn apply_step_editor(&mut self, se: StepEditor) {
        let step = se.to_step();
        match se.editing {
            Some(i) if i < self.steps.len() => self.steps[i] = step,
            Some(_) | None => self.insert_step(se.insert_at, step),
        }
    }

    /// 在 `at` 处插入（上方/下方插入按钮），选中新行（C# `OnInsertAbove/Below`）。
    pub fn insert_step(&mut self, at: usize, step: MacroStep) {
        let at = at.min(self.steps.len());
        self.steps.insert(at, step);
        self.selected = Some(at.min(self.steps.len() - 1));
    }
}

/// 命名对话框的两种用途。
#[derive(Debug, Clone)]
pub enum NamePurpose {
    /// 重命名，按宏的稳定 id 定位。
    Rename(String),
    SaveRecording(Vec<MacroStep>),
}

pub struct MacroNameDialog {
    pub value: String,
    pub purpose: NamePurpose,
}

impl MacroNameDialog {
    /// 去掉首尾空白；空名返回 `None`（调用方据此保持对话框打开）。
    pub fn take_trimmed(&self) -> Option<String> {
        let name = self.value.trim();
        (!name.is_empty()).then(|| name.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroConfirmKind {
    /// 删除，按宏的稳定 id 定位。
    Delete(String),
    Export,
}

pub struct MacroConfirm {
    pub kind: MacroConfirmKind,
}

/// 信息对话框：`Info` 只有「确定」；`ExportWarning` 有「是(Y)/否(N)」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoKind {
    Info,
    ExportWarning,
}

pub struct MacroInfoDialog {
    pub title: String,
    pub message: String,
    pub kind: InfoKind,
}

/// 非 Windows 平台的文件路径输入对话框。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathPurpose {
    Import,
    Export,
}

pub struct MacroPathDialog {
    pub purpose: PathPurpose,
    pub value: String,
}

/// 录制横幅：终端上方 26 px 横条（`#fff3f3` 底、`#e03131` 上边线），
/// 左侧文案、右侧「停止」按钮。点击停止：有输入则弹命名对话框，空录制直接丢弃。
pub fn draw_recording_banner(app: &mut crate::app::ComtoolApp, ui: &mut egui::Ui) {
    if !app.is_recording() {
        return;
    }
    let mut stop = false;
    let frame = egui::Frame::new()
        .fill(egui::Color32::from_rgb(255, 243, 243))
        .inner_margin(egui::Margin {
            left: 8,
            right: 8,
            top: 4,
            bottom: 4,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(18.0);
                ui.label(
                    egui::RichText::new(RECORDING_BANNER_TEXT)
                        .size(11.0)
                        .color(egui::Color32::from_rgb(201, 42, 42)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_sized([64.0, 20.0], egui::Button::new(RECORDING_STOP_LABEL))
                        .clicked()
                    {
                        stop = true;
                    }
                });
            });
        });
    let rect = frame.response.rect;
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(1.0, egui::Color32::from_rgb(224, 49, 49)),
    );
    if stop && let Some(steps) = app.stop_recording() {
        app.macro_name_dialog = Some(MacroNameDialog {
            value: default_recorded_name(&steps),
            purpose: NamePurpose::SaveRecording(steps),
        });
    }
}

/// `Ctrl+Space` 宏弹层：屏幕居中、宽 300，列出全部宏（名 + 热键），
/// 选中行填充 `theme.selection`；点击行立即执行并关闭。
/// 键盘（↑/↓/Enter/Esc）在 `ComtoolApp::ui` 的输入阶段处理。
pub fn draw_macro_popup(app: &mut crate::app::ComtoolApp, ctx: &egui::Context) {
    if app.macro_popup.is_none() {
        return;
    }
    let Some(selected) = app.macro_popup_selected() else {
        return;
    };
    let width = 300.0;
    let mut clicked: Option<usize> = None;
    egui::Area::new(egui::Id::unique("macro_popup"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(app.theme.panel_bg)
                .stroke(egui::Stroke::new(1.0, app.theme.border))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.label(
                        egui::RichText::new("宏")
                            .size(11.0)
                            .color(app.theme.section_text),
                    );
                    ui.add_space(2.0);
                    for (i, m) in app.macros.iter().enumerate() {
                        let hotkey = app
                            .hotkey_for(i)
                            .map(|h| format!("  [{}]", h))
                            .unwrap_or_default();
                        let text = format!("{}{}", m.name, hotkey);
                        let frame = egui::Frame::new()
                            .fill(if i == selected {
                                app.theme.selection
                            } else {
                                egui::Color32::TRANSPARENT
                            })
                            .corner_radius(3.0)
                            .inner_margin(egui::Margin {
                                left: 4,
                                right: 4,
                                top: 2,
                                bottom: 2,
                            });
                        let resp = frame
                            .show(ui, |ui| {
                                ui.set_width(width - 20.0);
                                ui.label(egui::RichText::new(&text).size(12.0))
                            })
                            .response
                            .interact(egui::Sense::click());
                        // 与侧栏宏列表一致：单击只选中，双击才执行（Enter 仍可执行）。
                        if resp.clicked()
                            && let Some(popup) = app.macro_popup.as_mut()
                        {
                            popup.selected = i;
                        }
                        if resp.double_clicked() {
                            clicked = Some(i);
                        }
                    }
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("↑↓ 选择，Enter 执行，Esc 关闭")
                            .size(10.0)
                            .color(app.theme.section_text),
                    );
                });
        });
    if let Some(i) = clicked {
        app.macro_popup = None;
        app.start_macro(i);
    }
}

/// 宏编辑窗口（C# `MacroEditorWindow`，560×400 不可缩放）：
/// 左步骤列表（`summary()`），右四按钮，底部快捷键下拉 + 确定/取消。
pub fn draw_macro_editor(app: &mut crate::app::ComtoolApp, ctx: &egui::Context) {
    if app.macro_editor.is_none() {
        return;
    }
    let style = crate::dialog::Style::from_theme(&app.theme);
    let mut discard = false;
    let mut apply = false;
    let closed = crate::dialog::show(
        ctx,
        style,
        "macro_editor",
        "宏编辑",
        egui::vec2(560.0, 432.0),
        egui::Margin::same(6),
        |ui, _content| {
            let card_bg = app.theme.card_bg;
            let border = app.theme.border;
            if let Some(ed) = app.macro_editor.as_mut() {
                // C# `Grid Margin="12"`：egui 窗口自带 6px 内边距，这里再补 6px。
                egui::Frame::NONE
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.spacing_mut().interact_size.y = 32.0;
                        ui.label(egui::RichText::new(&ed.name).size(13.0).strong());
                        // C# 名称行 Margin="0,0,0,8"；egui 已含 8px 行距，再补 6。
                        ui.add_space(6.0);
                        // C# 第 1 行为 `*`：列表占满剩余高度；底部行为 32px 控件加 10px 间距。
                        // 实测列表外框 308、底行控件高 32，间距 10，预留 43 与 C# 对齐。
                        let list_h = (ui.available_height() - 43.0).max(120.0);
                        ui.horizontal(|ui| {
                            // C# 列表与右列按钮间距 7px（`shot-cs-macro-editor.png` 实测）。
                            ui.spacing_mut().item_spacing.x = 7.0;
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width() - 140.0);
                                egui::Frame::new()
                                    .fill(card_bg)
                                    .stroke(egui::Stroke::new(1.0, border))
                                    .inner_margin(egui::Margin::same(1))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .auto_shrink([false, false])
                                            .max_height(list_h - 2.0)
                                            .min_scrolled_height(list_h - 2.0)
                                            .show(ui, |ui| {
                                                // C# ListBoxItem：整行高 40、选中底色 #99c9ef、
                                                // 文本左距 15（截图像素实测）。
                                                let row_w = ui.available_width();
                                                let font = egui::TextStyle::Body.resolve(ui.style());
                                                let color = ui.visuals().text_color();
                                                for (i, step) in ed.steps.iter().enumerate() {
                                                    let (rect, resp) = ui.allocate_exact_size(
                                                        egui::vec2(row_w, 40.0),
                                                        egui::Sense::click(),
                                                    );
                                                    let painter = ui.painter();
                                                    if ed.selected == Some(i) {
                                                        painter.rect_filled(
                                                            rect,
                                                            0.0,
                                                            egui::Color32::from_rgb(
                                                                0x99, 0xc9, 0xef,
                                                            ),
                                                        );
                                                    }
                                                    let galley = painter.layout_no_wrap(
                                                        step.summary(),
                                                        font.clone(),
                                                        color,
                                                    );
                                                    painter.galley(
                                                        egui::pos2(
                                                            rect.left() + 15.0,
                                                            rect.center().y
                                                                - galley.size().y * 0.5,
                                                        ),
                                                        galley,
                                                        color,
                                                    );
                                                    if resp.clicked() {
                                                        ed.selected = Some(i);
                                                    }
                                                }
                                            });
                                    });
                            });
                            ui.vertical(|ui| {
                                // C# `StackPanel Spacing="6"`；按钮实测外框高 29。
                                ui.spacing_mut().item_spacing.y = 6.0;
                                ui.spacing_mut().interact_size.y = 29.0;
                                let has_sel = ed.selected.is_some_and(|i| i < ed.steps.len());
                                if ui
                                    .add_enabled(
                                        has_sel,
                                        egui::Button::new("编辑选定的行")
                                            .min_size(egui::vec2(132.0, 29.0)),
                                    )
                                    .clicked()
                                    && let Some(i) = ed.selected
                                {
                                    ed.step_editor = Some(StepEditor::new(ed.steps.get(i), i));
                                }
                                if ui
                                    .add(
                                        egui::Button::new("在上方插入新行")
                                            .min_size(egui::vec2(132.0, 29.0)),
                                    )
                                    .clicked()
                                {
                                    let idx = ed.selected.unwrap_or(0).min(ed.steps.len());
                                    ed.step_editor = Some(StepEditor::new(None, idx));
                                }
                                if ui
                                    .add(
                                        egui::Button::new("在下方插入新行")
                                            .min_size(egui::vec2(132.0, 29.0)),
                                    )
                                    .clicked()
                                {
                                    let idx = ed
                                        .selected
                                        .map(|i| i + 1)
                                        .unwrap_or(ed.steps.len())
                                        .min(ed.steps.len());
                                    ed.step_editor = Some(StepEditor::new(None, idx));
                                }
                                if ui
                                    .add_enabled(
                                        has_sel,
                                        egui::Button::new("删除行")
                                            .min_size(egui::vec2(132.0, 29.0)),
                                    )
                                    .clicked()
                                {
                                    ed.delete_selected();
                                }
                            });
                        });
                        // C# 底行 Margin="0,10,0,0"；egui 已含 8px 行距，再补 7。
                        ui.add_space(7.0);
                        ui.horizontal(|ui| {
                            ui.label("快捷键:");
                            let current = ed.hotkey.clone().unwrap_or_else(|| "<none>".into());
                            with_field_style(ui, |ui| {
                                egui::ComboBox::from_id_salt("macro_editor_hotkey")
                                    .icon(combo_chevron)
                                    .selected_text(&current)
                                    .width(140.0)
                                    .show_ui(ui, |ui| {
                                        for opt in crate::macro_hotkey::Hotkey::options() {
                                            let value = (opt != "<none>").then(|| opt.clone());
                                            ui.selectable_value(&mut ed.hotkey, value, &opt);
                                        }
                                    });
                            });
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new("或使用 Ctrl+SPACE 显示宏弹出菜单")
                                            .size(10.0)
                                            .color(egui::Color32::from_rgb(0x9e, 0x9e, 0x9e)),
                                    );
                                },
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().interact_size.y = 29.0;
                                    if ui
                                        .add_sized([80.0, 29.0], egui::Button::new("取消"))
                                        .clicked()
                                    {
                                        discard = true;
                                    }
                                    if ui
                                        .add_sized([80.0, 29.0], egui::Button::new("确定"))
                                        .clicked()
                                    {
                                        apply = true;
                                    }
                                },
                            );
                        });
                    });
            }
            false
        },
    );
    if apply {
        app.apply_editor();
    } else if closed || discard {
        app.macro_editor = None;
    }
}

/// 步骤编辑对话框（C# `MacroStepEditorDialog`，440×300）：
/// 文本/按键/睡眠/等待字符串 四个单选项，确定后替换选行或插入新行。
pub fn draw_step_editor(app: &mut crate::app::ComtoolApp, ctx: &egui::Context) {
    if !app
        .macro_editor
        .as_ref()
        .is_some_and(|e| e.step_editor.is_some())
    {
        return;
    }
    let style = crate::dialog::Style::from_theme(&app.theme);
    let mut confirm = false;
    let mut cancel = false;
    let closed = crate::dialog::show(
        ctx,
        style,
        "macro_step_editor",
        "宏编辑",
        // C# `MacroStepEditorDialog` 客户区 440×300。
        egui::vec2(440.0, 332.0),
        egui::Margin::same(6),
        |ui, _content| {
            if let Some(se) = app
                .macro_editor
                .as_mut()
                .and_then(|e| e.step_editor.as_mut())
            {
                // C# `Grid Margin="14"`：窗口自带 6px，再补 8px。
                egui::Frame::NONE
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.spacing_mut().interact_size.y = 32.0;
                        ui.spacing_mut().item_spacing.y = 8.0;
                        // C# 子面板 `Margin="24,0,0,0"`。
                        ui.spacing_mut().indent = 24.0;
                        if radio_row(ui, se.kind == StepKind::Text, "文本").clicked() {
                            se.kind = StepKind::Text;
                        }
                        if se.kind == StepKind::Text {
                            ui.indent("macro_step_text", |ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                with_field_style(ui, |ui| {
                                    ui.add_sized(
                                        [ui.available_width(), 32.0],
                                        egui::TextEdit::singleline(&mut se.text)
                                            .hint_text("要发送的文本"),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("按键之间的延迟:");
                                    numeric_field(
                                        ui,
                                        &mut se.key_delay_ms,
                                        NumField::fluent(90.0, 0, 5000, 1),
                                    );
                                    ui.label("ms");
                                });
                            });
                        }
                        if radio_row(ui, se.kind == StepKind::Key, "按键").clicked() {
                            se.kind = StepKind::Key;
                        }
                        if se.kind == StepKind::Key {
                            ui.indent("macro_step_key", |ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                let combo_w = ui.available_width();
                                with_field_style(ui, |ui| {
                                    egui::ComboBox::from_id_salt("macro_step_keyname")
                                        .icon(combo_chevron)
                                        .selected_text(&se.key)
                                        .width(combo_w)
                                        .show_ui(ui, |ui| {
                                            for k in comtool_core::macros::MacroKeys::ALL {
                                                ui.selectable_value(&mut se.key, k.to_string(), k);
                                            }
                                        });
                                });
                            });
                        }
                        if radio_row(ui, se.kind == StepKind::Sleep, "睡眠").clicked() {
                            se.kind = StepKind::Sleep;
                        }
                        if se.kind == StepKind::Sleep {
                            ui.indent("macro_step_sleep", |ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                ui.horizontal(|ui| {
                                    numeric_field(
                                        ui,
                                        &mut se.sleep_ms,
                                        NumField::fluent(120.0, 0, 600_000, 1),
                                    );
                                    ui.label("ms");
                                });
                            });
                        }
                        if radio_row(ui, se.kind == StepKind::Wait, "等待字符串").clicked() {
                            se.kind = StepKind::Wait;
                        }
                        if se.kind == StepKind::Wait {
                            ui.indent("macro_step_wait", |ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                with_field_style(ui, |ui| {
                                    ui.add_sized(
                                        [ui.available_width(), 32.0],
                                        egui::TextEdit::singleline(&mut se.pattern)
                                            .hint_text("模式（可用 * / ? 通配符）"),
                                    );
                                });
                            });
                        }
                        // C# 按钮行 `Margin="0,12,0,0"`，无分隔线。
                        // 上一个单选项已推进 8px item_spacing，这里再补 4px 凑 12。
                        ui.add_space(4.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().interact_size.y = 29.0;
                            if ui
                                .add_sized([80.0, 29.0], egui::Button::new("取消"))
                                .clicked()
                            {
                                cancel = true;
                            }
                            if ui
                                .add_sized([80.0, 29.0], egui::Button::new("确定"))
                                .clicked()
                            {
                                confirm = true;
                            }
                        });
                    });
            }
            false
        },
    );
    if confirm {
        if let Some(ed) = app.macro_editor.as_mut()
            && let Some(se) = ed.step_editor.take()
        {
            ed.apply_step_editor(se);
        }
    } else if (cancel || closed)
        && let Some(ed) = app.macro_editor.as_mut()
    {
        ed.step_editor = None;
    }
}

/// 命名/删除/提示对话框统一入口（每帧在 `ui()` 末尾调用）。
pub fn draw_macro_dialogs(app: &mut crate::app::ComtoolApp, ctx: &egui::Context) {
    draw_name_dialog(app, ctx);
    draw_delete_dialog(app, ctx);
    draw_info_dialog(app, ctx);
}

/// 宏对话框左侧图标（C# `TextBlock` + Font Awesome，左上对齐）。
fn dialog_icon(
    ui: &mut egui::Ui,
    at: egui::Pos2,
    glyph: char,
    size: f32,
    color: egui::Color32,
) {
    ui.painter().text(
        at,
        egui::Align2::LEFT_TOP,
        glyph,
        egui::FontId::new(
            size,
            egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
        ),
        color,
    );
}

/// 蓝色信息/删除图标（C# `#0078d7`）。
const INFO_BLUE: egui::Color32 = egui::Color32::from_rgb(0x00, 0x78, 0xd7);
/// 铅笔图标色（C# `#2f7ed8`）。
const PENCIL_BLUE: egui::Color32 = egui::Color32::from_rgb(0x2f, 0x7e, 0xd8);

fn draw_name_dialog(app: &mut crate::app::ComtoolApp, ctx: &egui::Context) {
    if app.macro_name_dialog.is_none() {
        return;
    }
    let style = crate::dialog::Style::from_theme(&app.theme);
    let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let mut cancel = false;
    let mut apply = false;
    let mut valid = false;
    let closed = crate::dialog::show(
        ctx,
        style,
        "macro_name_dialog",
        crate::dialog::DEFAULT_TITLE,
        egui::vec2(460.0, 200.0),
        egui::Margin::same(16),
        |ui, content| {
            // C#：40px 铅笔图标，右距 18；输入区在图标右侧。
            dialog_icon(
                ui,
                egui::pos2(content.left(), content.top() + 4.0),
                '\u{f303}',
                40.0,
                PENCIL_BLUE,
            );
            let button_y = content.bottom() - 30.0;
            let input_rect = egui::Rect::from_min_max(
                egui::pos2(content.left() + 58.0, content.top()),
                egui::pos2(content.right(), button_y - 16.0),
            );
            if let Some(d) = app.macro_name_dialog.as_mut() {
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(input_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                    |ui| {
                        ui.set_width(input_rect.width());
                        ui.label(egui::RichText::new("请为此宏输入一个名称").size(12.0));
                        ui.add_space(8.0);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut d.value)
                                .font(egui::FontId::proportional(13.0))
                                .desired_width(f32::INFINITY),
                        );
                        let no_focus = ctx.memory(|m| m.focused().is_none());
                        if no_focus {
                            resp.request_focus();
                            // C# 命名框默认全选（`box.SelectAll()`），输入即替换默认名。
                            if let Some(mut state) = egui::TextEdit::load_state(ctx, resp.id) {
                                state.cursor.set_char_range(Some(
                                    egui::text::CCursorRange::two(
                                        egui::text::CCursor::new(0),
                                        egui::text::CCursor::new(d.value.chars().count()),
                                    ),
                                ));
                                state.store(ctx, resp.id);
                            }
                        }
                    },
                );
                valid = d.take_trimmed().is_some();
            }
            let buttons = [
                crate::dialog::Btn::ok("macro_name_ok").enabled(valid),
                crate::dialog::Btn::cancel("macro_name_cancel"),
            ];
            if let Some(i) = crate::dialog::row(
                ui,
                content,
                button_y,
                &buttons,
                12.0,
                crate::dialog::RowAlign::Center,
                &style,
            ) {
                if i == 0 {
                    apply = true;
                } else {
                    cancel = true;
                }
            }
            false
        },
    );
    if (apply || enter) && valid {
        app.apply_name();
    } else if closed || cancel {
        app.macro_name_dialog = None;
    }
}

fn draw_delete_dialog(app: &mut crate::app::ComtoolApp, ctx: &egui::Context) {
    let Some(confirm) = app.macro_confirm.as_ref() else {
        return;
    };
    let crate::macro_ui::MacroConfirmKind::Delete(macro_id) = &confirm.kind else {
        app.macro_confirm = None;
        return;
    };
    let name = app
        .macros
        .iter()
        .find(|m| &m.id == macro_id)
        .map(|m| m.name.clone())
        .unwrap_or_default();
    let style = crate::dialog::Style::from_theme(&app.theme);
    let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let mut cancel = false;
    let mut yes = false;
    let closed = crate::dialog::show(
        ctx,
        style,
        "macro_delete_dialog",
        crate::dialog::DEFAULT_TITLE,
        egui::vec2(460.0, 170.0),
        egui::Margin::same(16),
        |ui, content| {
            dialog_icon(
                ui,
                egui::pos2(content.left(), content.top() + 2.0),
                '\u{f05a}',
                28.0,
                INFO_BLUE,
            );
            let message = format!("确定删除宏 \"{name}\" 吗？");
            let galley = ui.fonts_mut(|f| {
                f.layout(
                    message.clone(),
                    egui::FontId::proportional(12.0),
                    style.text,
                    content.width() - 42.0,
                )
            });
            ui.painter().galley(
                egui::pos2(content.left() + 42.0, content.top() + 2.0),
                galley,
                style.text,
            );
            let button_y = content.bottom() - 30.0;
            let buttons = [
                crate::dialog::Btn::yes("macro_delete_yes"),
                crate::dialog::Btn::no("macro_delete_no"),
            ];
            if let Some(i) = crate::dialog::row(
                ui,
                content,
                button_y,
                &buttons,
                12.0,
                crate::dialog::RowAlign::Center,
                &style,
            ) {
                if i == 0 {
                    yes = true;
                } else {
                    cancel = true;
                }
            }
            false
        },
    );
    if yes || enter {
        app.confirm_delete();
    } else if closed || cancel {
        app.macro_confirm = None;
    }
}

fn draw_info_dialog(app: &mut crate::app::ComtoolApp, ctx: &egui::Context) {
    let Some(dialog) = app.macro_info.as_ref() else {
        return;
    };
    let title = dialog.title.clone();
    let message = dialog.message.clone();
    let warning = dialog.kind == crate::macro_ui::InfoKind::ExportWarning;
    let style = crate::dialog::Style::from_theme(&app.theme);
    let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let mut close = false;
    let mut yes = false;
    let closed = crate::dialog::show(
        ctx,
        style,
        "macro_info_dialog",
        &title,
        egui::vec2(460.0, if warning { 200.0 } else { 190.0 }),
        egui::Margin::same(16),
        |ui, content| {
            dialog_icon(
                ui,
                egui::pos2(content.left(), content.top() + 2.0),
                '\u{f05a}',
                28.0,
                INFO_BLUE,
            );
            let galley = ui.fonts_mut(|f| {
                f.layout(
                    message.clone(),
                    egui::FontId::proportional(12.0),
                    style.text,
                    content.width() - 42.0,
                )
            });
            ui.painter().galley(
                egui::pos2(content.left() + 42.0, content.top() + 2.0),
                galley,
                style.text,
            );
            let button_y = content.bottom() - 30.0;
            let buttons: Vec<crate::dialog::Btn> = if warning {
                vec![
                    crate::dialog::Btn::yes("macro_info_yes"),
                    crate::dialog::Btn::no("macro_info_no"),
                ]
            } else {
                vec![crate::dialog::Btn::ok("macro_info_ok")]
            };
            if let Some(i) = crate::dialog::row(
                ui,
                content,
                button_y,
                &buttons,
                12.0,
                crate::dialog::RowAlign::Center,
                &style,
            ) {
                if warning && i == 0 {
                    yes = true;
                } else {
                    close = true;
                }
            }
            false
        },
    );
    if warning && (yes || enter) {
        app.confirm_export_warning();
    } else if close || closed {
        app.macro_info = None;
    }
}

/// 非 Windows 平台的文件路径输入框（导入/导出共用）。
pub fn draw_macro_path_dialog(app: &mut crate::app::ComtoolApp, ctx: &egui::Context) {
    let Some(purpose) = app.macro_path_dialog.as_ref().map(|d| d.purpose) else {
        return;
    };
    let title = match purpose {
        PathPurpose::Import => "导入宏",
        PathPurpose::Export => "导出宏",
    };
    let style = crate::dialog::Style::from_theme(&app.theme);
    let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let mut cancel = false;
    let mut action: Option<(PathPurpose, String)> = None;
    let closed = crate::dialog::show(
        ctx,
        style,
        "macro_path_dialog",
        title,
        egui::vec2(460.0, 170.0),
        egui::Margin::same(16),
        |ui, content| {
            ui.label(match purpose {
                PathPurpose::Import => "宏文件路径：",
                PathPurpose::Export => "导出到：",
            });
            if let Some(d) = app.macro_path_dialog.as_mut() {
                ui.add(
                    egui::TextEdit::singleline(&mut d.value)
                        .font(egui::FontId::proportional(13.0))
                        .desired_width(f32::INFINITY)
                        .hint_text("文件路径"),
                );
                let button_y = content.bottom() - 30.0;
                let valid = !d.value.trim().is_empty();
                let buttons = [
                    crate::dialog::Btn::text("macro_path_ok", "确定").enabled(valid),
                    crate::dialog::Btn::text("macro_path_cancel", "取消"),
                ];
                if let Some(i) = crate::dialog::row(
                    ui,
                    content,
                    button_y,
                    &buttons,
                    8.0,
                    crate::dialog::RowAlign::Right,
                    &style,
                ) {
                    if i == 0 {
                        action = Some((purpose, d.value.trim().to_string()));
                    } else {
                        cancel = true;
                    }
                }
                if enter && valid {
                    action = Some((purpose, d.value.trim().to_string()));
                }
            }
            false
        },
    );
    if let Some((purpose, path)) = action {
        let path = std::path::PathBuf::from(path);
        match purpose {
            PathPurpose::Import => app.import_macros_file(&path),
            PathPurpose::Export => app.export_macros_file(&path),
        }
    } else if closed || cancel {
        app.macro_path_dialog = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_name_falls_back_to_first_step_summary() {
        assert_eq!(
            default_recorded_name(&[
                MacroStep::Sleep { ms: 5 },
                MacroStep::Key { key: "F5".into() }
            ]),
            "SLEEP ms=5"
        );
    }

    #[test]
    fn now_ms_is_monotonic_enough() {
        let a = now_ms();
        let b = now_ms();
        assert!(b >= a);
    }
}
