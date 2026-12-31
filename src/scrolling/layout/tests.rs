use super::*;

const SPACING: PageSpacing = PageSpacing {
    vertical_top: 24.0,
    label_row: 24.0,
    vertical_bottom: 12.0,
    horizontal_margin: 24.0,
};

#[test]
fn rebuilds_page_offsets() {
    let layout = PageLayout::new(&[(595.0, 842.0); 3], 595.0, SPACING, false);
    assert_eq!(layout.vertical_offset_of_page(0), Some(0.0));
    // 595 wide at A4 aspect is 842 tall, plus the 60pt block gap; the
    // formula's rounding may land a hair off the exact sum.
    let second = layout.vertical_offset_of_page(1).unwrap();
    assert!((second - 902.0).abs() < 0.01, "{second}");
    let third = layout.vertical_offset_of_page(2).unwrap();
    assert!((third - 1804.0).abs() < 0.01, "{third}");
    assert_eq!(layout.vertical_offset_of_page(3), None);
    let (content_width, content_height) = layout.content_size();
    assert_eq!(content_width, 3.0 * 643.0);
    assert!((content_height - 2706.0).abs() < 0.01, "{content_height}");
}

#[test]
fn horizontal_slots_show_last_page_first() {
    let layout = PageLayout::new(&[(595.0, 842.0); 3], 595.0, SPACING, false);
    assert_eq!(layout.slot_to_page(0), 2);
    assert_eq!(layout.page_to_slot(0), 2);
    assert_eq!(layout.horizontal_offset_of_page(2), Some(0.0));
    assert_eq!(layout.horizontal_offset_of_page(0), Some(2.0 * 643.0));
}

#[test]
fn horizontal_slots_show_first_page_first_when_ltr() {
    let layout = PageLayout::new(&[(595.0, 842.0); 3], 595.0, SPACING, true);
    assert_eq!(layout.slot_to_page(0), 0);
    assert_eq!(layout.page_to_slot(2), 2);
    assert_eq!(layout.horizontal_offset_of_page(0), Some(0.0));
    assert_eq!(layout.horizontal_offset_of_page(2), Some(2.0 * 643.0));
}

#[test]
fn mixed_page_sizes_stack_by_their_own_aspect() {
    // A landscape page between portrait ones takes only its own height.
    let layout = PageLayout::new(
        &[(595.0, 842.0), (842.0, 595.0), (595.0, 842.0)],
        595.0,
        SPACING,
        false,
    );
    let portrait = 842.0 + 60.0;
    let landscape = 595.0 * (595.0 / 842.0) + 60.0;
    let second = layout.vertical_offset_of_page(1).unwrap();
    assert!((second - portrait).abs() < 0.01, "{second}");
    let third = layout.vertical_offset_of_page(2).unwrap();
    assert!((third - (portrait + landscape)).abs() < 0.01, "{third}");
    assert!((layout.max_display_height() - 842.0).abs() < 0.01);
}
