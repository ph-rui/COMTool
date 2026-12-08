//! SFTP 面板渲染（M2-WP5 T6）：工具条 / 路径栏 / 列头 / 列表 / 状态行 /
//! 冲突面板 / 行内输入。渲染期只收集动作（`SftpAct`），面板外统一执行，
//! 避免 egui 闭包内借用冲突（与 `sidebar.rs` 同一模式）。
//!
//! 布局对齐 C# `SftpPane.axaml`：首列 18px FontAwesome 类型图标，名称(*)，
//! 大小(KB) 58、最后修改 98、权限 54、所有者 70；行高 18、左右内边距 6，
//! 列表行底 `#f2f2f2`；列头 `#f7f7f7` 底 + 下边框 `#d4d4d4`；工具条
//! `#f4f4f4` 底 + 下边框 `#d4d4d4`。

use egui::{self, PointerButton, RichText, Sense};

use comtool_conn::ConnStatus;
use comtool_sftp::conflict::ConflictAction;
use comtool_sftp::entry::Entry;

use crate::app::ComtoolApp;
use crate::field_style::{checkbox_row, with_field_style};
use crate::sftp_pane::{
    Prompt, PromptMode, SftpPane, SortColumn, conflict_message, display_name, modified_text,
    permission_text, progress_percent, size_kb_text,
};
use crate::sidebar::SidebarTab;

pub const COL_ICON: f32 = 18.0;
pub const COL_SIZE: f32 = 58.0;
pub const COL_MODIFIED: f32 = 98.0;
pub const COL_PERM: f32 = 54.0;
pub const COL_OWNER: f32 = 70.0;
const COL_FIXED: f32 = COL_ICON + COL_SIZE + COL_MODIFIED + COL_PERM + COL_OWNER;
/// 行高（C# `SftpPane.axaml:419` `MinHeight="18"`）。
const ROW_H: f32 = 18.0;
/// 列表行左右内边距（C# `ListBoxItem Padding="6,0"`）。
const ROW_PAD: f32 = 6.0;
/// 列头内容高：11px 文字约 15px，加 `Padding="6,2"` 后总高 19。
const HEADER_H: f32 = 15.0;

/// 类型图标（C# `SftpEntryIconConverter` / `SftpEntryIconBrushConverter`）。
const ICON_FOLDER: char = '\u{f114}';
const ICON_FILE: char = '\u{f016}';
const ICON_LINK: char = '\u{f0c1}';
const ICON_FOLDER_RGB: [u8; 3] = [0xd9, 0x98, 0x20];
const ICON_FILE_RGB: [u8; 3] = [0x6d, 0x6d, 0x6d];
const ICON_LINK_RGB: [u8; 3] = [0x2b, 0x57, 0x9a];
/// 上级行（C# `SftpPane.axaml:98-113,361-382`）。
const PARENT_ICON: char = '\u{f148}';
const PARENT_ICON_RGB: [u8; 3] = [0x43, 0xa0, 0x47];
const PARENT_TEXT_RGB: [u8; 3] = [0x33, 0x33, 0x33];
const PARENT_HOVER_RGB: [u8; 3] = [0xee, 0xf4, 0xfb];
/// 列头底色 / 下边框 / 悬停底色 / 排序箭头（`SftpPane.axaml:86-97,292-295,306`）。
const HEADER_BG_RGB: [u8; 3] = [0xf7, 0xf7, 0xf7];
const HEADER_LINE_RGB: [u8; 3] = [0xd4, 0xd4, 0xd4];
const HEADER_HOVER_RGB: [u8; 3] = [0xe4, 0xed, 0xf7];
const SORT_GLYPH_RGB: [u8; 3] = [0x2b, 0x57, 0x9a];
/// 工具条底色 / 下边框（C# `SftpPane.axaml:121-127`：#f4f4f4、下边框 #d4d4d4 1px）。
const TOOLBAR_BG_RGB: [u8; 3] = [0xf4, 0xf4, 0xf4];
const TOOLBAR_LINE_RGB: [u8; 3] = [0xd4, 0xd4, 0xd4];

fn rgb(c: [u8; 3]) -> egui::Color32 {
    egui::Color32::from_rgb(c[0], c[1], c[2])
}

/// 名称列宽：内容宽减去左右内边距与四个定宽列。
fn name_col_width(content_w: f32) -> f32 {
    (content_w - 2.0 * ROW_PAD - COL_FIXED).max(80.0)
}

/// 条目类型图标与颜色（C#：链接优先，其次目录，其余文件）。
fn entry_icon(e: &Entry) -> (char, [u8; 3]) {
    if e.is_symlink {
        (ICON_LINK, ICON_LINK_RGB)
    } else if e.is_dir {
        (ICON_FOLDER, ICON_FOLDER_RGB)
    } else {
        (ICON_FILE, ICON_FILE_RGB)
    }
}

/// 打开文件的方式（对齐 C# `SftpOpenMode`）。
#[derive(Debug, Clone, PartialEq)]
pub enum OpenMode {
    /// 自动：内建查看器（图片/文本），其余走系统默认。
    Auto,
    /// 用默认文本文编辑器打开（缓存后 notepad/$EDITOR）。
    TextEditor,
    /// 用指定程序打开（缓存后启动）。
    With(String),
    /// 系统默认程序（缓存后启动）。
    SystemDefault,
}

