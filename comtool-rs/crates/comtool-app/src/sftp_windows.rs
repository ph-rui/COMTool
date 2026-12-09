//! SFTP 附属窗口（M2-WP5 T7/T8）：图像查看 / 文本查看 / 文件属性 / 权限。
//!
//! 每个窗口是独立 viewport（与 `servers_view` 同口径），对应 C# 的独立
//! 系统窗口；tab 关闭或窗口被关闭时移除。标题、字段与按钮文案对齐 C#：
//! 查看器 `"{name} — 图像查看"` / `"{name} — 文本查看"`，状态行
//! `"{name}    {bytes} B"`；属性 `文件属性: {name}`；权限
//! `Permissions for "{name}"`，写回期间标题变「正在修改权限...」。

use egui::{self, CentralPanel, Color32, Image, RichText, ScrollArea, ViewportBuilder, ViewportId};

use comtool_conn::sftp::format_local_seconds;
use comtool_sftp::entry::Entry;
use comtool_sftp::permission::Permission;

use crate::app::ComtoolApp;
use crate::sftp_pane::OpKind;

/// 查看器上限：文本 1 MiB、图片 10 MiB（C# MaxTextViewerBytes / MaxImageViewerBytes）。
pub const MAX_TEXT_BYTES: u64 = 1024 * 1024;
pub const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewerKind {
    Image,
    Text,
}

pub struct Viewer {
    pub id: u64,
    pub tab_id: u64,
    pub name: String,
    pub kind: ViewerKind,
    /// 底部状态行：`{name}    {bytes} B`
    pub status: String,
    image: Option<egui::TextureHandle>,
    image_err: Option<String>,
    /// 待解码的原始字节（首帧解码成纹理）。
    pending_image: Option<Vec<u8>>,
    text: Option<String>,
}

pub struct PropsWindow {
    pub tab_id: u64,
    entry: Entry,
    /// 首帧按主窗口居中（C# `WindowStartupLocation="CenterOwner"`），之后不抢位置。
    shown: bool,
}

pub struct PermWindow {
    pub tab_id: u64,
    pub entry: Entry,
    pub permission: Permission,
    pub rwx_text: String,
    pub octal_text: String,
    /// 应用写回进行中：标题变「正在修改权限...」，按钮禁用。
    pub applying: bool,
}

/// 全部 SFTP 附属窗口（查看器可多开，属性/权限各一个）。
#[derive(Default)]
pub struct SftpWindows {
    next_id: u64,
    pub viewers: Vec<Viewer>,
    pub props: Option<PropsWindow>,
    pub perm: Option<PermWindow>,
}

impl SftpWindows {
    pub fn new() -> Self {
        Self::default()
    }

    fn next_window_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn open_image(&mut self, tab_id: u64, name: String, bytes: Vec<u8>) {
        let id = self.next_window_id();
        let status = format!("{name}    {} B", bytes.len());
        self.viewers.push(Viewer {
            id,
            tab_id,
            name,
            kind: ViewerKind::Image,
            status,
            image: None,
            image_err: None,
            pending_image: Some(bytes),
            text: None,
        });
    }

    pub fn open_text(&mut self, tab_id: u64, name: String, bytes: Vec<u8>) {
        let id = self.next_window_id();
        let status = format!("{name}    {} B", bytes.len());
        self.viewers.push(Viewer {
            id,
            tab_id,
            name,
            kind: ViewerKind::Text,
            status,
            image: None,
            image_err: None,
            pending_image: None,
            // C# 用 Encoding.UTF8.GetString：非法序列替换为 U+FFFD。
            text: Some(String::from_utf8_lossy(&bytes).into_owned()),
        });
    }

    pub fn open_props(&mut self, tab_id: u64, entry: Entry) {
        self.props = Some(PropsWindow {
            tab_id,
            entry,
            shown: false,
        });
    }

    pub fn open_perm(&mut self, tab_id: u64, entry: Entry) {
        let permission = entry.permission;
        self.perm = Some(PermWindow {
            tab_id,
            entry,
            rwx_text: permission.to_rwx(),
            octal_text: permission.to_octal_text(),
            applying: false,
            permission,
        });
    }

