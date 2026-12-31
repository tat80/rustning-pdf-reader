use std::sync::Arc;

use eframe::egui;

const ICON_FONT_NAME: &str = "MaterialSymbolsRounded";

pub fn configure_japanese_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // The bundled Noto Sans JP is a variable font; run it heavier than its
    // default 400 so small UI text stays legible.
    let mut noto = egui::FontData::from_static(include_bytes!("../../fonts/NotoSansJP-VF.ttf"));
    noto.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 550.0)]);
    fonts
        .font_data
        .insert("NotoSansJP".to_owned(), Arc::new(noto));

    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "NotoSansJP".to_owned());
    }

    let mut icon_data = egui::FontData::from_static(include_bytes!(
        "../../fonts/MaterialSymbolsRounded_Filled-Regular.ttf"
    ));
    icon_data.tweak.y_offset_factor = 0.05;
    fonts
        .font_data
        .insert(ICON_FONT_NAME.to_owned(), Arc::new(icon_data));
    fonts
        .families
        .entry(crate::platform::icons::font_family())
        .or_default()
        .push(ICON_FONT_NAME.to_owned());
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .push(ICON_FONT_NAME.to_owned());

    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests;
