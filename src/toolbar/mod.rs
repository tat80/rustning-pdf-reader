pub(crate) use std::sync::Arc;

pub(crate) use eframe::egui;

pub(crate) use crate::app::{PdfReaderApp, ScrollMode, ZOOM_BUTTON_FACTOR};
pub(crate) use crate::platform::icons;
pub(crate) use crate::rendering::load_progress::REPAINT_INTERVAL;
pub(crate) use crate::scrolling::autohide::{AutoHideInput, TOOLBAR_SLIDE_SECS, autohide_step};
pub(crate) use crate::scrolling::state::{position_for_slider_value, slider_value_for_position};
pub(crate) use crate::text::search_ui::{search_progress_label, search_progress_visible};
pub(crate) use crate::view::zoom_for_percent_of_true_size;

/// Stable id of the search text field; the Android soft keyboard follows its focus.
pub(crate) fn search_field_id() -> egui::Id {
    egui::Id::unique("search_query_field")
}

#[derive(Clone, Copy)]
pub(super) enum PageStep {
    Prev,
    Next,
}

/// Paints the icon's ink bounds at the button center, since font metrics skew text-based buttons.
/// The button side is the style's interact height, which the toolbar scope
/// has already scaled by the icon-size setting (see `scaled_toolbar_style`).
pub(super) fn material_icon_button(ui: &mut egui::Ui, icon: &str) -> egui::Response {
    material_icon_button_enabled(ui, icon, true, 0.0)
}

/// `material_icon_button` with the glyph turned a quarter turn clockwise,
/// for the fit-to-height button reusing the fit-to-width glyph.
pub(super) fn material_icon_button_turned(ui: &mut egui::Ui, icon: &str) -> egui::Response {
    material_icon_button_enabled(ui, icon, true, std::f32::consts::FRAC_PI_2)
}

/// `material_icon_button`, but a disabled one is dimmed, does not react to clicks, and keeps its hover text.
pub(super) fn material_icon_button_enabled(
    ui: &mut egui::Ui,
    icon: &str,
    enabled: bool,
    angle: f32,
) -> egui::Response {
    let side = ui.spacing().interact_size.y;
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), sense);
    if ui.is_rect_visible(rect) {
        let mut visuals = if enabled {
            *ui.style().interact(&response)
        } else {
            ui.style().visuals.widgets.inactive
        };
        if !enabled {
            visuals.fg_stroke.color = visuals.fg_stroke.color.gamma_multiply(0.35);
        }
        ui.painter().rect(
            rect,
            visuals.corner_radius,
            visuals.weak_bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let font_id = egui::FontId::new(side * 0.7, icons::font_family());
        let galley = ui
            .painter()
            .layout_no_wrap(icon.to_owned(), font_id, visuals.text_color());
        use egui::emath::GuiRounding as _;
        let ppp = ui.ctx().pixels_per_point();
        let ink_center = galley.mesh_bounds.center().to_vec2().round_to_pixels(ppp);
        // The text shape turns around its origin, so the ink centre's
        // offset turns with it before being centred on the button.
        let turned_center = egui::emath::Rot2::from_angle(angle) * ink_center;
        let pos = rect.center().round_to_pixels(ppp) - turned_center;
        let mut shape = egui::epaint::TextShape::new(pos, galley, visuals.text_color());
        shape.angle = angle;
        ui.painter().add(egui::Shape::Text(shape));
    }
    response
}

pub(super) fn material_icon_text(ui: &egui::Ui, icon: &str) -> egui::RichText {
    let size = ui.spacing().interact_size.y * 0.7;
    egui::RichText::new(icon).font(egui::FontId::new(size, icons::font_family()))
}

/// A copy of `style` with the metrics the toolbar's widgets size themselves
/// by, multiplied by `scale` (the icon-size setting). Scaling the style for
/// the whole toolbar - instead of passing a factor to the icon buttons only -
/// is what makes text buttons, text fields and the slider follow the setting
/// too:
///
/// - `interact_size.y` is the minimum height of buttons and text fields
///   (egui's `ButtonStyle`/`TextEditStyle`), the icon buttons' side, and the
///   floor for the slider's thickness (`SliderCore::desired_size`).
/// - `button_padding` is the frame margin inside buttons and text fields.
/// - The Body and Button font sizes drive the text in buttons, labels,
///   selectable labels and text fields, and the Body height is the other
///   half of the slider's thickness.
/// - `slider_rail_height` is the slider rail's thickness
///   (`slider_core::paint_rail`); the handle radius follows the widget
///   height, so it scales with the two values above.
/// - `item_spacing` grows the gaps along with the widgets.
///
/// The slider's length (`slider_width`) is a width budget, not a thickness,
/// so it is left alone.
pub(super) fn scaled_toolbar_style(style: &egui::Style, scale: f32) -> egui::Style {
    let mut scaled = style.clone();
    scaled.spacing.interact_size.y *= scale;
    scaled.spacing.button_padding *= scale;
    scaled.spacing.item_spacing *= scale;
    scaled.spacing.slider_rail_height *= scale;
    for text_style in [egui::TextStyle::Body, egui::TextStyle::Button] {
        if let Some(font) = scaled.text_styles.get_mut(&text_style) {
            font.size *= scale;
        }
    }
    scaled
}