/// 面板渲染期收集、面板外对 app 执行的动作。
#[derive(Debug)]
pub enum SftpAct {
    /// 上传所选本地文件；空列表 = 先弹选择（对话框或行内路径输入）。
    UploadFiles(Vec<String>),
    /// 下载选中条目；空目录 = 先弹目录选择。
    DownloadTo(String),
    Open(Entry, OpenMode),
    /// 行内输入了「打开方式」的程序（app 侧持有条目）。
    OpenWithProgram(String),
    NewFolder(String),
    NewFile(String),
    Rename(String),
    CopyPath(String),
    SendPath(String),
    Props(Entry),
    Perm(Entry),
    /// SFTP 面板底部通栏开关：切换本会话远程监控。
    SetMonitor(bool),
}

/// 轨道页 SshBrowser 可见条件：活动 tab 是 SSH tab 且终端连接已建立（C# 同）。
pub fn sftp_rail_visible(tab: Option<&crate::tabs::Tab>) -> bool {
    matches!(tab, Some(t) if t.sftp.is_some() && matches!(t.status, ConnStatus::Open))
}

/// 最后一个 SSH 会话断开时，SshBrowser 页自动退回 Sessions（C# `LeaveBrowserWhenNoSshIsLeft`）。
pub fn fallback_sidebar_tab(current: SidebarTab, can_show: bool) -> SidebarTab {
    if current == SidebarTab::SshBrowser && !can_show {
        SidebarTab::Sessions
    } else {
        current
    }
}

/// 路径行图标（C# `SftpPane.axaml:250-283`：橙色地球 + `f078` 菜单）。
const PATH_GLOBE: char = '\u{f57d}';
const PATH_MENU: char = '\u{f078}';
const PATH_GLOBE_RGB: [u8; 3] = [0xff, 0x98, 0x00];
const PATH_MENU_RGB: [u8; 3] = [0x55, 0x55, 0x55];

/// 路径输入框宽度：占满路径行剩余空间并给右侧 18px 菜单按钮留位。
///
/// 不能用 `desired_width(f32::INFINITY)`：egui 侧栏会按内容最小宽度增长，
/// 无限宽输入框把 SFTP 面板撑到 `max_size`，终端被挤成窄条
/// （C# 侧栏宽度由 `sessionSidebar` / `DefaultBrowserSidebarWidth` 固定）。
fn path_input_width(available: f32) -> f32 {
    (available - 18.0).max(40.0)
}

/// 定宽列：egui 0.37 的 `allocate_ui_with_layout` 只按实际使用量推进
/// 游标（文档注明），需要把剩余宽度也占住，否则下一列紧贴上一列文字。
fn fixed_col(ui: &mut egui::Ui, w: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(w, ROW_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            add(ui);
            let rem = ui.available_size();
            if rem.x > 0.5 {
                ui.allocate_response(egui::vec2(rem.x, ROW_H), egui::Sense::hover());
            }
        },
    );
}

/// 绘制 SFTP 面板（在侧栏 Panel 内容区调用）。
pub fn draw_sftp_pane(app: &mut ComtoolApp, ui: &mut egui::Ui) {
    let tab_id = match app.tabs.get(app.active) {
        Some(t) => t.id,
        None => return,
    };
    let acts = {
        let Some(tab) = app.tabs.get_mut(app.active) else {
            return;
        };
        let Some(pane) = tab.sftp.as_mut() else {
            ui.label("当前标签不是 SSH 会话");
            return;
        };
        pane.ensure_loaded();
        draw_pane_body(pane, ui, &app.theme)
    };
    for act in acts {
        app.apply_sftp_act(ui.ctx(), tab_id, act);
    }
}

/// SFTP 工具条图标表（C# `SftpPane.axaml`：FontAwesome 12px 类型色；
/// 按钮 27×23、透明底、hover #d8e6f5、disabled 图标 #a8a8a8）。
pub fn sftp_tool_icons() -> Vec<(char, [u8; 3], &'static str)> {
    vec![
        ('\u{f021}', [0x2e, 0x7d, 0x32], "刷新当前目录"),
        ('\u{f019}', [0x19, 0x76, 0xd2], "下载到本地"),
        ('\u{f093}', [0x19, 0x76, 0xd2], "上传到当前文件夹"),
        ('\u{f07b}', [0xf9, 0xa8, 0x25], "新建文件夹"),
        ('\u{f044}', [0x19, 0x76, 0xd2], "重命名"),
        ('\u{f014}', [0xc6, 0x28, 0x28], "删除"),
        ('\u{f084}', [0xf5, 0x7c, 0x00], "修改权限"),
    ]
}

/// 工具条开关表（C# `SftpPane.axaml`：`f0c1` #00897b、`f06e` #607d8b，27×23）。
pub fn sftp_toggle_icons() -> Vec<(char, [u8; 3], &'static str)> {
    vec![
        ('\u{f0c1}', [0x00, 0x89, 0x7b], "跟随符号链接"),
        ('\u{f06e}', [0x60, 0x7d, 0x8b], "显示隐藏文件"),
    ]
}

/// 工具条开关：checked #cfe3f7、hover #d8e6f5（C# `ToggleButton.SftpTool`）。
fn sftp_toggle_btn(
    ui: &mut egui::Ui,
    glyph: char,
    color: [u8; 3],
    checked: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(27.0, 23.0), egui::Sense::click());
    let bg = if checked {
        Some(egui::Color32::from_rgb(0xcf, 0xe3, 0xf7))
    } else if resp.hovered() {
        Some(egui::Color32::from_rgb(0xd8, 0xe6, 0xf5))
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().rect_filled(rect, 3.0, bg);
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph.to_string(),
        egui::FontId::new(12.0, egui::FontFamily::Name(crate::fonts::FA_FAMILY.into())),
        egui::Color32::from_rgb(color[0], color[1], color[2]),
    );
    resp.on_hover_text(tooltip)
}

