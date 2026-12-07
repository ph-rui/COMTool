//! C# Fluent 输入控件外观：下拉框、数字框与文本框为白底、1px `#666666` 描边、
//! 2px 圆角；复选框 18×18，未勾选白底灰边，勾选为整块 accent 蓝加白勾。
//!
//! egui 的下拉框、数字框与文本框复用 `Button`/`WidgetVisuals` 的填充与描边，
//! 复选框填充取 `widgets.*.bg_fill` 且勾选线与文字同色，无法只改勾选色。
//! 因此这里用闭包内临时替换 `Visuals` 的方式改下拉框与文本框，并在退出时恢复，
//! 不影响同一窗口内的普通按钮及其余界面；复选框、单选项与带上下调节按钮的
//! 数字框则整体自绘。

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

/// C# Fluent `ComboBox`：白底、1px `#666666`、2px 圆角；文本左内边距 13px，
/// 比行盒垂直中心上移 1.5px，右侧 12×6 折线箭头中心距右缘 16px（均为 C#
/// `ConnectionSettingsWindow` 截图实测）。返回本次选中的选项索引。
pub(crate) fn combo_box(
    ui: &mut egui::Ui,
    id_salt: &str,
    size: egui::Vec2,
    text: &str,
    weak: bool,
    options: &[&str],
    selected: Option<usize>,
) -> Option<usize> {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::ComboBox, ui.is_enabled(), text)
    });
    let visuals = ui.style().interact(&response);
    ui.painter().rect(
        rect,
        2.0,
        egui::Color32::WHITE,
        egui::Stroke::new(1.0, FIELD_BORDER),
        egui::StrokeKind::Inside,
    );
    let color = if weak {
        ui.visuals().weak_text_color()
    } else {
        ui.visuals().text_color()
    };
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    // 选中值与行盒中心对齐偏上 1.5px；C# 的 PlaceholderText 单独走一条
    // 垂直居中的 TextBlock，因此占位文字不加这条偏移。
    let dy = if weak { 0.0 } else { 1.5 };
    // C# 的 ContentPresenter 在箭头前截止（宽 67 的 Parity 会把 "None" 截成
    // "Non"），这里按同一右边界做硬裁剪而不是画进箭头区。
    let clip = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 12.0, rect.top() + 1.0),
        egui::pos2(rect.right() - 30.0, rect.bottom() - 1.0),
    );
    ui.painter().with_clip_rect(clip).galley(
        egui::pos2(
            rect.left() + 13.0,
            rect.center().y - galley.size().y * 0.5 - dy,
        ),
        galley,
        color,
    );
    let c = egui::pos2(rect.right() - 16.5, rect.center().y);
    ui.painter().add(egui::Shape::line(
        vec![
            egui::pos2(c.x - 6.0, c.y - 3.0),
            egui::pos2(c.x, c.y + 3.0),
            egui::pos2(c.x + 6.0, c.y - 3.0),
        ],
        egui::Stroke::new(1.0, visuals.fg_stroke.color),
    ));
    let mut chosen = None;
    egui::Popup::menu(&response)
        .id(ui.scope_id().with(id_salt))
        .show(|ui| {
            for (i, opt) in options.iter().enumerate() {
                if ui.selectable_label(selected == Some(i), *opt).clicked() {
                    chosen = Some(i);
                }
            }
        });
    chosen
}

