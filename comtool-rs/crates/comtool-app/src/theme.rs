//! 明暗主题：C# `ThemeLight.axaml` / `ThemeDark.axaml` 关键色的 egui 映射。

use egui::Color32;

/// 主题皮肤；配置文件只认 `"dark"`（大小写不敏感），其余回落浅色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skin {
    Light,
    Dark,
}

pub fn normalize_skin(raw: &str) -> Skin {
    if raw.trim().eq_ignore_ascii_case("dark") {
        Skin::Dark
    } else {
        Skin::Light
    }
}

/// 界面关键色。终端 16 色 ANSI 调色板不在其中（与 C# 一致）。
pub struct Theme {
    pub window_bg: Color32,
    pub window_text: Color32,
    pub border: Color32,
    pub titlebar_bg: Color32,
    pub titlebar_fg: Color32,
    /// C# `TitleBarBorderBrush`：标题栏下沿 1px 分隔线。
    pub titlebar_border: Color32,
    /// C# `TitleBarHoverBrush`：标题栏按钮/pin 悬停底色。
    pub titlebar_hover: Color32,
    /// C# `MinimizeHoverBrush` / `MaximizeHoverBrush` / `CloseHoverBrush`。
    pub minimize_hover: Color32,
    pub maximize_hover: Color32,
    pub close_hover: Color32,
    pub rail_bg: Color32,
    pub rail_active: Color32,
    pub panel_bg: Color32,
    pub section_text: Color32,
    // 侧栏节标题（C# `SidebarSectionBrush`：#607d8b / #9e9e9e）。
    pub sidebar_section: Color32,
    // 侧栏会话行文字（C# `SessionNameBrush` / `SessionDetailBrush`）。
    pub session_name: Color32,
    pub session_detail: Color32,
    pub tab_bar_bg: Color32,
    pub tab_unsel_bg: Color32,
    pub tab_unsel_border: Color32,
    pub tab_sel_bg: Color32,
    pub tab_sel_border: Color32,
    pub tab_sel_fg: Color32,
    // C# `TabStripLineBrush`：标签条下沿 1px 分隔线。
    pub tab_strip_line: Color32,
    pub status_bg: Color32,
    pub mon_seg_bg: Color32,
    pub mon_seg_border: Color32,
    pub mon_seg_hot: Color32,
    // C# `MainWindow.axaml` 远程监控分段：正文 `WindowTextBrush`、图标
    // `MonIcon*Brush`、CPU 迷你条轨道 `MonCpuBarTrackBrush`。
    pub mon_seg_text: Color32,
    pub mon_icon: Color32,
    pub mon_icon_dark: Color32,
    pub mon_cpu_icon: Color32,
    pub mon_ram_icon: Color32,
    pub mon_net_up_icon: Color32,
    pub mon_net_down_icon: Color32,
    pub mon_icon_disk: Color32,
    pub mon_icon_uptime: Color32,
    pub mon_cpu_track: Color32,
    pub accent: Color32,
    // C# `AccentHoverBrush`（ThemeLight #1a7fd4 / ThemeDark #0772ca）。
    pub accent_hover: Color32,
    // C# ConnectionSettingsWindow OPEN 按钮两主题均硬编码 #0f88eb。
    pub open_btn: Color32,
    pub danger: Color32,
    pub selection: Color32,
    pub search_hit: Color32,
    pub search_current: Color32,
    pub row_sel_bg: Color32,
    pub row_sel_border: Color32,
    pub row_sel_text: Color32,
    // SFTP 列表行底色（C# 默认 ListBoxItem 背景，浅色实测 #f2f2f2）。
    pub sftp_row_bg: Color32,
    // 侧栏卡片底色（C# `SidebarListBackgroundBrush`）。
    pub card_bg: Color32,
    // 列表行悬停底色（C# `TitleBarHoverBrush`）。
    pub hover_bg: Color32,
    // 禁用控件文字色（C# 禁用按钮实测 #b4b4b4；深色取同一相对亮度）。
    pub disabled_text: Color32,
    // 终端滚动条（C# Fluent ScrollBar：浅色轨道 #ededed、滑块 #bdbdbd、
    // 箭头折线 #bcbcbc；深色按同一相对亮度推导）。
    pub scroll_track: Color32,
    pub scroll_thumb: Color32,
    pub scroll_arrow: Color32,
    pub link_text: Color32,
    pub warn_bg: Color32,
    pub warn_border: Color32,
    // 通用按钮基样。C# 用 Avalonia Fluent 默认 Button：填充是
    // `SystemControlBackgroundBaseLowBrush` = #33000000（20% 黑，叠在父背景上），
    // 无边框；hover = 10% 黑，pressed = 40% 黑（主题实测 #cc/#e6/#66 叠白）。
    // 深色按 C# 深色调色板推导，Task 8 深色截图后最终校准。
    pub btn_bg: Color32,
    pub btn_border: Color32,
    pub btn_hover: Color32,
    pub btn_active: Color32,
    // 确认框等标准对话框按钮：C# Fluent 默认按钮实测 `#cccccc`（浅色）、
    // `DialogDanger` 的 `DangerBrush`（浅色 #c42b1c / 深色 #d13438）。
    pub dialog_btn_bg: Color32,
    pub dialog_btn_hover: Color32,
    pub danger_btn: Color32,
    pub danger_btn_hover: Color32,
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Theme {
    pub fn for_skin(skin: Skin) -> Self {
        match skin {
            Skin::Light => Self {
                window_bg: rgb(0xffffff),
                window_text: rgb(0x1c1c1c),
                border: rgb(0xb4b4b4),
                titlebar_bg: rgb(0xffffff),
                titlebar_fg: rgb(0x000000),
                titlebar_border: rgb(0xb4b4b4),
                titlebar_hover: rgb(0xe5e5e5),
                minimize_hover: rgb(0xe5e5e5),
                maximize_hover: rgb(0xe5e5e5),
                close_hover: rgb(0xe81123),
                rail_bg: rgb(0xe6e6e6),
                // C# `SidebarRailActiveBrush`（ThemeLight.axaml）。
                rail_active: rgb(0xffffff),
                panel_bg: rgb(0xffffff),
                section_text: rgb(0x3c4043),
                sidebar_section: rgb(0x607d8b),
                session_name: rgb(0x263238),
                session_detail: rgb(0x607d8b),
                tab_bar_bg: rgb(0xffffff),
                // C# `TabUnselectedBackgroundBrush` / `TabUnselectedBorderBrush`。
                tab_unsel_bg: rgb(0xffffff),
                tab_unsel_border: rgb(0xb4b4b4),
                // C# `TabSelectedBrush` 为 #4d4d4d→#1f1f1f 竖向渐变；
                // egui `Button` 只支持纯色填充，取渐变中点 #363636 近似。
                tab_sel_bg: rgb(0x363636),
                tab_sel_border: rgb(0x1f1f1f),
                // C# `Border.TabItemBorder.selected TextBlock.TabTitle` 为 White。
                tab_sel_fg: rgb(0xffffff),
                // C# `TabStripLineBrush`（ThemeLight.axaml）。
                tab_strip_line: rgb(0x8b99a8),
                status_bg: rgb(0xf0f0f0),
                mon_seg_bg: rgb(0xffffff),
                mon_seg_border: rgb(0xb4b4b4),
                mon_seg_hot: rgb(0xff6400),
                // C# ThemeLight.axaml 远程监控分段配色。
                mon_seg_text: rgb(0x1c1c1c),
                mon_icon: rgb(0x5f6368),
                mon_icon_dark: rgb(0x000000),
                mon_cpu_icon: rgb(0x4aaf4f),
                mon_ram_icon: rgb(0x4aaf4f),
                mon_net_up_icon: rgb(0xab6000),
                mon_net_down_icon: rgb(0xff6400),
                mon_icon_disk: rgb(0x009588),
                mon_icon_uptime: rgb(0x009588),
                mon_cpu_track: rgb(0x1f1f1f),
                // C# ThemeLight.axaml `AccentBrush` / `AccentHoverBrush`。
                accent: rgb(0x1e95f4),
                accent_hover: rgb(0x1a7fd4),
                // C# ConnectionSettingsWindow OPEN 按钮硬编码 #0f88eb。
                open_btn: rgb(0x0f88eb),
                danger: rgb(0xd13438),
                selection: Color32::from_rgba_unmultiplied(70, 120, 255, 90),
                search_hit: rgb(0xfff3b0),
                search_current: rgb(0xffb74d),
                row_sel_bg: rgb(0xdbeafe),
                row_sel_border: rgb(0x60a5fa),
                row_sel_text: rgb(0x1d4ed8),
                sftp_row_bg: rgb(0xf2f2f2),
                card_bg: rgb(0xffffff),
                hover_bg: rgb(0xe5e5e5),
                disabled_text: rgb(0xb4b4b4),
                scroll_track: rgb(0xededed),
                scroll_thumb: rgb(0xbdbdbd),
                scroll_arrow: rgb(0xbcbcbc),
                link_text: rgb(0x2b579a),
                warn_bg: rgb(0xfff4ce),
                warn_border: rgb(0xd8b45a),
                // C# 浅色默认按钮：Avalonia Fluent 半透明黑填充，边框只留 10% 黑发丝线
                // （C# 实际无边框，边缘像素是圆角抗锯齿，取 10% 黑近似同值）。
                btn_bg: egui::Color32::from_black_alpha(0x33),
                btn_border: egui::Color32::from_black_alpha(0x1a),
                btn_hover: egui::Color32::from_black_alpha(0x1a),
                btn_active: egui::Color32::from_black_alpha(0x66),
                // 436×172 确认框截图实测填充 #cccccc（悬停色未取到 C# 样本，按
                // Fluent 悬停压暗 10% 推导）；危险色取 `ThemeLight.axaml` 的
                // `DangerBrush` / `DangerHoverBrush`。
                dialog_btn_bg: rgb(0xcccccc),
                dialog_btn_hover: rgb(0xb8b8b8),
                danger_btn: rgb(0xc42b1c),
                danger_btn_hover: rgb(0xa3221a),
            },
            Skin::Dark => Self {
                window_bg: rgb(0x212121),
                window_text: rgb(0xbcbcbd),
                border: rgb(0x3a3a3a),
                titlebar_bg: rgb(0x212121),
                titlebar_fg: rgb(0xffffff),
                titlebar_border: rgb(0x3a3a3a),
                titlebar_hover: rgb(0x273b4e),
                minimize_hover: rgb(0x2ba13e),
                maximize_hover: rgb(0xcf9001),
                close_hover: rgb(0xdf2f25),
                rail_bg: rgb(0x262626),
                // C# `SidebarRailActiveBrush`（ThemeDark.axaml）。
                rail_active: rgb(0x3a3a3a),
                panel_bg: rgb(0x212121),
                section_text: rgb(0xd0d0d0),
                sidebar_section: rgb(0x9e9e9e),
                session_name: rgb(0xe0e0e0),
                session_detail: rgb(0x9e9e9e),
                tab_bar_bg: rgb(0x2b2b2b),
                tab_unsel_bg: rgb(0x2b2b2b),
                tab_unsel_border: rgb(0x404040),
                tab_sel_bg: rgb(0x0f88eb),
                tab_sel_border: rgb(0x0f88eb),
                tab_sel_fg: rgb(0xffffff),
                // C# `TabStripLineBrush`（ThemeDark.axaml）。
                tab_strip_line: rgb(0x3a3a3a),
                status_bg: rgb(0x212121),
                mon_seg_bg: rgb(0x2b2b2b),
                mon_seg_border: rgb(0x3a3a3a),
                mon_seg_hot: rgb(0xff8a3d),
                // C# ThemeDark.axaml 远程监控分段配色。
                mon_seg_text: rgb(0xbcbcbd),
                mon_icon: rgb(0x9e9e9e),
                mon_icon_dark: rgb(0xd8d8d8),
                mon_cpu_icon: rgb(0x2e9e4f),
                mon_ram_icon: rgb(0x2e9e4f),
                mon_net_up_icon: rgb(0x2e9e4f),
                mon_net_down_icon: rgb(0x2f7ed8),
                mon_icon_disk: rgb(0x9aa5b1),
                mon_icon_uptime: rgb(0x6fc39a),
                mon_cpu_track: rgb(0x111111),
                // C# ThemeDark.axaml `AccentBrush` / `AccentHoverBrush`。
                accent: rgb(0x0f88eb),
                accent_hover: rgb(0x0772ca),
                open_btn: rgb(0x0f88eb),
                danger: rgb(0xff6b6b),
                selection: Color32::from_rgba_unmultiplied(70, 120, 255, 120),
                search_hit: rgb(0x5c4b00),
                search_current: rgb(0xb35c00),
                row_sel_bg: rgb(0x1f3a5f),
                row_sel_border: rgb(0x2f6fb0),
                row_sel_text: rgb(0x8ab4f8),
                sftp_row_bg: rgb(0x2b2b2b),
                card_bg: rgb(0x2b2b2b),
                hover_bg: rgb(0x273b4e),
                disabled_text: rgb(0x6f6f6f),
                // 深色滚动条按 Fluent 深色调色板推导（浅色 #ededed/#bdbdbd/#bcbcbc
                // 换成同相对亮度的深色档位）。
                scroll_track: rgb(0x2b2b2b),
                scroll_thumb: rgb(0x5a5a5a),
                scroll_arrow: rgb(0x9a9a9a),
                link_text: rgb(0x8ab4f8),
                warn_bg: rgb(0x4a3a12),
                warn_border: rgb(0x8a6d2f),
                // C# 深色调色板推导（面板比底色浅一档、边框 #404040、hover #3a3a3a）
                btn_bg: rgb(0x2d2d2d),
                btn_border: rgb(0x404040),
                btn_hover: rgb(0x3a3a3a),
                btn_active: rgb(0x4a4a4a),
                // 深色确认框按钮未取得 C# 截图：中性按钮按深色 Fluent 推导，
                // 危险色取 `ThemeDark.axaml` 的 `DangerBrush` / `DangerHoverBrush`。
                dialog_btn_bg: rgb(0x333333),
                dialog_btn_hover: rgb(0x3f3f3f),
                danger_btn: rgb(0xd13438),
                danger_btn_hover: rgb(0xe05257),
            },
        }
    }

    pub fn visuals(&self) -> egui::Visuals {
        let dark = self.window_bg.r() < 128;
        let mut v = if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        v.panel_fill = self.window_bg;
        v.window_fill = self.window_bg;
        v.extreme_bg_color = if dark {
            rgb(0x1b1b1b)
        } else {
            rgb(0xffffff)
        };
        v.faint_bg_color = if dark {
            rgb(0x2d2d2d)
        } else {
            rgb(0xf7f7f7)
        };
        v.override_text_color = Some(self.window_text);
        v.window_stroke = egui::Stroke::new(1.0, self.border);
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, self.border);
        v.widgets.noninteractive.bg_fill = self.panel_bg;
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, self.border);
        v.selection.bg_fill = self.selection;
        // C# TextBox 聚焦边框：2px #0078d7（`AppStyles.axaml` TextBox focus）。
        // egui 的 TextEdit 聚焦描边直接取 `selection.stroke`，宽度一并生效。
        v.selection.stroke = egui::Stroke::new(2.0, rgb(0x0078d7));
        // 通用按钮基样（C#：Avalonia Fluent 默认 Button，填充/悬停/按下分别为
        // 20%/10%/40% 黑；0.37 默认按钮取 widgets.<state>.weak_bg_fill +
        // corner_radius + bg_stroke）。
        let cr3 = egui::CornerRadius::same(3);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.corner_radius = cr3;
            w.bg_stroke = egui::Stroke::new(1.0, self.btn_border);
            w.fg_stroke = egui::Stroke::new(1.0, self.window_text);
        }
        v.widgets.inactive.weak_bg_fill = self.btn_bg;
        v.widgets.hovered.weak_bg_fill = self.btn_hover;
        v.widgets.active.weak_bg_fill = self.btn_active;
        v
    }
}

