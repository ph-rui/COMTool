//! 终端 Shift+右键菜单（C# `OpenTerminalContextMenu`）。
//!
//! 结构、顺序、文案与 C# 19 项 + 4 条分隔线一致。COMTool 已实现的能力接通；
//! RTF 复制与打印仍置灰（C# 依赖 Win32 剪贴板格式与 PowerShell 打印，
//! Rust 侧暂无等价实现），后续任务逐项处理。终端显示子菜单（重置输出、
//! 清除回滚、设置标题、滚动条、全屏、只读）、录制终端输出、保存到文件、
//! 事件日志已接通。
//!
//! 菜单内容先构造成纯数据 [`Entry`] 列表，便于单测锁定顺序与启用条件；
//! [`show`] 只负责把数据画成 egui 菜单。

use comtool_term::HighlightScheme;

/// 编码菜单项（C# `TerminalEncodings`；当前只持久化，不参与终端解码）。
pub const ENCODINGS: [&str; 6] = ["ASCII", "UTF-8", "UTF-16", "GBK", "GB2312", "GB18030"];

/// 终端显示子菜单（C# `BuildDisplayMenuItem`）。
const DISPLAY_ITEMS: [(&str, Option<&str>); 6] = [
    ("重置终端输出", None),
    ("清除终端回滚", None),
    ("设置终端标题", None),
    ("切换终端滚动条", None),
    ("全屏终端", Some("F11")),
    ("只读终端", None),
];

/// 特殊命令子菜单顶层 5 项（C# `SpecialCommands.TopLevel`，本轮全部置灰）。
const SPECIAL_ITEMS: [&str; 5] = [
    "Break",
    "SIGINT（中断）",
    "SIGTERM（终止）",
    "SIGKILL（强制结束）",
    "SIGHUP（挂断）",
];

/// 更多信号（C# `SpecialCommands.More`，本轮全部置灰）。
const MORE_SIGNAL_ITEMS: [&str; 14] = [
    "SIGABRT（中止）",
    "SIGALRM（闹钟）",
    "SIGCONT（继续）",
    "SIGSTOP（停止）",
    "SIGTSTP（暂停）",
    "SIGTTIN（终端输入）",
    "SIGTTOU（终端输出）",
    "SIGURG（紧急）",
    "SIGUSR1（用户 1）",
    "SIGUSR2（用户 2）",
    "SIGVTALRM（虚拟闹钟）",
    "SIGXCPU（CPU 超限）",
    "SIGXFSZ（文件大小超限）",
    "SIGQUIT（注销）",
];

/// 子菜单标签（对齐 C# `SyntaxHighlightMenuItems`）。
pub(crate) fn scheme_label(scheme: HighlightScheme) -> &'static str {
    match scheme {
        HighlightScheme::Default => "默认",
        HighlightScheme::ErrorWarning => "错误/警告/成功关键字",
        HighlightScheme::UnixShell => "Unix shell 脚本",
        HighlightScheme::Cisco => "Cisco（网络配置）",
        HighlightScheme::Sql => "SQL 语法",
        HighlightScheme::Standard => "标准关键字",
        HighlightScheme::PerLine => "逐行",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Copy,
    CopyAll,
    Paste,
    Find,
    OpenFont,
    SetScheme(HighlightScheme),
    MacroPopup,
    ToggleRecording,
    ToggleOutputRecording,
    SaveTranscript,
    EventLog,
    ZmodemReceive,
    ZmodemSend,
    OpenSettings,
    SetEncoding(&'static str),
    ResetOutput,
    ClearScrollback,
    SetTitle,
    ToggleScrollbar,
    ToggleFullscreen,
    ToggleReadOnly,
}

/// 当前终端/应用状态，决定菜单项的启用与勾选。
#[derive(Clone, Debug)]
pub struct State {
    pub has_selection: bool,
    pub live: bool,
    pub zmodem_active: bool,
    pub macro_count: usize,
    pub can_record: bool,
    /// 该终端存在（决定「录制终端输出」「保存到文件」是否可用）。
    pub has_tab: bool,
    /// 该终端正在录制输出（菜单文案切换为「停止录制终端输出」）。
    pub recording_output: bool,
    pub scheme: HighlightScheme,
    pub encoding: String,
    pub read_only: bool,
}

/// 菜单条目：普通项、分隔线，或带子菜单的项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Separator,
    Item(Item),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub shortcut: Option<&'static str>,
    pub enabled: bool,
    pub checked: bool,
    pub action: Option<Action>,
    pub children: Vec<Entry>,
}