/// 工具条单个图标按钮（27×23）；不可用时图标变灰 #a8a8a8（C# 同）。
fn sftp_tool_btn(
    ui: &mut egui::Ui,
    glyph: char,
    color: [u8; 3],
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp0) = ui.allocate_exact_size(egui::vec2(27.0, 23.0), egui::Sense::hover());
    let resp = if enabled {
        resp0.interact(egui::Sense::click())
    } else {
        resp0
    };
    if resp.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, 3.0, egui::Color32::from_rgb(0xd8, 0xe6, 0xf5));
    }
    let icon_color = if enabled {
        egui::Color32::from_rgb(color[0], color[1], color[2])
    } else {
        egui::Color32::from_rgb(0xa8, 0xa8, 0xa8)
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph.to_string(),
        egui::FontId::new(12.0, egui::FontFamily::Name(crate::fonts::FA_FAMILY.into())),
        icon_color,
    );
    resp.on_hover_text(tooltip)
}

/// 工具条分隔线（C#：1×15 #d4d4d4）。
fn sftp_sep(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(7.0, 15.0), egui::Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment(
        [
            egui::pos2(x, rect.center().y - 7.0),
            egui::pos2(x, rect.center().y + 7.0),
        ],
        egui::Stroke::new(1.0, egui::Color32::from_rgb(0xd4, 0xd4, 0xd4)),
    );
}