pub fn apply(ctx: &egui::Context, theme: &Theme) {
    ctx.set_visuals(theme.visuals());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skin_normalization_matches_csharp() {
        assert!(matches!(normalize_skin("dark"), Skin::Dark));
        assert!(matches!(normalize_skin("DARK"), Skin::Dark));
        assert!(matches!(normalize_skin(" dark "), Skin::Dark));
        assert!(matches!(normalize_skin("light"), Skin::Light));
        assert!(matches!(normalize_skin(""), Skin::Light));
        assert!(matches!(normalize_skin("whatever"), Skin::Light));
    }

    #[test]
    fn key_colors_match_theme_resources() {
        let light = Theme::for_skin(Skin::Light);
        assert_eq!(light.window_bg, egui::Color32::from_rgb(0xff, 0xff, 0xff));
        assert_eq!(light.window_text, egui::Color32::from_rgb(0x1c, 0x1c, 0x1c));
        assert_eq!(light.border, egui::Color32::from_rgb(0xb4, 0xb4, 0xb4));
        // C# ThemeLight.axaml 标题栏资源
        assert_eq!(
            light.titlebar_border,
            egui::Color32::from_rgb(0xb4, 0xb4, 0xb4)
        );
        assert_eq!(light.titlebar_hover, egui::Color32::from_rgb(0xe5, 0xe5, 0xe5));
        assert_eq!(
            light.minimize_hover,
            egui::Color32::from_rgb(0xe5, 0xe5, 0xe5)
        );
        assert_eq!(
            light.maximize_hover,
            egui::Color32::from_rgb(0xe5, 0xe5, 0xe5)
        );
        assert_eq!(light.close_hover, egui::Color32::from_rgb(0xe8, 0x11, 0x23));
        assert_eq!(light.status_bg, egui::Color32::from_rgb(0xf0, 0xf0, 0xf0));
        // C# ThemeLight.axaml `MonSeg*` / `MonIcon*` / `MonCpuBarTrack*`。
        assert_eq!(
            light.mon_seg_border,
            egui::Color32::from_rgb(0xb4, 0xb4, 0xb4)
        );
        assert_eq!(light.mon_seg_hot, egui::Color32::from_rgb(0xff, 0x64, 0x00));
        assert_eq!(
            light.mon_seg_text,
            egui::Color32::from_rgb(0x1c, 0x1c, 0x1c)
        );
        assert_eq!(
            light.mon_icon_dark,
            egui::Color32::from_rgb(0x00, 0x00, 0x00)
        );
        assert_eq!(
            light.mon_cpu_icon,
            egui::Color32::from_rgb(0x4a, 0xaf, 0x4f)
        );
        assert_eq!(
            light.mon_net_up_icon,
            egui::Color32::from_rgb(0xab, 0x60, 0x00)
        );
        assert_eq!(
            light.mon_cpu_track,
            egui::Color32::from_rgb(0x1f, 0x1f, 0x1f)
        );
        assert_eq!(light.rail_bg, egui::Color32::from_rgb(0xe6, 0xe6, 0xe6));

        assert_eq!(light.tab_bar_bg, egui::Color32::from_rgb(0xff, 0xff, 0xff));
        assert_eq!(
            light.tab_unsel_bg,
            egui::Color32::from_rgb(0xff, 0xff, 0xff)
        );
        assert_eq!(
            light.tab_unsel_border,
            egui::Color32::from_rgb(0xb4, 0xb4, 0xb4)
        );
        assert_eq!(light.tab_sel_bg, egui::Color32::from_rgb(0x36, 0x36, 0x36));
        assert_eq!(
            light.tab_sel_border,
            egui::Color32::from_rgb(0x1f, 0x1f, 0x1f)
        );
        assert_eq!(light.tab_sel_fg, egui::Color32::from_rgb(0xff, 0xff, 0xff));
        // C# 浅色默认按钮（Fluent #33000000 / 悬停 10% 黑 / 按下 40% 黑）
        assert_eq!(light.tab_strip_line, egui::Color32::from_rgb(0x8b, 0x99, 0xa8));
        assert_eq!(light.btn_bg, egui::Color32::from_black_alpha(0x33));
        assert_eq!(light.btn_border, egui::Color32::from_black_alpha(0x1a));
        assert_eq!(light.btn_hover, egui::Color32::from_black_alpha(0x1a));
        assert_eq!(light.btn_active, egui::Color32::from_black_alpha(0x66));
        // C# ThemeLight.axaml `SidebarListBackgroundBrush` / `TitleBarHoverBrush`
        assert_eq!(light.card_bg, egui::Color32::from_rgb(0xff, 0xff, 0xff));
        assert_eq!(light.hover_bg, egui::Color32::from_rgb(0xe5, 0xe5, 0xe5));
        // C# ThemeLight.axaml `SidebarSectionBrush` / `SessionNameBrush` / `SessionDetailBrush`
        assert_eq!(
            light.sidebar_section,
            egui::Color32::from_rgb(0x60, 0x7d, 0x8b)
        );
        assert_eq!(light.session_name, egui::Color32::from_rgb(0x26, 0x32, 0x38));
        assert_eq!(
            light.session_detail,
            egui::Color32::from_rgb(0x60, 0x7d, 0x8b)
        );
        assert_eq!(
            light.disabled_text,
            egui::Color32::from_rgb(0xb4, 0xb4, 0xb4)
        );
        // C# Fluent ScrollBar 实测（浅色深色终端截图）
        assert_eq!(
            light.scroll_track,
            egui::Color32::from_rgb(0xed, 0xed, 0xed)
        );
        assert_eq!(
            light.scroll_thumb,
            egui::Color32::from_rgb(0xbd, 0xbd, 0xbd)
        );
        // C# ThemeLight.axaml / ConnectionSettingsWindow.axaml
        assert_eq!(light.accent, egui::Color32::from_rgb(0x1e, 0x95, 0xf4));
        assert_eq!(light.accent_hover, egui::Color32::from_rgb(0x1a, 0x7f, 0xd4));
        assert_eq!(light.open_btn, egui::Color32::from_rgb(0x0f, 0x88, 0xeb));

        let dark = Theme::for_skin(Skin::Dark);
        assert_eq!(dark.window_bg, egui::Color32::from_rgb(0x21, 0x21, 0x21));
        assert_eq!(dark.window_text, egui::Color32::from_rgb(0xbc, 0xbc, 0xbd));
        assert_eq!(dark.border, egui::Color32::from_rgb(0x3a, 0x3a, 0x3a));
        // C# ThemeDark.axaml 标题栏资源
        assert_eq!(dark.titlebar_border, egui::Color32::from_rgb(0x3a, 0x3a, 0x3a));
        assert_eq!(dark.titlebar_hover, egui::Color32::from_rgb(0x27, 0x3b, 0x4e));
        assert_eq!(dark.minimize_hover, egui::Color32::from_rgb(0x2b, 0xa1, 0x3e));
        assert_eq!(dark.maximize_hover, egui::Color32::from_rgb(0xcf, 0x90, 0x01));
        assert_eq!(dark.close_hover, egui::Color32::from_rgb(0xdf, 0x2f, 0x25));
        assert_eq!(dark.status_bg, egui::Color32::from_rgb(0x21, 0x21, 0x21));
        // C# ThemeDark.axaml `MonSeg*` / `MonIcon*` / `MonCpuBarTrack*`。
        assert_eq!(
            dark.mon_seg_border,
            egui::Color32::from_rgb(0x3a, 0x3a, 0x3a)
        );
        assert_eq!(dark.mon_seg_hot, egui::Color32::from_rgb(0xff, 0x8a, 0x3d));
        assert_eq!(
            dark.mon_seg_text,
            egui::Color32::from_rgb(0xbc, 0xbc, 0xbd)
        );
        assert_eq!(
            dark.mon_icon_disk,
            egui::Color32::from_rgb(0x9a, 0xa5, 0xb1)
        );
        assert_eq!(
            dark.mon_cpu_track,
            egui::Color32::from_rgb(0x11, 0x11, 0x11)
        );
        assert_eq!(dark.rail_bg, egui::Color32::from_rgb(0x26, 0x26, 0x26));
        assert_eq!(dark.tab_bar_bg, egui::Color32::from_rgb(0x2b, 0x2b, 0x2b));
        assert_eq!(dark.tab_unsel_bg, egui::Color32::from_rgb(0x2b, 0x2b, 0x2b));
        assert_eq!(
            dark.tab_unsel_border,
            egui::Color32::from_rgb(0x40, 0x40, 0x40)
        );
        assert_eq!(dark.tab_sel_bg, egui::Color32::from_rgb(0x0f, 0x88, 0xeb));
        assert_eq!(
            dark.tab_sel_border,
            egui::Color32::from_rgb(0x0f, 0x88, 0xeb)
        );
        assert_eq!(dark.tab_sel_fg, egui::Color32::from_rgb(0xff, 0xff, 0xff));
        assert_eq!(dark.tab_strip_line, egui::Color32::from_rgb(0x3a, 0x3a, 0x3a));
        // C# ThemeDark.axaml `SidebarListBackgroundBrush` / `TitleBarHoverBrush`
        assert_eq!(dark.card_bg, egui::Color32::from_rgb(0x2b, 0x2b, 0x2b));
        assert_eq!(dark.hover_bg, egui::Color32::from_rgb(0x27, 0x3b, 0x4e));
        // C# ThemeDark.axaml `SidebarSectionBrush` / `SessionNameBrush` / `SessionDetailBrush`
        assert_eq!(
            dark.sidebar_section,
            egui::Color32::from_rgb(0x9e, 0x9e, 0x9e)
        );
        assert_eq!(dark.session_name, egui::Color32::from_rgb(0xe0, 0xe0, 0xe0));
        assert_eq!(
            dark.session_detail,
            egui::Color32::from_rgb(0x9e, 0x9e, 0x9e)
        );
        assert_eq!(
            dark.disabled_text,
            egui::Color32::from_rgb(0x6f, 0x6f, 0x6f)
        );
        // C# ThemeDark.axaml / ConnectionSettingsWindow.axaml
        assert_eq!(dark.accent, egui::Color32::from_rgb(0x0f, 0x88, 0xeb));
        assert_eq!(dark.accent_hover, egui::Color32::from_rgb(0x07, 0x72, 0xca));
        assert_eq!(dark.open_btn, egui::Color32::from_rgb(0x0f, 0x88, 0xeb));
    }

    #[test]
    fn visuals_follow_theme_text_and_panel() {
        let light = Theme::for_skin(Skin::Light);
        let v = light.visuals();
        assert_eq!(v.panel_fill, light.window_bg);
        assert_eq!(v.window_fill, light.window_bg);
        assert_eq!(v.override_text_color, Some(light.window_text));
        assert_eq!(
            v.selection.stroke,
            egui::Stroke::new(2.0, egui::Color32::from_rgb(0x00, 0x78, 0xd7))
        );

        let dark = Theme::for_skin(Skin::Dark);
        assert!(dark.visuals().dark_mode);
        assert!(!light.visuals().dark_mode);
    }
}
