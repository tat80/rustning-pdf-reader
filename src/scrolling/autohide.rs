//! Auto-hide decision for the toolbar overlay.
//!
//! Reading forward hides the toolbar. Reading back shows it again only past a larger step, so one wheel notch
//! (or a short touch drag) back keeps it hidden; at the very start it stays hidden until the user tries to
//! scroll further back past the start. A plain tap on the page toggles it. Pinches and anything involving the toolbar itself leave the visibility alone. The decision is pure so
//! the rules can be tested without a window. Input is the settled scroll position (see `view.rs`), so wheel, drag,
//! flick inertia and page-jump animations all count the same way.

use eframe::egui;

use crate::scrolling::long_press::LONG_PRESS_SECS;

/// Forward position change, in pages, that counts as a deliberate scroll. Smaller drift does not change the toolbar.
pub(crate) const AUTOHIDE_STEP_PAGES: f32 = 0.02;
/// Backward position change, in pages, that shows the toolbar again. Larger than the hide step, so going
/// back by about one wheel notch (or a short touch drag) keeps the toolbar hidden.
pub(crate) const AUTOHIDE_SHOW_STEP_PAGES: f32 = 0.1;
/// Positions at or below this count as the very start of the document.
const AUTOHIDE_START_PAGES: f32 = 1e-4;
/// Seconds for the toolbar to slide in or out.
pub(crate) const TOOLBAR_SLIDE_SECS: f32 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AutoHide {
    pub(crate) visible: bool,
    /// Position that the next scroll step is measured from. It moves when a decision is made, and it follows the
    /// position while input holds the toolbar visible, so that scrolling done in that time does not count later.
    pub(crate) anchor: f32,
    /// Cross-axis offset last frame, to tell cross scrolling
    /// apart from reading-direction scrolling.
    pub(crate) last_cross: f32,
}

impl Default for AutoHide {
    /// Visible, at the start of the document. Also the state after a document opens.
    fn default() -> Self {
        Self {
            visible: true,
            anchor: 0.0,
            last_cross: 0.0,
        }
    }
}

/// What happened this frame, as far as the toolbar decision is concerned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct AutoHideInput {
    /// Settled scroll position in pages, after the scroll areas ran this frame.
    pub(crate) position: f32,
    /// Two fingers are down. Visibility is left alone.
    pub(crate) pinching: bool,
    /// The pointer is over the toolbar, a press began on it, or one of its text fields has focus.
    pub(crate) toolbar_engaged: bool,
    /// A plain tap landed on the page area this frame.
    pub(crate) tapped: bool,
    /// Cross-axis offset this frame. Cross scrolling alone
    /// never toggles the toolbar.
    pub(crate) cross_offset: f32,
    /// The user tried to scroll back past the very start this frame (wheel up or
    /// a touch drag toward earlier pages while already at the start).
    pub(crate) overscroll_before_start: bool,
}

/// Next toolbar state for one frame.
pub(crate) fn autohide_step(state: AutoHide, input: AutoHideInput) -> AutoHide {
    let position = input.position;
    let cross_scrolled = (input.cross_offset - state.last_cross).abs() > 0.5;
    let state = AutoHide {
        last_cross: input.cross_offset,
        ..state
    };
    if input.pinching {
        return AutoHide {
            anchor: position,
            ..state
        };
    }
    if input.tapped {
        return AutoHide {
            visible: !state.visible,
            anchor: position,
            ..state
        };
    }
    if input.overscroll_before_start && position <= AUTOHIDE_START_PAGES {
        return AutoHide {
            visible: true,
            anchor: position,
            ..state
        };
    }
    if cross_scrolled && !input.tapped {
        // Scrolling across the reading direction leaves the
        // toolbar as it is; only reading-direction scrolls
        // and taps toggle it. The anchor follows so the
        // cross movement is not counted later.
        return AutoHide {
            anchor: position,
            ..state
        };
    }
    if input.toolbar_engaged {
        return AutoHide {
            anchor: position,
            ..state
        };
    }
    let moved = position - state.anchor;
    if moved > AUTOHIDE_STEP_PAGES {
        AutoHide {
            visible: false,
            anchor: position,
            ..state
        }
    } else if moved < -AUTOHIDE_SHOW_STEP_PAGES {
        AutoHide {
            visible: true,
            anchor: position,
            ..state
        }
    } else {
        state
    }
}

/// Recognizes a plain tap: a press released before the long-press time. Movement is not checked here, because a
/// drag never produces an egui click.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TapTracker {
    press: Option<(egui::Pos2, f64)>,
}

impl TapTracker {
    /// `pressed` is the origin and start time of a press this frame. `clicked_at` is the time of a click this frame.
    /// Returns the origin of the tap when this frame completes one.
    pub(crate) fn update(
        &mut self,
        pressed: Option<(egui::Pos2, f64)>,
        clicked_at: Option<f64>,
    ) -> Option<egui::Pos2> {
        if let Some(press) = pressed {
            self.press = Some(press);
        }
        let now = clicked_at?;
        let (origin, started) = self.press.take()?;
        (now - started < LONG_PRESS_SECS).then_some(origin)
    }
}

#[cfg(test)]
mod tests;