    /// tab 关闭时一并关闭其全部附属窗口。
    pub fn close_tab(&mut self, tab_id: u64) {
        self.viewers.retain(|v| v.tab_id != tab_id);
        if self.props.as_ref().is_some_and(|p| p.tab_id == tab_id) {
            self.props = None;
        }
        if self.perm.as_ref().is_some_and(|p| p.tab_id == tab_id) {
            self.perm = None;
        }
    }
}

/// 绘制全部 SFTP 附属窗口；在主窗口帧内调用（同 `draw_servers_window`）。
pub fn draw_sftp_windows(app: &mut ComtoolApp, ctx: &egui::Context) {
    let alive: Vec<u64> = app.tabs.iter().map(|t| t.id).collect();

    // 1) 查看器（独立 viewport，可多开）
    let mut closed: Vec<u64> = Vec::new();
    for v in app.sftp_windows.viewers.iter_mut() {
        if draw_viewer(ctx, v) {
            closed.push(v.id);
        }
    }
    app.sftp_windows
        .viewers
        .retain(|v| !closed.contains(&v.id) && alive.contains(&v.tab_id));

    // 2) 属性窗口
    if app.sftp_windows.props.is_some() {
        let closed = draw_props(ctx, app.sftp_windows.props.as_mut().unwrap());
        if closed {
            app.sftp_windows.props = None;
        }
    }
    if app
        .sftp_windows
        .props
        .as_ref()
        .is_some_and(|p| !alive.contains(&p.tab_id))
    {
        app.sftp_windows.props = None;
    }

    // 3) 权限窗口：先查写回是否完成（C#：无论成败，回复到达即关窗）
    if let Some(perm) = app.sftp_windows.perm.as_ref()
        && perm.applying
    {
        let tab_id = perm.tab_id;
        let mut done = false;
        if let Some(tab) = app.tabs.iter_mut().find(|t| t.id == tab_id)
            && let Some(pane) = tab.sftp.as_mut()
            && let Some((op, _ok)) = pane.last_op.take()
            && matches!(op, OpKind::Chmod(_))
        {
            done = true;
        }
        if done {
            app.sftp_windows.perm = None;
        }
    }
    if app
        .sftp_windows
        .perm
        .as_ref()
        .is_some_and(|p| !alive.contains(&p.tab_id))
    {
        app.sftp_windows.perm = None;
    }
    if app.sftp_windows.perm.is_some() {
        let tab_id = app.sftp_windows.perm.as_ref().unwrap().tab_id;
        let (apply, close) = {
            let perm = app.sftp_windows.perm.as_mut().unwrap();
            draw_perm(ctx, perm)
        };
        if close {
            app.sftp_windows.perm = None;
        } else if apply {
            let path = app.sftp_windows.perm.as_ref().unwrap().entry.path.clone();
            let mode = app
                .sftp_windows
                .perm
                .as_ref()
                .unwrap()
                .permission
                .to_octal();
            if let Some(tab) = app.tabs.iter_mut().find(|t| t.id == tab_id)
                && let Some(pane) = tab.sftp.as_mut()
            {
                pane.set_selected(Some(path));
                pane.chmod_selected(mode);
            }
            if let Some(perm) = app.sftp_windows.perm.as_mut() {
                perm.applying = true;
            }
        }
    }
}

// ── 查看器 ────────────────────────────────────────────────────────────────

