//! SSH 密码重输框（C# `SshPasswordDialog.cs`）。
//!
//! C# 是 390×190 的独立窗口（系统标题栏、`CanResize=false`、`ShowDialog(owner)`
//! 居中于主窗），内容为 16px 外边距的 StackPanel：加粗「Password for {target}」、
//! 密码框（`PasswordChar='●'`、占位「Password」）、默认勾选的「Remember password」
//! 与右对齐的 Cancel/OK（各 80 宽、间距 8）。Rust 用 `egui::Viewport` 复刻独立
//! 窗口（系统标题栏由 winit 提供），客户区按截图像素坐标绘制。
//!
//! 会话用户名为空时，同一窗口改为「SSH login」：标题下先放 Username 输入框
//! （占位「Username」），再放密码框，OK 在用户名为空时置灰；密码允许为空，
//! 连接时由 SSH 传输层尝试 `none` 认证。C# 没有这一形态，布局沿用同一套
//! 14px 正文与 32px 输入框常量。

use std::ops::Range;

use comtool_core::SshSession;
use egui::TextBuffer;

/// 窗口标题（C# `Title = "SSH password"`）。
pub const TITLE: &str = "SSH password";
/// 需要补录用户名时的窗口标题（Rust 扩展，C# 无此形态）。
pub const LOGIN_TITLE: &str = "SSH login";
/// 窗口客户区尺寸（C# `Width = 390` / `Height = 190`）。
pub const WIDTH: f32 = 390.0;
pub const HEIGHT: f32 = 190.0;
/// 登录形态比密码形态多一行 32px 输入框与 8px 间距，高度相应增加 40px；
/// 底部留白沿用密码形态的 18px。
pub const LOGIN_HEIGHT: f32 = HEIGHT + 40.0;
/// 密码掩码字符（C# `PasswordChar = '\u25cf'`，U+25CF 黑圆）。
pub const MASK: char = '\u{25cf}';
/// 占位文案（C# `PlaceholderText = "Password"`）。
const PLACEHOLDER: &str = "Password";
/// 用户名占位文案（Rust 扩展）。
const USERNAME_PLACEHOLDER: &str = "Username";
/// 内容外边距（`StackPanel Margin="16"`）。
const MARGIN: f32 = 16.0;
/// 对话框正文为 14px（C# 未显式设 FontSize，继承 Avalonia 默认 14）。
const TEXT_SIZE: f32 = 14.0;
/// 标题行顶部与行盒高度（C# TextBlock 行盒 20px，见对话框截图）。
const LABEL_TOP: f32 = 17.0;
const LINE: f32 = 20.0;
/// 密码框：358×32，圆角 4；聚焦时 2px `#0078d7`，失焦 1px `#666666`。
const FIELD_TOP: f32 = 45.0;
const FIELD_H: f32 = 32.0;
/// 登录形态下用户名框与密码框之间的间距（Rust 扩展）。
const FIELD_GAP: f32 = 8.0;
/// 复选框视觉：Fluent 20×20（含 1px 抗锯齿边），方框中心 y=102.5。
const CHECK_BOX_TOP: f32 = 92.5;
const CHECK_BOX: f32 = 20.0;
/// 复选框文字左缘（C# 方框右缘 36 + ContentPresenter 间距 8）。
const REMEMBER_X: f32 = 44.0;
/// 复选框文字行盒顶部（C# 实测文字墨迹 y=99..111，14px 行盒从 97 起）。
const REMEMBER_TOP: f32 = 96.0;
/// 按钮行：80×28、间距 8、圆角 3、右对齐到 374。
const BUTTON_TOP: f32 = 128.0;
const BUTTON_W: f32 = 80.0;
const BUTTON_H: f32 = 28.0;
const BUTTON_GAP: f32 = 8.0;
/// 占位文字色（C# 实测 `#b3b3b3`）。
const PLACEHOLDER_COLOR: egui::Color32 = egui::Color32::from_rgb(0xb3, 0xb3, 0xb3);
/// 掩码字符的额外字距。C# 的 `●` 步进约 12.8px（实测 6 个掩码占 28..102），
/// `Segoe UI Symbol` 14px 的整字步进为 12px，补 0.8px 与 Avalonia 的排布一致。
const MASK_LETTER_SPACING: f32 = 0.8;
/// 掩码行的行盒高度。C# 文本光标实测 y=52..68（17px，居中于 32px 输入框）；
/// `Segoe UI Symbol` 的自然行高约 21px，显式压到 17px 同时把字形上移约 2px，
/// 与 C# 的基线和光标高度一致。
const MASK_LINE_HEIGHT: f32 = 17.0;

