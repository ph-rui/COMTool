//! C# Fluent 输入控件外观：下拉框、数字框与文本框为白底、1px `#666666` 描边、
//! 2px 圆角；复选框 18×18，未勾选白底灰边，勾选为整块 accent 蓝加白勾。
//!
//! egui 的下拉框、数字框与文本框复用 `Button`/`WidgetVisuals` 的填充与描边，
//! 复选框填充取 `widgets.*.bg_fill` 且勾选线与文字同色，无法只改勾选色。
//! 因此这里用闭包内临时替换 `Visuals` 的方式改输入控件，并在退出时恢复，
//! 不影响同一窗口内的普通按钮及其余界面。

/// 输入类控件边框色（C# Fluent 截图像素实测 `#666666`）。
pub(crate) const FIELD_BORDER: egui::Color32 = egui::Color32::from_rgb(0x66, 0x66, 0x66);
/// 复选框勾选色（C# `SystemAccentColor`）。
pub(crate) const CHECK_BLUE: egui::Color32 = egui::Color32::from_rgb(0x00, 0x78, 0xd7);

/// 在闭包内把按钮基样临时改为 C# 输入控件外观，退出后恢复原 `Visuals`。
pub(crate) fn with_field_style<R>(
    ui: &mut egui::Ui,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let saved = ui.visuals().clone();
    {
        let v = ui.visuals_mut();
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
        ] {
            w.weak_bg_fill = egui::Color32::WHITE;
            w.bg_fill = egui::Color32::WHITE;
            w.bg_stroke = egui::Stroke::new(1.0, FIELD_BORDER);
            w.corner_radius = egui::CornerRadius::same(2);
        }
        v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(0xf7, 0xf7, 0xf7);
        v.widgets.active.weak_bg_fill = egui::Color32::from_rgb(0xef, 0xef, 0xef);
    }
    let out = add(ui);
    *ui.visuals_mut() = saved;
    out
}

/// 下拉框右侧的细折线箭头（C# 为 12×6、1px `∨`，egui 默认是实心三角）。
pub(crate) fn combo_chevron(
    ui: &egui::Ui,
    rect: egui::Rect,
    visuals: &egui::style::WidgetVisuals,
    _open: bool,
) {
    let c = rect.center();
    ui.painter().add(egui::Shape::line(
        vec![
            egui::pos2(c.x - 6.0, c.y - 3.0),
            egui::pos2(c.x, c.y + 3.0),
            egui::pos2(c.x + 6.0, c.y - 3.0),
        ],
        egui::Stroke::new(1.0, visuals.fg_stroke.color),
    ));
}

/// C# Fluent 复选框：18×18 白底、1px `#666666` 描边、2px 圆角；
/// 勾选为整块 `#0078d7` 填充加 2px 白勾。行高取 `interact_size.y`（至少 18）。
pub(crate) fn checkbox_row(
    ui: &mut egui::Ui,
    checked: &mut bool,
    text: &str,
) -> egui::Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let width = (18.0 + 8.0 + galley.size().x + 2.0).min(ui.available_width());
    let row_h = ui.spacing().interact_size.y.max(18.0);
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(width, row_h), egui::Sense::click());
    if resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *checked, text)
    });
    let box_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left(), rect.center().y - 9.0),
        egui::vec2(18.0, 18.0),
    );
    let painter = ui.painter();
    let (fill, stroke) = if *checked {
        (CHECK_BLUE, egui::Stroke::new(1.0, CHECK_BLUE))
    } else {
        (egui::Color32::WHITE, egui::Stroke::new(1.0, FIELD_BORDER))
    };
    painter.rect(box_rect, 2.0, fill, stroke, egui::StrokeKind::Inside);
    if *checked {
        let r = box_rect.shrink(3.5);
        painter.add(egui::Shape::line(
            vec![
                egui::pos2(r.left(), r.center().y),
                egui::pos2(r.center().x, r.bottom()),
                egui::pos2(r.right(), r.top()),
            ],
            egui::Stroke::new(2.0, egui::Color32::WHITE),
        ));
    }
    painter.galley(
        egui::pos2(box_rect.right() + 8.0, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    resp
}

/// C# Fluent 单选框：20×20 圆形，未选中白底 1px `#666666` 描边；
/// 选中为整块 `#0078d7` 圆环加白色圆心。行高取 `interact_size.y`（至少 20）。
pub(crate) fn radio_row(ui: &mut egui::Ui, checked: bool, text: &str) -> egui::Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let width = (20.0 + 8.0 + galley.size().x + 2.0).min(ui.available_width());
    let row_h = ui.spacing().interact_size.y.max(20.0);
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(width, row_h), egui::Sense::click());
    if resp.clicked() {
        resp.mark_changed();
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), checked, text)
    });
    let center = egui::pos2(rect.left() + 10.0, rect.center().y);
    let painter = ui.painter();
    painter.circle(
        center,
        9.5,
        if checked {
            CHECK_BLUE
        } else {
            egui::Color32::WHITE
        },
        egui::Stroke::new(1.0, FIELD_BORDER),
    );
    if checked {
        painter.circle(center, 4.0, egui::Color32::WHITE, egui::Stroke::NONE);
    }
    painter.galley(
        egui::pos2(rect.left() + 28.0, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    resp
}