fn item(
    label: impl Into<String>,
    shortcut: Option<&'static str>,
    enabled: bool,
    action: Option<Action>,
) -> Entry {
    Entry::Item(Item {
        label: label.into(),
        shortcut,
        enabled,
        checked: false,
        action,
        children: Vec::new(),
    })
}

fn checkable(
    label: impl Into<String>,
    checked: bool,
    action: Option<Action>,
) -> Entry {
    Entry::Item(Item {
        label: label.into(),
        shortcut: None,
        enabled: action.is_some(),
        checked,
        action,
        children: Vec::new(),
    })
}

fn disabled(label: &str) -> Entry {
    item(label, None, false, None)
}

fn submenu(label: &str, children: Vec<Entry>) -> Entry {
    Entry::Item(Item {
        label: label.into(),
        shortcut: None,
        enabled: true,
        checked: false,
        action: None,
        children,
    })
}

/// 构造与 C# 顺序一致的完整菜单。
pub fn build(state: &State) -> Vec<Entry> {
    let mut out = Vec::new();

    out.push(item("复制", None, state.has_selection, Some(Action::Copy)));
    out.push(item("复制全部", None, state.live, Some(Action::CopyAll)));
    out.push(item(
        "复制带格式文本（RTF）",
        None,
        false,
        None,
    ));
    out.push(item(
        "粘贴",
        Some("Shift+INSERT"),
        state.live && !state.read_only,
        Some(Action::Paste),
    ));
    out.push(item(
        "查找",
        Some("Ctrl+Shift+F"),
        true,
        Some(Action::Find),
    ));
    out.push(Entry::Separator);

    out.push(item("字体设置", None, true, Some(Action::OpenFont)));
    out.push(submenu(
        "终端显示",
        DISPLAY_ITEMS
            .iter()
            .map(|(label, shortcut)| match *label {
                "重置终端输出" => item(*label, *shortcut, true, Some(Action::ResetOutput)),
                "清除终端回滚" => item(*label, *shortcut, true, Some(Action::ClearScrollback)),
                "设置终端标题" => item(*label, *shortcut, true, Some(Action::SetTitle)),
                "切换终端滚动条" => item(*label, *shortcut, true, Some(Action::ToggleScrollbar)),
                "全屏终端" => item(*label, *shortcut, true, Some(Action::ToggleFullscreen)),
                "只读终端" => checkable(
                    *label,
                    state.read_only,
                    Some(Action::ToggleReadOnly),
                ),
                _ => disabled(label),
            })
            .collect(),
    ));
    out.push(submenu(
        "语法高亮",
        HighlightScheme::MENU
            .iter()
            .map(|&scheme| {
                checkable(
                    scheme_label(scheme),
                    scheme == state.scheme,
                    Some(Action::SetScheme(scheme)),
                )
            })
            .collect(),
    ));
    out.push(Entry::Separator);

    out.push(item(
        "执行宏",
        Some("Ctrl+空格"),
        state.macro_count > 0,
        Some(Action::MacroPopup),
    ));
    out.push(item(
        "录制宏",
        None,
        state.can_record,
        Some(Action::ToggleRecording),
    ));
    out.push(item(
        if state.recording_output {
            "停止录制终端输出"
        } else {
            "录制终端输出到文件"
        },
        None,
        state.has_tab,
        Some(Action::ToggleOutputRecording),
    ));
    out.push(item(
        "保存到文件",
        Some("Ctrl+Shift+S"),
        state.live,
        Some(Action::SaveTranscript),
    ));
    out.push(item("打印", Some("Ctrl+Shift+P"), false, None));
    out.push(Entry::Separator);

    out.push(item(
        "使用 Zmodem 接收文件",
        None,
        state.live && !state.zmodem_active,
        Some(Action::ZmodemReceive),
    ));
    out.push(item(
        "使用 Zmodem 发送文件",
        None,
        state.live && !state.zmodem_active,
        Some(Action::ZmodemSend),
    ));
    out.push(Entry::Separator);

    out.push(item(
        "更改终端设置…",
        None,
        true,
        Some(Action::OpenSettings),
    ));
    out.push(submenu(
        "编码",
        ENCODINGS
            .iter()
            .map(|&name| {
                checkable(
                    name,
                    name.eq_ignore_ascii_case(state.encoding.trim()),
                    Some(Action::SetEncoding(name)),
                )
            })
            .collect(),
    ));
    out.push(submenu(
        "特殊命令",
        SPECIAL_ITEMS
            .iter()
            .map(|label| disabled(label))
            .chain(std::iter::once(submenu(
                "更多信号",
                MORE_SIGNAL_ITEMS.iter().map(|label| disabled(label)).collect(),
            )))
            .collect(),
    ));
    out.push(item("事件日志", None, true, Some(Action::EventLog)));

    out
}