/// 密码输入缓冲：对外是「●」掩码串，内部保留明文，供提交与撤销还原。
///
/// egui 内置的 `TextEdit::password` 用 U+2022「•」，与 C# 的 U+25CF「●」不同，
/// 因此这里用自定义 `TextBuffer` 让掩码字形与 C# 一致。
#[derive(Default)]
pub struct PasswordBuffer {
    plain: String,
    masked: String,
    /// 每次修改前的（掩码, 明文）快照，供 egui 撤销/重做按掩码还原明文。
    history: Vec<(String, String)>,
}

impl PasswordBuffer {
    /// 明文（不会出现在界面或剪贴板中）。
    pub fn plain(&self) -> &str {
        &self.plain
    }

    /// 用已有明文初始化（SSH 设置窗把已填密码带入登录框时使用）。
    pub fn from_plain(plain: &str) -> Self {
        let masked = std::iter::repeat_n(MASK, plain.chars().count()).collect();
        Self {
            plain: plain.to_string(),
            masked,
            history: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.plain.is_empty()
    }

    fn snapshot(&mut self) {
        const LIMIT: usize = 64;
        if self.history.len() == LIMIT {
            self.history.remove(0);
        }
        self.history.push((self.masked.clone(), self.plain.clone()));
    }

    fn rebuild(&mut self) {
        self.masked.clear();
        self.masked
            .extend(std::iter::repeat_n(MASK, self.plain.chars().count()));
    }

    /// 字符下标 → 明文字节下标（越界钳到末尾）。
    fn char_to_byte(&self, index: usize) -> usize {
        self.plain
            .char_indices()
            .nth(index)
            .map(|(b, _)| b)
            .unwrap_or(self.plain.len())
    }
}

impl TextBuffer for PasswordBuffer {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        &self.masked
    }

    fn insert_text(&mut self, text: &str, char_index: egui::text::CharIndex) -> usize {
        self.snapshot();
        let at = self.char_to_byte(char_index.0);
        self.plain.insert_str(at, text);
        self.rebuild();
        text.chars().count()
    }

    fn delete_char_range(&mut self, char_range: Range<egui::text::CharIndex>) {
        self.snapshot();
        let start = self.char_to_byte(char_range.start.0);
        let end = self.char_to_byte(char_range.end.0.max(char_range.start.0));
        self.plain.replace_range(start..end, "");
        self.rebuild();
    }

    fn replace_with(&mut self, text: &str) {
        if text == self.masked {
            return;
        }
        // egui 的撤销/重做把「当前掩码串」当作快照回放，按快照记录还原明文。
        if let Some((_, plain)) = self
            .history
            .iter()
            .rev()
            .find(|(masked, _)| masked == text)
            .cloned()
        {
            self.plain = plain;
        } else {
            // 未知来源（无障碍接口整值写入等）：丢弃掩码字符本身。
            self.plain = text.chars().filter(|c| *c != MASK).collect();
        }
        self.rebuild();
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Self>()
    }
}

/// 打开中的 SSH 密码/登录框状态。
pub struct SshPasswordPrompt {
    pub session: SshSession,
    /// 会话用户名为空：同窗补录用户名，标题改为 `SSH login`。
    pub needs_username: bool,
    pub username: String,
    pub password: PasswordBuffer,
    /// C# `IsChecked = true`：默认记住密码并写入配置。
    pub remember: bool,
    /// 由 SSH 设置窗「连接」带入的表单：补录用户名后按此表单保存会话。
    pub pending_dialog: Option<crate::app::NewTabDialog>,
    /// 首帧把键盘焦点交给用户名框（登录形态）或密码框（C# `Opened +=
    /// _password.Focus()`）。
    focus: bool,
    /// 已渲染过至少一帧；用于避免每帧重复递交窗口位置。
    shown: bool,
}