fn draw_viewer(ctx: &egui::Context, v: &mut Viewer) -> bool {
    let id = ViewportId::from_hash_of(format!("sftp_viewer_{}", v.id));
    // C# SftpImageViewerWindow 900×680 / SftpTextViewerWindow 900×640，标题同 C#。
    let title = match v.kind {
        ViewerKind::Image => "Remote Image Viewer".to_string(),
        ViewerKind::Text => "Remote Text Viewer".to_string(),
    };
    let size = match v.kind {
        ViewerKind::Image => [900.0, 680.0],
        ViewerKind::Text => [900.0, 640.0],
    };
    let builder = ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(size)
        .with_min_inner_size([360.0, 240.0])
        .with_resizable(true);
    let mut close = false;
    ctx.show_viewport_immediate(id, builder, |ui, _class| {
        if ui.input(|i| i.viewport().close_requested()) {
            close = true;
            return;
        }
        // 状态栏固定在窗口底部，与 C# 的 DockPanel 底栏一致；
        // 若放在 CentralPanel 末尾，文本查看器的 ScrollArea 会占满高度把它挤出视野。
        let status_id = ("sftp_viewer_status", v.id);
        egui::Panel::bottom(status_id).show(ui, |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new(&v.status).weak().small());
            });
            ui.add_space(2.0);
        });
        CentralPanel::default().show(ui, |ui| {
            match v.kind {
                ViewerKind::Image => {
                    if let Some(bytes) = v.pending_image.take() {
                        match image::load_from_memory(&bytes) {
                            Ok(img) => {
                                let rgba = img.to_rgba8();
                                let size = [rgba.width() as usize, rgba.height() as usize];
                                let pixels: Vec<Color32> = rgba
                                    .as_raw()
                                    .chunks(4)
                                    .map(|c| {
                                        Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3])
                                    })
                                    .collect();
                                let color = egui::ColorImage::new(size, pixels);
                                let vctx = ui.ctx();
                                v.image = Some(vctx.load_texture(
                                    format!("sftp_viewer_{}", v.id),
                                    color,
                                    egui::TextureOptions::default(),
                                ));
                            }
                            Err(_) => {
                                v.image_err =
                                    Some("无法解码图像，文件可能不是有效图像".to_string());
                            }
                        }
                    }
                    if let Some(tex) = v.image.as_ref() {
                        let avail = ui.available_size();
                        ui.add(Image::new(tex).max_size(avail).maintain_aspect_ratio(true));
                    } else if let Some(err) = &v.image_err {
                        ui.label(RichText::new(err).color(Color32::from_rgb(0xc6, 0x28, 0x28)));
                    } else {
                        ui.label("正在解码…");
                    }
                }
                ViewerKind::Text => {
                    let text = v.text.clone().unwrap_or_default();
                    // egui 0.37 的 RichText 没有 wrap_mode：查看器 viewport 有自己的
                    // 风格副本，整帧切成不折行（主窗口不受影响）。
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    ScrollArea::both()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for line in text.lines() {
                                ui.label(RichText::new(line).monospace().size(12.5));
                            }
                        });
                }
            }
        });
    });
    close
}

// ── 文件属性 ───────────────────────────────────────────────────────────────

/// 大小文本（C# FormatSize：<1 KiB 用 B；<1 MiB 用 KB；否则 MB，两位内小数）。
pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        trim_decimals(bytes as f64 / 1024.0) + " KB"
    } else {
        trim_decimals(bytes as f64 / 1024.0 / 1024.0) + " MB"
    }
}

