//! SFTP 附属窗口（M2-WP5 T7/T8）：图像查看 / 文本查看 / 文件属性 / 权限 /
//! 删除确认。
//!
//! 属性、权限是独立 viewport（与 `servers_view` 同口径），对应 C# 的独立
//! 系统窗口；删除确认在主窗口内模态绘制。属性与权限按 MobaXterm 截图重排，
//! 视图器与删除确认之外的行为保持原状。

use egui::{
    Align2, CentralPanel, Color32, FontId, Id, Image, Key, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, ViewportBuilder, ViewportId, pos2, vec2,
};

use comtool_conn::sftp::format_local;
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
    /// 应用写回进行中：标题变「正在修改权限...」，控件禁用。
    pub applying: bool,
    /// 首帧按主窗口居中（MobaXterm 对话框居中于父窗口），之后不抢位置。
    shown: bool,
}

/// 待确认的删除（MobaXterm `Are you sure you want to delete ...`）。
pub struct DeleteConfirm {
    pub tab_id: u64,
    pub entry: Entry,
}

/// 全部 SFTP 附属窗口（查看器可多开，属性/权限各一个）。
#[derive(Default)]
pub struct SftpWindows {
    next_id: u64,
    pub viewers: Vec<Viewer>,
    pub props: Option<PropsWindow>,
    pub perm: Option<PermWindow>,
    pub confirm_delete: Option<DeleteConfirm>,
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
            shown: false,
        });
    }

    /// 打开删除确认框（不立即执行删除）。
    pub fn open_delete(&mut self, tab_id: u64, entry: Entry) {
        self.confirm_delete = Some(DeleteConfirm { tab_id, entry });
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
        if self
            .confirm_delete
            .as_ref()
            .is_some_and(|c| c.tab_id == tab_id)
        {
            self.confirm_delete = None;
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
    if app
        .sftp_windows
        .confirm_delete
        .as_ref()
        .is_some_and(|c| !alive.contains(&c.tab_id))
    {
        app.sftp_windows.confirm_delete = None;
    }
    // 4) 删除确认（主窗口内模态；确认后走既有 delete_selected）
    if app.sftp_windows.confirm_delete.is_some()
        && let Some(yes) = draw_delete_confirm(ctx)
    {
        let confirm = app.sftp_windows.confirm_delete.take().unwrap();
        if yes
            && let Some(tab) = app.tabs.iter_mut().find(|t| t.id == confirm.tab_id)
            && let Some(pane) = tab.sftp.as_mut()
        {
            pane.set_selected(Some(confirm.entry.path.clone()));
            pane.delete_selected();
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

/// 属性窗口客户区：MobaXterm 截图 289×241 去掉系统标题栏与边框。
pub const PROPS_CLIENT_W: f32 = 287.0;
pub const PROPS_CLIENT_H: f32 = 223.0;
/// 底栏高度与「确定」按钮尺寸（截图：底栏 49px，按钮外框 86×26）。
pub const PROPS_FOOTER_H: f32 = 49.0;
/// 默认按钮外框 86×26：灰色按钮面 82×22，外圈 2px `#0078d7` 蓝框。
pub const PROPS_OK_W: f32 = 86.0;
pub const PROPS_OK_H: f32 = 26.0;
/// 系统外框：100% DPI 下左右边框共 16、标题栏加顶边框 39（`GetWindowRect`
/// 与 `GetClientRect` 实测 303×262 对 287×223）。`with_position` 定位外框。
const PROPS_FRAME_W: f32 = 16.0;
const PROPS_FRAME_H: f32 = 39.0;

/// 右对齐边距、文本左缘、图标圆心与五行顶端（截图坐标减 18px 标题栏）。
const PROPS_TEXT_X: f32 = 61.0;
const PROPS_ICON_X: f32 = 36.0;
const PROPS_ICON_Y: f32 = 50.0;
const PROPS_ICON_R: f32 = 14.0;
const PROPS_ICON_RIM_R: f32 = 15.0;
const PROPS_ICON_RIM: Color32 = Color32::from_rgb(0x00, 0x4e, 0x8c);
const PROPS_ROW_Y: [f32; 5] = [67.0, 83.0, 99.0, 115.0, 131.0];
/// 标签冒号与值之间的间距（MobaXterm 截图实测 8–14px）。
const PROPS_LABEL_GAP: f32 = 10.0;

/// 千位用半角空格分隔，单位「字节」（MobaXterm：`5 057 字节`）。
pub fn format_byte_count(bytes: u64) -> String {
    let digits = bytes.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 4);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(ch);
    }
    out.push_str(" 字节");
    out
}

/// 权限文本：文件类型首字符 + 九位 `rwx`（`-rwxr-xr-x`）。
pub fn permission_display(entry: &Entry) -> String {
    let kind = if entry.is_symlink {
        'l'
    } else if entry.is_dir {
        'd'
    } else {
        '-'
    };
    format!("{kind}{}", entry.permission.to_rwx())
}

/// 属性窗五行字段：大小、最后修改、属主、群组、权限。
pub fn props_fields(entry: &Entry) -> [(&'static str, String); 5] {
    let dash = |s: &str| {
        if s.is_empty() {
            "-".to_string()
        } else {
            s.to_string()
        }
    };
    [
        (
            "文件大小",
            if entry.is_dir {
                "-".to_string()
            } else {
                format_byte_count(entry.size)
            },
        ),
        (
            "最后修改",
            entry.modified.map(format_local).unwrap_or_default(),
        ),
        ("属主", dash(&entry.owner)),
        ("群组", dash(&entry.group)),
        ("权限", permission_display(entry)),
    ]
}

/// 「确定」按钮外框（右对齐、底栏内，MobaXterm 截图 86×26 @ (187,187)）。
pub fn props_ok_rect() -> Rect {
    let x = PROPS_CLIENT_W - 14.0 - PROPS_OK_W;
    let y = PROPS_CLIENT_H - PROPS_FOOTER_H + 13.0;
    Rect::from_min_size(pos2(x, y), vec2(PROPS_OK_W, PROPS_OK_H))
}

fn draw_props(ctx: &egui::Context, props: &mut PropsWindow) -> bool {
    let id = ViewportId::from_hash_of("sftp_props");
    let first_frame = !props.shown;
    let mut builder = ViewportBuilder::default()
        .with_title("文件属性")
        .with_inner_size([PROPS_CLIENT_W, PROPS_CLIENT_H])
        .with_resizable(false);
    if first_frame
        && let Some(parent) = ctx.input(|i| i.viewport().outer_rect)
    {
        // 居中外框（C# CenterOwner），不是居中客户区。
        let frame = vec2(
            PROPS_CLIENT_W + PROPS_FRAME_W,
            PROPS_CLIENT_H + PROPS_FRAME_H,
        );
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
        let frame = egui::Frame::NONE.fill(Color32::WHITE);
        CentralPanel::default().frame(frame).show(ui, |ui| {
            let rect = ui.max_rect();
            let painter = ui.painter().clone();
            // 蓝色圆形 i 图标与文件名（外圈 1px 深蓝、内圆 28px）。
            let icon = pos2(rect.left() + PROPS_ICON_X, rect.top() + PROPS_ICON_Y);
            painter.circle_filled(icon, PROPS_ICON_RIM_R, PROPS_ICON_RIM);
            painter.circle_filled(icon, PROPS_ICON_R, MOBA_BLUE);
            let white = Color32::WHITE;
            painter.rect_filled(
                Rect::from_min_size(pos2(icon.x - 1.0, icon.y - 9.0), vec2(2.0, 2.0)),
                0.0,
                white,
            );
            painter.rect_filled(
                Rect::from_min_size(pos2(icon.x - 1.0, icon.y - 5.0), vec2(2.0, 14.0)),
                0.0,
                white,
            );
            painter.text(
                pos2(rect.left() + PROPS_TEXT_X, rect.top() + 42.0),
                Align2::LEFT_CENTER,
                &props.entry.name,
                FontId::proportional(12.0),
                Color32::BLACK,
            );
            // 五行字段：标签与值同排，标签冒号后留 10px 间距（截图为 8–14px）。
            for (i, (label, value)) in props_fields(&props.entry).iter().enumerate() {
                let x = rect.left() + PROPS_TEXT_X;
                let y = rect.top() + PROPS_ROW_Y[i];
                let font = FontId::proportional(12.0);
                let galley =
                    painter.layout_no_wrap(format!("{label}:"), font.clone(), Color32::BLACK);
                painter.galley(pos2(x, y), galley.clone(), Color32::BLACK);
                painter.text(
                    pos2(x + galley.size().x + PROPS_LABEL_GAP, y),
                    Align2::LEFT_TOP,
                    value,
                    font,
                    Color32::BLACK,
                );
            }
            // 底栏与确定按钮。
            let footer = Rect::from_min_size(
                pos2(rect.left(), rect.bottom() - PROPS_FOOTER_H),
                vec2(rect.width(), PROPS_FOOTER_H),
            );
            painter.rect_filled(footer, 0.0, Color32::from_rgb(0xf0, 0xf0, 0xf0));
            let ok = props_ok_rect().translate(rect.min.to_vec2());
            if moba_button(ui, ok, "确定", true, true) {
                close = true;
            }
            if ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Escape)) {
                close = true;
            }
        });
    });
    close
}