fn draw_pane_body(
    pane: &mut SftpPane,
    ui: &mut egui::Ui,
    theme: &crate::theme::Theme,
) -> Vec<SftpAct> {
    let mut acts: Vec<SftpAct> = Vec::new();

    let toolbar = egui::Frame::new()
        .fill(rgb(TOOLBAR_BG_RGB))
        .inner_margin(egui::Margin {
            left: 2,
            right: 2,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.set_height(23.0);
                let ready = pane.is_ready();
                if sftp_tool_btn(ui, '\u{f021}', [0x2e, 0x7d, 0x32], ready && !pane.transferring, "刷新当前目录").clicked()
                {
                    pane.refresh();
                }
                if sftp_tool_btn(ui, '\u{f019}', [0x19, 0x76, 0xd2], ready && !pane.transferring && pane.selected.is_some(), "下载到本地").clicked()
                {
                    acts.push(download_target_request());
                }
                if sftp_tool_btn(ui, '\u{f093}', [0x19, 0x76, 0xd2], ready && !pane.transferring, "上传到当前文件夹").clicked()
                {
                    acts.push(SftpAct::UploadFiles(vec![])); // 空 = 触发文件选择流程
                }
                sftp_sep(ui);
                if sftp_tool_btn(ui, '\u{f07b}', [0xf9, 0xa8, 0x25], ready, "新建文件夹").clicked()
                {
                    pane.prompt = Some(crate::sftp_pane::Prompt {
                        mode: PromptMode::NewFolder,
                        title: "新建文件夹".into(),
                        ok_label: "确定".into(),
                        cancel_label: "取消".into(),
                        text: String::new(),
                    });
                }
                if sftp_tool_btn(ui, '\u{f044}', [0x19, 0x76, 0xd2], ready && pane.selected.is_some(), "重命名").clicked()
                    && let Some(e) = pane.selected_entry().cloned()
                {
                    pane.prompt = Some(crate::sftp_pane::Prompt {
                        mode: PromptMode::Rename,
                        title: "重命名".into(),
                        ok_label: "确定".into(),
                        cancel_label: "取消".into(),
                        text: e.name,
                    });
                }
                // 删除：二次确认（armed）时图标转红 #c00000（C# SftpTool.Armed 同）。
                let del_color: [u8; 3] = if pane.delete_armed {
                    [0xc0, 0x00, 0x00]
                } else {
                    [0xc6, 0x28, 0x28]
                };
                if sftp_tool_btn(ui, '\u{f014}', del_color, ready && pane.selected.is_some(), if pane.delete_armed {
                    "再次点击确认删除（目录含内容一并删除）"
                } else {
                    "删除"
                })
                .clicked()
                {
                    if pane.delete_armed {
                        pane.delete_armed = false;
                        pane.delete_selected();
                    } else {
                        pane.delete_armed = true;
                    }
                }
                if sftp_tool_btn(ui, '\u{f084}', [0xf5, 0x7c, 0x00], ready && pane.selected.is_some(), "修改权限").clicked()
                    && let Some(e) = pane.selected_entry().cloned()
                {
                    acts.push(SftpAct::Perm(e));
                }
                sftp_sep(ui);
                // 跟随符号链接/显示隐藏文件：图标 toggle，与 C# 同（27×23、checked 蓝底）。
                let toggles = sftp_toggle_icons();
                if sftp_toggle_btn(ui, toggles[0].0, toggles[0].1, pane.follow_links, toggles[0].2).clicked()
                {
                    pane.follow_links = !pane.follow_links;
                }
                if sftp_toggle_btn(ui, toggles[1].0, toggles[1].1, pane.show_hidden, toggles[1].2).clicked()
                {
                    pane.show_hidden = !pane.show_hidden;
                    pane.apply_entries();
                }
            });
        });
    // C# `BorderThickness="0,0,0,1"`：只画下边框。
    ui.painter().hline(
        toolbar.response.rect.x_range(),
        toolbar.response.rect.bottom(),
        egui::Stroke::new(1.0, rgb(TOOLBAR_LINE_RGB)),
    );

    // ── 行内输入（新建/重命名/上传路径/下载目录/打开方式）──
    if pane.prompt.is_some() {
        let mut prompt = pane.prompt.take().unwrap();
        let mut result: Option<Vec<SftpAct>> = None;
        egui::Frame::default()
            .fill(theme.row_sel_bg)
            .stroke(egui::Stroke::new(1.0, theme.row_sel_border))
            .inner_margin(egui::Margin::symmetric(6, 4))
            .corner_radius(3.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&prompt.title)
                            .strong()
                            .color(theme.row_sel_text),
                    );
                    ui.add(egui::TextEdit::singleline(&mut prompt.text).desired_width(180.0));
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button(&prompt.ok_label).clicked() || enter {
                        result = Some(prompt_action_inner(&mut prompt));
                    }
                    if ui.button(&prompt.cancel_label).clicked() {
                        result = Some(Vec::new());
                    }
                });
            });
        if let Some(out) = result.take() {
            acts.extend(out);
        } else {
            // 未确定（Esc/无操作）则保留输入框
            pane.prompt = Some(prompt);
        }
    }

    // ── 路径栏（C# `SftpPane.axaml:242-290`：橙色地球 + 路径输入 + 操作菜单）──
    {
        let path = pane.path_input.clone();
        let frame = egui::Frame::new()
            .fill(egui::Color32::WHITE)
            .stroke(egui::Stroke::new(
                1.0,
                egui::Color32::from_rgb(0xb8, 0xc4, 0xcc),
            ))
            .corner_radius(2.0)
            .inner_margin(egui::Margin::symmetric(0, 1))
            .outer_margin(egui::Margin {
                left: 3,
                right: 3,
                top: 2,
                bottom: 2,
            });
        frame.show(ui, |ui| {
            ui.set_height(21.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(5.0);
                ui.label(
                    RichText::new(PATH_GLOBE.to_string())
                        .font(egui::FontId::new(
                            12.0,
                            egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
                        ))
                        .color(egui::Color32::from_rgb(
                            PATH_GLOBE_RGB[0],
                            PATH_GLOBE_RGB[1],
                            PATH_GLOBE_RGB[2],
                        )),
                );
                ui.add_space(4.0);
                let mut input = path.clone();
                let input_w = path_input_width(ui.available_width());
                let resp = ui.add_sized(
                    [input_w, 21.0],
                    egui::TextEdit::singleline(&mut input)
                        .font(egui::FontId::proportional(11.0))
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::symmetric(0, 2))
                        .align(egui::Align2::LEFT_CENTER),
                );
                if resp.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && !input.trim().is_empty()
                    && input != path
                {
                    pane.navigate(input.trim());
                }
                let (rect, menu_resp) =
                    ui.allocate_exact_size(egui::vec2(18.0, 21.0), Sense::click());
                if menu_resp.hovered() {
                    ui.painter()
                        .rect_filled(rect, 2.0, egui::Color32::from_rgb(0xd8, 0xe6, 0xf5));
                }
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    PATH_MENU.to_string(),
                    egui::FontId::new(
                        9.0,
                        egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
                    ),
                    egui::Color32::from_rgb(
                        PATH_MENU_RGB[0],
                        PATH_MENU_RGB[1],
                        PATH_MENU_RGB[2],
                    ),
                );
                egui::Popup::menu(&menu_resp).show(|ui| {
                    let can_up = path != "/";
                    if ui
                        .add_enabled(can_up, egui::Button::new("上级目录"))
                        .clicked()
                    {
                        pane.up();
                        ui.close();
                    }
                    if ui.button("主目录").clicked() {
                        pane.go_home();
                        ui.close();
                    }
                });
            });
        });
    }

    // ── 列头（#f7f7f7 底、下边框；点击排序，当前列显示 ▲/▼）──
    // 列宽在表头与列表之间共用：两处必须按同一整宽计算，否则列不对齐。
    let list_name_w = name_col_width(ui.available_width());
    {
        let cur = pane.sort_col;
        let desc = pane.sort_desc;
        let glyph = |col: SortColumn| -> &'static str {
            if cur == col {
                if desc { "▼" } else { "▲" }
            } else {
                ""
            }
        };
        let text_color = ui.visuals().text_color();
        let header = egui::Frame::new()
            .fill(rgb(HEADER_BG_RGB))
            .inner_margin(egui::Margin {
                left: 0,
                right: 0,
                top: 2,
                bottom: 2,
            })
            .show(ui, |ui| {
                let name_w = list_name_w;
                let mut clicked: Option<SortColumn> = None;
                ui.horizontal(|ui| {
                    ui.set_height(HEADER_H);
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(ROW_PAD);
                    // 首列图标位：表头为空（C# 网格列 0 无内容）。
                    ui.allocate_exact_size(egui::vec2(COL_ICON, HEADER_H), Sense::hover());
                    let cells: [(Option<SortColumn>, f32, &str); 4] = [
                        (Some(SortColumn::Name), name_w, "名称"),
                        (Some(SortColumn::Size), COL_SIZE, "大小 (KB)"),
                        (Some(SortColumn::Modified), COL_MODIFIED, "最后修改"),
                        (Some(SortColumn::Permissions), COL_PERM, "权限"),
                    ];
                    for (col, w, title) in cells {
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(w, HEADER_H), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, 0.0, rgb(HEADER_HOVER_RGB));
                        }
                        let r = ui.painter().text(
                            egui::pos2(rect.left(), rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            title,
                            egui::FontId::proportional(11.0),
                            text_color,
                        );
                        if let Some(col) = col {
                            let g = glyph(col);
                            if !g.is_empty() {
                                ui.painter().text(
                                    egui::pos2(r.right() + 2.0, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    g,
                                    egui::FontId::proportional(8.0),
                                    rgb(SORT_GLYPH_RGB),
                                );
                            }
                            if resp.clicked() {
                                clicked = Some(col);
                            }
                        }
                    }
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(COL_OWNER, HEADER_H), Sense::hover());
                    ui.painter().text(
                        egui::pos2(rect.left() + 2.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "所有者",
                        egui::FontId::proportional(11.0),
                        text_color,
                    );
                    ui.add_space(ROW_PAD);
                });
                clicked
            });
        // C# Border 仅下边框 1px（`SftpPane.axaml:292-295`）。
        let rect = header.response.rect;
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(1.0, rgb(HEADER_LINE_RGB)),
        );
        if let Some(col) = header.inner {
            pane.set_sort(col);
        }
    }

    // ── 状态行 + 进度 + 取消 / 冲突面板（固定在面板底部；列表占其余高度）──
    // C# 底栏与面板同宽、贴住窗口底边（`SftpPane.axaml` 第 7 行无外边距、
    // 无分隔线）；egui 默认 side/top 面板的 8,2 内边距与分隔线会各缩进 8px、
    // 底部留 2px，这里全部去掉。
    egui::Panel::bottom("sftp_footer")
        .frame(egui::Frame::NONE)
        .show_separator_line(false)
        .show(ui, |ui| draw_footer(pane, ui, &mut acts, theme));

    // ── 列表区（含 .. 行；空白处右键 = 目录级菜单）──
    // 列宽按滚动区外的整宽计算：C# 的滚动条覆盖在列表上，不压缩列宽。
    let prev_selected = pane.selected.clone();
    let list_scope = ui.scope(|ui| {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_right(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let name_w = list_name_w;
                // .. 行（C# `SftpPane.axaml:361-382`：18px 平铺行、
                // 绿色 f148 + ".."，按 18px 图标列对齐）。
                if pane.path_input != "/" {
                    let (rect, resp) = ui
                        .allocate_exact_size(egui::vec2(ui.available_width(), ROW_H), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, 0.0, rgb(PARENT_HOVER_RGB));
                    }
                    ui.painter().text(
                        egui::pos2(rect.left() + ROW_PAD, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        PARENT_ICON.to_string(),
                        egui::FontId::new(
                            11.0,
                            egui::FontFamily::Name(crate::fonts::FA_FAMILY.into()),
                        ),
                        rgb(PARENT_ICON_RGB),
                    );
                    ui.painter().text(
                        egui::pos2(rect.left() + ROW_PAD + COL_ICON, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "..",
                        egui::FontId::proportional(11.0),
                        rgb(PARENT_TEXT_RGB),
                    );
                    if resp.on_hover_text("返回上级目录").clicked() {
                        pane.up();
                    }
                }
                // 快照列表再遍历：循环内要改 pane 的选中态，
                // 不能一边持有 &pane.entries 一边可变借用 pane。
                for entry in &pane.entries.clone() {
                    let e = entry.clone();
                    let is_sel = pane.selected.as_deref() == Some(e.path.as_str());
                    let (icon, icon_rgb) = entry_icon(&e);
                    let row_w = ui.available_width();
                    let resp = ui
                        .allocate_ui_with_layout(
                            egui::vec2(row_w, ROW_H),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                // 行底色先画，避免盖住文字（egui 后画覆盖先画）。
                                // C# 默认 ListBoxItem 底色 #f2f2f2（Theme.sftp_row_bg）。
                                let bg = if is_sel {
                                    theme.row_sel_bg
                                } else {
                                    theme.sftp_row_bg
                                };
                                ui.painter().rect_filled(ui.max_rect(), 0.0, bg);
                                ui.spacing_mut().item_spacing.x = 0.0;
                                ui.add_space(ROW_PAD);
                                fixed_col(ui, COL_ICON, |ui| {
                                    ui.label(
                                        RichText::new(icon.to_string())
                                            .font(egui::FontId::new(
                                                11.0,
                                                egui::FontFamily::Name(
                                                    crate::fonts::FA_FAMILY.into(),
                                                ),
                                            ))
                                            .color(rgb(icon_rgb)),
                                    );
                                });
                                fixed_col(ui, name_w, |ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(display_name(&e)).small())
                                            .truncate(),
                                    );
                                });
                                for (w, txt) in [
                                    (COL_SIZE, size_kb_text(&e)),
                                    (COL_MODIFIED, modified_text(&e)),
                                    (COL_PERM, permission_text(&e)),
                                    (COL_OWNER, e.owner.clone()),
                                ] {
                                    fixed_col(ui, w, |ui| {
                                        ui.add(egui::Label::new(RichText::new(txt).small()).truncate());
                                    });
                                }
                                ui.add_space(ROW_PAD);
                            },
                        )
                        .response
                        .interact(Sense::click());
                    if resp.secondary_clicked() {
                        // 先选中再弹菜单（C# ApplyMenuVariant 语义）
                        if !is_sel {
                            pane.set_selected(Some(e.path.clone()));
                        }
                        pane.delete_armed = false;
                    }
                    if resp.double_clicked() {
                        pane.delete_armed = false;
                        if e.is_dir || e.is_symlink {
                            pane.enter(&e.path);
                        } else {
                            acts.push(SftpAct::Open(e.clone(), OpenMode::Auto));
                        }
                    }
                    if resp.clicked_by(PointerButton::Middle) {
                        acts.push(SftpAct::SendPath(e.path.clone()));
                    }
                    if resp.clicked() && !is_sel {
                        pane.set_selected(Some(e.path.clone()));
                        pane.delete_armed = false;
                    }
                }
            });
    });

    // 右键菜单：有选中 = 条目菜单（11 项）；无选中 = 空白处菜单（5 项）。
    // egui 0.37 的 ScrollArea 不再返回 Response：用 scope 包裹，
    // container_context_menu 触发（右键判定范围与原先一致）。
    let selected = pane.selected_entry().cloned();
    list_scope.response.container_context_menu(|ui| {
        if let Some(e) = selected {
            if !e.is_dir {
                if ui.button("打开").clicked() {
                    acts.push(SftpAct::Open(e.clone(), OpenMode::Auto));
                    ui.close();
                }
                if ui.button("使用默认文本文编辑器打开").clicked() {
                    acts.push(SftpAct::Open(e.clone(), OpenMode::TextEditor));
                    ui.close();
                }
                if ui.button("打开方式...").clicked() {
                    acts.push(SftpAct::Open(e.clone(), OpenMode::With(String::new())));
                    ui.close();
                }
                if ui.button("使用默认程序打开...").clicked() {
                    acts.push(SftpAct::Open(e.clone(), OpenMode::SystemDefault));
                    ui.close();
                }
            } else if ui.button("打开").clicked() {
                pane.enter(&e.path);
                ui.close();
            }
            if ui.button("下载").clicked() {
                acts.push(download_target_request());
                ui.close();
            }
            ui.separator();
            if ui.button("删除").clicked() {
                pane.set_selected(Some(e.path.clone()));
                pane.delete_selected();
                ui.close();
            }
            if ui.button("重命名").clicked() {
                pane.prompt = Some(crate::sftp_pane::Prompt {
                    mode: PromptMode::Rename,
                    title: "重命名".into(),
                    ok_label: "确定".into(),
                    cancel_label: "取消".into(),
                    text: e.name.clone(),
                });
                ui.close();
            }
            ui.separator();
            if ui.button("复制文件路径").clicked() {
                acts.push(SftpAct::CopyPath(e.path.clone()));
                ui.close();
            }
            if ui.button("将文件路径复制到终端（鼠标中键单击）").clicked() {
                acts.push(SftpAct::SendPath(e.path.clone()));
                ui.close();
            }
            ui.separator();
            if ui.button("属性").clicked() {
                acts.push(SftpAct::Props(e.clone()));
                ui.close();
            }
            if ui.button("权限").clicked() {
                acts.push(SftpAct::Perm(e.clone()));
                ui.close();
            }
        } else {
            if ui.button("上一级目录").clicked() {
                pane.up();
                ui.close();
            }
            if ui.button("新建文件夹").clicked() {
                pane.prompt = Some(crate::sftp_pane::Prompt {
                    mode: PromptMode::NewFolder,
                    title: "新建文件夹".into(),
                    ok_label: "确定".into(),
                    cancel_label: "取消".into(),
                    text: String::new(),
                });
                ui.close();
            }
            if ui.button("新建文件").clicked() {
                pane.prompt = Some(crate::sftp_pane::Prompt {
                    mode: PromptMode::NewFile,
                    title: "新建文件".into(),
                    ok_label: "确定".into(),
                    cancel_label: "取消".into(),
                    text: String::new(),
                });
                ui.close();
            }
            if ui.button("刷新当前文件夹列表").clicked() {
                pane.refresh();
                ui.close();
            }
            if ui.button("上传到当前文件夹").clicked() {
                acts.push(SftpAct::UploadFiles(vec![]));
                ui.close();
            }
        }
    });
    if pane.selected != prev_selected {
        pane.delete_armed = false;
    }

    acts
}

