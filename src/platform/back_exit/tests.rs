use super::*;

#[test]
fn hidden_without_a_press() {
    assert!(!hint_visible(None, Instant::now()));
}

#[test]
fn shown_right_after_the_press_and_until_just_before_the_window_ends() {
    let start = Instant::now();
    assert!(hint_visible(Some(start), start));
    assert!(hint_visible(
        Some(start),
        start + Duration::from_millis(1999)
    ));
}

#[test]
fn hidden_once_the_window_has_expired() {
    let start = Instant::now();
    assert!(!hint_visible(Some(start), start + EXIT_WINDOW));
    assert!(!hint_visible(Some(start), start + Duration::from_secs(10)));
}

#[test]
fn press_without_a_previous_press_shows_the_hint() {
    assert_eq!(press_action(None, Instant::now()), PressAction::ShowHint);
}

#[test]
fn press_within_the_duplicate_window_is_ignored() {
    let start = Instant::now();
    assert_eq!(
        press_action(Some(start), start + Duration::from_millis(50)),
        PressAction::IgnoreDuplicate
    );
}

#[test]
fn press_at_the_duplicate_window_edge_counts_as_a_second_press() {
    let start = Instant::now();
    assert_eq!(
        press_action(Some(start), start + DUPLICATE_WINDOW),
        PressAction::Exit
    );
}

#[test]
fn press_after_the_duplicate_window_within_the_exit_window_exits() {
    let start = Instant::now();
    assert_eq!(
        press_action(Some(start), start + Duration::from_millis(1000)),
        PressAction::Exit
    );
}

#[test]
fn press_after_the_exit_window_shows_the_hint_again() {
    let start = Instant::now();
    assert_eq!(
        press_action(Some(start), start + Duration::from_millis(2500)),
        PressAction::ShowHint
    );
}

#[test]
fn hidden_when_now_is_before_the_press() {
    let start = Instant::now();
    assert!(!hint_visible(Some(start + Duration::from_secs(1)), start));
}
