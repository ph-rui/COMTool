//! SFTP 面板渲染（M2-WP5 T6）：工具条 / 路径栏 / 列头 / 列表 / 状态行 /
//! 冲突面板 / 行内输入。渲染期只收集动作（`SftpAct`），面板外统一执行，
//! 避免 egui 闭包内借用冲突（与 `sidebar.rs` 同一模式）。
//!
//! 布局对齐 C# `SftpPane.axaml`：列宽 名称(*), 大小(KB) 58, 最后修改 98,
//! 权限 54, 所有者 70；C# 首列 18px FontAwesome 图标列省略（无图标字体，
//! 目录/链接以 `/`、`@` 后缀标识，偏离已登记）。

use egui::{self, PointerButton, RichText, Sense};

use comtool_conn::ConnStatus;
use comtool_sftp::conflict::ConflictAction;
use comtool_sftp::entry::Entry;

use crate::app::ComtoolApp;
use crate::sftp_pane::{
    Prompt, PromptMode, SftpPane, SortColumn, conflict_message, display_name, modified_text,
    permission_text, progress_percent, size_kb_text,
};
use crate::sidebar::SidebarTab;

pub const COL_SIZE: f32 = 58.0;
pub const COL_MODIFIED: f32 = 98.0;
pub const COL_PERM: f32 = 66.0;
pub const COL_OWNER: f32 = 70.0;
const COL_FIXED: f32 = COL_SIZE + COL_MODIFIED + COL_PERM + COL_OWNER;
const ROW_H: f32 = 20.0;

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

    // ── 工具条（C# SftpPane.axaml 同款：纯图标行 + 分隔线 + 两个开关）──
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
                        .margin(egui::Margin::symmetric(0, 2)),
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

    // ── 列头（点击排序，当前列显示 ▲/▼；所有者列不可排序，C# 同）──
    let name_w = (ui.available_width() - COL_FIXED).max(80.0);
    {
        let cur = pane.sort_col;
        let desc = pane.sort_desc;
        let glyph = |col: SortColumn| -> String {
            if cur == col {
                if desc { "▼" } else { "▲" }
            } else {
                ""
            }
            .to_string()
        };
        ui.horizontal(|ui| {
            ui.set_height(ROW_H);
            ui.spacing_mut().item_spacing.x = 0.0;
            let name_btn = egui::Button::new(
                RichText::new(format!("名称 {}", glyph(SortColumn::Name))).small(),
            )
            .frame(false);
            fixed_col(ui, name_w, |ui| {
                if ui.add(name_btn).clicked() {
                    pane.set_sort(SortColumn::Name);
                }
            });
            for (col, w, title) in [
                (SortColumn::Size, COL_SIZE, "大小 (KB)"),
                (SortColumn::Modified, COL_MODIFIED, "最后修改"),
                (SortColumn::Permissions, COL_PERM, "权限"),
            ] {
                let g = glyph(col);
                let btn =
                    egui::Button::new(RichText::new(format!("{title} {g}")).small()).frame(false);
                fixed_col(ui, w, |ui| {
                    if ui.add(btn).clicked() {
                        pane.set_sort(col);
                    }
                });
            }
            fixed_col(ui, COL_OWNER, |ui| {
                ui.label(RichText::new("所有者").small());
            });
        });
    }
    ui.separator();

    // ── 状态行 + 进度 + 取消 / 冲突面板（固定在面板底部；列表占其余高度）──
    egui::Panel::bottom("sftp_footer")
        .show(ui, |ui| draw_footer(pane, ui, &mut acts, theme));

    // ── 列表区（含 .. 行；空白处右键 = 目录级菜单）──
    let prev_selected = pane.selected.clone();
    let list_scope = ui.scope(|ui| {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_right(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // .. 行
                if pane.path_input != "/" && ui.button("…").on_hover_text("返回上级目录").clicked()
                {
                    pane.up();
                }
                // 快照列表再遍历：循环内要改 pane 的选中态，
                // 不能一边持有 &pane.entries 一边可变借用 pane。
                for entry in &pane.entries.clone() {
                    let e = entry.clone();
                    let is_sel = pane.selected.as_deref() == Some(e.path.as_str());
                    let name_rt = RichText::new(display_name(&e)).small();
                    let name_rt = if e.is_dir || e.is_symlink {
                        name_rt.color(theme.link_text)
                    } else {
                        name_rt
                    };
                    let resp = ui
                        .horizontal(|ui| {
                            ui.set_height(ROW_H);
                            ui.spacing_mut().item_spacing.x = 0.0;
                            // 选中背景先画，避免盖住文字（egui 后画覆盖先画）。
                            if is_sel {
                                let r = egui::Rect::from_min_max(
                                    ui.cursor().min,
                                    ui.cursor().min + egui::vec2(name_w + COL_FIXED, ROW_H),
                                );
                                ui.painter().rect_filled(r, 0.0, theme.row_sel_bg);
                            }
                            fixed_col(ui, name_w, |ui| {
                                ui.add(egui::Label::new(name_rt).truncate());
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
                        })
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
                    ui.add(
                        egui::TextEdit::singleline(&mut pane.conflict_rename).desired_width(140.0),
                    );
                    ui.checkbox(&mut pane.apply_to_all, "Apply to all")
                        .on_hover_text("本次传输后续冲突同样处理");
                    ui.checkbox(&mut pane.never_ask_again, "Never ask again")
                        .on_hover_text("本会话后续冲突同样处理");
                });
            });
    }

    // ── 底部通栏「远程监控」开关（C# MonitorToggleButton）──
    ui.separator();
    let button = egui::Button::new("远程监控")
        .selected(pane.monitor_enabled)
        .min_size(egui::vec2(ui.available_width(), 22.0));
    if ui.add(button).clicked() {
        acts.push(SftpAct::SetMonitor(!pane.monitor_enabled));
    }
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
