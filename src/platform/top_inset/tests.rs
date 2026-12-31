use super::{dialog_bounds_for, px_to_points};
use eframe::egui::{Rect, pos2};

#[test]
fn zero_inset_keeps_the_whole_screen() {
    let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 800.0));
    assert_eq!(dialog_bounds_for(screen, 0.0, None), screen);
}

#[test]
fn inset_shrinks_from_the_top_only() {
    let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 800.0));
    let bounds = dialog_bounds_for(screen, 48.0, None);
    let expected = Rect::from_min_max(pos2(0.0, 48.0), pos2(400.0, 800.0));
    assert_eq!(bounds, expected);
}

#[test]
fn oversized_inset_does_not_invert_the_rect() {
    let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 800.0));
    let bounds = dialog_bounds_for(screen, 5000.0, None);
    assert!(bounds.min.y <= bounds.max.y);
    assert_eq!(bounds.min.y, 800.0);
}

#[test]
fn toolbar_bottom_pushes_dialogs_below_the_overlay() {
    let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 800.0));
    let bounds = dialog_bounds_for(screen, 48.0, Some(120.0));
    assert_eq!(bounds.min.y, 124.0);
}

#[test]
fn toolbar_bottom_above_the_inset_top_keeps_the_inset() {
    let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 800.0));
    let bounds = dialog_bounds_for(screen, 48.0, Some(20.0));
    assert_eq!(bounds.min.y, 48.0);
}

#[test]
fn zero_px_is_zero_points() {
    assert_eq!(px_to_points(0, 2.0), 0.0);
}

#[test]
fn negative_px_is_treated_as_zero() {
    assert_eq!(px_to_points(-48, 2.0), 0.0);
}

#[test]
fn ppp_two_halves_the_value() {
    assert_eq!(px_to_points(96, 2.0), 48.0);
    assert_eq!(px_to_points(96, 1.0), 96.0);
}

#[test]
fn non_positive_pixels_per_point_gives_zero() {
    assert_eq!(px_to_points(96, 0.0), 0.0);
}
