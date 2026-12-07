//! 移除会话确认框（C# `ConfirmDialog.axaml`，r67.9 无系统标题栏版本）。
//!
//! C# 用独立无边框窗口 `SizeToContent="Height"`，自绘 35px 标题栏与危险色确认
//! 按钮；Rust 在主窗口内以模态层绘制同尺寸的 436 宽面板，几何常量取自 C#
//! 临时实例 `--selftest-r70` 落盘的 436×172 截图。

use std::collections::HashSet;

use comtool_core::{
    AppConfig, ssh_detail, ssh_display_name, tcp_detail, tcp_display_name, telnet_detail,
    telnet_display_name,
};

use crate::sidebar::SessionKind;

/// 确认框标题（C# `SessionRemovalPrompt.DefaultTitle`）。
pub const DIALOG_TITLE: &str = "Remove session";
/// 会话带内存密码时的备注（C# `SessionRemovalPrompt.PasswordNote`）。
pub const PASSWORD_NOTE: &str = "The saved password will also be deleted.";

/// 窗口宽度（C# `ConfirmDialog` `Width="436"`）。
pub const WIDTH: f32 = 436.0;
/// 标题栏高度（`Grid RowDefinitions="35,..."` 含下沿 1px 分隔线）。
const TITLE_BAR: f32 = 35.0;
/// 内容左右外边距（`StackPanel Margin="16,14,16,0"`）。
const MARGIN_X: f32 = 16.0;
const MARGIN_TOP: f32 = 14.0;
/// 按钮行外边距（`Margin="16,16,16,14"`）。
const BUTTON_TOP_GAP: f32 = 16.0;
const MARGIN_BOTTOM: f32 = 14.0;
/// 内容行间距（`Spacing="6"`）。
const SPACING: f32 = 6.0;
/// 问句 13px 的行高；名称/端点/备注 12px 的行高（C# 实测行盒）。
const QUESTION_LINE: f32 = 18.0;
const LINE: f32 = 16.0;
/// 按钮与间距（`Width="80"`、`Spacing="8"`；Fluent 默认高度实测 28）。
const BUTTON_W: f32 = 80.0;
const BUTTON_H: f32 = 28.0;
const BUTTON_GAP: f32 = 8.0;
/// 文本列宽：窗口宽减两侧 1px 边框与 16px 外边距。
const TEXT_W: f32 = WIDTH - 2.0 - 2.0 * MARGIN_X;

/// 确认框内容（C# `SessionRemovalPrompt` 的 Title/Question/Name/Detail/Note）。
pub struct RemoveConfirm {
    pub kind: SessionKind,
    pub id: String,
    pub title: String,
    pub question: String,
    pub name: String,
    pub detail: String,
    pub note: String,
}

/// 组装移除确认文案（C# `SessionRemovalPrompt.Build`）。
///
/// 名称与端点相同（按序号比较）时只保留名称；SSH/Telnet 且本进程内存里持有
/// 密码时追加备注（C# 取 `PasswordCache`，Rust 由 `pw_cache` 记录）。
pub fn remove_prompt(
    cfg: &AppConfig,
    pw_cache: &HashSet<String>,
    kind: SessionKind,
    id: &str,
) -> RemoveConfirm {
    let (kind_label, name, detail) = match kind {
        SessionKind::Serial => ("serial", id.to_string(), String::new()),
        SessionKind::Ssh => match cfg.ssh_sessions.iter().find(|s| s.key == id) {
            Some(s) => ("SSH", ssh_display_name(s), ssh_detail(s)),
            None => ("SSH", id.to_string(), String::new()),
        },
        SessionKind::Telnet => match cfg.telnet_sessions.iter().find(|s| s.key == id) {
            Some(s) => ("Telnet", telnet_display_name(s), telnet_detail(s)),
            None => ("Telnet", id.to_string(), String::new()),
        },
        SessionKind::Tcp => match cfg.tcp_sessions.iter().find(|s| s.key == id) {
            Some(s) => ("TCP", tcp_display_name(s), tcp_detail(s)),
            None => ("TCP", id.to_string(), String::new()),
        },
    };
    // C# 用 `string.Equals(name, detail, StringComparison.Ordinal)`。
    let detail = if name == detail { String::new() } else { detail };
    // C# 只对 SSH/Telnet 的 `dropsPassword` 分支取密码缓存。
    let drops_password = matches!(kind, SessionKind::Ssh | SessionKind::Telnet);
    let note = if drops_password && pw_cache.contains(id) {
        PASSWORD_NOTE.to_string()
    } else {
        String::new()
    };
    RemoveConfirm {
        kind,
        id: id.to_string(),
        title: DIALOG_TITLE.to_string(),
        question: format!("Remove this {kind_label} session?"),
        name,
        detail,
        note,
    }
}

