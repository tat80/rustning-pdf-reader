use eframe::egui;

pub(crate) use crate::app::{PdfReaderApp, ScrollMode, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP};
pub(crate) use crate::platform::design::PAGE_SPACING;
pub(crate) use crate::scrolling::pinch::{
    PinchAnchor, anchor_offset, anchor_position, centered_point_after_resize,
    offset_keeping_anchor, pinched_zoom, scaled_point,
};
pub(crate) use crate::scrolling::rotation::ViewRotation;
pub(crate) use crate::scrolling::state::flick_decay_time;

/// A pinch step, measured on the layout that was on screen before the zoom changed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PinchFrame {
    /// Page position of the content under the pinch centre.
    position: f32,
    /// Pinch centre distance from the view start on the main axis.
    main_px: f32,
    /// Content coordinate under the pinch centre on the cross axis.
    cross_point: f32,
    /// Pinch centre distance from the view start on the cross axis.
    cross_px: f32,
    /// Page width before the zoom.
    old_page_width: f32,
    /// A one-shot zoom (double tap) rather than one step of a live pinch gesture.
    /// One-shot anchors are applied only after the rebuilt layout has been drawn
    /// (see `scroll::ScrollState::pinch_oneshot`).
    one_shot: bool,
}

/// Scroll area ids of the page views. The egui area id is derived from these, so the glide check can find it.
const PAGES_AREA_SALT: &str = "pdf-pages";
const PAGES_AREA_SALT_HORIZONTAL: &str = "pdf-pages-horizontal";

/// Zoom range for percent zooms, as a percent of true size. Every zoom change is bounded by this.
pub(crate) const PERCENT_ZOOM_MIN: f32 = 20.0;
pub(crate) const PERCENT_ZOOM_MAX: f32 = 500.0;

/// Fit actions keep their historical internal clamp. They are not percent zooms, so they may land outside the percent range.
const FIT_ZOOM_MIN: f32 = 0.25;
const FIT_ZOOM_MAX: f32 = 5.0;

/// Zoom that shows a page of `pdf_width` PDF points at `points_per_inch` egui points per inch.
/// The page is `view_width * zoom` egui points wide and PDF points are 1/72 inch, so the on-screen
/// scale is `points_per_inch / 72 = page_width / pdf_width`. The result is clamped to the outer safety bounds.
pub(crate) fn zoom_for_true_size(pdf_width: f32, view_width: f32, points_per_inch: f32) -> f32 {
    let zoom = (points_per_inch / 72.0) * pdf_width / view_width;
    zoom.clamp(ZOOM_MIN, ZOOM_MAX)
}

/// Clamps an internal zoom so the true-size percent stays within `PERCENT_ZOOM_MIN..=PERCENT_ZOOM_MAX`.
/// `true_size_zoom` is the internal zoom of true size for the page. If it is unknown (not finite or not positive),
/// only the outer safety bounds apply.
pub(crate) fn clamp_zoom_to_percent_range(zoom: f32, true_size_zoom: f32) -> f32 {
    if !(true_size_zoom.is_finite() && true_size_zoom > 0.0) {
        return zoom.clamp(ZOOM_MIN, ZOOM_MAX);
    }
    zoom.clamp(
        true_size_zoom * PERCENT_ZOOM_MIN / 100.0,
        true_size_zoom * PERCENT_ZOOM_MAX / 100.0,
    )
}

/// Percent shown in the zoom box for `zoom`, expressed as a magnification of true size:
/// 100% means the page is at its physical size.
pub(crate) fn percent_of_true_size(zoom: f32, true_size_zoom: f32) -> f32 {
    if true_size_zoom > 0.0 {
        zoom / true_size_zoom * 100.0
    } else {
        zoom * 100.0
    }
}

