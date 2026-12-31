use super::*;

#[test]
fn empty_history_has_nothing_to_go_to() {
    let mut history = NavHistory::default();
    assert!(!history.can_go_back());
    assert!(!history.can_go_forward());
    assert_eq!(history.go_back(), None);
    assert_eq!(history.go_forward(), None);
}

#[test]
fn first_jump_registers_origin_and_destination() {
    let mut history = NavHistory::default();
    history.record_jump(1.0, 7.0);
    // Current point is the destination (index 1); back goes to the
    // origin, forward returns to the destination as registered, not
    // to wherever the reader scrolled in between.
    assert!(history.can_go_back());
    assert!(!history.can_go_forward());
    assert_eq!(history.go_back(), Some(1.0));
    assert!(!history.can_go_back());
    assert!(history.can_go_forward());
    assert_eq!(history.go_forward(), Some(7.0));
    assert_eq!(history.go_forward(), None);
}

#[test]
fn consecutive_jumps_unwind_in_reverse_order() {
    let mut history = NavHistory::default();
    history.record_jump(0.0, 4.0);
    // Landed at 4.0 and jumped again from there: the origin is the
    // current point, so only the destination is added.
    history.record_jump(4.0, 9.0);
    assert_eq!(history.points, vec![0.0, 4.0, 9.0]);
    assert_eq!(history.go_back(), Some(4.0));
    assert_eq!(history.go_back(), Some(0.0));
    assert_eq!(history.go_back(), None);
    assert_eq!(history.go_forward(), Some(4.0));
    assert_eq!(history.go_forward(), Some(9.0));
    assert_eq!(history.go_forward(), None);
}

#[test]
fn jump_after_scrolling_registers_the_new_origin() {
    let mut history = NavHistory::default();
    history.record_jump(0.0, 4.0);
    // The reader scrolled from the landing point to 6.0, then jumped.
    history.record_jump(6.0, 12.0);
    assert_eq!(history.points, vec![0.0, 4.0, 6.0, 12.0]);
    assert_eq!(history.go_back(), Some(6.0));
    assert_eq!(history.go_back(), Some(4.0));
}

#[test]
fn jump_after_going_back_truncates_the_forward_points() {
    let mut history = NavHistory::default();
    history.record_jump(0.0, 4.0);
    history.record_jump(4.0, 9.0);
    assert_eq!(history.go_back(), Some(4.0));
    assert!(history.can_go_forward());
    history.record_jump(4.0, 2.0);
    assert_eq!(history.points, vec![0.0, 4.0, 2.0]);
    assert!(!history.can_go_forward());
    assert_eq!(history.go_forward(), None);
    assert_eq!(history.go_back(), Some(4.0));
}

#[test]
fn jump_to_the_same_place_records_nothing() {
    let mut history = NavHistory::default();
    history.record_jump(3.0, 3.0);
    assert_eq!(history, NavHistory::default());
}

#[test]
fn oldest_points_drop_past_the_limit() {
    let mut history = NavHistory::default();
    for page in 0..=HISTORY_LIMIT {
        history.record_jump(page as f32, page as f32 + 0.5);
    }
    assert_eq!(history.points.len(), HISTORY_LIMIT);
    assert_eq!(history.current, Some(HISTORY_LIMIT - 1));
    assert!(history.can_go_back());
}

#[test]
fn manual_scroll_deviation_returns_to_the_current_point_first() {
    let mut history = NavHistory::default();
    history.record_jump(0.0, 4.0);
    history.record_jump(4.0, 9.0);
    // A nudge does not count as leaving the point.
    history.note_manual_scroll(9.01);
    assert_eq!(history.take_deviation(), None);
    // Scrolling away does: the first press returns to the current
    // point (9.0) without moving the index, the next goes back.
    history.note_manual_scroll(11.0);
    assert_eq!(history.take_deviation(), Some(9.0));
    assert_eq!(history.take_deviation(), None);
    assert_eq!(history.go_back(), Some(4.0));
}

#[test]
fn deviation_at_the_first_point_still_allows_returning() {
    let mut history = NavHistory::default();
    history.record_jump(0.0, 4.0);
    assert_eq!(history.go_back(), Some(0.0));
    assert!(!history.can_go_back());
    history.note_manual_scroll(2.0);
    assert!(
        history.can_go_back(),
        "returning to the point is a back move"
    );
    assert_eq!(history.take_deviation(), Some(0.0));
    assert!(!history.can_go_back());
}

#[test]
fn forward_while_deviated_moves_to_the_next_point() {
    let mut history = NavHistory::default();
    history.record_jump(0.0, 4.0);
    history.record_jump(4.0, 9.0);
    assert_eq!(history.go_back(), Some(4.0));
    history.note_manual_scroll(6.0);
    // Forward does not spend a press returning to the current point.
    assert_eq!(history.go_forward(), Some(9.0));
    // And the deviation is gone once a point is landed on.
    assert_eq!(history.take_deviation(), None);
}

#[test]
fn clear_empties_everything() {
    let mut history = NavHistory::default();
    history.record_jump(1.0, 2.0);
    history.go_back();
    history.clear();
    assert_eq!(history, NavHistory::default());
    assert!(!history.can_go_back());
    assert!(!history.can_go_forward());
}