/// 确认框总高度。
///
/// 组成：上边框 1 + 标题栏 34（`35` 行减去下沿分隔线）+ 分隔线 1 + 上边距 14 +
/// 问句行 + 6 + 名称行 +（端点 6 + 行）+（备注 6 + 行）+ 按钮上边距 16 +
/// 按钮 28 + 下边距 14 + 下边框 1，合计 171；C# 的 `SizeToContent` 因半像素行高
/// 向上取整到 172，Rust 额外补 1px，使无备注/带备注分别为 172/194。
pub fn dialog_height(
    question_lines: usize,
    has_name: bool,
    has_detail: bool,
    note_lines: usize,
) -> f32 {
    let question = QUESTION_LINE * question_lines.max(1) as f32;
    let mut content = MARGIN_TOP + question;
    if has_name {
        content += SPACING + LINE;
    }
    if has_detail {
        content += SPACING + LINE;
    }
    if note_lines > 0 {
        content += SPACING + LINE * note_lines as f32;
    }
    content += BUTTON_TOP_GAP + BUTTON_H + MARGIN_BOTTOM;
    // C# 的 `SizeToContent` 高度含半像素行高后向上取整到 172，这里补 1px 对齐。
    1.0 + (TITLE_BAR - 1.0) + 1.0 + content + 1.0 + 1.0
}