/// Zoom value for a percent entered relative to true size, clamped to the percent range.
/// Without a known true size, the percent is taken as a plain zoom factor, matching `percent_of_true_size`.
pub(crate) fn zoom_for_percent_of_true_size(percent: f32, true_size_zoom: f32) -> f32 {
    let unit = if true_size_zoom > 0.0 {
        true_size_zoom
    } else {
        1.0
    };
    clamp_zoom_to_percent_range(percent / 100.0 * unit, true_size_zoom)
}

/// The slot whose page centre along the scroll axis is closest to the
/// viewport centre. Page centres increase with the slot index, so a
/// binary search over them plus the two neighbours of the insertion
/// point finds the closest in O(log n) — this runs every frame. Ties go
/// to the earlier slot.
pub(crate) fn closest_centre_slot(
    count: usize,
    start: impl Fn(usize) -> f32,
    main_size: impl Fn(usize) -> f32,
    view_start: f32,
    view_main: f32,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let view_centre = view_start + view_main * 0.5;
    let centre = |slot: usize| start(slot) + main_size(slot) * 0.5;
    // First slot whose centre is at or past the viewport centre.
    let mut lo = 0;
    let mut hi = count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if centre(mid) < view_centre {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let mut best: Option<(usize, f32)> = None;
    for slot in [lo.checked_sub(1), (lo < count).then_some(lo)]
        .into_iter()
        .flatten()
    {
        let distance = (centre(slot) - view_centre).abs();
        if best.is_none_or(|(_, best_distance)| distance < best_distance) {
            best = Some((slot, distance));
        }
    }
    best.map(|(slot, _)| slot)
}

/// Splits an (x, y) pair into (main, cross) for the scroll mode. Vertical scrolling runs along y.
pub(crate) fn split_main_cross(mode: ScrollMode, x: f32, y: f32) -> (f32, f32) {
    match mode {
        ScrollMode::Vertical => (y, x),
        ScrollMode::Horizontal => (x, y),
    }
}

/// Slot range to draw for the span `[span_start, span_end]`, with one extra slot on each side.
/// `slack` is how far past a slot's start the span must reach before that slot counts as visible.
/// `offset` gives a slot's start; starts increase with the slot index, so
/// both bounds are binary searches over the formula, with no offset list.
pub(crate) fn wanted_slots(
    count: usize,
    offset: impl Fn(usize) -> f32,
    span_start: f32,
    span_end: f32,
    slack: f32,
) -> (usize, usize) {
    let last_page = count.saturating_sub(1);
    if count == 0 {
        return (0, last_page);
    }
    let partition = |pred: &dyn Fn(f32) -> bool| {
        let (mut lo, mut hi) = (0, count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if pred(offset(mid)) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    };
    let first = partition(&|offset| offset + slack < span_start)
        .saturating_sub(1)
        .saturating_sub(1);
    let last = (partition(&|offset| offset < span_end).saturating_sub(1) + 1).min(last_page);
    (first.saturating_sub(1), (last + 1).min(last_page))
}

/// Folds wheel input into horizontal scroll. Shift scrolls right; a fitting horizontal page scrolls toward the next page.
/// egui moves the offset by `-delta`. Right to left, the next page is at a smaller offset, so wheel down maps to a
/// positive amount. Left to right the next page is at a larger offset, so the sign flips.
pub(crate) fn route_wheel(ctx: &egui::Context, horizontal_fit: bool, rtl: bool) {
    let shift = ctx.input(|input| input.modifiers.shift);
    if !shift && !horizontal_fit {
        return;
    }
    ctx.input_mut(|input| {
        let amount = if shift {
            input.smooth_scroll_delta.x + input.smooth_scroll_delta.y
        } else if rtl {
            input.smooth_scroll_delta.x - input.smooth_scroll_delta.y
        } else {
            input.smooth_scroll_delta.y - input.smooth_scroll_delta.x
        };
        input.smooth_scroll_delta = egui::vec2(amount, 0.0);
    });
}

mod navigation;
mod pages;
mod scroll_frame;
mod zoom;

#[cfg(test)]
mod tests;