fn trim_decimals(x: f64) -> String {
    let s = format!("{x:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s.is_empty() { "0".into() } else { s }
}

/// C# `SftpPropertiesWindow`：宽 380、`SizeToContent="Height"`、不可缩放。
pub const PROPS_WIDTH: f32 = 380.0;
/// C# `StackPanel Margin="12"`。
pub const PROPS_MARGIN: f32 = 12.0;
/// C# `Grid ColumnDefinitions="70,*"`。
pub const PROPS_LABEL_COL: f32 = 70.0;
/// C# `StackPanel Spacing="8"`（属性表与按钮之间）。
pub const PROPS_GAP: f32 = 8.0;
/// C# Fluent 默认按钮高度（T39 实测填充 28px）。
pub const PROPS_BUTTON_H: f32 = 28.0;
/// 系统外框：100% DPI 下左右边框各 8、标题栏加顶边框 39（`GetWindowRect`
/// 与 `GetClientRect` 实测 396×206 对 380×167）。`with_position` 定位外框。
const PROPS_FRAME_W: f32 = 16.0;
const PROPS_FRAME_H: f32 = 39.0;

/// 属性窗口客户区高度：上下边距 + 7 行 + 行后间距 + 按钮。
///
/// 对应 C# `SizeToContent="Height"`；行高取 egui 正文字体的实际行高，
/// 保证窗口底边紧贴「确定」按钮，不留固定 320 的空白。
pub fn props_client_height(row_h: f32) -> f32 {
    PROPS_MARGIN * 2.0 + row_h * 7.0 + PROPS_GAP + PROPS_BUTTON_H
}

fn draw_props(ctx: &egui::Context, props: &mut PropsWindow) -> bool {
    // C# SftpPropertiesWindow：宽 380、高度随内容、不可缩放，标题「文件属性」；
    // `WindowStartupLocation="CenterOwner"` 用首帧位置复刻。
    let id = ViewportId::from_hash_of("sftp_props");
    let style = ctx.style_of(ctx.theme());
    let body = egui::TextStyle::Body.resolve(&style);
    let row_h = ctx.fonts_mut(|f| f.row_height(&body));
    let height = props_client_height(row_h).ceil();
    let first_frame = !props.shown;
    let mut builder = ViewportBuilder::default()
        .with_title("文件属性")
        .with_inner_size([PROPS_WIDTH, height])
        .with_resizable(false);
    if first_frame
        && let Some(parent) = ctx.input(|i| i.viewport().outer_rect)
    {
        // 居中外框（C# CenterOwner），不是居中客户区。
        let frame = egui::vec2(PROPS_WIDTH + PROPS_FRAME_W, height + PROPS_FRAME_H);
        let pos = parent.center() - frame * 0.5;
        builder = builder.with_position([pos.x.round(), pos.y.round()]);
    }
    let mut close = false;
    ctx.show_viewport_immediate(id, builder, |ui, _class| {
        props.shown = true;
        if ui.input(|i| i.viewport().close_requested()) {
            close = true;
            return;
        }
        let frame = egui::Frame::default()
            .inner_margin(PROPS_MARGIN)
            .fill(ui.visuals().panel_fill);
        CentralPanel::default().frame(frame).show(ui, |ui| {
            // 垂直 item_spacing 会在属性表与按钮之间再加 3px；C# 只有 Spacing=8。
            ui.spacing_mut().item_spacing.y = 0.0;
            let e = &props.entry;
            let rows: [(&str, String); 7] = [
                ("名称", e.name.clone()),
                ("路径", e.path.clone()),
                (
                    "类型",
                    if e.is_dir {
                        "目录".into()
                    } else if e.is_symlink {
                        "符号链接".into()
                    } else {
                        "文件".into()
                    },
                ),
                (
                    "大小",
                    if e.is_dir {
                        "-".into()
                    } else {
                        format_size(e.size)
                    },
                ),
                (
                    "最后修改",
                    e.modified.map(format_local_seconds).unwrap_or_default(),
                ),
                (
                    "权限",
                    format!(
                        "{} ({})",
                        e.permission.to_rwx(),
                        e.permission.to_octal_text()
                    ),
                ),
                (
                    "属主",
                    if e.owner.is_empty() {
                        "-".into()
                    } else {
                        e.owner.clone()
                    },
                ),
            ];
            // C#：标签列固定 70px、值列超出时 CharacterEllipsis；行间不额外留白。
            // Grid 默认最小行高取 `interact_size.y`（20），会把 12px 文本行
            // 撑高；C# 的 Auto 行高就是文本行高，这里显式压回 `row_h`。
            egui::Grid::new("sftp_props_grid")
                .num_columns(2)
                .min_col_width(PROPS_LABEL_COL)
                .min_row_height(row_h)
                .spacing([0.0, 0.0])
                .show(ui, |ui| {
                    for (key, value) in rows {
                        ui.label(key);
                        ui.add(egui::Label::new(value).truncate());
                        ui.end_row();
                    }
                });
            ui.add_space(PROPS_GAP);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let button = egui::Button::new("确定").min_size(egui::vec2(0.0, PROPS_BUTTON_H));
                if ui.add(button).clicked() {
                    close = true;
                }
            });
        });
    });
    close
}

// ── 权限 ─────────────────────────────────────────────────────────────────

