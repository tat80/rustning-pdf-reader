use super::*;
use crate::app::{PdfReaderApp, ScrollMode};
use crate::scrolling::layout::{PageLayout, PageSpacing};

const ALL_TURNS: [ViewRotation; 4] = [
    ViewRotation { quarter_turns: 0 },
    ViewRotation { quarter_turns: 1 },
    ViewRotation { quarter_turns: 2 },
    ViewRotation { quarter_turns: 3 },
];

const SPACING: PageSpacing = PageSpacing {
    vertical_top: 24.0,
    label_row: 24.0,
    vertical_bottom: 12.0,
    horizontal_margin: 24.0,
};

fn assert_close(a: egui::Pos2, b: egui::Pos2) {
    assert!((a - b).length() < 1e-3, "{a:?} != {b:?}");
}

#[test]
fn clockwise_steps_through_all_four_turns() {
    let mut turn = ViewRotation::NONE;
    let mut seen = Vec::new();
    for _ in 0..5 {
        seen.push(turn.quarter_turns);
        turn = turn.clockwise();
    }
    assert_eq!(seen, [0, 1, 2, 3, 0]);
}

#[test]
fn display_size_swaps_on_odd_turns_only() {
    for rotation in ALL_TURNS {
        let expected = if rotation.swaps_axes() {
            (842.0, 595.0)
        } else {
            (595.0, 842.0)
        };
        assert_eq!(
            rotation.display_size((595.0, 842.0)),
            expected,
            "{rotation:?}"
        );
    }
}

#[test]
fn display_size_at_width_keeps_width_and_uses_the_displayed_aspect() {
    let portrait = (595.0, 842.0);
    let (unturned_width, unturned_height) =
        ViewRotation::NONE.display_size_at_width(portrait, 400.0);
    assert_eq!(unturned_width, 400.0);
    assert!((unturned_height - 400.0 * 842.0 / 595.0).abs() < 1e-3);
    let turned = ViewRotation::NONE.clockwise();
    let (width, height) = turned.display_size_at_width(portrait, 400.0);
    assert_eq!(width, 400.0);
    assert!((height - 400.0 * 595.0 / 842.0).abs() < 1e-3);
}

#[test]
fn page_x_extent_is_the_unturned_width_on_screen() {
    let portrait = (595.0, 842.0);
    assert_eq!(
        ViewRotation::NONE.page_x_extent_at_width(portrait, 400.0),
        400.0
    );
    let turned = ViewRotation::NONE.clockwise();
    // On 90 degrees the page's x axis is the displayed height.
    assert!((turned.page_x_extent_at_width(portrait, 400.0) - 400.0 * 595.0 / 842.0).abs() < 1e-3);
    let half = ViewRotation::NONE.clockwise().clockwise();
    assert_eq!(half.page_x_extent_at_width(portrait, 400.0), 400.0);
}

#[test]
fn layout_at_a_quarter_turn_uses_swapped_sizes() {
    let sizes = effective_page_sizes(&[(595.0, 842.0); 3], ViewRotation::NONE.clockwise());
    assert_eq!(sizes, vec![(842.0, 595.0); 3]);
    let layout = PageLayout::new(&sizes, 595.0, SPACING, false);
    // Each page is 595 wide and 595 * 595 / 842 high, so the rows are shorter than unturned ones.
    let (width, height) = layout.display_size(0).unwrap();
    assert_eq!(width, 595.0);
    assert!((height - 595.0 * 595.0 / 842.0).abs() < 1e-3);
    let unturned = PageLayout::new(&[(595.0, 842.0); 3], 595.0, SPACING, false);
    assert!(layout.content_size().1 < unturned.content_size().1);
    // A half turn keeps the unturned layout.
    let half = effective_page_sizes(
        &[(595.0, 842.0); 3],
        ViewRotation::NONE.clockwise().clockwise(),
    );
    assert_eq!(
        PageLayout::new(&half, 595.0, SPACING, false).content_size(),
        unturned.content_size()
    );
}

