use super::*;
use std::sync::Arc;

fn glyph(ch: char, left: f32, top: f32) -> PageChar {
    PageChar {
        ch,
        rect: Some([left, top, left + 10.0, top + 12.0]),
    }
}

/// "abc" on one line at y = 0, page 0; "def" on page 1.
fn chars_abc() -> Arc<[PageChar]> {
    Arc::from(vec![
        glyph('a', 0.0, 0.0),
        glyph('b', 10.0, 0.0),
        glyph('c', 20.0, 0.0),
    ])
}

fn at(page: usize, x: f32) -> TextPoint {
    TextPoint {
        page,
        point: [x, 5.0],
    }
}

/// Pages 0 and 1 drawn at 1:1 scale, page 0 at the origin and page 1 below it.
fn drawn_pages() -> (HashMap<usize, egui::Rect>, Vec<(f32, f32)>) {
    let rects = [
        (
            0,
            egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 100.0)),
        ),
        (
            1,
            egui::Rect::from_min_size(egui::pos2(0.0, 110.0), egui::vec2(100.0, 100.0)),
        ),
    ]
    .into_iter()
    .collect();
    (rects, vec![(100.0, 100.0), (100.0, 100.0)])
}

fn spot(endpoint: Endpoint, is_start: bool, glyph: egui::Rect) -> HandleSpot {
    HandleSpot {
        endpoint,
        is_start,
        glyph,
    }
}

fn glyph_box(left: f32, top: f32) -> egui::Rect {
    egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(10.0, 12.0))
}

#[test]
fn handle_tip_is_the_outer_edge_of_its_glyph() {
    let rect = glyph_box(20.0, 30.0);
    assert_eq!(
        spot(Endpoint::Anchor, true, rect).tip(),
        egui::pos2(20.0, 36.0)
    );
    assert_eq!(
        spot(Endpoint::Anchor, false, rect).tip(),
        egui::pos2(30.0, 36.0)
    );
    // The disc hangs below the line, starting at the glyph bottom.
    assert_eq!(
        spot(Endpoint::Anchor, true, rect).centre(),
        egui::pos2(20.0, 42.0 + HANDLE_RADIUS)
    );
}

#[test]
fn anchor_comes_first_by_page_then_by_glyph() {
    // Different pages: the earlier page starts.
    assert!(anchor_is_first(at(0, 0.0), at(1, 0.0), None));
    assert!(!anchor_is_first(at(2, 0.0), at(1, 0.0), None));
    // Same page: the glyph with the smaller index starts, whichever is the anchor.
    let chars = chars_abc();
    assert!(anchor_is_first(at(0, 0.0), at(0, 25.0), Some(&chars[..])));
    assert!(!anchor_is_first(at(0, 25.0), at(0, 0.0), Some(&chars[..])));
    // Same glyph: the anchor keeps the first place.
    assert!(anchor_is_first(at(0, 12.0), at(0, 14.0), Some(&chars[..])));
}

#[test]
fn handles_mark_the_endpoints_in_reading_order() {
    let (rects, sizes) = drawn_pages();
    let mut selection = TextSelection::new(at(0, 25.0));
    selection.focus = at(0, 0.0);
    selection.pages.insert(0, chars_abc());
    // The anchor is the later end, so it is the end handle, and the focus is the start handle.
    let spots = handle_spots(&selection, &rects, &sizes);
    assert_eq!(spots.len(), 2);
    assert_eq!(spots[0].endpoint, Endpoint::Anchor);
    assert!(!spots[0].is_start);
    assert_eq!(spots[1].endpoint, Endpoint::Focus);
    assert!(spots[1].is_start);
    // The start handle hangs from the first glyph's left edge, the end handle from the last glyph's right edge.
    assert_eq!(spots[1].tip().x, 0.0);
    assert_eq!(spots[0].tip().x, 30.0);
}

#[test]
fn handles_follow_the_pages_drawn_and_loaded() {
    let (mut rects, sizes) = drawn_pages();
    let mut selection = TextSelection::new(at(0, 0.0));
    selection.focus = at(1, 0.0);
    selection.pages.insert(0, chars_abc());
    // Page 1 has no glyph boxes yet, so only the start handle exists.
    let spots = handle_spots(&selection, &rects, &sizes);
    assert_eq!(
        spots.iter().map(|s| s.endpoint).collect::<Vec<_>>(),
        vec![Endpoint::Anchor]
    );
    // Page 0 scrolled off screen: no handle there.
    rects.remove(&0);
    assert!(handle_spots(&selection, &rects, &sizes).is_empty());
}

#[test]
fn press_on_a_handle_grabs_the_endpoint_it_belongs_to() {
    // Reading order: focus is the start (left), anchor the end (right), so the anchor is the later endpoint.
    let spots = [
        spot(Endpoint::Anchor, false, glyph_box(30.0, 0.0)),
        spot(Endpoint::Focus, true, glyph_box(0.0, 0.0)),
    ];
    let start_centre = spots[1].centre();
    let grab = grab_handle(&spots, start_centre + egui::vec2(3.0, 0.0)).expect("start handle");
    assert_eq!(grab.endpoint, Endpoint::Focus);
    let end_centre = spots[0].centre();
    let grab = grab_handle(&spots, end_centre).expect("end handle");
    assert_eq!(grab.endpoint, Endpoint::Anchor);
}

