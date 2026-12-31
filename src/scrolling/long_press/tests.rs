use super::*;

fn at(x: f32, y: f32) -> Option<egui::Pos2> {
    Some(egui::pos2(x, y))
}

/// A press at (100, 100) that began at t = 1.0.
fn pending() -> LongPress {
    let mut press = LongPress::default();
    press.begin(egui::pos2(100.0, 100.0), 1.0);
    press
}

#[test]
fn fires_after_hold_without_much_movement() {
    let mut press = pending();
    assert_eq!(
        press.update(true, at(102.0, 101.0), 1.2),
        LongPressEvent::None
    );
    assert!(!press.is_fired());
    let origin = egui::pos2(100.0, 100.0);
    assert_eq!(
        press.update(true, at(103.0, 100.0), 1.0 + LONG_PRESS_SECS),
        LongPressEvent::Fired(origin)
    );
    assert!(press.is_fired());
    // Moving on after the fire keeps the gesture; release ends it once.
    assert_eq!(
        press.update(true, at(300.0, 400.0), 2.0),
        LongPressEvent::None
    );
    assert_eq!(
        press.update(false, at(300.0, 400.0), 2.1),
        LongPressEvent::Released
    );
    assert_eq!(press, LongPress::Idle);
}

#[test]
fn quick_drag_never_fires() {
    let mut press = pending();
    // Moves well past the slop within the first frames.
    assert_eq!(
        press.update(true, at(140.0, 100.0), 1.05),
        LongPressEvent::None
    );
    assert_eq!(press, LongPress::Spent);
    // Holding on past the hold time does not fire either.
    assert_eq!(
        press.update(true, at(160.0, 100.0), 2.0),
        LongPressEvent::None
    );
    assert!(!press.is_fired());
    assert_eq!(press.update(false, None, 2.1), LongPressEvent::None);
    assert_eq!(press, LongPress::Idle);
}

#[test]
fn quick_tap_never_fires() {
    let mut press = pending();
    assert_eq!(
        press.update(false, at(100.0, 100.0), 1.1),
        LongPressEvent::None
    );
    assert_eq!(press, LongPress::Idle);
}

#[test]
fn movement_too_early_cancels_even_if_held_long_enough_later() {
    let mut press = pending();
    assert_eq!(
        press.update(true, at(120.0, 100.0), 1.1),
        LongPressEvent::None
    );
    assert_eq!(press, LongPress::Spent);
    // The press no longer fires, even after the hold time, while the finger stays down.
    assert_eq!(
        press.update(true, at(120.0, 100.0), 1.0 + LONG_PRESS_SECS + 0.5),
        LongPressEvent::None
    );
    assert!(!press.is_fired());
}

#[test]
fn small_jitter_just_inside_the_slop_still_fires() {
    let mut press = pending();
    let edge = 100.0 + LONG_PRESS_SLOP_PX - 0.5;
    assert_eq!(
        press.update(true, at(edge, 100.0), 1.0 + LONG_PRESS_SECS),
        LongPressEvent::Fired(egui::pos2(100.0, 100.0))
    );
}

#[test]
fn begin_is_ignored_while_already_tracking() {
    let mut press = pending();
    press.begin(egui::pos2(500.0, 500.0), 5.0);
    assert_eq!(
        press,
        LongPress::Pending {
            origin: egui::pos2(100.0, 100.0),
            started: 1.0
        }
    );
}

#[test]
fn cancel_stops_a_pending_press_until_the_finger_lifts() {
    let mut press = pending();
    press.cancel();
    assert_eq!(press, LongPress::Spent);
    // Holding past the hold time after a cancel does not fire.
    assert_eq!(
        press.update(true, at(100.0, 100.0), 10.0),
        LongPressEvent::None
    );
    assert!(!press.is_fired());
}

#[test]
fn idle_stays_idle() {
    let mut press = LongPress::default();
    assert_eq!(press.update(true, at(0.0, 0.0), 10.0), LongPressEvent::None);
    assert_eq!(press, LongPress::Idle);
}