impl SshPasswordPrompt {
    pub fn new(session: &SshSession) -> Self {
        let needs_username = session.user.trim().is_empty();
        Self {
            session: session.clone(),
            needs_username,
            username: session.user.trim().to_string(),
            password: PasswordBuffer::default(),
            remember: true,
            pending_dialog: None,
            focus: true,
            shown: false,
        }
    }

    /// 窗口标题：登录形态用 `SSH login`，否则沿用 C# 的 `SSH password`。
    pub fn title(&self) -> &'static str {
        if self.needs_username {
            LOGIN_TITLE
        } else {
            TITLE
        }
    }

    /// 标题文案：登录形态为 `Login for {host}:{port}`（Rust 扩展）；
    /// 否则为 C# 的 `$"Password for {target}"`（target = `user@host:port`）。
    pub fn label(&self) -> String {
        if self.needs_username {
            format!(
                "Login for {}:{}",
                self.session.host.trim(),
                self.session.port
            )
        } else {
            format!("Password for {}", comtool_core::ssh_detail(&self.session))
        }
    }

    /// OK 是否可用：登录形态要求用户名非空；密码允许为空。
    pub fn can_submit(&self) -> bool {
        !self.needs_username || !self.username.trim().is_empty()
    }
}

/// 标题多出一行时，其后所有内容的整体下移量（C# TextBlock 自动换行）。
pub fn extra_shift(label_lines: usize) -> f32 {
    (label_lines.saturating_sub(1)) as f32 * LINE
}

/// 登录形态下密码框及其后内容的额外下移量（用户名框 32px + 间距 8px）。
pub fn login_extra(needs_username: bool) -> f32 {
    if needs_username {
        FIELD_H + FIELD_GAP
    } else {
        0.0
    }
}

/// 用户名框矩形（客户区坐标，仅登录形态使用）。
pub fn username_rect(shift: f32) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(MARGIN, FIELD_TOP + shift),
        egui::vec2(WIDTH - 2.0 * MARGIN, FIELD_H),
    )
}

/// 密码框矩形（客户区坐标）。登录形态下位于用户名框下方 8px。
pub fn field_rect(shift: f32, needs_username: bool) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(MARGIN, FIELD_TOP + shift + login_extra(needs_username)),
        egui::vec2(WIDTH - 2.0 * MARGIN, FIELD_H),
    )
}

/// 复选框方框矩形（客户区坐标）。
pub fn checkbox_rect(shift: f32, needs_username: bool) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(
            MARGIN,
            CHECK_BOX_TOP + shift + login_extra(needs_username),
        ),
        egui::vec2(CHECK_BOX, CHECK_BOX),
    )
}

/// Cancel / OK 按钮矩形（客户区坐标）。
pub fn button_rects(shift: f32, needs_username: bool) -> (egui::Rect, egui::Rect) {
    let top = BUTTON_TOP + shift + login_extra(needs_username);
    let right = WIDTH - MARGIN;
    let ok = egui::Rect::from_min_size(
        egui::pos2(right - BUTTON_W, top),
        egui::vec2(BUTTON_W, BUTTON_H),
    );
    let cancel = egui::Rect::from_min_size(
        egui::pos2(ok.left() - BUTTON_GAP - BUTTON_W, top),
        egui::vec2(BUTTON_W, BUTTON_H),
    );
    (cancel, ok)
}

enum Action {
    None,
    Submit,
    Cancel,
}

