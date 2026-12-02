//! 宏界面状态与对话框（M4-WP5）。
//!
//! 纯逻辑部分（默认名、时间、步骤编辑）可直接单测；绘制函数
//! （`draw_*`）在后续任务接入 `ComtoolApp`。

use std::time::{SystemTime, UNIX_EPOCH};

use comtool_core::macros::{MacroRecorder, MacroRun, MacroStep};

/// 录制横幅固定文案（照 C#）。
pub const RECORDING_BANNER_TEXT: &str =
    "● 正在录制新宏: 您在当前终端中键入的所有内容都将被保存。";
/// 横幅右侧停止按钮。
pub const RECORDING_STOP_LABEL: &str = "停止";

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
    s.chars()
        .any(|c| !c.is_control() || c == '\t' || c == '\r')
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

/// 宏编辑窗口（在副本上操作，取消不改原宏；Review Focus 4）。
pub struct MacroEditor {
    pub index: usize,
    pub name: String,
    pub steps: Vec<MacroStep>,
    pub hotkey: Option<String>,
    pub selected: Option<usize>,
    pub step_editor: Option<StepEditor>,
}

/// 命名对话框的两种用途。
#[derive(Debug, Clone)]
pub enum NamePurpose {
    Rename(usize),
    SaveRecording(Vec<MacroStep>),
}

pub struct MacroNameDialog {
    pub value: String,
    pub purpose: NamePurpose,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroConfirmKind {
    Delete(usize),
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
    let mut stop_resp: Option<egui::Response> = None;
    let inner = ui.horizontal(|ui| {
        ui.set_min_height(26.0);
        ui.label(
            egui::RichText::new(RECORDING_BANNER_TEXT)
                .size(11.0)
                .color(egui::Color32::from_rgb(201, 42, 42)),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            stop_resp = Some(ui.add_sized(
                [64.0, 20.0],
                egui::Button::new(RECORDING_STOP_LABEL),
            ));
        });
    });
    let rect = inner.response.rect;
    // `add` 插到图层后面，背景不压住已绘制的文字。
    ui.painter().add(egui::epaint::RectShape::filled(
        rect,
        0.0,
        egui::Color32::from_rgb(255, 243, 243),
    ));
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(1.0, egui::Color32::from_rgb(224, 49, 49)),
    );
    if stop_resp.is_some_and(|r| r.clicked())
        && let Some(steps) = app.stop_recording()
    {
        app.macro_name_dialog = Some(MacroNameDialog {
            value: default_recorded_name(&steps),
            purpose: NamePurpose::SaveRecording(steps),
        });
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