fn draw_perm(ctx: &egui::Context, perm: &mut PermWindow) -> (bool, bool) {
    let id = ViewportId::from_hash_of("sftp_perm");
    // C# SftpPermissionsWindow：宽 440、高度随内容、不可缩放，标题「Permissions」。
    let title = if perm.applying {
        "正在修改权限...".to_string()
    } else {
        "Permissions".to_string()
    };
    let builder = ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([440.0, 420.0])
        .with_resizable(false);
    let mut apply = false;
    let mut close = false;
    ctx.show_viewport_immediate(id, builder, |ui, _class| {
        if ui.input(|i| i.viewport().close_requested()) {
            return; // 关窗 = 取消，不写回（C# OnCancelClick 同）
        }
        CentralPanel::default().show(ui, |ui| {
            ui.heading("Permissions");
            ui.add_space(4.0);

            // rwx 文本框
            ui.horizontal(|ui| {
                ui.label("权限:");
                let mut rwx = perm.rwx_text.clone();
                let resp = ui.add_enabled(
                    !perm.applying,
                    egui::TextEdit::singleline(&mut rwx).desired_width(120.0),
                );
                // 非法输入忽略，保留上一次合法值（C# 同）
                if resp.changed()
                    && !perm.applying
                    && let Some(p) = Permission::from_rwx(&rwx)
                {
                    perm.rwx_text = rwx;
                    perm.octal_text = p.to_octal_text();
                    perm.permission = p;
                }
            });

            // 九格复选框
            for (label, fields) in [
                ("用户:", &["owner_read", "owner_write", "owner_execute"]),
                ("群组:", &["group_read", "group_write", "group_execute"]),
                ("其他:", &["others_read", "others_write", "others_execute"]),
            ] {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).strong());
                    let mut touched = false;
                    for (i, bit) in fields.iter().enumerate() {
                        let key = format!("{bit}_{i}");
                        let mut checked = match key.as_str() {
                            "owner_read_0" => perm.permission.owner_read,
                            "owner_write_1" => perm.permission.owner_write,
                            "owner_execute_2" => perm.permission.owner_execute,
                            "group_read_0" => perm.permission.group_read,
                            "group_write_1" => perm.permission.group_write,
                            "group_execute_2" => perm.permission.group_execute,
                            "others_read_0" => perm.permission.others_read,
                            "others_write_1" => perm.permission.others_write,
                            "others_execute_2" => perm.permission.others_execute,
                            _ => false,
                        };
                        if ui
                            .add_enabled(
                                !perm.applying,
                                egui::Checkbox::new(&mut checked, label_checkbox(i)),
                            )
                            .changed()
                        {
                            bit_apply(perm, key.as_str(), checked);
                            touched = true;
                        }
                    }
                    if touched {
                        perm.rwx_text = perm.permission.to_rwx();
                        perm.octal_text = perm.permission.to_octal_text();
                    }
                });
            }

            // 八进制文本框
            ui.horizontal(|ui| {
                ui.label("八进制模式:");
                let mut octal = perm.octal_text.clone();
                let resp = ui.add_enabled(
                    !perm.applying,
                    egui::TextEdit::singleline(&mut octal).desired_width(80.0),
                );
                // 非法输入忽略，保留上一次合法值（C# 同）
                if resp.changed()
                    && !perm.applying
                    && let Some(p) = Permission::from_octal_text(&octal)
                {
                    perm.octal_text = octal.trim().to_string();
                    perm.rwx_text = p.to_rwx();
                    perm.permission = p;
                }
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!perm.applying, egui::Button::new("✖ 取消"))
                        .clicked()
                    {
                        close = true;
                    }
                    if ui
                        .add_enabled(!perm.applying, egui::Button::new("✔ 应用"))
                        .clicked()
                    {
                        apply = true;
                    }
                });
            });
        });
    });
    (apply, close)
}

fn label_checkbox(i: usize) -> &'static str {
    match i {
        0 => "读取",
        1 => "写入",
        _ => "执行",
    }
}

