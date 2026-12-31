use super::*;

fn glyph(ch: char, left: f32) -> PageChar {
    glyph_at(ch, left, 0.0)
}

fn glyph_at(ch: char, left: f32, top: f32) -> PageChar {
    PageChar {
        ch,
        rect: Some([left, top, left + 10.0, top + 12.0]),
    }
}

fn virtual_space() -> PageChar {
    PageChar {
        ch: ' ',
        rect: None,
    }
}

/// "ab" on line one, "cd" on line two.
fn two_lines() -> Vec<PageChar> {
    vec![
        glyph('a', 0.0),
        glyph('b', 10.0),
        glyph_at('c', 0.0, 20.0),
        glyph_at('d', 10.0, 20.0),
    ]
}

/// One line of glyphs starting at x = 0, 10, 20, ...
fn line(text: &str) -> Vec<PageChar> {
    text.chars()
        .enumerate()
        .map(|(index, ch)| glyph(ch, index as f32 * 10.0))
        .collect()
}

fn at(page: usize, x: f32) -> TextPoint {
    TextPoint {
        page,
        point: [x, 5.0],
    }
}

/// Three pages "abc", "def", "ghi", as the text thread would have them.
fn three_pages() -> HashMap<usize, Arc<[PageChar]>> {
    [(0, "abc"), (1, "def"), (2, "ghi")]
        .into_iter()
        .map(|(page, text)| (page, Arc::from(line(text))))
        .collect()
}

#[test]
fn point_inside_a_glyph_maps_to_that_glyph() {
    let chars = two_lines();
    assert_eq!(char_index_at(&chars, [15.0, 5.0]), Some(1));
    assert_eq!(char_index_at(&chars, [5.0, 25.0]), Some(2));
}

#[test]
fn point_between_glyphs_maps_to_the_nearest_one() {
    let chars = two_lines();
    // Right of the line end: the last glyph on that line.
    assert_eq!(char_index_at(&chars, [40.0, 5.0]), Some(1));
    // Gap between the lines, closer to line two.
    assert_eq!(char_index_at(&chars, [2.0, 18.0]), Some(2));
}

#[test]
fn virtual_spaces_are_never_hit() {
    let chars = vec![glyph('a', 0.0), virtual_space(), glyph('b', 20.0)];
    assert_eq!(char_index_at(&chars, [10.0, 6.0]), Some(0));
    assert_eq!(char_index_at(&[virtual_space()], [0.0, 0.0]), None);
}

#[test]
fn range_is_ordered_and_inclusive() {
    let chars = two_lines();
    assert_eq!(char_range(&chars, [0.0, 5.0], [15.0, 25.0]), Some(0..4));
    assert_eq!(char_range(&chars, [15.0, 25.0], [0.0, 5.0]), Some(0..4));
    assert_eq!(char_range(&chars, [15.0, 5.0], [15.0, 5.0]), Some(1..2));
    assert_eq!(char_range(&[], [0.0, 0.0], [0.0, 0.0]), None);
}

#[test]
fn cross_page_range_puts_the_earlier_page_first() {
    let forward = ordered_points(at(0, 0.0), at(2, 0.0));
    assert_eq!(forward, (at(0, 0.0), at(2, 0.0)));
    // Dragging upward: the focus is the earlier page and becomes the start.
    let backward = ordered_points(at(2, 0.0), at(0, 0.0));
    assert_eq!(backward, (at(0, 0.0), at(2, 0.0)));
    // Same page keeps its order; char_range sorts the glyph indices.
    let same = ordered_points(at(1, 20.0), at(1, 0.0));
    assert_eq!(same, (at(1, 20.0), at(1, 0.0)));
}

#[test]
fn spans_cover_partial_first_full_middle_and_partial_last_page() {
    let pages = three_pages();
    // Start on "b" of page 0, end on "h" of page 2.
    let (first, last) = ordered_points(at(0, 12.0), at(2, 12.0));
    let spans = selected_spans(first, last, &pages);
    assert_eq!(spans, vec![(0, 1..3), (1, 0..3), (2, 0..2)]);
}

#[test]
fn text_is_assembled_page_by_page_with_newlines() {
    let pages = three_pages();
    let (first, last) = ordered_points(at(0, 12.0), at(2, 12.0));
    let spans = selected_spans(first, last, &pages);
    assert_eq!(selected_text_across(&spans, &pages), "bc\ndef\ngh");
    // Dragging upward selects the same text.
    let (first, last) = ordered_points(at(2, 12.0), at(0, 12.0));
    let spans = selected_spans(first, last, &pages);
    assert_eq!(selected_text_across(&spans, &pages), "bc\ndef\ngh");
}