// ── 权限 ─────────────────────────────────────────────────────────────────

/// 权限窗口客户区：MobaXterm 截图 363×360 去掉 1px 边框与 19px 非客户区。
pub const PERM_CLIENT_W: f32 = 361.0;
pub const PERM_CLIENT_H: f32 = 340.0;
/// 输入框（权限 / 八进制）、复选框与按钮的截图坐标。
const PERM_FIELD_X: f32 = 152.0;
const PERM_FIELD_W: f32 = 121.0;
const PERM_FIELD_H: f32 = 22.0;
const PERM_RWX_Y: f32 = 71.0;
const PERM_OCTAL_Y: f32 = 215.0;
const PERM_ROW_Y: [f32; 3] = [115.0, 147.0, 179.0];
const PERM_CHECK_X: [f32; 3] = [120.0, 188.0, 256.0];
const PERM_CHECK_LABEL_X: [f32; 3] = [137.0, 205.0, 273.0];
const PERM_BOX: f32 = 13.0;
pub const PERM_BTN_W: f32 = 80.0;
pub const PERM_BTN_H: f32 = 29.0;
pub const PERM_BTN_Y: f32 = 282.0;

/// 两个按钮：应用、取消（截图 x=72 / 208，宽 80）。
pub fn perm_button_rects() -> [Rect; 2] {
    [
        Rect::from_min_size(pos2(72.0, PERM_BTN_Y), vec2(PERM_BTN_W, PERM_BTN_H)),
        Rect::from_min_size(
            pos2(208.0, PERM_BTN_Y),
            vec2(PERM_BTN_W, PERM_BTN_H),
        ),
    ]
}