#[test]
fn corners_follow_clockwise_rotation() {
    let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(100.0, 200.0));
    let pdf = (100.0, 200.0);
    // Unturned: top-left stays top-left.
    assert_close(
        ViewRotation::NONE.pdf_to_screen([0.0, 0.0], pdf, rect),
        egui::pos2(10.0, 20.0),
    );
    // One quarter turn clockwise: the top-left corner moves to the top-right corner of the displayed page.
    let turned = ViewRotation::NONE.clockwise();
    let display = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(200.0, 100.0));
    assert_close(
        turned.pdf_to_screen([0.0, 0.0], pdf, display),
        egui::pos2(210.0, 20.0),
    );
    assert_close(
        turned.pdf_to_screen([100.0, 0.0], pdf, display),
        egui::pos2(210.0, 120.0),
    );
    let half = turned.clockwise();
    assert_close(
        half.pdf_to_screen([0.0, 0.0], pdf, rect),
        egui::pos2(110.0, 220.0),
    );
    let three = half.clockwise();
    assert_close(
        three.pdf_to_screen([0.0, 0.0], pdf, display),
        egui::pos2(10.0, 120.0),
    );
}

#[test]
fn point_round_trips_for_all_four_turns() {
    let pdf = (612.0, 792.0);
    for rotation in ALL_TURNS {
        let (w, h) = rotation.display_size(pdf);
        let rect = egui::Rect::from_min_size(egui::pos2(33.0, 7.0), egui::vec2(w * 0.5, h * 0.5));
        for point in [[0.0, 0.0], [612.0, 792.0], [100.0, 650.0], [400.0, 13.5]] {
            let screen = rotation.pdf_to_screen(point, pdf, rect);
            assert!(
                rect.expand(1e-3).contains(screen),
                "{rotation:?} {point:?} -> {screen:?}"
            );
            let back = rotation.screen_to_pdf_unclamped(screen, rect, pdf);
            assert!(
                (back[0] - point[0]).abs() < 1e-2 && (back[1] - point[1]).abs() < 1e-2,
                "{rotation:?} {point:?} -> {back:?}"
            );
        }
    }
}

#[test]
fn points_outside_the_displayed_page_stay_outside_after_mapping() {
    let pdf = (100.0, 200.0);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(50.0, 100.0));
    // Left of the displayed page on a quarter turn: the unturned page's bottom edge is passed, so y goes past 200.
    let turned = ViewRotation::NONE.clockwise();
    let back = turned.screen_to_pdf_unclamped(egui::pos2(-10.0, 50.0), rect, pdf);
    assert!(
        (back[0] - 50.0).abs() < 1e-3 && (back[1] - 240.0).abs() < 1e-3,
        "{back:?}"
    );
}

#[test]
fn rect_round_trips_for_all_four_turns() {
    let pdf = (612.0, 792.0);
    let rect_pdf = [72.0, 100.0, 200.0, 140.0];
    for rotation in ALL_TURNS {
        let (w, h) = rotation.display_size(pdf);
        let display = egui::Rect::from_min_size(egui::pos2(5.0, 9.0), egui::vec2(w, h) * 0.75);
        let screen = rotation.pdf_rect_to_screen(rect_pdf, pdf, display);
        assert!(display.expand(1e-3).contains_rect(screen), "{rotation:?}");
        // The mapped rect has the displayed orientation: wide on 0 and 180 degrees, tall on 90 and 270.
        let (long, short) = (128.0 * 0.75, 40.0 * 0.75);
        let (expected_w, expected_h) = if rotation.swaps_axes() {
            (short, long)
        } else {
            (long, short)
        };
        assert!((screen.width() - expected_w).abs() < 1e-3, "{rotation:?}");
        assert!((screen.height() - expected_h).abs() < 1e-3, "{rotation:?}");
        // Mapping each corner back returns the original page rect.
        let inverse_a = rotation.screen_to_pdf_unclamped(screen.min, display, pdf);
        let inverse_b = rotation.screen_to_pdf_unclamped(screen.max, display, pdf);
        let back = [
            inverse_a[0].min(inverse_b[0]),
            inverse_a[1].min(inverse_b[1]),
            inverse_a[0].max(inverse_b[0]),
            inverse_a[1].max(inverse_b[1]),
        ];
        for (got, want) in back.iter().zip(rect_pdf) {
            assert!((got - want).abs() < 1e-2, "{rotation:?} {back:?}");
        }
    }
}