#[test]
fn pages_still_loading_are_skipped_until_they_arrive() {
    let mut pages = three_pages();
    pages.remove(&1);
    let (first, last) = ordered_points(at(0, 12.0), at(2, 12.0));
    let spans = selected_spans(first, last, &pages);
    assert_eq!(spans, vec![(0, 1..3), (2, 0..2)]);
    assert_eq!(selected_text_across(&spans, &pages), "bc\ngh");
}

#[test]
fn middle_page_highlight_covers_the_whole_page() {
    let pages = three_pages();
    let (first, last) = ordered_points(at(0, 12.0), at(2, 12.0));
    let middle = &pages[&1];
    let range = span_on_page(first, last, 1, middle).expect("middle page is selected");
    assert_eq!(range, 0..3);
    assert_eq!(selection_rects(middle, range), vec![[0.0, 0.0, 30.0, 12.0]]);
    // Pages outside the selection get no span.
    assert_eq!(span_on_page(first, last, 3, middle), None);
}

#[test]
fn middle_page_highlight_is_one_box_per_line() {
    let middle: Arc<[PageChar]> = Arc::from(two_lines());
    let (first, last) = (at(0, 0.0), at(2, 0.0));
    let range = span_on_page(first, last, 1, &middle).expect("middle page is selected");
    assert_eq!(
        selection_rects(&middle, range),
        vec![[0.0, 0.0, 20.0, 12.0], [0.0, 20.0, 20.0, 32.0]]
    );
}

#[test]
fn selected_text_keeps_inner_virtual_spaces_and_trims_edges() {
    let chars = vec![
        virtual_space(),
        glyph('a', 0.0),
        virtual_space(),
        glyph('b', 20.0),
        virtual_space(),
    ];
    assert_eq!(selected_text(&chars, 0..5), "a b");
    assert_eq!(selected_text(&chars, 1..2), "a");
    assert_eq!(selected_text(&chars, 2..3), "");
}

#[test]
fn selected_text_clamps_out_of_range_indices() {
    let chars = two_lines();
    assert_eq!(selected_text(&chars, 2..99), "cd");
    assert_eq!(selected_text(&chars, 9..99), "");
}

#[test]
fn selection_rects_merge_per_line() {
    let chars = two_lines();
    let rects = selection_rects(&chars, 0..4);
    assert_eq!(rects, vec![[0.0, 0.0, 20.0, 12.0], [0.0, 20.0, 20.0, 32.0]]);
    assert!(selection_rects(&chars, 2..2).is_empty());
}

#[test]
fn page_under_pointer_is_the_page_drawn_there_or_the_nearest_one() {
    let rects: HashMap<usize, egui::Rect> = [
        (
            4,
            egui::Rect::from_min_size(egui::pos2(0.0, 100.0), egui::vec2(100.0, 200.0)),
        ),
        (
            5,
            egui::Rect::from_min_size(egui::pos2(0.0, 320.0), egui::vec2(100.0, 200.0)),
        ),
    ]
    .into_iter()
    .collect();
    assert_eq!(page_at(&rects, egui::pos2(50.0, 150.0)), Some(4));
    assert_eq!(page_at(&rects, egui::pos2(50.0, 400.0)), Some(5));
    // In the gap between the pages, the closer one wins.
    assert_eq!(page_at(&rects, egui::pos2(50.0, 315.0)), Some(5));
    assert_eq!(page_at(&rects, egui::pos2(50.0, 305.0)), Some(4));
    assert_eq!(page_at(&rects, egui::pos2(50.0, 310.0)), Some(4));
    // Above the first page or below the last one.
    assert_eq!(page_at(&rects, egui::pos2(50.0, 0.0)), Some(4));
    assert_eq!(page_at(&rects, egui::pos2(50.0, 900.0)), Some(5));
    assert_eq!(page_at(&HashMap::default(), egui::pos2(0.0, 0.0)), None);
}

#[test]
fn pointer_maps_to_pdf_points_and_clamps_to_the_page() {
    let image = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(200.0, 400.0));
    // Page is 100 x 200 points, so the image is drawn at 2x scale.
    let inside = pdf_point(egui::pos2(150.0, 150.0), image, (100.0, 200.0));
    assert_eq!(inside, [25.0, 50.0]);
    let outside = pdf_point(egui::pos2(0.0, 1000.0), image, (100.0, 200.0));
    assert_eq!(outside, [0.0, 200.0]);
}