/// 加粗文本：egui 无合成粗体，按 0.6px 偏移重绘一次近似。
fn bold_text(ui: &egui::Ui, pos: egui::Pos2, anchor: Align2, text: &str, size: f32) {
    let painter = ui.painter();
    let font = FontId::proportional(size);
    painter.text(pos, anchor, text, font.clone(), Color32::BLACK);
    painter.text(pos + vec2(0.6, 0.0), anchor, text, font, Color32::BLACK);
}

/// 自绘复选框（13×13，白底 1px #333 边，黑勾）。
fn moba_checkbox(ui: &mut egui::Ui, rect: Rect, checked: bool, enabled: bool) -> bool {
    let id = ui.scope_id().with((
        "moba_checkbox",
        rect.min.x as i32,
        rect.min.y as i32,
    ));
    let resp = ui.interact(rect, id, Sense::click());
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0.0, Color32::WHITE);
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, Color32::from_gray(0x33)),
        StrokeKind::Inside,
    );
    if checked {
        painter.add(egui::Shape::line(
            vec![
                pos2(rect.left() + 1.0, rect.top() + 6.0),
                pos2(rect.left() + 4.5, rect.bottom() - 4.0),
                pos2(rect.right() - 3.0, rect.top() + 3.0),
            ],
            Stroke::new(1.0, Color32::BLACK),
        ));
    }
    enabled && resp.clicked()
}

