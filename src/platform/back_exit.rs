//! Decision logic for the Android "press back again to exit" behaviour.
//!
//! A back press can reach the app through more than one Java path (`onBackPressed` and
//! `OnBackInvokedCallback`), so both feed the same [`press_action`] decision in
//! `android_picker::handle_back_press`. Presses closer than [`DUPLICATE_WINDOW`] count as one physical press.

use std::time::{Duration, Instant};

/// How long after a first back press a second press exits the app, and how long the hint stays visible.
pub(crate) const EXIT_WINDOW: Duration = Duration::from_millis(2000);

/// Presses this close to the recorded one are the same physical press delivered twice.
/// The two deliveries of one press arrive within the same input dispatch (a few
/// milliseconds apart), so the window only has to cover that; at the earlier
/// 300 ms it also swallowed genuine fast second presses, which the user reported
/// as the back button not reacting.
pub(crate) const DUPLICATE_WINDOW: Duration = Duration::from_millis(100);

/// What a back press should do, given the time of the press that is currently recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) enum PressAction {
    /// Same physical press as the recorded one: do nothing.
    IgnoreDuplicate,
    /// Second press inside the window: leave the app.
    Exit,
    /// First press (or the window has expired): show the hint and record this press.
    ShowHint,
}

/// Decides what a back press at `now` means, given the last recorded press (`None` if there is none).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn press_action(last: Option<Instant>, now: Instant) -> PressAction {
    let Some(last) = last else {
        return PressAction::ShowHint;
    };
    let elapsed = now.saturating_duration_since(last);
    if elapsed < DUPLICATE_WINDOW {
        PressAction::IgnoreDuplicate
    } else if elapsed < EXIT_WINDOW {
        PressAction::Exit
    } else {
        PressAction::ShowHint
    }
}

/// True while the hint started by a first back press at `first_press` should still be shown.
/// `None` (no press yet) and a `now` before the press both give false.
pub(crate) fn hint_visible(first_press: Option<Instant>, now: Instant) -> bool {
    first_press
        .and_then(|at| now.checked_duration_since(at))
        .is_some_and(|elapsed| elapsed < EXIT_WINDOW)
}

#[cfg(test)]
mod tests;