/// Width of a text button showing `text`, measured from the current style
/// (Button font plus the frame padding), so row-break checks track font,
/// padding and icon-size changes.
pub(super) fn text_button_width(ui: &egui::Ui, text: &str) -> f32 {
    let font = ui.style().text_styles[&egui::TextStyle::Button].clone();
    let text_width = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE)
        .size()
        .x;
    text_width + 2.0 * ui.spacing().button_padding.x
}

/// Outer width of a single-line text field whose widest expected content
/// is `widest`, measured from the current style so it grows with the
/// toolbar icon size. A fixed width clips the value once the scaled font
/// outgrows it. The allowance covers the field's frame padding and caret.
pub(super) fn text_field_width(ui: &egui::Ui, widest: &str) -> f32 {
    let body = label_width(ui, widest);
    let button_font = ui.style().text_styles[&egui::TextStyle::Button].clone();
    let button = ui
        .painter()
        .layout_no_wrap(widest.to_owned(), button_font, egui::Color32::WHITE)
        .size()
        .x;
    body.max(button) + 2.0 * ui.spacing().button_padding.x + 10.0
}

/// Outer width of the page number field in a document of `page_count`
/// pages: wide enough for the largest page number (at least three digits).
pub(super) fn page_field_width(ui: &egui::Ui, page_count: usize) -> f32 {
    let digits = page_count.to_string().len().max(3);
    text_field_width(ui, &"8".repeat(digits))
}

/// Width of a plain label showing `text` (Body font, no frame padding).
pub(super) fn label_width(ui: &egui::Ui, text: &str) -> f32 {
    let font = ui.style().text_styles[&egui::TextStyle::Body].clone();
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE)
        .size()
        .x
}

/// Width of one square icon button under the current style.
pub(super) fn icon_button_width(ui: &egui::Ui) -> f32 {
    ui.spacing().interact_size.y
}

/// Total width of a row of widgets: the parts plus the spacing between
/// them, with a little slack for frames and rounding.
pub(super) fn group_width(parts: &[f32], spacing: f32) -> f32 {
    if parts.is_empty() {
        return 0.0;
    }
    parts.iter().sum::<f32>() + spacing * (parts.len() - 1) as f32 + 4.0
}

/// Whether a widget group of `group_width` should start on a fresh row:
/// it fits a whole row (`row_width`) but not what is left of the current
/// one. A group wider than a whole row is left to wrap naturally.
pub(super) fn should_break_row(remaining: f32, group_width: f32, row_width: f32) -> bool {
    group_width <= row_width && remaining < group_width
}

/// Ends the current row when the group measured by `group_width` no
/// longer fits on it, so related widgets move to the next row together
/// instead of being split by the wrap.
pub(super) fn break_row_for_group(ui: &mut egui::Ui, group_width: f32, row_width: f32) {
    // `available_width` reports the whole row width in a wrapping layout, not what is left on
    // this row; the width before the wrap point is the remaining width.
    let remaining = ui.available_rect_before_wrap().width();
    if should_break_row(remaining, group_width, row_width) {
        ui.end_row();
    }
}

/// Width of the +, − and percent-field trio in the toolbar, measured from
/// the current style so the row-break check in `zoom_controls` tracks
/// font and padding changes. The field's frame is approximated from the
/// button padding.
pub(super) fn zoom_trio_width(ui: &egui::Ui) -> f32 {
    let field = text_field_width(ui, "888%");
    group_width(
        &[
            text_button_width(ui, "+"),
            text_button_width(ui, "−"),
            field,
        ],
        ui.spacing().item_spacing.x,
    )
}

mod contents;
mod overlay;

#[cfg(test)]
mod tests;