/// 可编辑下拉框（C# `ComboBox IsEditable="True"`，如 Baudrate）：白底、1px
/// `#666666`、2px 圆角；文本可直接编辑，右侧 12×6 折线点击后弹出候选列表。
///
/// C# 的内联 TextBox 只占行盒顶部 24px，文本墨迹落在行内 8..16px；
/// 因此编辑区取顶部 24px 高、左内边距 12px，而不是整行垂直居中。
pub(crate) fn editable_combo(
    ui: &mut egui::Ui,
    id_salt: &str,
    value: &mut String,
    options: &[&str],
    width: f32,
    height: f32,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    ui.painter().rect(
        rect,
        2.0,
        egui::Color32::WHITE,
        egui::Stroke::new(1.0, FIELD_BORDER),
        egui::StrokeKind::Inside,
    );
    let arrow_w = 24.0;
    let edit_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 12.0, rect.top()),
        egui::pos2(rect.right() - arrow_w, rect.top() + 24.0),
    );
    // egui 的 TextEdit 最小高度取 `spacing.interact_size.y`（本对话框为 32），
    // 会把 24px 的编辑区撑到 32px 并把文字下移 4px；放置期间临时收窄。
    let prev_interact = ui.spacing().interact_size.y;
    ui.spacing_mut().interact_size.y = edit_rect.height();
    ui.place(
        edit_rect,
        egui::TextEdit::singleline(value)
            .frame(egui::Frame::NONE)
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(edit_rect.width()),
    );
    ui.spacing_mut().interact_size.y = prev_interact;
    let arrow_rect = egui::Rect::from_min_max(
        egui::pos2(rect.right() - 28.0, rect.top()),
        rect.max,
    );
    let arrow = ui.interact(
        arrow_rect,
        ui.scope_id().with(id_salt).with("__combo_arrow"),
        egui::Sense::click(),
    );
    ui.painter().add(egui::Shape::line(
        vec![
            egui::pos2(arrow_rect.right() - 22.5, arrow_rect.center().y - 3.0),
            egui::pos2(arrow_rect.right() - 16.5, arrow_rect.center().y + 3.0),
            egui::pos2(arrow_rect.right() - 10.5, arrow_rect.center().y - 3.0),
        ],
        egui::Stroke::new(1.0, ui.style().interact(&arrow).fg_stroke.color),
    ));
    egui::Popup::menu(&arrow)
        .id(ui.scope_id().with(id_salt).with("__combo_popup"))
        .show(|ui| {
            for opt in options {
                if ui.selectable_label(value.as_str() == *opt, *opt).clicked() {
                    *value = (*opt).to_string();
                }
            }
        });
}

