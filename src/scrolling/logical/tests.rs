use super::*;

#[test]
fn anchors_normalize_and_nearest_page_ignores_direction() {
    // RTL: page heads decrease along the offset axis.
    let starts = [900.0, 600.0, 300.0, 0.0];
    let anchors = page_anchors(4, |page| starts[page], 1200.0);
    assert_eq!(anchors, vec![0.75, 0.5, 0.25, 0.0]);
    // Offset near page 1's head (600) names page 1 even though
    // several pages are visible around it.
    let logical = logical_of_offset(610.0, 1200.0);
    assert_eq!(nearest_anchor_page(&anchors, logical), Some(1));
}
