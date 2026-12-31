//! Top inset (Android status bar or display cutout) reported by `PdfPickerActivity`.
//!
//! The activity sends the inset in physical pixels through JNI. The UI needs it in
//! egui points, so the conversion lives here. This module is not Android-only so the
//! conversion can be unit tested on the desktop; on other targets nothing stores a
//! value and the inset stays 0.

use std::sync::atomic::{AtomicI32, Ordering};

use eframe::egui;

/// Top inset in physical pixels, as last reported by the activity.
static TOP_INSET_PX: AtomicI32 = AtomicI32::new(0);

/// Stores the inset reported by the activity. Negative values are stored as 0.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn set_top_inset_px(px: i32) {
    TOP_INSET_PX.store(px.max(0), Ordering::Relaxed);
}

/// Converts a physical-pixel length to egui points. Negative values count as 0.
pub(crate) fn px_to_points(px: i32, pixels_per_point: f32) -> f32 {
    if px <= 0 || pixels_per_point <= 0.0 {
        return 0.0;
    }
    px as f32 / pixels_per_point
}

/// The top inset in egui points for `ctx`; 0 until the activity reports one.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn top_inset_points(ctx: &egui::Context) -> f32 {
    px_to_points(TOP_INSET_PX.load(Ordering::Relaxed), ctx.pixels_per_point())
}

/// Gap kept between the overlay toolbar's bottom edge and a dialog's top edge.
const DIALOG_TOOLBAR_GAP: f32 = 4.0;

/// Area that dialog windows must stay inside: the screen shrunk from the top by `inset`.
///
/// Dialogs use this as their `constrain_to` rect so neither their initial position nor a
/// title-bar drag can move them under the Android status bar. While the auto-hide toolbar
/// overlay is shown, `toolbar_bottom` (its bottom edge, in screen points) pushes the area
/// further down so a dialog never slides under the overlay buttons. With an inset of 0 and
/// no toolbar this equals `ctx.content_rect()`, which is egui's default, so desktop behavior
/// is unchanged.
pub(crate) fn dialog_bounds(ctx: &egui::Context, toolbar_bottom: Option<f32>) -> egui::Rect {
    dialog_bounds_for(ctx.content_rect(), top_inset_points(ctx), toolbar_bottom)
}

/// Shrinks `screen` from the top by `inset` points (and past `toolbar_bottom`, when given),
/// never past its bottom edge.
fn dialog_bounds_for(screen: egui::Rect, inset: f32, toolbar_bottom: Option<f32>) -> egui::Rect {
    let mut top = (screen.min.y + inset.max(0.0)).min(screen.max.y);
    if let Some(bottom) = toolbar_bottom {
        top = top.max((bottom + DIALOG_TOOLBAR_GAP).min(screen.max.y));
    }
    egui::Rect::from_min_max(egui::pos2(screen.min.x, top), screen.max)
}

#[cfg(test)]
mod tests;
