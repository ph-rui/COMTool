//! UI 字体注册与字号阶梯（spec 2026-12-03 §4.1）。
//!
//! Windows：注册 Microsoft YaHei UI（regular + bold）与 Consolas，
//! 使 UI/终端字形与 C# 同族；所有平台：注册捆绑 FontAwesome 供 rail/标签图标。
//!
//! 注册顺序：以 egui 默认字体表为底（保留 Ubuntu-Light/Hack 兜底），
//! 在其前插入系统字体，保证 UI 中文命中 YaHei UI 而非 system fallback。

/// UI 正文字族（与 C# 一致：Microsoft YaHei UI）。
pub const UI_FAMILY: &str = "Microsoft YaHei UI";
/// UI 粗体字族。epaint 0.37 的 `FontId` 无 weight 维度，加粗必须用独立族名。
pub const UI_BOLD_FAMILY: &str = "Microsoft YaHei UI Bold";
/// 等宽字族（终端主字体）。
pub const MONO_FAMILY: &str = "Consolas";
/// 密码掩码字族：C# 的 `PasswordChar='●'`（U+25CF）经 Avalonia 字体回退落在
/// `Segoe UI Symbol` 上（14px 时墨迹约 10×10、步进约 12），而 `Microsoft YaHei UI`
/// 自带 U+25CF 只有约 6.5×6.5、步进 9。为保证掩码字形与间距一致，密码框有内容时
/// 显式使用该字族。
pub const PASSWORD_MASK_FAMILY: &str = "Segoe UI Symbol";
/// 图标字族（FontAwesome 6 Free Solid，OFL-1.1）。
pub const FA_FAMILY: &str = "FontAwesome";
/// 标题栏窗口按钮字族（Material Design Icons 6，Apache-2.0）。
pub const MDI_FAMILY: &str = "Material Design Icons";
/// 标题栏 pin 字族（Phosphor 1.3，MIT）。
pub const PH_FAMILY: &str = "Phosphor";

const FA_BYTES: &[u8] = include_bytes!("../assets/fonts/fontawesome6-solid.ttf");
const MDI_BYTES: &[u8] = include_bytes!("../assets/fonts/materialdesignicons6.ttf");
const PH_BYTES: &[u8] = include_bytes!("../assets/fonts/phosphor.ttf");

/// 把一个 face 按 `name` 注册进 epaint 字体表：字节表 + 显式 Name 族。
fn insert_font(
    defs: &mut egui::epaint::text::FontDefinitions,
    name: &str,
    data: &'static [u8],
    index: u32,
) {
    // data 是 'static 泄漏字节；同 epaint from_static：包一层引用再转 Blob
    let blob: egui::epaint::text::FontData =
        egui::epaint::text::FontData::from_blob(std::sync::Arc::new(data), index);
    defs.font_data.insert(name.to_owned(), std::sync::Arc::new(blob));
    defs.families
        .entry(egui::FontFamily::Name(std::sync::Arc::from(name.to_string())))
        .or_default()
        .push(name.to_owned());
}

/// 在 egui 上下文注册 UI 字体并设置字号阶梯（C# 基准 12px，spec §3.1/§4.1-2）。
pub fn install_ui_fonts(ctx: &egui::Context, fonts: &comtool_term::FontSet) {
    let mut defs = egui::epaint::text::FontDefinitions::default();

    // 1) FontAwesome（所有平台；图标字族，独立 family，不进 Proportional）
    insert_font(&mut defs, FA_FAMILY, FA_BYTES, 0);
    // 标题栏按钮与 pin：与 C# `IconMaterialDesign` / `IconPhosphor` 同一字体文件，
    // 字形码位才能逐像素一致。
    insert_font(&mut defs, MDI_FAMILY, MDI_BYTES, 0);
    insert_font(&mut defs, PH_FAMILY, PH_BYTES, 0);

    // 2) Windows：YaHei UI regular/bold、Consolas
    #[cfg(windows)]
    {
        if let Some((_, data, index)) =
            comtool_term::fontmap::pick_system_face(UI_FAMILY, false)
        {
            insert_font(&mut defs, UI_FAMILY, data, index);
            defs.families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, UI_FAMILY.to_owned());
        }
        if let Some((_, data, index)) =
            comtool_term::fontmap::pick_system_face(UI_FAMILY, true)
        {
            insert_font(&mut defs, UI_BOLD_FAMILY, data, index);
        }
        if let Some((_, data, index)) =
            comtool_term::fontmap::pick_system_face(MONO_FAMILY, false)
        {
            insert_font(&mut defs, MONO_FAMILY, data, index);
            defs.families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, MONO_FAMILY.to_owned());
        }
        if let Some((_, data, index)) =
            comtool_term::fontmap::pick_system_face(PASSWORD_MASK_FAMILY, false)
        {
            insert_font(&mut defs, PASSWORD_MASK_FAMILY, data, index);
        }
    }

    // 3) 终端 FontSet 的 face（Consolas + CJK 回退族名）注册同族名，
    //    让 term_view 的 FontFamily::Name 确定性命中，不依赖 system provider 顺序。
    for f in fonts.egui_faces() {
        if defs.font_data.contains_key(&f.name) {
            continue;
        }
        insert_font(&mut defs, &f.name, f.data, f.index);
    }

    ctx.set_fonts(defs);

    // 4) UI 字号阶梯（C# 基准 12px，spec §3.1/§4.1-2）。
    //    0.37 的 Style 按明暗两套保存，app 只 set_visuals 不 set_theme，
    //    用 all_styles_mut 同时写入两套，保证任意主题下字号一致。
    ctx.all_styles_mut(|s| {
        use egui::{FontId, FontFamily, TextStyle};
        let prop = FontFamily::Proportional;
        s.text_styles.insert(TextStyle::Body, FontId::new(12.0, prop.clone()));
        s.text_styles.insert(TextStyle::Button, FontId::new(12.0, prop.clone()));
        s.text_styles.insert(TextStyle::Small, FontId::new(11.0, prop.clone()));
        s.text_styles.insert(TextStyle::Heading, FontId::new(14.0, prop.clone()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_registers_fontawesome_and_styles() {
        let ctx = egui::Context::default();
        // 空 FontSet：无系统 YaHei（Linux CI）也要能跑，install 不 panic。
        install_ui_fonts(&ctx, &comtool_term::FontSet::default());
        let styles = ctx.style_of(egui::Theme::Dark).text_styles.clone();
        assert_eq!(styles[&egui::TextStyle::Body].size, 12.0);
        assert_eq!(styles[&egui::TextStyle::Button].size, 12.0);
        assert_eq!(styles[&egui::TextStyle::Small].size, 11.0);
        assert_eq!(styles[&egui::TextStyle::Heading].size, 14.0);
    }
}