/// 把菜单数据画成 egui 菜单；点击动作追加到 `actions`。
pub fn show(ui: &mut egui::Ui, state: &State, actions: &mut Vec<Action>) {
    show_entries(ui, &build(state), actions);
}

/// 菜单内容宽度与行高（C# Fluent 菜单像素实测：外框 232×615，行距 30px、
/// 分隔线相邻项中心距 39px）。egui popup 的 `Frame::popup` 内边距为 6，
/// 内容宽 218 时外框 232。
const MENU_CONTENT_W: f32 = 218.0;
const MENU_ROW_H: f32 = 30.0;
/// C# Fluent 菜单配色：底色、1px 边框、分隔线。
const MENU_FILL: egui::Color32 = egui::Color32::from_rgb(0xf2, 0xf2, 0xf2);
const MENU_STROKE: egui::Color32 = egui::Color32::from_rgb(0x74, 0x74, 0x74);
const MENU_SEPARATOR: egui::Color32 = egui::Color32::from_rgb(0x91, 0x91, 0x91);

/// 终端菜单专用弹层样式；只作用于该菜单，不改全局 `window_fill`。
/// 上边距 2px 对齐 C# 首项文字位置（其余方向沿用 popup 默认 6px）。
pub fn frame(style: &egui::Style) -> egui::Frame {
    egui::Frame::popup(style)
        .fill(MENU_FILL)
        .stroke(egui::Stroke::new(1.0, MENU_STROKE))
        .corner_radius(4)
        .inner_margin(egui::Margin {
            left: 6,
            right: 6,
            top: 2,
            bottom: 6,
        })
}

/// 子菜单沿用顶层弹层的 C# 配色与内边距。egui 的子菜单由
/// `SubMenuButton` 按 `MenuConfig` 自行建窗，默认取全局 `window_fill`（白底）
/// 与 6px 四边内边距，需逐项覆盖后才能与顶层一致。
fn submenu_config() -> egui::containers::menu::MenuConfig {
    egui::containers::menu::MenuConfig::new().style(|s: &mut egui::Style| {
        s.visuals.window_fill = MENU_FILL;
        s.visuals.window_stroke = egui::Stroke::new(1.0, MENU_STROKE);
        s.visuals.menu_corner_radius = egui::CornerRadius::same(4);
        s.spacing.menu_margin = egui::Margin {
            left: 6,
            right: 6,
            top: 2,
            bottom: 6,
        };
    })
}

/// C# Fluent 子菜单箭头：8×16 的 `>` 折线，2px 描边。
fn chevron_atom() -> egui::Atom<'static> {
    egui::AtomKind::closure(|_ui, _args| {
        let size = egui::vec2(16.0, 16.0);
        egui::IntoSizedResult {
            intrinsic_size: size,
            sized: egui::SizedAtomKind::Paint {
                paint: std::sync::Arc::new(|ui: &egui::Ui, args: egui::AtomPaintArgs| {
                    let c = args.rect.center() + egui::vec2(1.0, 1.0);
                    ui.painter().add(egui::Shape::line(
                        vec![
                            egui::pos2(c.x - 3.0, c.y - 7.0),
                            egui::pos2(c.x + 3.0, c.y),
                            egui::pos2(c.x - 3.0, c.y + 7.0),
                        ],
                        egui::Stroke::new(1.3, args.fallback_text_color),
                    ));
                }),
                size,
            },
        }
    })
    .into()
}