/// 单行输入框：白底、1px 边框、高 22；边框内衬 `pad_x`/`pad_y` 像素。
fn perm_field(
    ui: &mut egui::Ui,
    rect: Rect,
    text: &mut String,
    enabled: bool,
    border: Color32,
    pad_x: i8,
    pad_y: i8,
) -> bool {
    let frame = egui::Frame::NONE
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1.0, border))
        .inner_margin(egui::Margin::symmetric(pad_x, pad_y));
    let edit = egui::TextEdit::singleline(text)
        .font(FontId::proportional(13.0))
        .text_color(Color32::BLACK)
        .interactive(enabled)
        .frame(frame)
        .desired_width(rect.width() - 2.0 - 2.0 * f32::from(pad_x));
    ui.put(rect, edit).changed()
}

/// 应用 / 取消按钮上的圆形图标。
#[derive(Clone, Copy)]
enum PermIcon {
    Check,
    Cross,
}

fn perm_button(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    icon: PermIcon,
    enabled: bool,
) -> bool {
    let id = ui.scope_id().with(("perm_button", label));
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = enabled && resp.hovered();
    let painter = ui.painter().clone();
    let fill = if hovered {
        Color32::from_rgb(0xe8, 0xe8, 0xe8)
    } else {
        Color32::from_rgb(0xe1, 0xe1, 0xe1)
    };
    painter.rect_filled(rect, 0.0, fill);
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, Color32::from_rgb(0xad, 0xad, 0xad)),
        StrokeKind::Inside,
    );
    let icon_center = pos2(rect.left() + 25.0, rect.center().y);
    let icon_color = if enabled {
        match icon {
            PermIcon::Check => Color32::from_rgb(0x4a, 0xaf, 0x4f),
            PermIcon::Cross => Color32::from_rgb(0xf3, 0x43, 0x36),
        }
    } else {
        Color32::from_gray(0xb0)
    };
    painter.circle_filled(icon_center, 8.0, icon_color);
    match icon {
        PermIcon::Check => {
            painter.add(egui::Shape::line(
                vec![
                    icon_center + vec2(-3.0, 0.0),
                    icon_center + vec2(-1.0, 2.2),
                    icon_center + vec2(3.2, -2.5),
                ],
                Stroke::new(1.4, Color32::WHITE),
            ));
        }
        PermIcon::Cross => {
            painter.add(egui::Shape::line(
                vec![
                    icon_center + vec2(-2.6, -2.6),
                    icon_center + vec2(2.6, 2.6),
                ],
                Stroke::new(1.4, Color32::WHITE),
            ));
            painter.add(egui::Shape::line(
                vec![
                    icon_center + vec2(2.6, -2.6),
                    icon_center + vec2(-2.6, 2.6),
                ],
                Stroke::new(1.4, Color32::WHITE),
            ));
        }
    }
    painter.text(
        pos2(rect.left() + 39.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        if enabled {
            Color32::BLACK
        } else {
            Color32::from_gray(0x80)
        },
    );
    enabled && resp.clicked()
}

/// 权限窗口收到关窗请求（标题栏 X）时应执行的动作，返回 `(apply, close)`。
///
/// 与「取消」等价：丢弃窗口、不写回。必须把 `close` 交回调用方，不能只从绘制
/// 回调里 `return`：`show_viewport_immediate` 的窗口由调用方每帧重新展示，不置
/// `close` 时窗口不会关闭，而该帧没有任何绘制内容，客户区会整块闪黑。
fn perm_close_action() -> (bool, bool) {
    (false, true)
}