/// 绘制 SSH 密码框；提交/取消后更新 `app`。
pub fn draw(app: &mut crate::app::ComtoolApp, ctx: &egui::Context) {
    if app.ssh_prompt.is_none() {
        return;
    }
    let dark = matches!(
        crate::theme::normalize_skin(&app.cfg.skin),
        crate::theme::Skin::Dark
    );
    let theme = &app.theme;
    let bg = theme.window_bg;
    // C# 浅色对话框文字为纯黑（Fluent TextBlock 默认）；深色取主题文字色。
    let text = if dark {
        theme.window_text
    } else {
        egui::Color32::BLACK
    };
    // C# Fluent 的 TextBox 聚焦边框与 CheckBox 选中色都用系统强调色
    // `SystemAccentColor` #0078d7，而不是应用主题的 `AccentBrush` #1e95f4。
    let accent = crate::field_style::CHECK_BLUE;
    let neutral = (theme.dialog_btn_bg, theme.dialog_btn_hover);
    let field_border = crate::field_style::FIELD_BORDER;

    let mut action = Action::None;
    let login = app
        .ssh_prompt
        .as_ref()
        .is_some_and(|p| p.needs_username);
    let height = if login { LOGIN_HEIGHT } else { HEIGHT };
    let first_frame = app.ssh_prompt.as_ref().is_some_and(|p| !p.shown);
    let mut builder = egui::ViewportBuilder::default()
        .with_title(if login { LOGIN_TITLE } else { TITLE })
        .with_inner_size([WIDTH, height])
        .with_min_inner_size([320.0, if login { 210.0 } else { 170.0 }])
        .with_resizable(false);
    // 居中于主窗口（C# `WindowStartupLocation.CenterOwner`）；31 为系统标题栏高度估值。
    if first_frame
        && let Some(parent) = ctx.input(|i| i.viewport().outer_rect)
    {
        let pos = parent.center() - egui::vec2(WIDTH, height + 31.0) * 0.5;
        builder = builder.with_position([pos.x.round(), pos.y.round()]);
    }

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("comtool_ssh_password"),
        builder,
        |ctx, _class| {
            if ctx.input(|i| i.viewport().close_requested()) {
                action = Action::Cancel;
            }
            let enter = ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
            });
            let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if escape {
                action = Action::Cancel;
            } else if enter {
                action = Action::Submit;
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(bg))
                .show(ctx, |ui| {
                    let Some(prompt) = app.ssh_prompt.as_mut() else {
                        return;
                    };
                    let origin = ui.max_rect().min;
                    let label = prompt.label();
                    let bold = egui::FontId::new(
                        TEXT_SIZE,
                        egui::FontFamily::Name(crate::fonts::UI_BOLD_FAMILY.into()),
                    );
                    let galley = ui.painter().layout(
                        label,
                        bold,
                        text,
                        WIDTH - 2.0 * MARGIN,
                    );
                    let shift = extra_shift(galley.rows.len());
                    ui.painter().galley(
                        origin + egui::vec2(MARGIN, LABEL_TOP),
                        galley,
                        text,
                    );

                    // 登录形态：先画用户名框，密码框及以下内容整体下移 40px。
                    if prompt.needs_username {
                        let user_rect = username_rect(shift).translate(origin.to_vec2());
                        let user_edit = user_rect.shrink2(egui::vec2(2.0, 2.0));
                        ui.painter().rect_filled(user_rect, 4.0, bg);
                        let saved_cursor = ui.visuals().text_cursor.clone();
                        let saved_weak = ui.visuals().weak_text_color;
                        {
                            let v = ui.visuals_mut();
                            v.text_cursor.stroke = egui::Stroke::new(1.0, text);
                            v.weak_text_color = Some(PLACEHOLDER_COLOR);
                        }
                        let resp = ui.put(
                            user_edit,
                            egui::TextEdit::singleline(&mut prompt.username)
                                .id_salt("ssh_username_field")
                                .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                                    left: 9,
                                    right: 9,
                                    top: 0,
                                    bottom: 0,
                                }))
                                .font(egui::FontId::proportional(TEXT_SIZE))
                                .text_color(text)
                                .hint_text(
                                    egui::RichText::new(USERNAME_PLACEHOLDER).size(TEXT_SIZE),
                                )
                                .min_size(egui::vec2(0.0, user_edit.height()))
                                .align(egui::Align2::LEFT_CENTER),
                        );
                        {
                            let v = ui.visuals_mut();
                            v.text_cursor = saved_cursor;
                            v.weak_text_color = saved_weak;
                        }
                        if prompt.focus {
                            resp.request_focus();
                            prompt.focus = false;
                        }
                        let focused = resp.has_focus();
                        ui.painter().rect_stroke(
                            user_rect,
                            4.0,
                            if focused {
                                egui::Stroke::new(2.0, accent)
                            } else {
                                egui::Stroke::new(1.0, field_border)
                            },
                            egui::StrokeKind::Inside,
                        );
                    }

                    let field = field_rect(shift, prompt.needs_username).translate(origin.to_vec2());
                    let edit_rect = field.shrink2(egui::vec2(2.0, 2.0));
                    ui.painter().rect_filled(field, 4.0, bg);
                    let saved_cursor = ui.visuals().text_cursor.clone();
                    let saved_weak = ui.visuals().weak_text_color;
                    {
                        let v = ui.visuals_mut();
                        v.text_cursor.stroke = egui::Stroke::new(1.0, text);
                        v.weak_text_color = Some(PLACEHOLDER_COLOR);
                    }
                    let mask_font = if prompt.password.is_empty() {
                        egui::FontId::proportional(TEXT_SIZE)
                    } else {
                        egui::FontId::new(
                            TEXT_SIZE,
                            egui::FontFamily::Name(
                                crate::fonts::PASSWORD_MASK_FAMILY.into(),
                            ),
                        )
                    };
                    let mut mask_layouter =
                        |ui: &egui::Ui, buf: &dyn TextBuffer, _wrap_width: f32| {
                            let mut job = egui::text::LayoutJob::simple_singleline(
                                buf.as_str().to_owned(),
                                mask_font.clone(),
                                text,
                            );
                            job.keep_trailing_whitespace = true;
                            let line_height = ui.fonts_mut(|f| f.row_height(&mask_font))
                                + ui.spacing().extra_text_line_spacing;
                            let masked = !buf.as_str().is_empty();
                            for section in &mut job.sections {
                                section.format.line_height = Some(if masked {
                                    MASK_LINE_HEIGHT
                                } else {
                                    line_height
                                });
                                section.format.extra_letter_spacing = if masked {
                                    MASK_LETTER_SPACING
                                } else {
                                    0.0
                                };
                            }
                            ui.fonts_mut(|f| f.layout_job(job))
                        };
                    let resp = ui.put(
                        edit_rect,
                        egui::TextEdit::singleline(&mut prompt.password)
                            .id_salt("ssh_password_field")
                            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                                left: 9,
                                right: 9,
                                top: 0,
                                bottom: 0,
                            }))
                            // 有内容时用 `Segoe UI Symbol`（C# 掩码字的实际回退字体）；
                            // 空框的占位文字仍用 UI 正文字族。
                            .font(mask_font.clone())
                            .layouter(&mut mask_layouter)
                            .text_color(text)
                            .hint_text(egui::RichText::new(PLACEHOLDER).size(TEXT_SIZE))
                            .min_size(egui::vec2(0.0, edit_rect.height()))
                            .align(egui::Align2::LEFT_CENTER),
                    );
                    {
                        let v = ui.visuals_mut();
                        v.text_cursor = saved_cursor;
                        v.weak_text_color = saved_weak;
                    }
                    if prompt.focus {
                        resp.request_focus();
                        prompt.focus = false;
                    }
                    let focused = resp.has_focus();
                    ui.painter().rect_stroke(
                        field,
                        4.0,
                        if focused {
                            egui::Stroke::new(2.0, accent)
                        } else {
                            egui::Stroke::new(1.0, field_border)
                        },
                        egui::StrokeKind::Inside,
                    );

                    // 复选框：Fluent 20×20 蓝底白勾，整行可点击。
                    let check = checkbox_rect(shift, prompt.needs_username).translate(origin.to_vec2());
                    let label_galley = ui.painter().layout_no_wrap(
                        "Remember password".to_owned(),
                        egui::FontId::proportional(TEXT_SIZE),
                        text,
                    );
                    let row = egui::Rect::from_min_size(
                        egui::pos2(check.left(), check.center().y - 16.0),
                        egui::vec2(
                            REMEMBER_X - MARGIN + label_galley.size().x + 4.0,
                            32.0,
                        ),
                    );
                    let check_resp = ui.interact(
                        row,
                        ui.scope_id().with("ssh_password_remember"),
                        egui::Sense::click(),
                    );
                    if check_resp.clicked() {
                        prompt.remember = !prompt.remember;
                    }
                    let painter = ui.painter();
                    if prompt.remember {
                        painter.rect_filled(check, 3.0, accent);
                        let p = |dx: f32, dy: f32| {
                            check.min + egui::vec2(dx, dy)
                        };
                        painter.add(egui::Shape::line(
                            vec![p(4.0, 11.0), p(7.5, 14.0), p(15.0, 7.0)],
                            egui::Stroke::new(1.2, egui::Color32::WHITE),
                        ));
                    } else {
                        painter.rect_stroke(
                            check,
                            3.0,
                            egui::Stroke::new(1.0, field_border),
                            egui::StrokeKind::Inside,
                        );
                    }
                    painter.galley(
                        egui::pos2(
                            origin.x + REMEMBER_X,
                            origin.y + REMEMBER_TOP + shift + login_extra(prompt.needs_username),
                        ),
                        label_galley,
                        text,
                    );

                    // 按钮行。登录形态下用户名为空时 OK 置灰。
                    let ok_enabled = prompt.can_submit();
                    let (cancel, ok) = button_rects(shift, prompt.needs_username);
                    for (rect, label, is_confirm) in [
                        (cancel, "Cancel", false),
                        (ok, "OK", true),
                    ] {
                        let rect = rect.translate(origin.to_vec2());
                        let enabled = !is_confirm || ok_enabled;
                        let resp = ui.interact(
                            rect,
                            ui.scope_id().with(("ssh_password_button", label)),
                            if enabled {
                                egui::Sense::click()
                            } else {
                                egui::Sense::hover()
                            },
                        );
                        let (fill, text_color) = if !enabled {
                            (
                                egui::Color32::from_rgb(0xe6, 0xe6, 0xe6),
                                egui::Color32::from_rgb(0xa0, 0xa0, 0xa0),
                            )
                        } else if resp.hovered() {
                            (neutral.1, text)
                        } else {
                            (neutral.0, text)
                        };
                        ui.painter().rect_filled(rect, 3.0, fill);
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(TEXT_SIZE),
                            text_color,
                        );
                        if resp.clicked() {
                            if is_confirm {
                                action = Action::Submit;
                            } else {
                                action = Action::Cancel;
                            }
                        }
                    }
                });
            if let Some(prompt) = app.ssh_prompt.as_mut() {
                prompt.shown = true;
            }
        },
    );

    match action {
        Action::None => {}
        Action::Cancel => app.ssh_prompt = None,
        Action::Submit => {
            let Some(prompt) = app.ssh_prompt.take() else {
                return;
            };
            // 登录形态要求用户名非空；密码允许为空（走 SSH `none` 认证）。
            if !prompt.can_submit() {
                app.ssh_prompt = Some(prompt);
            } else {
                app.submit_ssh_login(prompt);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sess() -> SshSession {
        SshSession {
            key: "zlgmcu@172.16.66.48:22".into(),
            host: "172.16.66.48".into(),
            port: 22,
            user: "zlgmcu".into(),
            alias: String::new(),
            ssh_key: String::new(),
            passwd_enc: String::new(),
            monitor: false,
            updated: 0,
            extra: Default::default(),
        }
    }

    #[test]
    fn prompt_label_and_remember_default_match_csharp() {
        let p = SshPasswordPrompt::new(&sess());
        assert_eq!(p.title(), TITLE);
        assert_eq!(p.label(), "Password for zlgmcu@172.16.66.48:22");
        assert!(!p.needs_username);
        assert!(p.can_submit());
        assert!(p.remember);
        assert!(p.password.is_empty());
    }

    #[test]
    fn empty_user_switches_to_login_dialog() {
        let mut s = sess();
        s.user.clear();
        s.key = "@172.16.66.48:22".into();
        let p = SshPasswordPrompt::new(&s);
        assert_eq!(p.title(), LOGIN_TITLE);
        assert_eq!(p.label(), "Login for 172.16.66.48:22");
        assert!(p.needs_username);
        assert!(!p.can_submit(), "用户名为空时 OK 置灰");
        assert!(p.password.is_empty());
    }

    #[test]
    fn login_allows_empty_password_once_username_filled() {
        let mut s = sess();
        s.user.clear();
        let mut p = SshPasswordPrompt::new(&s);
        p.username = "  alice  ".into();
        assert!(p.can_submit());
        assert!(p.password.is_empty());
    }

    #[test]
    fn password_buffer_from_plain_masks_existing_text() {
        let b = PasswordBuffer::from_plain("secret");
        assert_eq!(b.plain(), "secret");
        assert_eq!(b.as_str(), "●●●●●●");
    }

    #[test]
    fn mask_uses_black_circle_and_keeps_plain_text() {
        let mut b = PasswordBuffer::default();
        b.insert_text("päss", egui::text::CharIndex(0));
        assert_eq!(b.as_str(), "●●●●");
        assert_eq!(b.plain(), "päss");
        assert_eq!(b.plain().chars().count(), b.as_str().chars().count());
    }

    #[test]
    fn insert_and_delete_keep_plain_aligned() {
        let mut b = PasswordBuffer::default();
        b.insert_text("abcd", egui::text::CharIndex(0));
        b.insert_text("X", egui::text::CharIndex(2));
        assert_eq!(b.plain(), "abXcd");
        assert_eq!(b.as_str(), "●●●●●");
        b.delete_char_range(egui::text::CharIndex(1)..egui::text::CharIndex(3));
        assert_eq!(b.plain(), "acd");
        assert_eq!(b.as_str(), "●●●");
    }

    #[test]
    fn undo_snapshot_restores_plain_text() {
        let mut b = PasswordBuffer::default();
        b.insert_text("abc", egui::text::CharIndex(0));
        let before = b.as_str().to_owned();
        b.insert_text("d", egui::text::CharIndex(3));
        assert_eq!(b.plain(), "abcd");
        // egui 撤销回放的是旧掩码串。
        b.replace_with(&before);
        assert_eq!(b.plain(), "abc");
        assert_eq!(b.as_str(), "●●●");
    }

    #[test]
    fn geometry_matches_csharp_dialog() {
        let field = field_rect(0.0, false);
        assert_eq!(field.min, egui::pos2(16.0, 45.0));
        assert_eq!(field.size(), egui::vec2(358.0, 32.0));
        let check = checkbox_rect(0.0, false);
        assert_eq!(check.min, egui::pos2(16.0, 92.5));
        assert_eq!(check.size(), egui::vec2(20.0, 20.0));
        let (cancel, ok) = button_rects(0.0, false);
        assert_eq!(cancel.min, egui::pos2(206.0, 128.0));
        assert_eq!(ok.min, egui::pos2(294.0, 128.0));
        assert_eq!(ok.max, egui::pos2(374.0, 156.0));
        assert_eq!(extra_shift(1), 0.0);
        assert_eq!(extra_shift(2), 20.0);
    }

    #[test]
    fn login_geometry_adds_username_row() {
        let username = username_rect(0.0);
        assert_eq!(username.min, egui::pos2(16.0, 45.0));
        assert_eq!(username.size(), egui::vec2(358.0, 32.0));
        let field = field_rect(0.0, true);
        assert_eq!(field.min, egui::pos2(16.0, 85.0));
        assert_eq!(field.size(), egui::vec2(358.0, 32.0));
        let check = checkbox_rect(0.0, true);
        assert_eq!(check.min, egui::pos2(16.0, 132.5));
        let (cancel, ok) = button_rects(0.0, true);
        assert_eq!(cancel.min, egui::pos2(206.0, 168.0));
        assert_eq!(ok.max, egui::pos2(374.0, 196.0));
        assert_eq!(LOGIN_HEIGHT, 230.0);
    }
}