fn show_entries(ui: &mut egui::Ui, entries: &[Entry], actions: &mut Vec<Action>) {
    ui.set_width(MENU_CONTENT_W);
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.spacing_mut().interact_size.y = MENU_ROW_H;
    for entry in entries {
        match entry {
            Entry::Separator => {
                // C# Fluent 分隔线：1px #919191、左右各缩进 12px；上方留 5px、
                // 下方留 3px，使分隔线落在 C# 的行间位置且相邻项中心距为 39px。
                // 弹层左右内边距为 6，故相对内容区再缩进 6px。
                ui.add_space(5.0);
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                let y = rect.center().y;
                ui.painter().line_segment(
                    [
                        egui::pos2(rect.left() + 6.0, y),
                        egui::pos2(rect.right() - 6.0, y),
                    ],
                    egui::Stroke::new(1.0, MENU_SEPARATOR),
                );
                ui.add_space(3.0);
            }
            Entry::Item(item) => {
                if !item.children.is_empty() {
                    // C# 子菜单箭头为 8×16、2px 细折线；egui 默认画实心三角，这里自绘。
                    let button = egui::Button::new(&item.label).right_text(chevron_atom());
                    egui::containers::menu::SubMenuButton::from_button(button)
                        .config(submenu_config())
                        .ui(ui, |ui| show_entries(ui, &item.children, actions));
                    continue;
                }
                let button = egui::Button::new(&item.label)
                    .selected(item.checked)
                    .shortcut_text(item.shortcut.unwrap_or_default());
                if ui.add_enabled(item.enabled, button).clicked()
                    && let Some(action) = item.action
                {
                    actions.push(action);
                    ui.close();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State {
            has_selection: false,
            live: false,
            zmodem_active: false,
            macro_count: 0,
            can_record: false,
            has_tab: true,
            recording_output: false,
            scheme: HighlightScheme::Default,
            encoding: "UTF-8".into(),
            read_only: false,
        }
    }

    fn labels(entries: &[Entry]) -> Vec<&str> {
        entries
            .iter()
            .map(|e| match e {
                Entry::Separator => "<sep>",
                Entry::Item(item) => item.label.as_str(),
            })
            .collect()
    }

    fn find<'a>(entries: &'a [Entry], label: &str) -> &'a Item {
        entries
            .iter()
            .find_map(|e| match e {
                Entry::Item(item) if item.label == label => Some(item),
                _ => None,
            })
            .unwrap_or_else(|| panic!("菜单缺少 {label}"))
    }

    #[test]
    fn top_level_matches_csharp_order_and_separators() {
        let entries = build(&state());
        assert_eq!(
            labels(&entries),
            vec![
                "复制",
                "复制全部",
                "复制带格式文本（RTF）",
                "粘贴",
                "查找",
                "<sep>",
                "字体设置",
                "终端显示",
                "语法高亮",
                "<sep>",
                "执行宏",
                "录制宏",
                "录制终端输出到文件",
                "保存到文件",
                "打印",
                "<sep>",
                "使用 Zmodem 接收文件",
                "使用 Zmodem 发送文件",
                "<sep>",
                "更改终端设置…",
                "编码",
                "特殊命令",
                "事件日志",
            ]
        );
    }

    #[test]
    fn enablement_follows_session_state() {
        let mut st = state();
        let idle = build(&st);
        assert!(!find(&idle, "复制").enabled, "无选区时复制置灰");
        assert!(!find(&idle, "复制全部").enabled, "未连接时复制全部置灰");
        assert!(!find(&idle, "粘贴").enabled);
        assert!(find(&idle, "查找").enabled);
        assert!(find(&idle, "字体设置").enabled);
        assert!(find(&idle, "更改终端设置…").enabled);
        assert!(!find(&idle, "执行宏").enabled);
        assert!(!find(&idle, "录制宏").enabled);
        assert!(find(&idle, "录制终端输出到文件").enabled, "有标签即可录制输出");
        assert!(!find(&idle, "保存到文件").enabled, "未连接时保存置灰");
        assert!(find(&idle, "事件日志").enabled);

        st.has_selection = true;
        st.live = true;
        st.macro_count = 3;
        st.can_record = true;
        let live = build(&st);
        assert!(find(&live, "复制").enabled);
        assert!(find(&live, "复制全部").enabled);
        assert!(find(&live, "粘贴").enabled);
        assert!(find(&live, "保存到文件").enabled);
        assert!(find(&live, "执行宏").enabled);
        assert!(find(&live, "录制宏").enabled);
        assert!(find(&live, "使用 Zmodem 接收文件").enabled);
        assert!(find(&live, "使用 Zmodem 发送文件").enabled);

        st.zmodem_active = true;
        let busy = build(&st);
        assert!(!find(&busy, "使用 Zmodem 接收文件").enabled);
        assert!(!find(&busy, "使用 Zmodem 发送文件").enabled);
    }

    #[test]
    fn encoding_and_scheme_submenus_check_current_values() {
        let mut st = state();
        st.scheme = HighlightScheme::Cisco;
        st.encoding = "GBK".into();
        let entries = build(&st);

        let encoding = find(&entries, "编码");
        assert_eq!(encoding.children.len(), ENCODINGS.len());
        let checked: Vec<&str> = encoding
            .children
            .iter()
            .filter_map(|e| match e {
                Entry::Item(item) if item.checked => Some(item.label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(checked, vec!["GBK"]);

        let scheme = find(&entries, "语法高亮");
        let checked: Vec<&str> = scheme
            .children
            .iter()
            .filter_map(|e| match e {
                Entry::Item(item) if item.checked => Some(item.label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(checked, vec!["Cisco（网络配置）"]);
    }

    #[test]
    fn unimplemented_items_are_disabled_but_present() {
        let entries = build(&state());
        for label in ["复制带格式文本（RTF）", "打印"] {
            assert!(!find(&entries, label).enabled, "{label} 应置灰");
        }
    }

    #[test]
    fn recording_label_tracks_active_recording() {
        let idle = build(&state());
        let record = find(&idle, "录制终端输出到文件");
        assert_eq!(record.action, Some(Action::ToggleOutputRecording));
        assert_eq!(find(&idle, "事件日志").action, Some(Action::EventLog));

        let mut st = state();
        st.recording_output = true;
        let recording = build(&st);
        assert_eq!(
            find(&recording, "停止录制终端输出").action,
            Some(Action::ToggleOutputRecording)
        );

        st.has_tab = false;
        let detached = build(&st);
        assert!(!find(&detached, "停止录制终端输出").enabled);
    }

    #[test]
    fn display_submenu_is_wired_and_read_only_is_checkable() {
        let mut st = state();
        let entries = build(&st);
        let display = find(&entries, "终端显示");
        assert_eq!(display.children.len(), 6);
        let labels: Vec<&str> = display
            .children
            .iter()
            .filter_map(|e| match e {
                Entry::Item(item) => Some(item.label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                "重置终端输出",
                "清除终端回滚",
                "设置终端标题",
                "切换终端滚动条",
                "全屏终端",
                "只读终端",
            ]
        );
        assert!(
            display.children.iter().all(|e| matches!(
                e,
                Entry::Item(item) if item.enabled && item.action.is_some()
            )),
            "终端显示子项全部接通"
        );
        let read_only = |entries: &[Entry]| -> bool {
            let display = find(entries, "终端显示");
            display
                .children
                .iter()
                .find_map(|e| match e {
                    Entry::Item(item) if item.label == "只读终端" => Some(item.checked),
                    _ => None,
                })
                .expect("终端显示缺少只读终端")
        };
        assert!(!read_only(&entries));
        st.read_only = true;
        let entries = build(&st);
        assert!(read_only(&entries));
        assert!(!find(&entries, "粘贴").enabled, "只读时禁用粘贴");
    }
}