fn draw_perm(ctx: &egui::Context, perm: &mut PermWindow) -> (bool, bool) {
    let id = ViewportId::from_hash_of("sftp_perm");
    let title = if perm.applying {
        "正在修改权限..."
    } else {
        "修改权限"
    };
    let first_frame = !perm.shown;
    let mut builder = ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([PERM_CLIENT_W, PERM_CLIENT_H])
        .with_resizable(false);
    if first_frame
        && let Some(parent) = ctx.input(|i| i.viewport().outer_rect)
    {
        let frame = vec2(
            PERM_CLIENT_W + PROPS_FRAME_W,
            PERM_CLIENT_H + PROPS_FRAME_H,
        );
        let pos = parent.center() - frame * 0.5;
        builder = builder.with_position([pos.x.round(), pos.y.round()]);
    }
    let mut apply = false;
    let mut close = false;
    ctx.show_viewport_immediate(id, builder, |ui, _class| {
        perm.shown = true;
        if ui.input(|i| i.viewport().close_requested()) {
            // 关窗 = 取消，不写回（C# `OnCancelClick` 同）。这里不提前返回：关窗当帧
            // 继续画内容，否则该帧客户区为空，关闭瞬间会闪一帧黑。
            (apply, close) = perm_close_action();
        }
        let frame = egui::Frame::NONE.fill(Color32::WHITE);
        CentralPanel::default().frame(frame).show(ui, |ui| {
            let rect = ui.max_rect();
            let painter = ui.painter().clone();
            let enabled = !perm.applying;

            // 顶部居中加粗标题。
            bold_text(
                ui,
                pos2(rect.center().x, rect.top() + 24.0),
                Align2::CENTER_TOP,
                &format!("“{}” 的权限", perm.entry.name),
                14.0,
            );

            // 权限文本输入框。
            painter.text(
                pos2(rect.left() + 144.0, rect.top() + PERM_RWX_Y + 8.5),
                Align2::RIGHT_CENTER,
                "权限:",
                FontId::proportional(15.0),
                Color32::BLACK,
            );
            let rwx_rect = Rect::from_min_size(
                pos2(rect.left() + PERM_FIELD_X, rect.top() + PERM_RWX_Y),
                vec2(PERM_FIELD_W, PERM_FIELD_H),
            );
            if perm_field(
                ui,
                rwx_rect,
                &mut perm.rwx_text,
                enabled,
                Color32::from_gray(0x64),
                1,
                0,
            ) && enabled
                && let Some(p) = Permission::from_rwx(&perm.rwx_text)
            {
                perm.octal_text = p.to_octal_text();
                perm.permission = p;
            }

            // 用户 / 群组 / 其他三行复选框。
            let rows: [(&str, [&str; 3]); 3] = [
                ("用户", ["owner_read", "owner_write", "owner_execute"]),
                ("群组", ["group_read", "group_write", "group_execute"]),
                ("其他", ["others_read", "others_write", "others_execute"]),
            ];
            for (row, (label, fields)) in rows.iter().enumerate() {
                let cy = rect.top() + PERM_ROW_Y[row] + 4.5;
                bold_text(
                    ui,
                    pos2(rect.left() + 41.0, cy),
                    Align2::LEFT_CENTER,
                    &format!("{label}:"),
                    15.0,
                );
                let mut touched = false;
                for (i, bit) in fields.iter().enumerate() {
                    let key = format!("{bit}_{i}");
                    let checked = match key.as_str() {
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
                    let box_rect = Rect::from_min_size(
                        pos2(rect.left() + PERM_CHECK_X[i], rect.top() + PERM_ROW_Y[row]),
                        vec2(PERM_BOX, PERM_BOX),
                    );
                    if moba_checkbox(ui, box_rect, checked, enabled) {
                        bit_apply(perm, key.as_str(), !checked);
                        touched = true;
                    }
                    painter.text(
                        pos2(
                            rect.left() + PERM_CHECK_LABEL_X[i],
                            rect.top() + PERM_ROW_Y[row] + 4.5,
                        ),
                        Align2::LEFT_CENTER,
                        label_checkbox(i),
                        FontId::proportional(15.0),
                        Color32::BLACK,
                    );
                }
                if touched {
                    perm.rwx_text = perm.permission.to_rwx();
                    perm.octal_text = perm.permission.to_octal_text();
                }
            }

            // 八进制模式输入框。
            painter.text(
                pos2(
                    rect.left() + 144.0,
                    rect.top() + PERM_OCTAL_Y + 9.5,
                ),
                Align2::RIGHT_CENTER,
                "八进制模式:",
                FontId::proportional(15.0),
                Color32::BLACK,
            );
            let octal_rect = Rect::from_min_size(
                pos2(rect.left() + PERM_FIELD_X, rect.top() + PERM_OCTAL_Y),
                vec2(PERM_FIELD_W, PERM_FIELD_H + 2.0),
            );
            if perm_field(
                ui,
                octal_rect,
                &mut perm.octal_text,
                enabled,
                Color32::from_rgb(0x7a, 0x7a, 0x7a),
                2,
                1,
            ) && enabled
                && let Some(p) = Permission::from_octal_text(&perm.octal_text)
            {
                perm.octal_text = perm.octal_text.trim().to_string();
                perm.rwx_text = p.to_rwx();
                perm.permission = p;
            }

            // 应用 / 取消。
            let [apply_rect, cancel_rect] = perm_button_rects();
            let apply_rect = apply_rect.translate(rect.min.to_vec2());
            let cancel_rect = cancel_rect.translate(rect.min.to_vec2());
            if perm_button(ui, apply_rect, "应用", PermIcon::Check, enabled) {
                apply = true;
            }
            if perm_button(ui, cancel_rect, "取消", PermIcon::Cross, enabled) {
                close = true;
            }
            if enabled && ui.input(|i| i.key_pressed(Key::Escape)) {
                close = true;
            }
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

// ── 删除确认 ─────────────────────────────────────────────────────────────

/// 删除确认客户区：截图 368×163 去掉系统标题栏与边框（无标题栏模态）。
pub const DELETE_W: f32 = 366.0;
pub const DELETE_H: f32 = 144.0;
pub const DELETE_FOOTER_H: f32 = 50.0;
/// 按钮外框 86×26（灰色按钮面 82×22、1px/2px 边框）。
pub const DELETE_BTN_W: f32 = 86.0;
pub const DELETE_BTN_H: f32 = 26.0;
const DELETE_ICON_X: f32 = 38.0;
const DELETE_ICON_Y: f32 = 50.0;
const DELETE_ICON_R: f32 = 14.0;
const DELETE_ICON_RIM_R: f32 = 15.0;
const DELETE_ICON_RIM: Color32 = Color32::from_rgb(0x0a, 0x44, 0x73);
const DELETE_ICON_FILL: Color32 = Color32::from_rgb(0x00, 0x6b, 0xc8);

/// 是(Y) / 否(N) 按钮矩形（MobaXterm 截图外框 86×26 @ x=168/264、y=107）。
pub fn delete_button_rects() -> [Rect; 2] {
    let y = DELETE_H - DELETE_FOOTER_H + 13.0;
    [
        Rect::from_min_size(pos2(168.0, y), vec2(DELETE_BTN_W, DELETE_BTN_H)),
        Rect::from_min_size(pos2(264.0, y), vec2(DELETE_BTN_W, DELETE_BTN_H)),
    ]
}

/// 主窗口内的删除确认模态；返回 Some(true)=是，Some(false)=否。
fn draw_delete_confirm(ctx: &egui::Context) -> Option<bool> {
    let mut answer = None;
    egui::Modal::new(Id::unique("sftp_delete_confirm"))
        .frame(
            egui::Frame::NONE
                .fill(Color32::WHITE)
                .stroke(Stroke::new(1.0, Color32::from_gray(0xad))),
        )
        .backdrop_color(Color32::TRANSPARENT)
        .show(ctx, |ui| {
            let (rect, _) =
                ui.allocate_exact_size(vec2(DELETE_W, DELETE_H), Sense::hover());
            let painter = ui.painter().clone();
            let icon = pos2(rect.left() + DELETE_ICON_X, rect.top() + DELETE_ICON_Y);
            painter.circle_filled(icon, DELETE_ICON_RIM_R, DELETE_ICON_RIM);
            painter.circle_filled(icon, DELETE_ICON_R, DELETE_ICON_FILL);
            // 参照位图字形「?」墨迹 8×18、34 像素；egui 24px 为 8×17，先右下微调 1/0.25px，
            // 再同位叠绘一次加密边缘像素（灰度抗锯齿下第二次混合会加深覆盖率）。
            let question = FontId::proportional(24.0);
            let question_pos = icon + vec2(1.0, 0.25);
            painter.text(
                question_pos,
                Align2::CENTER_CENTER,
                "?",
                question.clone(),
                Color32::WHITE,
            );
            painter.text(
                question_pos,
                Align2::CENTER_CENTER,
                "?",
                question,
                Color32::WHITE,
            );
            painter.text(
                pos2(rect.left() + 62.0, rect.top() + 50.5),
                Align2::LEFT_CENTER,
                "确定要删除选中的文件吗？",
                FontId::proportional(12.0),
                Color32::BLACK,
            );
            let footer = Rect::from_min_size(
                pos2(rect.left(), rect.bottom() - DELETE_FOOTER_H),
                vec2(rect.width(), DELETE_FOOTER_H),
            );
            painter.rect_filled(footer, 0.0, Color32::from_rgb(0xf0, 0xf0, 0xf0));
            let [yes_rect, no_rect] = delete_button_rects();
            let yes_rect = yes_rect.translate(rect.min.to_vec2());
            let no_rect = no_rect.translate(rect.min.to_vec2());
            if moba_button(ui, yes_rect, "是(Y)", true, true) {
                answer = Some(true);
            }
            if moba_button(ui, no_rect, "否(N)", false, true) {
                answer = Some(false);
            }
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                answer = Some(true);
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                answer = Some(false);
            }
        });
    // 模态打开期间主窗口的指针交互已被屏蔽（与 Windows 禁用父窗口一致），
    // 终端在更早的绘制里按悬停把光标设成 I-beam，会残留到对话框和按钮上；
    // 这里统一覆盖为箭头。
    ctx.set_cursor_icon(egui::CursorIcon::Default);
    answer
}

/// MobaXterm 风格按钮：灰色按钮面、1px 灰边；默认按钮为 2px #0078d7 蓝框。
fn moba_button(ui: &mut egui::Ui, rect: Rect, label: &str, is_default: bool, enabled: bool) -> bool {
    let id = ui.scope_id().with((
        "moba_button",
        label,
        rect.min.x as i32,
        rect.min.y as i32,
    ));
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = enabled && resp.hovered();
    let painter = ui.painter().clone();
    let fill = if hovered {
        Color32::from_rgb(0xe5, 0xf1, 0xfb)
    } else {
        Color32::from_rgb(0xe1, 0xe1, 0xe1)
    };
    painter.rect_filled(rect, 0.0, fill);
    let stroke = if is_default {
        Stroke::new(2.0, MOBA_BLUE)
    } else {
        Stroke::new(1.0, Color32::from_rgb(0xad, 0xad, 0xad))
    };
    painter.rect_stroke(rect, 0.0, stroke, StrokeKind::Inside);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        if enabled {
            Color32::BLACK
        } else {
            Color32::from_gray(0x80)
        },
    );
    enabled && resp.clicked()
}

/// MobaXterm 默认按钮与图标蓝 #0078d7。
const MOBA_BLUE: Color32 = Color32::from_rgb(0x00, 0x78, 0xd7);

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
    fn byte_count_uses_space_thousands_and_unit() {
        assert_eq!(format_byte_count(0), "0 字节");
        assert_eq!(format_byte_count(999), "999 字节");
        assert_eq!(format_byte_count(1000), "1 000 字节");
        assert_eq!(format_byte_count(5057), "5 057 字节");
        assert_eq!(format_byte_count(1234567), "1 234 567 字节");
    }

    fn sample_entry(name: &str, perm: &str, dir: bool, link: bool, size: u64) -> Entry {
        Entry {
            name: name.into(),
            path: format!("/h/{name}"),
            is_dir: dir,
            is_symlink: link,
            size,
            modified: Some(0),
            permission: Permission::from_octal_text(perm).unwrap(),
            owner: "zlgmcu".into(),
            group: "zlgmcu".into(),
        }
    }

    #[test]
    fn props_fields_match_mobaxterm_order_and_formats() {
        let fields = props_fields(&sample_entry("zlg.mp4", "644", false, false, 5057));
        let labels: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
        assert_eq!(labels, ["文件大小", "最后修改", "属主", "群组", "权限"]);
        assert_eq!(fields[0].1, "5 057 字节");
        assert_eq!(fields[2].1, "zlgmcu");
        assert_eq!(fields[3].1, "zlgmcu");
        assert_eq!(fields[4].1, "-rw-r--r--");
        // 时间到分钟：`yyyy-MM-dd HH:mm`，只有一个冒号。
        assert_eq!(fields[1].1, format_local(0));
        assert_eq!(fields[1].1.matches(':').count(), 1);
    }

    #[test]
    fn props_fields_directory_and_symlink_type_chars() {
        let dir = props_fields(&sample_entry("dir", "755", true, false, 4096));
        assert_eq!(dir[4].1, "drwxr-xr-x");
        assert_eq!(dir[0].1, "-");
        let link = props_fields(&sample_entry("link", "777", false, true, 12));
        assert_eq!(link[4].1, "lrwxrwxrwx");
        assert_eq!(link[0].1, "12 字节");
    }

    #[test]
    fn props_window_geometry_matches_screenshots() {
        assert_eq!((PROPS_CLIENT_W, PROPS_CLIENT_H), (287.0, 223.0));
        assert_eq!(
            props_ok_rect(),
            Rect::from_min_size(pos2(187.0, 187.0), vec2(86.0, 26.0))
        );
        assert_eq!(PROPS_ROW_Y, [67.0, 83.0, 99.0, 115.0, 131.0]);
    }

    #[test]
    fn perm_window_geometry_matches_screenshots() {
        assert_eq!((PERM_CLIENT_W, PERM_CLIENT_H), (361.0, 340.0));
        let [apply, cancel] = perm_button_rects();
        assert_eq!(
            apply,
            Rect::from_min_size(pos2(72.0, 282.0), vec2(80.0, 29.0))
        );
        assert_eq!(
            cancel,
            Rect::from_min_size(pos2(208.0, 282.0), vec2(80.0, 29.0))
        );
        assert_eq!(PERM_ROW_Y, [115.0, 147.0, 179.0]);
    }

    #[test]
    fn closing_perm_window_cancels_without_applying() {
        // 标题栏 X 与「取消」等价：不写回，且必须置 `close`（只 return 会留下黑窗）。
        assert_eq!(perm_close_action(), (false, true));
    }

    #[test]
    fn delete_geometry_matches_screenshots() {
        assert_eq!((DELETE_W, DELETE_H), (366.0, 144.0));
        let [yes, no] = delete_button_rects();
        assert_eq!(
            yes,
            Rect::from_min_size(pos2(168.0, 107.0), vec2(86.0, 26.0))
        );
        assert_eq!(
            no,
            Rect::from_min_size(pos2(264.0, 107.0), vec2(86.0, 26.0))
        );
    }

    #[test]
    fn open_delete_then_close_tab_drops_confirm() {
        let mut w = SftpWindows::new();
        w.open_delete(1, sample_entry("a.txt", "644", false, false, 1));
        assert!(w.confirm_delete.is_some());
        w.close_tab(1);
        assert!(w.confirm_delete.is_none());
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
            group: String::new(),
        };
        w.open_props(1, entry.clone());
        w.open_perm(1, entry.clone());
        w.open_delete(1, entry);
        w.close_tab(1);
        assert!(
            w.viewers.is_empty()
                && w.props.is_none()
                && w.perm.is_none()
                && w.confirm_delete.is_none()
        );
    }
}
