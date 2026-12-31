use super::*;

#[test]
fn tile_spec_covers_visible_plus_margin_and_clamps_to_page() {
    // Page rendered 2000x2800, middle quarter visible.
    let spec = tile_spec_for_visible(2000, 2800, (0.25, 0.25, 0.75, 0.75), 8192).unwrap();
    // Visible px (500,700)-(1500,2100); margin 250 x 350.
    assert_eq!((spec.x, spec.y), (250, 350));
    assert_eq!((spec.width, spec.height), (1500, 2100));
    assert!(spec.covers(2000, visible_px_rect(2000, 2800, (0.25, 0.25, 0.75, 0.75))));
    // Scrolling within the margin still covers; past it does not.
    assert!(spec.covers(2000, visible_px_rect(2000, 2800, (0.15, 0.2, 0.65, 0.7))));
    assert!(!spec.covers(2000, visible_px_rect(2000, 2800, (0.05, 0.25, 0.55, 0.75))));
    // A zoom change (different full width) never counts as covering.
    assert!(!spec.covers(2100, visible_px_rect(2000, 2800, (0.25, 0.25, 0.75, 0.75))));
}

#[test]
fn tile_spec_at_page_edges_stays_inside() {
    let spec = tile_spec_for_visible(1000, 1400, (0.0, 0.0, 0.4, 0.3), 8192).unwrap();
    assert_eq!((spec.x, spec.y), (0, 0));
    assert!(spec.x + spec.width <= 1000);
    assert!(spec.y + spec.height <= 1400);
    let spec = tile_spec_for_visible(1000, 1400, (0.6, 0.7, 1.0, 1.0), 8192).unwrap();
    assert_eq!(spec.x + spec.width, 1000);
    assert_eq!(spec.y + spec.height, 1400);
}

#[test]
fn tile_spec_is_none_when_nothing_visible() {
    assert!(tile_spec_for_visible(1000, 1400, (0.5, 0.5, 0.5, 0.9), 8192).is_none());
    assert!(tile_spec_for_visible(1000, 1400, (1.2, 0.0, 1.5, 0.5), 8192).is_none());
}

#[test]
fn tile_size_is_bounded_by_viewport_not_page() {
    // At 300% an A4 page is ~2450 px wide; a phone viewport shows about
    // 1080x2400 device px of it. The tile must stay near viewport size.
    let full_width = 2450;
    let full_height = full_height_for(full_width, (595.0, 842.0));
    let shares = (
        0.0,
        0.0,
        1080.0 / full_width as f32,
        2400.0 / full_height as f32,
    );
    let spec = tile_spec_for_visible(full_width, full_height, shares, 8192).unwrap();
    assert!(spec.width <= 1080 * 3 / 2 + 2, "width {}", spec.width);
    assert!(spec.height <= 2400 * 3 / 2 + 2, "height {}", spec.height);
    assert!(spec.width * spec.height * 4 < full_width * full_height * 4 / 2);
}

#[test]
fn quantized_full_width_steps_by_64() {
    assert_eq!(quantized_full_width(816), 832);
    assert_eq!(quantized_full_width(768), 768);
    assert_eq!(quantized_full_width(10), 64);
    // Small pinch changes land on the same step.
    assert_eq!(quantized_full_width(1600), quantized_full_width(1620));
}

#[test]
fn full_height_matches_hayro_truncation() {
    // A4 at base width: scale (816.5)/595, height trunc(842*scale).
    assert_eq!(
        full_height_for(816, (595.0, 842.0)),
        (842.0f32 * 816.5 / 595.0) as usize
    );
    assert_eq!(full_height_for(612, (612.0, 792.0)), 792);
}
