use super::*;

// True size is internal zoom 2.0 in these tests, so percent = zoom / 2 * 100.
const TRUE_SIZE: f32 = 2.0;

#[test]
fn zoomed_out_double_tap_goes_to_configured_percent() {
    // At fit-page (60%), a double tap zooms in to 150% (internal 3.0).
    assert_eq!(
        double_tap_target_zoom(1.2, 1.2, TRUE_SIZE, 150.0),
        Some(3.0)
    );
    // Halfway there (80%) still counts as zoomed out.
    assert_eq!(
        double_tap_target_zoom(1.6, 1.2, TRUE_SIZE, 150.0),
        Some(3.0)
    );
}

#[test]
fn zoomed_in_double_tap_goes_back_to_fit_page() {
    // At the configured 150% a double tap returns to the fit-page zoom.
    assert_eq!(
        double_tap_target_zoom(3.0, 1.2, TRUE_SIZE, 150.0),
        Some(1.2)
    );
    // Below 150% (100% here) still zooms in to the configured percent.
    assert_eq!(
        double_tap_target_zoom(2.0, 1.2, TRUE_SIZE, 150.0),
        Some(3.0)
    );
}

#[test]
fn fit_above_the_target_still_toggles() {
    // A small page whose fit zoom is 200%: shrinking to fit
    // would not toggle, so a double tap goes to 150% instead
    // of doing nothing forever.
    assert_eq!(
        double_tap_target_zoom(4.0, 4.0, TRUE_SIZE, 150.0),
        Some(3.0)
    );
}

#[test]
fn a_hair_below_the_target_counts_as_at_it() {
    // Landing on 150% can recompute as 149.6% from the tapped
    // page's true size; that must toggle back out, not try to
    // zoom in to where it already is.
    assert_eq!(
        double_tap_target_zoom(2.992, 1.2, TRUE_SIZE, 150.0),
        Some(1.2)
    );
}

/// One tap at (100, 100): press at `start`, release 0.1 s later.
fn tap(detector: &mut DoubleTap, start: f64) -> Option<egui::Pos2> {
    tap_at(detector, egui::pos2(100.0, 100.0), start)
}

fn tap_at(detector: &mut DoubleTap, at: egui::Pos2, start: f64) -> Option<egui::Pos2> {
    assert_eq!(detector.update(true, Some(at), start), None);
    detector.update(false, Some(at), start + 0.1)
}

#[test]
fn two_quick_taps_near_each_other_fire_on_the_second_release() {
    let mut detector = DoubleTap::default();
    assert_eq!(tap(&mut detector, 1.0), None);
    assert_eq!(tap(&mut detector, 1.3), Some(egui::pos2(100.0, 100.0)));
    // The sequence is spent: a third tap starts a new one instead of firing.
    assert_eq!(tap(&mut detector, 1.6), None);
    assert_eq!(tap(&mut detector, 1.9), Some(egui::pos2(100.0, 100.0)));
}

#[test]
fn taps_too_far_apart_do_not_fire() {
    let mut detector = DoubleTap::default();
    assert_eq!(tap(&mut detector, 1.0), None);
    assert_eq!(
        tap_at(
            &mut detector,
            egui::pos2(100.0 + DOUBLE_TAP_SLOP_PX + 10.0, 100.0),
            1.3
        ),
        None
    );
}

#[test]
fn a_second_tap_after_the_window_does_not_fire() {
    let mut detector = DoubleTap::default();
    assert_eq!(tap(&mut detector, 1.0), None);
    // Released at 1.1; the next press starts after the window has passed.
    let late = 1.1 + DOUBLE_TAP_WINDOW_SECS + 0.1;
    assert_eq!(tap(&mut detector, late), None);
    // But it counts as a first tap for the one after it.
    assert_eq!(
        tap(&mut detector, late + 0.3),
        Some(egui::pos2(100.0, 100.0))
    );
}

#[test]
fn a_drag_is_not_a_tap_and_breaks_the_sequence() {
    let mut detector = DoubleTap::default();
    assert_eq!(tap(&mut detector, 1.0), None);
    // Second press drags away: no fire, and the first tap is forgotten.
    assert_eq!(
        detector.update(true, Some(egui::pos2(100.0, 100.0)), 1.3),
        None
    );
    assert_eq!(
        detector.update(true, Some(egui::pos2(200.0, 100.0)), 1.35),
        None
    );
    assert_eq!(
        detector.update(false, Some(egui::pos2(200.0, 100.0)), 1.4),
        None
    );
    assert_eq!(tap(&mut detector, 1.6), None);
}

#[test]
fn a_long_press_is_not_a_tap() {
    let mut detector = DoubleTap::default();
    assert_eq!(
        detector.update(true, Some(egui::pos2(100.0, 100.0)), 1.0),
        None
    );
    assert_eq!(
        detector.update(
            false,
            Some(egui::pos2(100.0, 100.0)),
            1.0 + TAP_MAX_SECS + 0.2
        ),
        None
    );
    // And it does not pair with a following tap.
    assert_eq!(tap(&mut detector, 2.0), None);
}

#[test]
fn reset_forgets_a_waiting_tap() {
    let mut detector = DoubleTap::default();
    assert_eq!(tap(&mut detector, 1.0), None);
    detector.reset();
    assert_eq!(tap(&mut detector, 1.3), None);
}