#[test]
fn select_all_endpoints_are_the_first_and_last_glyphs_of_the_range() {
    let pages = three_pages();
    let anchor = at(0, 12.0);
    let focus = at(2, 12.0);
    let (anchor, focus) = whole_text_points(anchor, focus, &pages[&0], &pages[&2]);
    // Centres of "a" on the first page and "i" on the last one.
    assert_eq!(anchor.point, [5.0, 6.0]);
    assert_eq!(focus.point, [25.0, 6.0]);
    assert_eq!((anchor.page, focus.page), (0, 2));
    // The points land exactly on the first and last glyph indices.
    assert_eq!(char_index_at(&pages[&0], anchor.point), Some(0));
    assert_eq!(char_index_at(&pages[&2], focus.point), Some(2));
    let (first, last) = ordered_points(anchor, focus);
    assert_eq!(
        selected_spans(first, last, &pages),
        vec![(0, 0..3), (1, 0..3), (2, 0..3)]
    );
}

#[test]
fn select_all_on_one_page_covers_that_page_only() {
    let pages = three_pages();
    let (anchor, focus) = whole_text_points(at(1, 0.0), at(1, 0.0), &pages[&1], &pages[&1]);
    let (first, last) = ordered_points(anchor, focus);
    assert_eq!(selected_spans(first, last, &pages), vec![(1, 0..3)]);
    assert_eq!(
        selected_text_across(&selected_spans(first, last, &pages), &pages),
        "def"
    );
}

#[test]
fn select_all_keeps_the_corner_point_of_a_page_without_glyph_boxes() {
    let pages = three_pages();
    let (anchor, focus) = whole_text_points(at(0, 12.0), at(2, 12.0), &[], &pages[&2]);
    assert_eq!(anchor.point, [12.0, 5.0]);
    assert_eq!(focus.point, [25.0, 6.0]);
    // Virtual spaces have no box, so only the real glyphs count as the first and last.
    let chars = vec![virtual_space(), glyph('a', 0.0), virtual_space()];
    let (anchor, focus) = whole_text_points(at(0, 0.0), at(0, 0.0), &chars, &chars);
    assert_eq!(anchor.point, [5.0, 6.0]);
    assert_eq!(focus.point, [5.0, 6.0]);
}

#[test]
fn select_all_of_the_document_waits_for_the_boxes_of_its_end_pages() {
    let mut app = PdfReaderApp {
        page_sizes: vec![(30.0, 12.0); 3],
        ..Default::default()
    };
    app.select_pages(0, 2);
    let selection = app.selection.as_mut().expect("selection");
    assert_eq!((selection.anchor.page, selection.focus.page), (0, 2));
    // Only the first page has arrived: the endpoints stay at the corners.
    selection.pages.insert(0, Arc::from(line("abc")));
    app.snap_selection_to_glyphs();
    assert!(app.selection.as_ref().is_some_and(|s| s.snap_to_glyphs));
    let selection = app.selection.as_mut().expect("selection");
    selection.pages.insert(1, Arc::from(line("def")));
    selection.pages.insert(2, Arc::from(line("ghi")));
    app.snap_selection_to_glyphs();
    assert_eq!(app.selected_text().as_deref(), Some("abc\ndef\nghi"));
    assert!(app.selection.as_ref().is_some_and(|s| !s.snap_to_glyphs));
}

#[test]
fn select_all_on_a_page_selects_that_page_text() {
    let mut app = PdfReaderApp {
        page_sizes: vec![(30.0, 12.0); 3],
        ..Default::default()
    };
    app.select_pages(1, 1);
    app.selection
        .as_mut()
        .expect("selection")
        .pages
        .insert(1, Arc::from(line("def")));
    app.snap_selection_to_glyphs();
    assert_eq!(app.selection_copy_text().as_deref(), Some("def"));
}

#[test]
fn copy_guard_yields_to_a_focused_text_field() {
    let copy = [egui::Event::Copy];
    // Ctrl+C with no field focused copies the page selection.
    assert!(selection_copy_requested(&copy, false));
    // A focused field keeps its own copy, so the page selection is left alone.
    assert!(!selection_copy_requested(&copy, true));
    // No copy event, focused or not: nothing to copy.
    let other = [egui::Event::Text("c".to_string())];
    assert!(!selection_copy_requested(&other, false));
    assert!(!selection_copy_requested(&[], false));
}

#[test]
fn selection_gesture_owns_a_drag_only_when_mode_is_on_over_a_page_or_long_press_fired() {
    // Desktop mode on: a drag that starts on a page is selection.
    assert!(selection_owns_drag(true, false, false, true));
    // Mode off, or the drag starts off the pages: it scrolls.
    assert!(!selection_owns_drag(false, false, false, true));
    assert!(!selection_owns_drag(true, false, false, false));
    // A fired touch long-press owns its gesture wherever it moves.
    assert!(selection_owns_drag(false, true, false, false));
    // A finger on a selection handle owns its drag too.
    assert!(selection_owns_drag(false, false, true, false));
    assert!(!selection_owns_drag(false, false, false, false));
}