/// C# Fluent 复选框：20×20 白底、1px `#666666` 描边、3px 圆角；勾选为整块
/// `#0078d7` 填充加 2px 白勾。行高取 `interact_size.y`（至少 20）。
pub(crate) fn checkbox_row(
    ui: &mut egui::Ui,
    checked: &mut bool,
    text: &str,
) -> egui::Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    // 文字左缘 = 方框右缘 + 9px（C# 截图像素）。
    let width = (20.0 + 9.0 + galley.size().x).min(ui.available_width());
    let row_h = ui.spacing().interact_size.y.max(20.0);
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(width, row_h), egui::Sense::click());
    if resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *checked, text)
    });
    let box_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left(), rect.center().y - 10.0),
        egui::vec2(20.0, 20.0),
    );
    let painter = ui.painter();
    let (fill, stroke) = if *checked {
        (CHECK_BLUE, egui::Stroke::new(1.0, CHECK_BLUE))
    } else {
        (egui::Color32::WHITE, egui::Stroke::new(1.0, FIELD_BORDER))
    };
    painter.rect(box_rect, 3.0, fill, stroke, egui::StrokeKind::Inside);
    if *checked {
        let r = box_rect.shrink(4.0);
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
        egui::pos2(
            box_rect.right() + 9.0,
            rect.center().y - galley.size().y * 0.5 - 1.0,
        ),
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
    if checked {
        // C# Fluent 选中态：整圆 accent 蓝，无描边，中心 8px 白点。
        painter.circle(center, 10.0, CHECK_BLUE, egui::Stroke::NONE);
        painter.circle(center, 4.0, egui::Color32::WHITE, egui::Stroke::NONE);
    } else {
        painter.circle(
            center,
            9.5,
            egui::Color32::WHITE,
            egui::Stroke::new(1.0, FIELD_BORDER),
        );
    }
    painter.galley(
        egui::pos2(rect.left() + 28.0, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    resp
}

// ---------------------------------------------------------------------------
// 数字框：C# `NumericUpDown`
// ---------------------------------------------------------------------------

/// C# 默认 Fluent 数字框右侧单个调节按钮的宽度（`shot-cs-term-font.png` 实测 34）。
const FLUENT_BTN_W: f32 = 34.0;
/// C# 默认 Fluent 数字框高度。
const FLUENT_HEIGHT: f32 = 32.0;
/// C# 服务器窗口 `ClassicNum` 数字框高度与右侧按钮列宽（`ServersManagementWindow.axaml`）。
const CLASSIC_HEIGHT: f32 = 22.0;
const CLASSIC_COL_W: f32 = 18.0;
/// `ClassicNum` 外框与按钮列配色（同上 XAML：`#7a7a7a` / `#e1e1e1` / `#a0a0a0` / `#404040`）。
const CLASSIC_BORDER: egui::Color32 = egui::Color32::from_rgb(0x7a, 0x7a, 0x7a);
const CLASSIC_COL_BG: egui::Color32 = egui::Color32::from_rgb(0xe1, 0xe1, 0xe1);
const CLASSIC_LINE: egui::Color32 = egui::Color32::from_rgb(0xa0, 0xa0, 0xa0);
const CLASSIC_ARROW: egui::Color32 = egui::Color32::from_rgb(0x40, 0x40, 0x40);
/// Fluent 数字框调节箭头色（`shot-cs-term-font.png` 实测核心像素 `#303030`）。
const FLUENT_ARROW: egui::Color32 = egui::Color32::from_rgb(0x30, 0x30, 0x30);
/// egui 将滚轮一行折算为 40 点（`InputOptions::line_scroll_speed` 默认值）；
/// 触控板逐点累计，满一档折算一次。
const WHEEL_NOTCH_POINTS: f32 = 40.0;

/// 触控板滚轮按点数累计到整档；余量保留到下一帧，慢速滑动不丢步。
fn wheel_points_to_steps(acc: f32, delta: f32) -> (f32, i32) {
    let acc = acc + delta;
    if acc >= WHEEL_NOTCH_POINTS {
        (acc - WHEEL_NOTCH_POINTS, 1)
    } else if acc <= -WHEEL_NOTCH_POINTS {
        (acc + WHEEL_NOTCH_POINTS, -1)
    } else {
        (acc, 0)
    }
}

/// 指针位于控件矩形内且未被其它图层遮挡（`rect_contains_pointer` 已含图层判断）。
fn pointer_over_self(ui: &egui::Ui, rect: egui::Rect) -> bool {
    ui.rect_contains_pointer(rect)
}

/// 本帧滚轮增量折算为档数：鼠标滚轮每个事件一档，触控板按点数累积。
fn wheel_steps(ui: &mut egui::Ui, id: egui::Id) -> i32 {
    let mut line_steps = 0i32;
    let mut points = 0.0;
    ui.input(|i| {
        for event in &i.events {
            if let egui::Event::MouseWheel { unit, delta, .. } = event {
                match unit {
                    egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => {
                        line_steps += delta.y.signum() as i32;
                    }
                    egui::MouseWheelUnit::Point => points += delta.y,
                }
            }
        }
    });
    let steps = if line_steps != 0 {
        line_steps
    } else if points != 0.0 {
        let acc_id = id.with("wheel");
        let acc = ui.data(|d| d.get_temp::<f32>(acc_id).unwrap_or(0.0));
        let (acc, steps) = wheel_points_to_steps(acc, points);
        ui.data_mut(|d| d.insert_temp(acc_id, acc));
        steps
    } else {
        0
    };
    if steps != 0 {
        // 数字框已处理该滚轮事件，不再交给父级滚动区域。
        ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
    }
    steps
}

/// 数字框数值类型：文本格式化、解析、按步进增减与范围钳制。
pub(crate) trait Numeric: Copy + PartialOrd {
    fn to_text(self) -> String;
    fn parse_text(text: &str) -> Option<Self>;
    fn stepped(self, step: Self, up: bool) -> Self;
    fn clamped(self, min: Self, max: Self) -> Self;
}

macro_rules! impl_int_numeric {
    ($($t:ty),* $(,)?) => {$(
        impl Numeric for $t {
            fn to_text(self) -> String {
                self.to_string()
            }

            fn parse_text(text: &str) -> Option<Self> {
                text.trim().parse().ok()
            }

            fn stepped(self, step: Self, up: bool) -> Self {
                if up {
                    self.saturating_add(step)
                } else {
                    self.saturating_sub(step)
                }
            }

            fn clamped(self, min: Self, max: Self) -> Self {
                self.max(min).min(max)
            }
        }
    )*};
}

impl_int_numeric!(u16, u32, i32);

impl Numeric for f64 {
    fn to_text(self) -> String {
        // C# 字体对话框整数显示为 `14`、半磅显示为 `14.5`。
        if self.fract().abs() < 1e-9 {
            format!("{self:.0}")
        } else {
            format!("{self:.1}")
        }
    }

    fn parse_text(text: &str) -> Option<Self> {
        text.trim().replace(',', ".").parse().ok()
    }

    fn stepped(self, step: Self, up: bool) -> Self {
        let v = if up { self + step } else { self - step };
        (v * 10.0).round() / 10.0
    }

    fn clamped(self, min: Self, max: Self) -> Self {
        self.max(min).min(max)
    }
}

/// 数字框样式：Fluent（宏步骤、字体设置）或 `ClassicNum`（服务器窗口）。
pub(crate) struct NumField<T> {
    width: f32,
    height: f32,
    min: T,
    max: T,
    step: T,
    classic: bool,
}

impl<T> NumField<T> {
    /// C# 默认 `NumericUpDown`：32 高，右侧两个 34px 并排按钮。
    pub(crate) fn fluent(width: f32, min: T, max: T, step: T) -> Self {
        Self {
            width,
            height: FLUENT_HEIGHT,
            min,
            max,
            step,
            classic: false,
        }
    }

    /// C# `ClassicNum`：22 高，右侧 18px 列内竖排两个按钮。
    pub(crate) fn classic(width: f32, min: T, max: T, step: T) -> Self {
        Self {
            width,
            height: CLASSIC_HEIGHT,
            min,
            max,
            step,
            classic: true,
        }
    }
}

/// C# `NumericUpDown` 同款数字框：左侧数值可直接编辑，右侧为上下调节按钮。
///
/// 值区用单行 `TextEdit`（无框），键盘输入即时生效并钳制到 `[min, max]`；
/// 失去焦点时非法文本回退为当前值。按钮按 `step` 增减，禁用态沿用调用方
/// 的 `ui.add_enabled_ui` 上下文。
pub(crate) fn numeric_field<T: Numeric>(
    ui: &mut egui::Ui,
    value: &mut T,
    cfg: NumField<T>,
) -> egui::Response {
    let (rect, mut response) =
        ui.allocate_exact_size(egui::vec2(cfg.width, cfg.height), egui::Sense::hover());
    let edit_id = response.id.with("input");

    // 几何：Fluent 两个并排按钮；ClassicNum 右侧窄列内上下两半。
    let (value_rect, up_rect, down_rect) = if cfg.classic {
        let col_x = rect.right() - CLASSIC_COL_W;
        (
            egui::Rect::from_min_max(rect.min, egui::pos2(col_x, rect.bottom())),
            egui::Rect::from_min_max(
                egui::pos2(col_x, rect.top()),
                egui::pos2(rect.right(), rect.center().y),
            ),
            egui::Rect::from_min_max(
                egui::pos2(col_x, rect.center().y),
                egui::pos2(rect.right(), rect.bottom()),
            ),
        )
    } else {
        let right = rect.right();
        (
            egui::Rect::from_min_max(rect.min, egui::pos2(right - 2.0 * FLUENT_BTN_W, rect.bottom())),
            egui::Rect::from_min_max(
                egui::pos2(right - 2.0 * FLUENT_BTN_W, rect.top()),
                egui::pos2(right - FLUENT_BTN_W, rect.bottom()),
            ),
            egui::Rect::from_min_max(
                egui::pos2(right - FLUENT_BTN_W, rect.top()),
                rect.max,
            ),
        )
    };

    let up = ui.interact(up_rect, response.id.with("up"), egui::Sense::click());
    let down = ui.interact(down_rect, response.id.with("down"), egui::Sense::click());

    let focused = ui.memory(|m| m.has_focus(edit_id));

    // C# `NumericUpDown`：按钮、键盘 ↑/↓ 与滚轮均可调节。
    // 键盘只在值区获得焦点时生效；先消费按键，避免 `TextEdit` 把光标移到行首/行尾。
    let mut steps = 0i32;
    if up.clicked() {
        steps += 1;
    }
    if down.clicked() {
        steps -= 1;
    }
    if focused {
        let (up_n, down_n) = ui.input_mut(|i| {
            (
                i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
            )
        });
        steps += up_n as i32 - down_n as i32;
    }
    if steps == 0 && pointer_over_self(ui, rect) {
        steps = wheel_steps(ui, edit_id);
    }

    let painter = ui.painter().clone();
    let radius = if cfg.classic {
        egui::CornerRadius::ZERO
    } else {
        // C# Fluent 控件默认 4px 圆角（`shot-cs-term-font.png` 角部实测偏移 3px）。
        egui::CornerRadius::same(4)
    };
    let (border, border_w) = if cfg.classic {
        (CLASSIC_BORDER, 1.0)
    } else if focused {
        (CHECK_BLUE, 2.0)
    } else {
        (FIELD_BORDER, 1.0)
    };
    // 先铺底与按钮列，再画分隔线与箭头，最后描外框，避免列底色盖住外框。
    painter.rect_filled(rect, radius, egui::Color32::WHITE);

    let hover = egui::Color32::from_rgb(0xd8, 0xd8, 0xd8);
    if cfg.classic {
        painter.rect_filled(up_rect.union(down_rect), egui::CornerRadius::ZERO, CLASSIC_COL_BG);
        for (r, resp) in [(up_rect, &up), (down_rect, &down)] {
            if resp.hovered() || resp.is_pointer_button_down_on() {
                painter.rect_filled(r, egui::CornerRadius::ZERO, hover);
            }
        }
        painter.line_segment(
            [
                egui::pos2(up_rect.left(), rect.top()),
                egui::pos2(up_rect.left(), rect.bottom()),
            ],
            egui::Stroke::new(1.0, CLASSIC_LINE),
        );
        painter.line_segment(
            [
                egui::pos2(up_rect.left(), rect.center().y),
                egui::pos2(rect.right(), rect.center().y),
            ],
            egui::Stroke::new(1.0, CLASSIC_LINE),
        );
        for (r, up_arrow) in [(up_rect, true), (down_rect, false)] {
            let c = r.center();
            let (dy, tip) = if up_arrow { (2.0, -2.0) } else { (-2.0, 2.0) };
            painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(c.x - 4.0, c.y + dy),
                    egui::pos2(c.x, c.y + tip),
                    egui::pos2(c.x + 4.0, c.y + dy),
                ],
                CLASSIC_ARROW,
                egui::Stroke::NONE,
            ));
        }
    } else {
        for (r, resp) in [(up_rect, &up), (down_rect, &down)] {
            if resp.hovered() || resp.is_pointer_button_down_on() {
                painter.rect_filled(r, radius, hover);
            }
        }
        for x in [up_rect.left(), down_rect.left()] {
            painter.line_segment(
                [
                    egui::pos2(x, rect.top() + border_w),
                    egui::pos2(x, rect.bottom() - border_w),
                ],
                egui::Stroke::new(1.0, FIELD_BORDER),
            );
        }
        for (r, up_arrow) in [(up_rect, true), (down_rect, false)] {
            let c = r.center();
            let (tip, base) = if up_arrow { (-4.0, 4.0) } else { (4.0, -4.0) };
            painter.add(egui::Shape::line(
                vec![
                    egui::pos2(c.x - 8.0, c.y + base),
                    egui::pos2(c.x, c.y + tip),
                    egui::pos2(c.x + 8.0, c.y + base),
                ],
                egui::Stroke::new(1.5, FLUENT_ARROW),
            ));
        }
    }
    painter.rect_stroke(
        rect,
        radius,
        egui::Stroke::new(border_w, border),
        egui::StrokeKind::Inside,
    );

    // 值区：无框单行编辑，文本左对齐、垂直居中。
    let mut text = if focused {
        ui.data_mut(|d| d.get_temp::<String>(edit_id))
    } else {
        None
    }
    .unwrap_or_else(|| value.to_text());
    let edit_rect = value_rect.shrink(1.0);
    let edit = ui.place(
        edit_rect,
        egui::TextEdit::singleline(&mut text)
            .id(edit_id)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(3, 0)))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(edit_rect.width() - 2.0)
            .min_size(egui::vec2(0.0, edit_rect.height() - 2.0))
            .clip_text(true),
    );
    if edit.changed()
        && let Some(parsed) = T::parse_text(&text)
    {
        let clamped = parsed.clamped(cfg.min, cfg.max);
        if clamped != *value {
            *value = clamped;
            response.mark_changed();
        }
    }

    if steps != 0 {
        let before = *value;
        for _ in 0..steps.unsigned_abs() {
            *value = value
                .stepped(cfg.step, steps > 0)
                .clamped(cfg.min, cfg.max);
        }
        if *value != before {
            response.mark_changed();
        }
        // 丢弃编辑中的旧文本（含无效输入），下一帧显示当前值。
        ui.data_mut(|d| d.remove_temp::<String>(edit_id));
        ui.ctx().request_repaint();
    }
    if edit.has_focus() {
        if steps == 0 {
            ui.data_mut(|d| d.insert_temp(edit_id, text));
        }
    } else {
        ui.data_mut(|d| d.remove_temp::<String>(edit_id));
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::SpinButton, ui.is_enabled(), value.to_text())
    });
    response
}

