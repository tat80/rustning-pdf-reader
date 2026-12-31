//! Touch long-press that starts a text selection (Android and other touch screens).
//!
//! egui's own `Response::long_touched` does not fit: it fires after `max_click_duration` (0.8 s), and on that frame it
//! clears the drag state and marks the widget clicked. Selection needs an earlier decision that keeps the gesture.
//! So this small state machine reads the raw pointer state every frame instead.
//!
//! A press that stays within `LONG_PRESS_SLOP_PX` of its origin for `LONG_PRESS_SECS` fires. Moving farther before
//! that cancels it (the press then scrolls as usual). Once fired, the gesture belongs to the selection until release.

use eframe::egui;

/// Hold time that starts a text selection.
pub(crate) const LONG_PRESS_SECS: f64 = 0.5;
/// Movement from the press origin that cancels a pending long-press, so ordinary drags keep scrolling.
pub(crate) const LONG_PRESS_SLOP_PX: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum LongPress {
    #[default]
    Idle,
    /// A touch on a page is held, waiting for the hold time.
    Pending { origin: egui::Pos2, started: f64 },
    /// The hold completed. The gesture selects text until the finger lifts.
    Fired { origin: egui::Pos2 },
    /// The press was cancelled by movement or an early release. Ignored until the finger lifts.
    Spent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LongPressEvent {
    None,
    /// The hold completed at this press origin.
    Fired(egui::Pos2),
    /// The finger lifted after the long-press had fired.
    Released,
}

impl LongPress {
    /// Starts tracking a press that began on a page at `started` (seconds). Ignored unless idle.
    pub(crate) fn begin(&mut self, origin: egui::Pos2, started: f64) {
        if *self == LongPress::Idle {
            *self = LongPress::Pending { origin, started };
        }
    }

    /// Advances one frame. `held` is whether the primary pointer is still down, `pos` its position, `now` the input time.
    pub(crate) fn update(
        &mut self,
        held: bool,
        pos: Option<egui::Pos2>,
        now: f64,
    ) -> LongPressEvent {
        match *self {
            LongPress::Idle => LongPressEvent::None,
            LongPress::Pending { origin, started } => {
                if !held {
                    *self = LongPress::Idle;
                    LongPressEvent::None
                } else if pos.unwrap_or(origin).distance(origin) > LONG_PRESS_SLOP_PX {
                    *self = LongPress::Spent;
                    LongPressEvent::None
                } else if now - started >= LONG_PRESS_SECS {
                    *self = LongPress::Fired { origin };
                    LongPressEvent::Fired(origin)
                } else {
                    LongPressEvent::None
                }
            }
            LongPress::Fired { .. } => {
                if held {
                    LongPressEvent::None
                } else {
                    *self = LongPress::Idle;
                    LongPressEvent::Released
                }
            }
            LongPress::Spent => {
                if !held {
                    *self = LongPress::Idle;
                }
                LongPressEvent::None
            }
        }
    }

    pub(crate) fn is_fired(&self) -> bool {
        matches!(self, LongPress::Fired { .. })
    }

    /// Ends the press without selecting, for example when a second finger lands for a pinch.
    /// Stays spent until the finger lifts, so it cannot start again during the same touch.
    pub(crate) fn cancel(&mut self) {
        if *self != LongPress::Idle {
            *self = LongPress::Spent;
        }
    }
}

#[cfg(test)]
mod tests;
