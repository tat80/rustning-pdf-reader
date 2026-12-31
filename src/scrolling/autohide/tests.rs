use super::*;

fn frame(position: f32) -> AutoHideInput {
    AutoHideInput {
        position,
        ..Default::default()
    }
}

/// Scroll step by step with no toolbar input; returns the state after the last step.
fn scroll_to(mut state: AutoHide, positions: &[f32]) -> AutoHide {
    for &position in positions {
        state = autohide_step(state, frame(position));
    }
    state
}

#[test]
fn starts_visible() {
    assert!(AutoHide::default().visible);
}

#[test]
fn reading_forward_hides() {
    let state = scroll_to(AutoHide::default(), &[0.0, 0.3, 0.6]);
    assert!(!state.visible);
}

#[test]
fn small_movement_below_the_step_does_not_hide() {
    let state = scroll_to(AutoHide::default(), &[0.0, AUTOHIDE_STEP_PAGES * 0.5]);
    assert!(state.visible);
    // Exactly the step is still below the threshold, which is strict.
    let from_middle = AutoHide {
        visible: true,
        anchor: 0.5,
        ..Default::default()
    };
    let state = scroll_to(from_middle, &[0.5 + AUTOHIDE_STEP_PAGES]);
    assert!(state.visible);
}

#[test]
fn slow_drift_hides_once_it_adds_up() {
    let mut state = AutoHide {
        visible: true,
        anchor: 2.0,
        ..Default::default()
    };
    let mut position = 2.0;
    for _ in 0..10 {
        position += AUTOHIDE_STEP_PAGES * 0.4;
        state = autohide_step(state, frame(position));
    }
    assert!(!state.visible);
}

#[test]
fn scrolling_back_shows() {
    let hidden = AutoHide {
        visible: false,
        anchor: 3.0,
        ..Default::default()
    };
    let state = autohide_step(hidden, frame(2.5));
    assert!(state.visible);
}

#[test]
fn reaching_the_start_alone_stays_hidden() {
    // A short backward step onto the start does not show the toolbar;
    // trying to scroll further back past the start does.
    let hidden = AutoHide {
        visible: false,
        anchor: 0.05,
        ..Default::default()
    };
    let state = autohide_step(hidden, frame(0.0));
    assert!(!state.visible);
    let state = autohide_step(
        state,
        AutoHideInput {
            position: 0.0,
            overscroll_before_start: true,
            ..Default::default()
        },
    );
    assert!(state.visible);
    // Overscroll away from the start means nothing.
    let hidden = AutoHide {
        visible: false,
        anchor: 3.0,
        ..Default::default()
    };
    let state = autohide_step(
        hidden,
        AutoHideInput {
            position: 3.0,
            overscroll_before_start: true,
            ..Default::default()
        },
    );
    assert!(!state.visible);
}

#[test]
fn one_notch_back_stays_hidden_but_more_shows() {
    let hidden = AutoHide {
        visible: false,
        anchor: 3.0,
        ..Default::default()
    };
    // About one wheel notch back: still hidden, and the anchor holds so
    // further backward movement keeps adding up.
    let state = autohide_step(hidden, frame(3.0 - AUTOHIDE_SHOW_STEP_PAGES * 0.8));
    assert!(!state.visible);
    let state = autohide_step(state, frame(3.0 - AUTOHIDE_SHOW_STEP_PAGES * 1.2));
    assert!(state.visible);
}

#[test]
fn plain_tap_shows() {
    let hidden = AutoHide {
        visible: false,
        anchor: 4.0,
        ..Default::default()
    };
    let state = autohide_step(
        hidden,
        AutoHideInput {
            position: 4.0,
            tapped: true,
            ..Default::default()
        },
    );
    assert!(state.visible);
}

#[test]
fn pinch_changes_nothing() {
    let visible = AutoHide::default();
    let pinch_forward = AutoHideInput {
        position: 5.0,
        pinching: true,
        ..Default::default()
    };
    assert!(autohide_step(visible, pinch_forward).visible);
    let hidden = AutoHide {
        visible: false,
        anchor: 5.0,
        ..Default::default()
    };
    let pinch_back = AutoHideInput {
        position: 2.0,
        pinching: true,
        ..Default::default()
    };
    assert!(!autohide_step(hidden, pinch_back).visible);
}

#[test]
fn toolbar_interaction_never_hides() {
    let mut state = AutoHide::default();
    // Dragging the slider forward while the pointer stays on the toolbar.
    for position in [1.0, 2.0, 3.0, 4.0] {
        state = autohide_step(
            state,
            AutoHideInput {
                position,
                toolbar_engaged: true,
                ..Default::default()
            },
        );
    }
    assert!(state.visible);
}

#[test]
fn scroll_during_toolbar_interaction_does_not_count_after_release() {
    let mut state = AutoHide::default();
    // Slider dragged from page 0 to page 4 while engaged, then released at page 4.
    state = autohide_step(
        state,
        AutoHideInput {
            position: 4.0,
            toolbar_engaged: true,
            ..Default::default()
        },
    );
    assert!(state.visible);
    // Settling at the same spot does not hide the toolbar.
    state = autohide_step(state, frame(4.0));
    assert!(state.visible);
    // A real forward scroll after that does.
    state = autohide_step(state, frame(4.0 + 0.1));
    assert!(!state.visible);
}

#[test]
fn engaged_frame_keeps_hidden_state() {
    let hidden = AutoHide {
        visible: false,
        anchor: 2.0,
        ..Default::default()
    };
    let state = autohide_step(
        hidden,
        AutoHideInput {
            position: 2.5,
            toolbar_engaged: true,
            ..Default::default()
        },
    );
    assert!(!state.visible);
}

#[test]
fn hide_then_show_then_hide_again() {
    let state = scroll_to(AutoHide::default(), &[0.0, 1.0, 0.5, 1.5]);
    assert!(!state.visible);
    let state = scroll_to(state, &[0.5]);
    assert!(state.visible);
    let state = scroll_to(state, &[1.0]);
    assert!(!state.visible);
}

#[test]
fn tap_tracker_accepts_a_quick_press_and_release() {
    let mut taps = TapTracker::default();
    let origin = egui::pos2(10.0, 20.0);
    assert_eq!(taps.update(Some((origin, 1.0)), None), None);
    assert_eq!(taps.update(None, Some(1.1)), Some(origin));
    // The press is used up by the click.
    assert_eq!(taps.update(None, Some(1.2)), None);
}

#[test]
fn tap_tracker_ignores_a_long_hold() {
    let mut taps = TapTracker::default();
    taps.update(Some((egui::pos2(0.0, 0.0), 1.0)), None);
    assert_eq!(taps.update(None, Some(1.0 + LONG_PRESS_SECS + 0.1)), None);
}