/// 状态行（含进度条 / 取消 / Retry）、冲突应答面板与底部通栏监控开关。
fn draw_footer(
    pane: &mut SftpPane,
    ui: &mut egui::Ui,
    acts: &mut Vec<SftpAct>,
    theme: &crate::theme::Theme,
) {
    // ── 状态行 + 进度 + 取消 ──
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(RichText::new(pane.status_text.clone()).small()).truncate());
        if pane.has_error && ui.button("Retry").clicked() {
            pane.retry();
        }
        if pane.transferring {
            let pct = progress_percent(pane.transfer_progress.as_ref().unwrap_or(
                &comtool_sftp::engine::TransferProgress {
                    stage: comtool_sftp::engine::Stage::Scanning,
                    file_name: String::new(),
                    completed_files: 0,
                    total_files: 0,
                    completed_bytes: 0,
                    total_bytes: 0,
                },
            ));
            ui.add_sized(
                [120.0, 12.0],
                egui::ProgressBar::new(pct / 100.0).text(format!("{pct:.0}%")),
            );
            if ui.button("Cancel").clicked() {
                pane.cancel_transfer();
            }
        }
    });

    // ── 冲突面板（黄底，C# ConflictPanel）──
    if let Some(ctx) = pane.conflict_ctx.as_ref() {
        let msg = conflict_message(ctx);
        egui::Frame::default()
            .fill(theme.warn_bg)
            .stroke(egui::Stroke::new(1.0, theme.warn_border))
            .inner_margin(6.0)
            .corner_radius(3.0)
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(msg).small()).truncate());
                ui.horizontal(|ui| {
                    if ui
                        .button("Overwrite")
                        .on_hover_text("覆盖已有目标")
                        .clicked()
                    {
                        pane.answer_conflict(ConflictAction::Overwrite);
                    }
                    if ui.button("Skip").on_hover_text("跳过该文件").clicked() {
                        pane.answer_conflict(ConflictAction::Skip);
                    }
                    if ui.button("Rename").on_hover_text("改名写入").clicked() {
                        pane.answer_conflict(ConflictAction::Rename);
                    }
                    if ui.button("Cancel").on_hover_text("中止整个传输").clicked() {
                        pane.answer_conflict(ConflictAction::Cancel);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("新名称:");
                    with_field_style(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut pane.conflict_rename)
                                .desired_width(140.0),
                        );
                    });
                    checkbox_row(ui, &mut pane.apply_to_all, "Apply to all")
                        .on_hover_text("本次传输后续冲突同样处理");
                    checkbox_row(ui, &mut pane.never_ask_again, "Never ask again")
                        .on_hover_text("本会话后续冲突同样处理");
                });
            });
    }

    // ── 底部通栏「远程监控」开关（C# `MonitorBar` / `MonitorToggleButton`）──
    // 边框 0,1,0,0 #d4d4d4、填充 #f1f1f1、整条 24px 高；未选中 #666666，
    // hover #e7e7e7/#3d3d3d，选中 #e8f5ee/#0f8a63（SemiBold），
    // 选中 hover #dcf0e5/#0b7454，选中按下 #d0e9dc。
    const BAR_H: f32 = 24.0;
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), BAR_H), egui::Sense::click());
    let checked = pane.monitor_enabled;
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let bg = if checked {
        if pressed {
            egui::Color32::from_rgb(0xd0, 0xe9, 0xdc)
        } else if hovered {
            egui::Color32::from_rgb(0xdc, 0xf0, 0xe5)
        } else {
            egui::Color32::from_rgb(0xe8, 0xf5, 0xee)
        }
    } else if hovered {
        egui::Color32::from_rgb(0xe7, 0xe7, 0xe7)
    } else {
        egui::Color32::from_rgb(0xf1, 0xf1, 0xf1)
    };
    let fg = if checked {
        if hovered {
            egui::Color32::from_rgb(0x0b, 0x74, 0x54)
        } else {
            egui::Color32::from_rgb(0x0f, 0x8a, 0x63)
        }
    } else if hovered {
        egui::Color32::from_rgb(0x3d, 0x3d, 0x3d)
    } else {
        egui::Color32::from_rgb(0x66, 0x66, 0x66)
    };
    ui.painter().rect_filled(rect, 0.0, bg);
    ui.painter().hline(
        rect.x_range(),
        rect.top() + 0.5,
        egui::Stroke::new(1.0, egui::Color32::from_rgb(0xd4, 0xd4, 0xd4)),
    );
    let text_family = if checked {
        egui::FontFamily::Name(crate::fonts::UI_BOLD_FAMILY.into())
    } else {
        egui::FontFamily::Proportional
    };
    let icon = ui.painter().layout_no_wrap(
        '\u{e163}'.to_string(),
        egui::FontId::new(11.0, egui::FontFamily::Name(crate::fonts::FA_FAMILY.into())),
        fg,
    );
    let label = ui.painter().layout_no_wrap(
        "远程监控".to_string(),
        egui::FontId::new(11.0, text_family),
        fg,
    );
    const GAP: f32 = 4.0;
    let total = icon.size().x + GAP + label.size().x;
    let x = rect.center().x - total * 0.5;
    let icon_pos = egui::pos2(x, rect.center().y - icon.size().y * 0.5);
    ui.painter().galley(icon_pos, icon, fg);
    let label_pos = egui::pos2(
        x + total - label.size().x,
        rect.center().y - label.size().y * 0.5,
    );
    ui.painter().galley(label_pos, label, fg);
    if resp.clicked() {
        acts.push(SftpAct::SetMonitor(!pane.monitor_enabled));
    }
    resp.on_hover_text("远程监控");
}