#[test]
fn press_away_from_the_handles_grabs_nothing() {
    let spots = [spot(Endpoint::Anchor, true, glyph_box(0.0, 0.0))];
    let centre = spots[0].centre();
    assert!(grab_handle(&spots, centre + egui::vec2(HANDLE_HIT_RADIUS + 1.0, 0.0)).is_none());
    assert!(grab_handle(&spots, centre + egui::vec2(HANDLE_HIT_RADIUS - 1.0, 0.0)).is_some());
    assert!(grab_handle(&[], centre).is_none());
}

#[test]
fn overlapping_handles_grab_the_nearer_one() {
    // Both endpoints on the same glyph: the start and end discs are 10 pt apart horizontally.
    let spots = [
        spot(Endpoint::Anchor, false, glyph_box(0.0, 0.0)),
        spot(Endpoint::Focus, true, glyph_box(0.0, 0.0)),
    ];
    let near_start = spots[1].centre() + egui::vec2(-2.0, 0.0);
    assert_eq!(
        grab_handle(&spots, near_start).unwrap().endpoint,
        Endpoint::Focus
    );
    let near_end = spots[0].centre() + egui::vec2(2.0, 0.0);
    assert_eq!(
        grab_handle(&spots, near_end).unwrap().endpoint,
        Endpoint::Anchor
    );
}

#[test]
fn grab_keeps_the_distance_from_the_finger_to_the_tip() {
    let spots = [spot(Endpoint::Focus, true, glyph_box(20.0, 30.0))];
    let press = spots[0].centre() + egui::vec2(1.0, -2.0);
    let grab = grab_handle(&spots, press).expect("hit");
    assert_eq!(grab.offset, press - spots[0].tip());
    // Dragging the finger by d moves the tip by d.
    let moved_finger = press + egui::vec2(40.0, 5.0);
    assert_eq!(
        moved_finger - grab.offset,
        spots[0].tip() + egui::vec2(40.0, 5.0)
    );
}

#[test]
fn menu_sits_above_the_start_when_there_is_room() {
    let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(400.0, 800.0));
    let size = egui::vec2(180.0, 48.0);
    let start = glyph_box(100.0, 200.0);
    let pos = menu_top_left(bounds, size, Some(start), Some(glyph_box(300.0, 400.0))).unwrap();
    assert_eq!(pos, egui::pos2(100.0, 200.0 - MENU_GAP - 48.0));
}

#[test]
fn menu_drops_below_the_end_when_the_start_has_no_room_above() {
    let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(400.0, 800.0));
    let size = egui::vec2(180.0, 48.0);
    // The start glyph sits at the top of the usable area, so the menu would cover the toolbar edge.
    let start = glyph_box(100.0, 60.0);
    let end = glyph_box(150.0, 300.0);
    let pos = menu_top_left(bounds, size, Some(start), Some(end)).unwrap();
    // Below the end glyph, clear of its handle.
    assert_eq!(
        pos,
        egui::pos2(150.0, 312.0 + 2.0 * HANDLE_RADIUS + MENU_GAP)
    );
}

#[test]
fn menu_is_clamped_inside_the_bounds() {
    let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(400.0, 800.0));
    let size = egui::vec2(180.0, 48.0);
    // Start near the right edge: the menu slides left so it stays on screen.
    let pos = menu_top_left(bounds, size, Some(glyph_box(390.0, 200.0)), None).unwrap();
    assert_eq!(pos.x, 400.0 - 180.0);
    // End near the bottom: the menu slides up.
    let pos = menu_top_left(bounds, size, None, Some(glyph_box(10.0, 790.0))).unwrap();
    assert_eq!(pos.y, 800.0 - 48.0);
    // Start left of the bounds: the menu moves right.
    let pos = menu_top_left(bounds, size, Some(glyph_box(-30.0, 200.0)), None).unwrap();
    assert_eq!(pos.x, 0.0);
}

#[test]
fn menu_needs_a_glyph_to_anchor_to() {
    let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(400.0, 800.0));
    assert_eq!(
        menu_top_left(bounds, egui::vec2(10.0, 10.0), None, None),
        None
    );
    // With only the end on screen, the menu goes below it.
    assert!(
        menu_top_left(
            bounds,
            egui::vec2(10.0, 10.0),
            None,
            Some(glyph_box(0.0, 0.0))
        )
        .is_some()
    );
}

#[test]
fn menu_is_never_placed_outside_a_too_small_area() {
    let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(100.0, 60.0));
    let pos = menu_top_left(
        bounds,
        egui::vec2(180.0, 48.0),
        Some(glyph_box(50.0, 50.0)),
        None,
    )
    .unwrap();
    assert_eq!(pos, egui::pos2(0.0, 48.0));
}