/// Twenty A4 pages shown in the vertical layout, as the view tests set them up.
fn vertical_app() -> PdfReaderApp {
    let mut app = PdfReaderApp {
        page_sizes: vec![(595.0, 842.0); 20],
        any_document_loaded: true,
        scroll_mode: ScrollMode::Vertical,
        last_page_width: 563.0,
        ..Default::default()
    };
    app.rebuild_layout(563.0);
    app
}

/// One frame of the vertical page view in an 800 by 600 window, with a 700 by 600 page area.
fn draw_frame(app: &mut PdfReaderApp, ctx: &egui::Context) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            app.last_view_size = (700.0, 600.0);
            let ctx = ui.ctx().clone();
            app.show_vertical_pages(&ctx, ui, 700.0, 563.0);
        });
    });
    output.textures_delta.clear();
}

/// Index of the page under the middle of the view, from the layout and the scroll offset.
fn page_at_view_centre(app: &PdfReaderApp) -> usize {
    let middle = app.scroll.offset + app.last_view_size.1 * 0.5;
    (0..app.layout.page_count())
        .rposition(|page| {
            app.layout
                .vertical_offset_of_page(page)
                .is_some_and(|start| start <= middle)
        })
        .unwrap_or(0)
}

#[test]
fn turning_the_view_keeps_the_page_at_the_view_centre() {
    let mut app = vertical_app();
    let ctx = egui::Context::default();
    app.scroll.jump_to(5.4);
    for _ in 0..4 {
        draw_frame(&mut app, &ctx);
    }
    let before = page_at_view_centre(&app);
    assert_eq!(before, 5);

    app.rotate_view_clockwise();
    assert_eq!(app.view_rotation.quarter_turns, 1);
    // The turned layout shows each page at its swapped height.
    let (_, turned_height) = app.layout.display_size(0).unwrap();
    assert!((turned_height - 563.0 * 595.0 / 842.0).abs() < 1e-3);
    for _ in 0..4 {
        draw_frame(&mut app, &ctx);
    }
    assert_eq!(page_at_view_centre(&app), before);

    // A full turn comes back to the unturned layout.
    for _ in 0..3 {
        app.rotate_view_clockwise();
    }
    assert_eq!(app.view_rotation, ViewRotation::NONE);
    let (_, unturned_height) = app.layout.display_size(0).unwrap();
    assert!((unturned_height - 563.0 * 842.0 / 595.0).abs() < 1e-3);
}

#[test]
fn turning_a_landscape_document_deep_in_keeps_the_centre_page() {
    // Landscape pages turned to portrait grow taller, so deep in the
    // document the anchored offset lies past the bounds egui measured
    // for the unturned layout. The anchor must wait for the turned
    // layout to be drawn, like a one-shot zoom, or egui clamps the
    // offset and the view lands pages too far back.
    let mut app = PdfReaderApp {
        page_sizes: vec![(842.0, 595.0); 33],
        any_document_loaded: true,
        scroll_mode: ScrollMode::Vertical,
        last_page_width: 563.0,
        ..Default::default()
    };
    app.rebuild_layout(563.0);
    let ctx = egui::Context::default();
    app.scroll.jump_to(24.0);
    for _ in 0..4 {
        draw_frame(&mut app, &ctx);
    }
    assert_eq!(page_at_view_centre(&app), 24);

    app.rotate_view_clockwise();
    for _ in 0..4 {
        draw_frame(&mut app, &ctx);
    }
    assert_eq!(page_at_view_centre(&app), 24);
}

