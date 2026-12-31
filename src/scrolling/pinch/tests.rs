use super::*;
use crate::scrolling::state::{offset_at_position, position_at_offset};

#[test]
fn pinch_out_zooms_in_and_pinch_in_zooms_out() {
    assert!(pinched_zoom(1.0, 1.5, 1.0) > 1.0);
    assert!(pinched_zoom(1.0, 0.5, 1.0) < 1.0);
    assert_eq!(pinched_zoom(1.0, 1.0, 1.0), 1.0);
    assert!((pinched_zoom(1.0, 2.0, 1.0) - 2.0).abs() < 1e-6);
}

#[test]
fn pinch_is_clamped_to_percent_range() {
    // True size 0.85: 20% is 0.17 and 500% is 4.25 in internal zoom.
    assert!((pinched_zoom(2.5, 3.0, 0.85) - 4.25).abs() < 1e-5);
    assert!((pinched_zoom(0.2, 0.1, 0.85) - 0.17).abs() < 1e-5);
}

#[test]
fn invalid_pinch_factor_is_ignored() {
    for delta in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(pinched_zoom(1.5, delta, 1.0), 1.5, "delta {delta}");
    }
}

#[test]
fn zoom_in_then_out_by_same_factors_returns_to_start() {
    let zoomed = pinched_zoom(1.0, 1.25, 1.0);
    let back = pinched_zoom(zoomed, 1.0 / 1.25, 1.0);
    assert!((back - 1.0).abs() < 1e-5);
}

#[test]
fn centered_cross_axis_keeps_point_on_wide_pages() {
    // View 400, page 600 wide (wider than the view, so its left edge is at x = 0), then zoomed to 900 wide.
    let view = 400.0;
    let new_point = centered_point_after_resize(250.0, view, 600.0, 900.0);
    assert!((new_point - 375.0).abs() < 1e-5);
    // Content under a centroid 120 px into the view stays there.
    let anchor = 120.0;
    let new_offset = offset_keeping_anchor(new_point, anchor);
    assert!((new_point - new_offset - anchor).abs() < 1e-5);
}

#[test]
fn centered_cross_axis_handles_narrow_page_in_wide_view() {
    // Page 200 wide centered in a 400 view: its left edge is at x = 100.
    let view = 400.0;
    // Content point at the page centre (x = 200) maps to share 0.5.
    let new_point = centered_point_after_resize(200.0, view, 200.0, 400.0);
    assert!((new_point - 200.0).abs() < 1e-5);
    // Zooming a page wider than the view: its left edge moves to x = 0 and the centre stays at 200.
    let new_point = centered_point_after_resize(200.0, view, 200.0, 800.0);
    assert!((new_point - 400.0).abs() < 1e-5);
}

#[test]
fn scaled_point_keeps_label_row_fixed() {
    let label_row = 24.0;
    let point = label_row + 0.5 * 300.0;
    let scaled = scaled_point(point, label_row, 2.0);
    assert!((scaled - (label_row + 0.5 * 600.0)).abs() < 1e-5);
    assert_eq!(scaled_point(label_row, label_row, 3.0), label_row);
}

#[test]
fn anchor_position_matches_scroll_mapping_inside_the_pages() {
    // RTL starts: page 0 at the high end, so the steps are negative.
    let starts = [1000.0_f32, 400.0, 0.0];
    let start = |page: usize| starts[page];
    for offset in [0.0, 150.0, 400.0, 700.0, 1000.0] {
        let expected = crate::scrolling::state::position_at_offset(3, start, offset);
        assert!(
            (anchor_position(3, start, offset) - expected).abs() < 1e-5,
            "offset {offset}"
        );
    }
}

#[test]
fn anchor_position_continues_past_the_first_page_and_inverts() {
    // RTL: page 0 starts at 1000. Offsets past that start are before page 0, so their positions are negative (-1/3 at 1200).
    let starts = [1000.0_f32, 400.0, 0.0];
    let start = |page: usize| starts[page];
    let beyond = anchor_position(3, start, 1200.0);
    assert!((beyond + 1.0 / 3.0).abs() < 1e-5, "beyond {beyond}");
    assert!((anchor_offset(3, start, beyond) - 1200.0).abs() < 1e-3);
    // Past the last page the position goes above the last index and still inverts.
    let past_end = anchor_position(3, start, -300.0);
    assert!((past_end - 2.75).abs() < 1e-5, "past end {past_end}");
    assert!((anchor_offset(3, start, past_end) + 300.0).abs() < 1e-3);
}

#[test]
fn anchor_round_trip_is_exact_everywhere() {
    // A non-uniform, LTR layout with a single page.
    let starts = [0.0_f32, 300.0, 900.0];
    let start = |page: usize| starts[page];
    for offset in [-250.0, -1.0, 0.0, 123.0, 600.0, 900.0, 1500.0] {
        let position = anchor_position(3, start, offset);
        let back = anchor_offset(3, start, position);
        assert!(
            (back - offset).abs() < 1e-3,
            "offset {offset} -> {position} -> {back}"
        );
    }
    assert_eq!(anchor_position(1, |_| 0.0, 40.0), 0.0);
}

#[test]
fn main_axis_anchor_keeps_content_under_centroid() {
    // Old layout: page starts at 0, 500, 1100. New layout after doubling page sizes (starts 0, 1000, 2200).
    let old_starts = [0.0_f32, 500.0, 1100.0];
    let new_starts = [0.0_f32, 1000.0, 2200.0];
    let old_start = |page: usize| old_starts[page];
    let new_start = |page: usize| new_starts[page];

    let offset = 320.0;
    let anchor_px = 150.0;
    // Content under the centroid, in the old layout.
    let position = position_at_offset(old_starts.len(), old_start, offset + anchor_px);
    // Same content point in the new layout, kept under the centroid.
    let new_offset = offset_keeping_anchor(
        offset_at_position(new_starts.len(), new_start, position),
        anchor_px,
    );
    let content_after = new_offset + anchor_px;
    let position_after = position_at_offset(new_starts.len(), new_start, content_after);
    assert!((position_after - position).abs() < 1e-5);
    // The page-relative share of the point is the same before and after.
    let before_share = (offset + anchor_px - old_starts[0]) / 500.0;
    let after_share = (content_after - new_starts[0]) / 1000.0;
    assert!((before_share - after_share).abs() < 1e-5);
}