/// 按字段名写回权限位（复选框回调）。
fn bit_apply(perm: &mut PermWindow, key: &str, value: bool) {
    match key {
        "owner_read_0" => perm.permission.owner_read = value,
        "owner_write_1" => perm.permission.owner_write = value,
        "owner_execute_2" => perm.permission.owner_execute = value,
        "group_read_0" => perm.permission.group_read = value,
        "group_write_1" => perm.permission.group_write = value,
        "group_execute_2" => perm.permission.group_execute = value,
        "others_read_0" => perm.permission.others_read = value,
        "others_write_1" => perm.permission.others_write = value,
        "others_execute_2" => perm.permission.others_execute = value,
        _ => {}
    }
}

// ── 系统程序打开（缓存文件后启动）──────────────────────────────────────

/// 「使用默认文本文编辑器打开」的程序（C# `TextEditorProgram`）。
pub fn text_editor_program() -> String {
    #[cfg(windows)]
    {
        "notepad.exe".to_string()
    }
    #[cfg(not(windows))]
    {
        std::env::var("EDITOR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "xdg-open".to_string())
    }
}

/// Windows 下 `cmd /C start "" "<file>"` 的命令行（空标题 + 转义引号）。
pub fn windows_start_arg(path: &str) -> String {
    format!("start \"\" \"{}\"", path.replace('"', r#"\""#))
}

/// 启动系统程序打开本地文件；`program` 为 None 时用系统默认程序。
pub fn launch_local(path: &std::path::Path, program: Option<&str>) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        match program {
            Some(p) => std::process::Command::new(p).arg(path).spawn().map(|_| ()),
            None => std::process::Command::new("cmd")
                .arg("/C")
                .arg(windows_start_arg(&path.to_string_lossy()))
                .spawn()
                .map(|_| ()),
        }
    }
    #[cfg(not(windows))]
    {
        match program {
            Some(p) => std::process::Command::new(p).arg(path).spawn().map(|_| ()),
            None => std::process::Command::new("xdg-open")
                .arg(path)
                .spawn()
                .map(|_| ()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comtool_sftp::entry::Entry;

    #[test]
    fn format_size_matches_csharp() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1024), "1 KB");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(1024 * 1024), "1 MB");
        assert_eq!(format_size(2_500_000), "2.38 MB");
    }

    #[test]
    fn text_viewer_replaces_invalid_utf8() {
        let mut w = SftpWindows::new();
        w.open_text(1, "a.txt".into(), vec![0x61, 0xFF, 0x62]);
        assert_eq!(w.viewers[0].text.as_deref(), Some("a\u{FFFD}b"));
    }

    #[test]
    fn windows_start_arg_escapes_quotes_and_keeps_empty_title() {
        assert_eq!(
            windows_start_arg("C:\\cache\\a.png"),
            r#"start "" "C:\cache\a.png""#
        );
        assert_eq!(
            windows_start_arg("C:\\cache\\a\"b.png"),
            r#"start "" "C:\cache\a\"b.png""#
        );
    }

    #[test]
    fn props_window_height_follows_csharp_content_size() {
        // C#：Margin 12×2 + 7 行 × 17 + Spacing 8 + Fluent 按钮 28 = 179。
        assert!((props_client_height(17.0) - 179.0).abs() < f32::EPSILON);
        // 行高每增加 1px，7 行共增加 7px；不再固定 320。
        assert!((props_client_height(18.0) - props_client_height(17.0) - 7.0).abs() < f32::EPSILON);
        assert_eq!(PROPS_LABEL_COL, 70.0);
    }

    #[test]
    fn close_tab_drops_all_windows() {
        let mut w = SftpWindows::new();
        w.open_text(1, "a.txt".into(), b"hello".to_vec());
        w.open_image(1, "b.png".into(), vec![0]);
        let entry = Entry {
            name: "c.txt".into(),
            path: "/h/c.txt".into(),
            is_dir: false,
            is_symlink: false,
            size: 1,
            modified: None,
            permission: Permission::default(),
            owner: String::new(),
        };
        w.open_props(1, entry.clone());
        w.open_perm(1, entry);
        w.close_tab(1);
        assert!(w.viewers.is_empty() && w.props.is_none() && w.perm.is_none());
    }
}