/// 行内输入「确定」→ 动作（面板内动作直接执行，app 级动作入队）。
fn prompt_action_inner(prompt: &mut Prompt) -> Vec<SftpAct> {
    let mode = prompt.mode;
    let text = std::mem::take(&mut prompt.text).trim().to_string();
    match mode {
        PromptMode::UploadPath => {
            let paths = crate::zmodem_tab::parse_send_paths(&text)
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            vec![SftpAct::UploadFiles(paths)]
        }
        PromptMode::DownloadPath => vec![SftpAct::DownloadTo(text)],
        PromptMode::OpenWith => vec![SftpAct::OpenWithProgram(text)],
        _ => {
            // 面板内动作（新建/重命名）在 apply 阶段执行，文本随动作携带
            vec![prompt_inner_action(mode, text)]
        }
    }
}

fn prompt_inner_action(mode: PromptMode, text: String) -> SftpAct {
    match mode {
        PromptMode::NewFolder => SftpAct::NewFolder(text),
        PromptMode::NewFile => SftpAct::NewFile(text),
        PromptMode::Rename => SftpAct::Rename(text),
        _ => SftpAct::NewFolder(String::new()),
    }
}

fn download_target_request() -> SftpAct {
    SftpAct::DownloadTo(String::new()) // 空 = 触发目录选择流程
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_visible_only_for_live_ssh_tab() {
        use crate::tabs::Tab;
        let mut tab = Tab::new(1, "ssh", 80, 24, 500, comtool_term::HighlightScheme::Default);
        assert!(!sftp_rail_visible(Some(&tab)), "无 SFTP 面板");
        tab.sftp = Some(SftpPane::new(comtool_core::SshSession {
            key: "u@h:22".into(),
            host: "h".into(),
            port: 22,
            user: "u".into(),
            alias: String::new(),
            ssh_key: String::new(),
            passwd_enc: String::new(),
            monitor: false,
            updated: 0,
            extra: Default::default(),
        }));
        assert!(!sftp_rail_visible(Some(&tab)), "连接未建立");
        tab.status = ConnStatus::Open;
        assert!(sftp_rail_visible(Some(&tab)));
        assert!(!sftp_rail_visible(None));
    }

    #[test]
    fn sftp_tool_icons_match_csharp() {
        // C# SftpPane.axaml 工具栏：字形 / 类型色 / tooltip（含分隔线位置）
        let icons = sftp_tool_icons();
        assert_eq!(icons.len(), 7);
        assert_eq!(icons[0], ('\u{f021}', [0x2e, 0x7d, 0x32], "刷新当前目录"));
        assert_eq!(icons[1], ('\u{f019}', [0x19, 0x76, 0xd2], "下载到本地"));
        assert_eq!(icons[2], ('\u{f093}', [0x19, 0x76, 0xd2], "上传到当前文件夹"));
        assert_eq!(icons[3], ('\u{f07b}', [0xf9, 0xa8, 0x25], "新建文件夹"));
        assert_eq!(icons[4], ('\u{f044}', [0x19, 0x76, 0xd2], "重命名"));
        assert_eq!(icons[5], ('\u{f014}', [0xc6, 0x28, 0x28], "删除"));
        assert_eq!(icons[6], ('\u{f084}', [0xf5, 0x7c, 0x00], "修改权限"));
    }

    #[test]
    fn sftp_toggle_icons_match_csharp() {
        // C# SftpPane.axaml：跟随链接 f0c1 / 显示隐藏 f06e，均为图标 toggle。
        let toggles = sftp_toggle_icons();
        assert_eq!(toggles.len(), 2);
        assert_eq!(
            toggles[0],
            ('\u{f0c1}', [0x00, 0x89, 0x7b], "跟随符号链接")
        );
        assert_eq!(
            toggles[1],
            ('\u{f06e}', [0x60, 0x7d, 0x8b], "显示隐藏文件")
        );
    }

    #[test]
    fn path_input_width_never_unbounded() {
        // 无限宽会把侧栏撑到 max_size；宽度必须随可用空间收缩。
        assert_eq!(path_input_width(400.0), 382.0);
        assert_eq!(path_input_width(1000.0), 982.0);
        // 窄窗口保底 40px，右侧 18px 菜单按钮仍可见。
        assert_eq!(path_input_width(100.0), 82.0);
        assert_eq!(path_input_width(20.0), 40.0);
    }

    #[test]
    fn sftp_path_row_icons_match_csharp() {
        // C# SftpPane.axaml:250-283：橙色地球 f57d + 9px f078 菜单。
        assert_eq!(PATH_GLOBE, '\u{f57d}');
        assert_eq!(PATH_MENU, '\u{f078}');
        assert_eq!(PATH_GLOBE_RGB, [0xff, 0x98, 0x00]);
        assert_eq!(PATH_MENU_RGB, [0x55, 0x55, 0x55]);
    }

    #[test]
    fn sftp_list_metrics_match_csharp() {
        // C# SftpPane.axaml:419 网格 18,*,58,98,54,70、MinHeight 18；
        // ListBoxItem Padding="6,0"（:111-114）。
        assert_eq!(COL_ICON, 18.0);
        assert_eq!(COL_SIZE, 58.0);
        assert_eq!(COL_MODIFIED, 98.0);
        assert_eq!(COL_PERM, 54.0);
        assert_eq!(COL_OWNER, 70.0);
        assert_eq!(ROW_H, 18.0);
        assert_eq!(ROW_PAD, 6.0);
        // 内容宽 470：名称 = 470 - 12 - 298。
        assert_eq!(name_col_width(470.0), 160.0);
        // 窄面板保底 80px。
        assert_eq!(name_col_width(300.0), 80.0);
        // 工具条底色/下边框（C# SftpPane.axaml:121-127）。
        assert_eq!(TOOLBAR_BG_RGB, [0xf4, 0xf4, 0xf4]);
        assert_eq!(TOOLBAR_LINE_RGB, [0xd4, 0xd4, 0xd4]);
    }

    #[test]
    fn sftp_entry_icons_and_colors_match_csharp() {
        // C# SftpConverters.cs:101-157：f114 #d99820、f016 #6d6d6d、f0c1 #2b579a。
        let mut e = Entry {
            name: "dir".into(),
            path: "/dir".into(),
            is_dir: true,
            is_symlink: false,
            size: 0,
            modified: None,
            permission: Default::default(),
            owner: String::new(),
        };
        assert_eq!(entry_icon(&e), (ICON_FOLDER, ICON_FOLDER_RGB));
        assert_eq!(entry_icon(&e), ('\u{f114}', [0xd9, 0x98, 0x20]));
        e.is_dir = false;
        assert_eq!(entry_icon(&e), (ICON_FILE, ICON_FILE_RGB));
        assert_eq!(entry_icon(&e), ('\u{f016}', [0x6d, 0x6d, 0x6d]));
        e.is_symlink = true;
        assert_eq!(entry_icon(&e), (ICON_LINK, ICON_LINK_RGB));
        assert_eq!(entry_icon(&e), ('\u{f0c1}', [0x2b, 0x57, 0x9a]));
        // 上级行与列头色值（SftpPane.axaml:98-113,292-306）。
        assert_eq!(PARENT_ICON, '\u{f148}');
        assert_eq!(PARENT_ICON_RGB, [0x43, 0xa0, 0x47]);
        assert_eq!(HEADER_BG_RGB, [0xf7, 0xf7, 0xf7]);
        assert_eq!(HEADER_LINE_RGB, [0xd4, 0xd4, 0xd4]);
        assert_eq!(HEADER_HOVER_RGB, [0xe4, 0xed, 0xf7]);
    }

    #[test]
    fn leaving_last_ssh_falls_back_to_sessions() {
        assert_eq!(
            fallback_sidebar_tab(SidebarTab::SshBrowser, false),
            SidebarTab::Sessions
        );
        assert_eq!(
            fallback_sidebar_tab(SidebarTab::SshBrowser, true),
            SidebarTab::SshBrowser
        );
        assert_eq!(
            fallback_sidebar_tab(SidebarTab::Tools, false),
            SidebarTab::Tools
        );
    }
}