#[test]
fn rotating_without_a_document_only_turns_the_view() {
    let mut app = PdfReaderApp::default();
    app.rotate_view_clockwise();
    assert_eq!(app.view_rotation.quarter_turns, 1);
    assert!(app.scroll.pinch.is_none());
}

#[test]
fn page_mesh_puts_each_texture_corner_where_the_page_point_is_drawn() {
    // The mesh and the point mapping must agree, or the image and the selection/link hit-tests would disagree.
    let pdf = (612.0, 792.0);
    let rect = egui::Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(300.0, 400.0));
    for rotation in ALL_TURNS {
        let mesh = rotation.page_mesh(egui::TextureId::Managed(0), rect);
        assert_eq!(mesh.indices, vec![0, 1, 2, 0, 2, 3]);
        for vertex in &mesh.vertices {
            let (u, v) = (vertex.uv.x, vertex.uv.y);
            let expected = rotation.pdf_to_screen([u * pdf.0, v * pdf.1], pdf, rect);
            assert_close(vertex.pos, expected);
        }
    }
}

#[test]
fn share_mapping_round_trips_for_all_four_turns() {
    for rotation in ALL_TURNS {
        for share in [(0.0, 0.0), (0.25, 0.1), (1.0, 1.0), (0.7, 0.33)] {
            let display = rotation.pdf_share_to_display(share);
            let back = rotation.display_to_pdf_share(display);
            assert!(
                (back.0 - share.0).abs() < 1e-6 && (back.1 - share.1).abs() < 1e-6,
                "{rotation:?} {share:?} -> {display:?} -> {back:?}"
            );
        }
    }
}

#[test]
fn tile_mesh_corners_land_on_the_covered_page_points() {
    let pdf = (612.0, 792.0);
    let shares = (0.25, 0.1, 0.75, 0.6);
    for rotation in ALL_TURNS {
        // The rect has the displayed aspect, as in the view.
        let (w, h) = rotation.display_size(pdf);
        let rect = egui::Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(w, h) * 0.5);
        let mesh = rotation.tile_mesh(egui::TextureId::Managed(0), rect, shares);
        for vertex in &mesh.vertices {
            let (u, v) = (vertex.uv.x, vertex.uv.y);
            let share = (
                shares.0 + u * (shares.2 - shares.0),
                shares.1 + v * (shares.3 - shares.1),
            );
            let expected = rotation.pdf_to_screen([share.0 * pdf.0, share.1 * pdf.1], pdf, rect);
            assert_close(vertex.pos, expected);
        }
    }
    // Full shares reproduce the page mesh.
    let rect = egui::Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(306.0, 396.0));
    let full =
        ViewRotation::NONE.tile_mesh(egui::TextureId::Managed(0), rect, (0.0, 0.0, 1.0, 1.0));
    let page = ViewRotation::NONE.page_mesh(egui::TextureId::Managed(0), rect);
    for (a, b) in full.vertices.iter().zip(&page.vertices) {
        assert_close(a.pos, b.pos);
        assert_eq!(a.uv, b.uv);
    }
}

#[test]
fn share_mapping_follows_the_turn() {
    // Top-left of the unturned page is the top-right of the displayed one on a quarter turn.
    assert_eq!(
        ViewRotation::NONE.pdf_share_to_display((0.25, 0.1)),
        (0.25, 0.1)
    );
    let turned = ViewRotation::NONE.clockwise();
    let (x, y) = turned.pdf_share_to_display((0.25, 0.1));
    assert!((x - 0.9).abs() < 1e-6 && (y - 0.25).abs() < 1e-6, "{x} {y}");
    let half = turned.clockwise();
    assert_eq!(half.pdf_share_to_display((0.25, 0.1)), (0.75, 0.9));
}
