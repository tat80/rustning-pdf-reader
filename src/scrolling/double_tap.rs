//! Double-click / double-tap zoom toggle.
//!
//! Below the configured zoom, a double tap zooms in on the tapped point to that
//! percent of true size. At or above it, a double tap zooms back out so the
//! whole page fits the view.
//! The anchoring reuses the pinch path (`view::PinchFrame`), so the content under the tap
//! stays under the tap.
//!
//! Detection is the small state machine below, not egui's double-click tracking: in this
//! stack (egui-winit over touch) `button_double_clicked` never fired for touch double taps
//! on a real device. A tap is a press released within [`TAP_MAX_SECS`] that never moved
//! more than [`TAP_SLOP_PX`] from its origin; two taps whose positions are within
//! [`DOUBLE_TAP_SLOP_PX`] and whose gap (first release to second press) is within
//! [`DOUBLE_TAP_WINDOW_SECS`] make a double tap, reported when the second tap is released.
//! A press that turns into a drag or a long press is not a tap and breaks the sequence,
//! so double-tap-then-drag keeps scrolling instead of zooming.

use eframe::egui;

use crate::view::{percent_of_true_size, zoom_for_percent_of_true_size};

/// Target zoom for a double tap, or `None` when the view is already there.
///
/// `current_zoom` and `fit_zoom` are internal (fit-width-relative) zooms; `true_size_zoom`
/// is the internal zoom of true size for the current page. Zooming in goes to
/// `target_percent` of true size; zooming out goes to `fit_zoom` (the whole
/// page fits the view).
pub(crate) fn double_tap_target_zoom(
    current_zoom: f32,
    fit_zoom: f32,
    true_size_zoom: f32,
    target_percent: f32,
) -> Option<f32> {
    let current_percent = percent_of_true_size(current_zoom, true_size_zoom);
    // Within a percent point of the target counts as at the
    // target: the percent is recomputed from the tapped page's
    // true size and the display density, so an exact landing
    // can read a hair below the target and every further
    // double tap would try to zoom in to where it already is.
    let at_target = (current_percent - target_percent).abs() < 1.0;
    let target = if at_target {
        fit_zoom
    } else if current_percent < target_percent {
        zoom_for_percent_of_true_size(target_percent, true_size_zoom)
    } else if percent_of_true_size(fit_zoom, true_size_zoom) >= target_percent {
        // Fit itself is at or above the target percent (small
        // page, large window): shrinking to fit would not
        // toggle, so shrink to the target percent instead.
        zoom_for_percent_of_true_size(target_percent, true_size_zoom)
    } else {
        fit_zoom
    };
    if (target - current_zoom).abs() < 0.001 {
        None
    } else {
        Some(target)
    }
}

/// Longest press that still counts as a tap.
pub(crate) const TAP_MAX_SECS: f64 = 0.3;
/// Movement from the press origin that stops a press being a tap (it is a drag instead).
pub(crate) const TAP_SLOP_PX: f32 = 24.0;
/// Longest gap between the first tap's release and the second tap's press.
pub(crate) const DOUBLE_TAP_WINDOW_SECS: f64 = 0.35;
/// Largest distance between the two taps' positions.
pub(crate) const DOUBLE_TAP_SLOP_PX: f32 = 48.0;

/// A press in progress: where and when it began, and whether it can still be a tap.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Press {
    origin: egui::Pos2,
    started: f64,
    valid: bool,
}

/// A completed tap, waiting for a possible second one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tap {
    pos: egui::Pos2,
    released: f64,
}

/// Double-tap detector, fed the raw pointer state once per frame (see `update`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct DoubleTap {
    press: Option<Press>,
    last_tap: Option<Tap>,
    prev_held: bool,
}

impl DoubleTap {
    /// Forgets any press or tap in progress, for example when a pinch starts or a
    /// press begins somewhere a tap must not count (a dialog, the toolbar).
    pub(crate) fn reset(&mut self) {
        self.press = None;
        self.last_tap = None;
    }

    /// Advances one frame. `held` is whether the primary pointer is down, `pos` its
    /// position, `now` the input time. Returns the second tap's position on the frame
    /// it is released, completing a double tap.
    pub(crate) fn update(
        &mut self,
        held: bool,
        pos: Option<egui::Pos2>,
        now: f64,
    ) -> Option<egui::Pos2> {
        let mut fired = None;
        if held && !self.prev_held {
            if let Some(origin) = pos {
                self.press = Some(Press {
                    origin,
                    started: now,
                    valid: true,
                });
            }
        } else if held {
            if let (Some(press), Some(pos)) = (self.press.as_mut(), pos)
                && pos.distance(press.origin) > TAP_SLOP_PX
            {
                press.valid = false;
            }
        } else if self.prev_held {
            if let Some(press) = self.press.take()
                && press.valid
                && now - press.started <= TAP_MAX_SECS
            {
                let tap = Tap {
                    pos: press.origin,
                    released: now,
                };
                match self.last_tap {
                    Some(last)
                        if press.started - last.released <= DOUBLE_TAP_WINDOW_SECS
                            && tap.pos.distance(last.pos) <= DOUBLE_TAP_SLOP_PX =>
                    {
                        self.last_tap = None;
                        fired = Some(tap.pos);
                    }
                    _ => {
                        self.last_tap = Some(tap);
                    }
                }
            } else {
                // A drag or a long press breaks the sequence: it pairs with nothing.
                self.last_tap = None;
            }
        }
        self.prev_held = held;
        fired
    }
}

#[cfg(test)]
mod tests;