/// 单行裁剪（C# `TextTrimming="CharacterEllipsis"`）。
fn single_line(
    ctx: &egui::Context,
    text: &str,
    size: f32,
    color: egui::Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat {
            font_id: egui::FontId::proportional(size),
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: TEXT_W,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ctx.fonts_mut(|f| f.layout_job(job))
}

/// 绘制确认框并执行结果。返回 `true` 表示本帧关掉了对话框。
pub fn draw(app: &mut crate::app::ComtoolApp, ctx: &egui::Context) -> bool {
    let Some(rc) = app.remove_confirm.as_ref() else {
        return false;
    };
    // 先取快照，避免绘制期间同时借用 `app`。
    let title = rc.title.clone();
    let question = rc.question.clone();
    let name = rc.name.clone();
    let detail = rc.detail.clone();
    let note = rc.note.clone();
    let theme = &app.theme;
    let text_color = theme.window_text;
    let name_color = theme.session_name;
    let detail_color = theme.session_detail;
    let border = theme.border;
    let titlebar_fg = theme.titlebar_fg;
    let titlebar_hover = theme.titlebar_hover;
    let neutral = (theme.dialog_btn_bg, theme.dialog_btn_hover);
    let danger = (theme.danger_btn, theme.danger_btn_hover);

    let question_galley = ctx.fonts_mut(|f| {
        f.layout(
            question.clone(),
            egui::FontId::proportional(13.0),
            text_color,
            TEXT_W,
        )
    });
    let question_lines = question_galley.rows.len();
    let note_lines = if note.is_empty() {
        0
    } else {
        ctx.fonts_mut(|f| {
            f.layout(
                note.clone(),
                egui::FontId::proportional(12.0),
                detail_color,
                TEXT_W,
            )
        })
        .rows
        .len()
    };
    let height = dialog_height(
        question_lines,
        !name.is_empty(),
        !detail.is_empty(),
        note_lines,
    );
    let rect =
        egui::Rect::from_center_size(ctx.content_rect().center(), egui::vec2(WIDTH, height));

    let mut cancel = ctx.input_mut(|i| {
        i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
            | i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
    });
    let mut confirm = false;

    crate::macro_ui::block_background(ctx, "remove_confirm_backdrop");
    egui::Area::new(egui::Id::unique("remove_confirm"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            ui.allocate_rect(rect, egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, 0.0, theme.window_bg);
            painter.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(1.0, border),
                egui::StrokeKind::Inside,
            );
            // 标题栏下沿分隔线（C# `DialogTitleBar` BorderThickness 0,0,0,1）。
            painter.rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(rect.left() + 1.0, rect.top() + TITLE_BAR),
                    egui::vec2(rect.width() - 2.0, 1.0),
                ),
                0.0,
                theme.titlebar_border,
            );
            let title_cy = rect.top() + 18.0;
            painter.text(
                egui::pos2(rect.left() + 13.0, title_cy),
                egui::Align2::LEFT_CENTER,
                &title,
                egui::FontId::proportional(12.0),
                titlebar_fg,
            );
            // 关闭按钮：35×34，MDI `f05ad`，悬停 `#e5e5e5`。
            let close_rect = egui::Rect::from_min_size(
                egui::pos2(rect.right() - 36.0, rect.top() + 1.0),
                egui::vec2(35.0, TITLE_BAR - 1.0),
            );
            let close = ui.interact(
                close_rect,
                ui.scope_id().with("confirm_close"),
                egui::Sense::click(),
            );
            if close.hovered() {
                painter.rect_filled(close_rect, 0.0, titlebar_hover);
            }
            painter.text(
                close_rect.center(),
                egui::Align2::CENTER_CENTER,
                "\u{f05ad}",
                egui::FontId::new(13.0, egui::FontFamily::Name(crate::fonts::MDI_FAMILY.into())),
                titlebar_fg,
            );
            if close.clicked() {
                cancel = true;
            }

            let mut y = rect.top() + TITLE_BAR + 1.0 + MARGIN_TOP;
            // 问句：13px 自动换行，单行在 18px 行盒内垂直居中。
            // egui 的 13px 行盒基线比 C# 低 1px，单行时上移 1px。
            let q_offset = if question_lines == 1 {
                (QUESTION_LINE - question_galley.size().y) * 0.5 - 1.0
            } else {
                0.0
            };
            painter.galley(
                egui::pos2(rect.left() + 1.0 + MARGIN_X, y + q_offset),
                question_galley,
                text_color,
            );
            y += QUESTION_LINE * question_lines as f32;
            if !name.is_empty() {
                y += SPACING;
                let g = single_line(ctx, &name, 12.0, name_color);
                painter.galley(
                    egui::pos2(
                        rect.left() + 1.0 + MARGIN_X,
                        y + (LINE - g.size().y) * 0.5,
                    ),
                    g,
                    name_color,
                );
                y += LINE;
            }
            if !detail.is_empty() {
                y += SPACING;
                let g = single_line(ctx, &detail, 12.0, detail_color);
                painter.galley(
                    egui::pos2(
                        rect.left() + 1.0 + MARGIN_X,
                        y + (LINE - g.size().y) * 0.5,
                    ),
                    g,
                    detail_color,
                );
                y += LINE;
            }
            if note_lines > 0 {
                y += SPACING;
                let g = ctx.fonts_mut(|f| {
                    f.layout(
                        note.clone(),
                        egui::FontId::proportional(12.0),
                        detail_color,
                        TEXT_W,
                    )
                });
                painter.galley(
                    egui::pos2(
                        rect.left() + 1.0 + MARGIN_X,
                        y + (LINE - g.size().y.min(LINE)) * 0.5,
                    ),
                    g,
                    detail_color,
                );
                y += LINE * note_lines as f32;
            }

            // 按钮行：右对齐，Remove 为危险色。
            let button_y = y + BUTTON_TOP_GAP;
            let remove_rect = egui::Rect::from_min_size(
                egui::pos2(
                    rect.right() - 1.0 - MARGIN_X - BUTTON_W,
                    button_y,
                ),
                egui::vec2(BUTTON_W, BUTTON_H),
            );
            let cancel_rect = egui::Rect::from_min_size(
                egui::pos2(remove_rect.left() - BUTTON_GAP - BUTTON_W, button_y),
                egui::vec2(BUTTON_W, BUTTON_H),
            );
            for (r, label, fill, fg, is_confirm) in [
                (cancel_rect, "Cancel", neutral, text_color, false),
                (remove_rect, "Remove", danger, egui::Color32::WHITE, true),
            ] {
                let resp = ui.interact(
                    r,
                    ui.scope_id().with(("confirm_button", label)),
                    egui::Sense::click(),
                );
                let bg = if resp.hovered() { fill.1 } else { fill.0 };
                painter.rect_filled(r, 3.0, bg);
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(12.0),
                    fg,
                );
                if resp.clicked() {
                    if is_confirm {
                        confirm = true;
                    } else {
                        cancel = true;
                    }
                }
            }
        });

    if confirm {
        app.confirm_remove();
        true
    } else if cancel {
        app.remove_confirm = None;
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comtool_core::{SshSession, TcpSession, TelnetSession};

    fn cfg() -> AppConfig {
        AppConfig::default()
    }

    fn ssh(key: &str, host: &str, user: &str) -> SshSession {
        SshSession {
            key: key.into(),
            host: host.into(),
            port: 22,
            user: user.into(),
            alias: String::new(),
            ssh_key: String::new(),
            passwd_enc: String::new(),
            monitor: false,
            updated: 0,
            extra: Default::default(),
        }
    }

    fn telnet(key: &str, host: &str, user: &str) -> TelnetSession {
        TelnetSession {
            transport: "telnet".into(),
            key: key.into(),
            host: host.into(),
            port: 23,
            user: user.into(),
            alias: String::new(),
            passwd_enc: String::new(),
            updated: 0,
            extra: Default::default(),
        }
    }

    fn tcp(key: &str, target: &str, mode: &str) -> TcpSession {
        TcpSession {
            protocol: "tcp".into(),
            key: key.into(),
            mode: mode.into(),
            target: target.into(),
            port: 2409,
            auto_reconnect: false,
            auto_reconnect_interval: 1.0,
            updated: 0,
            extra: Default::default(),
        }
    }

    #[test]
    fn ssh_prompt_splits_name_and_detail() {
        let mut c = cfg();
        c.ssh_sessions.push(ssh("u@h:22", "h", "u"));
        let p = remove_prompt(&c, &HashSet::new(), SessionKind::Ssh, "u@h:22");
        assert_eq!(p.title, "Remove session");
        assert_eq!(p.question, "Remove this SSH session?");
        assert_eq!(p.name, "h");
        assert_eq!(p.detail, "u@h:22");
        assert_eq!(p.note, "");
    }

    #[test]
    fn prompt_falls_back_to_id_and_notes_password() {
        // 配置里查不到该会话时 C# 用 sessionId 当名称、detail 为空。
        let c = cfg();
        let mut cache = HashSet::new();
        cache.insert("ghost:22".to_string());
        let p = remove_prompt(&c, &cache, SessionKind::Ssh, "ghost:22");
        assert_eq!(p.name, "ghost:22");
        assert!(p.detail.is_empty());
        assert_eq!(p.note, PASSWORD_NOTE);
    }

    #[test]
    fn serial_and_tcp_prompts_have_no_password_note() {
        let mut c = cfg();
        c.tcp_sessions.push(tcp("tcp:client:1.2.3.4:2409", "1.2.3.4:2409", "client"));
        let mut cache = HashSet::new();
        cache.insert("COM9".to_string());
        cache.insert("tcp:client:1.2.3.4:2409".to_string());
        let serial = remove_prompt(&c, &cache, SessionKind::Serial, "COM9");
        assert_eq!(serial.name, "COM9");
        assert!(serial.detail.is_empty());
        assert_eq!(serial.note, "");
        let tcp = remove_prompt(&c, &cache, SessionKind::Tcp, "tcp:client:1.2.3.4:2409");
        assert_eq!(tcp.question, "Remove this TCP session?");
        assert_eq!(tcp.detail, "TCP client");
        assert_eq!(tcp.note, "");
    }

    #[test]
    fn telnet_prompt_matches_csharp_fields() {
        let mut c = cfg();
        c.telnet_sessions.push(telnet("u@h:23", "h", "u"));
        let p = remove_prompt(&c, &HashSet::new(), SessionKind::Telnet, "u@h:23");
        assert_eq!(p.question, "Remove this Telnet session?");
        assert_eq!(p.name, "h");
        assert_eq!(p.detail, "u@h:23");
    }

    #[test]
    fn dialog_height_matches_reference_crop() {
        // C# 参照 436×172：单行问句 + 名称 + 端点，无备注。
        assert_eq!(dialog_height(1, true, true, 0), 172.0);
        // 有备注时多出 6 + 16。
        assert_eq!(dialog_height(1, true, true, 1), 194.0);
        // 无名称/端点（串口）只有问句与按钮。
        assert_eq!(dialog_height(1, false, false, 0), 128.0);
    }
}