#[cfg(test)]
mod tests {
    use super::{Numeric, wheel_points_to_steps};

    #[test]
    fn integer_numeric_clamps_and_parses() {
        assert_eq!(u16::parse_text(" 65535 "), Some(65535));
        assert_eq!(u16::parse_text("70000"), None);
        assert_eq!(u32::MAX.stepped(1, true), u32::MAX);
        assert_eq!(0u32.stepped(1, false), 0);
        assert_eq!(70000u32.clamped(1, 65535), 65535);
        assert_eq!((-5i32).clamped(1, 65535), 1);
    }

    #[test]
    fn float_numeric_formats_like_cs() {
        assert_eq!(14.0f64.to_text(), "14");
        assert_eq!(14.5f64.to_text(), "14.5");
        assert_eq!(f64::parse_text("14,5"), Some(14.5));
        assert_eq!(14.5f64.stepped(0.5, true), 15.0);
        assert_eq!(8.0f64.stepped(0.5, false), 7.5);
        assert_eq!(60.0f64.clamped(8.0, 48.0), 48.0);
    }

    #[test]
    fn wheel_points_accumulate_to_whole_notches() {
        assert_eq!(wheel_points_to_steps(0.0, 30.0), (30.0, 0));
        assert_eq!(wheel_points_to_steps(30.0, 20.0), (10.0, 1));
        assert_eq!(wheel_points_to_steps(0.0, -55.0), (-15.0, -1));
        assert_eq!(wheel_points_to_steps(-15.0, 15.0), (0.0, 0));
        assert_eq!(wheel_points_to_steps(0.0, 20.0), (20.0, 0));
        assert_eq!(wheel_points_to_steps(20.0, 20.0), (0.0, 1));
    }
}
