use super::*;
use crate::test_pdf::{page_objects, pdf_from_objects};
use hayro::hayro_syntax::Pdf;

/// Three pages, an outline with a sibling, a nested child, a URI entry, and a UTF-16 title.
fn outlined_pdf() -> Vec<u8> {
    let mut objects = page_objects(3);
    objects[0] = "<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R >>".to_string();
    objects.extend([
        "<< /Type /Outlines /First 7 0 R /Last 9 0 R /Count 4 >>".to_string(),
        "<< /Title (Intro) /Parent 6 0 R /Next 8 0 R /Dest [3 0 R /Fit] >>".to_string(),
        "<< /Title (Middle) /Parent 6 0 R /Prev 7 0 R /Next 9 0 R /First 10 0 R /Last 10 0 R /A << /S /GoTo /D [4 0 R /XYZ 0 300 0] >> >>".to_string(),
        "<< /Title (External) /Parent 6 0 R /Prev 8 0 R /A << /S /URI /URI (https://example.com) >> >>".to_string(),
        "<< /Title <FEFF30423044> /Parent 8 0 R /Dest [5 0 R /XYZ 0 300 0] >>".to_string(),
    ]);
    pdf_from_objects(&objects)
}

fn app_with_toc(bytes: &[u8]) -> PdfReaderApp {
    let pdf = Pdf::new(bytes.to_vec()).expect("test PDF should open");
    let mut app = PdfReaderApp {
        page_sizes: vec![(200.0, 300.0); pdf.pages().len()],
        any_document_loaded: true,
        toc: crate::text::outline::collect_toc(&pdf),
        toc_open: true,
        ..Default::default()
    };
    app.current_page = 0;
    app
}

/// One frame of the TOC window; `events` are the input for that frame.
fn toc_frame(app: &mut PdfReaderApp, ctx: &egui::Context, events: Vec<egui::Event>) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        let ctx = ui.ctx().clone();
        app.toc_window(&ctx);
    });
    output.textures_delta.clear();
}

/// Clicks the centre of TOC row `index`: hover in one frame, press and release in the next two.
fn click_toc_row(app: &mut PdfReaderApp, ctx: &egui::Context, index: usize) {
    toc_frame(app, ctx, Vec::new());
    let rect = ctx
        .read_response(toc_row_id(index))
        .expect("TOC row should be laid out")
        .rect;
    let pos = rect.center();
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    toc_frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
    toc_frame(app, ctx, vec![press(true)]);
    toc_frame(app, ctx, vec![press(false)]);
}

#[test]
fn clicking_a_row_jumps_to_its_page_and_keeps_the_window_open() {
    let bytes = outlined_pdf();
    let mut app = app_with_toc(&bytes);
    let ctx = egui::Context::default();

    click_toc_row(&mut app, &ctx, 1);
    assert_eq!(app.current_page, 1);
    assert_eq!(app.scroll.position, 1.0);
    assert!(app.toc_open);
}

#[test]
fn nested_row_jumps_like_top_level_rows() {
    let bytes = outlined_pdf();
    let mut app = app_with_toc(&bytes);
    let ctx = egui::Context::default();

    click_toc_row(&mut app, &ctx, 2);
    assert_eq!(app.current_page, 2);
    assert_eq!(app.scroll.position, 2.0);
}

/// Three pages; "Mid" points halfway down page 2 (`/XYZ 0 150 0`), "Plain" at page 3 with `/Fit`.
fn mid_page_pdf() -> Vec<u8> {
    let mut objects = page_objects(3);
    objects[0] = "<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R >>".to_string();
    objects.extend([
        "<< /Type /Outlines /First 7 0 R /Last 8 0 R /Count 2 >>".to_string(),
        "<< /Title (Mid) /Parent 6 0 R /Next 8 0 R /Dest [4 0 R /XYZ 0 150 0] >>".to_string(),
        "<< /Title (Plain) /Parent 6 0 R /Prev 7 0 R /Dest [5 0 R /Fit] >>".to_string(),
    ]);
    pdf_from_objects(&objects)
}

#[test]
fn row_with_mid_page_destination_lands_inside_the_page() {
    let bytes = mid_page_pdf();
    let mut app = app_with_toc(&bytes);
    // Navigation centres on the point, so the layout and view size must be known as in a real frame.
    app.rebuild_layout(400.0);
    app.last_view_size = (400.0, 300.0);
    let ctx = egui::Context::default();

    click_toc_row(&mut app, &ctx, 0);
    assert_eq!(app.current_page, 1);
    assert!(
        app.scroll.position > 1.0 && app.scroll.position < 2.0,
        "expected a position inside page 2, got {}",
        app.scroll.position
    );
    assert!(app.toc_open);
}

#[test]
fn row_without_position_still_lands_at_the_page_start() {
    let bytes = mid_page_pdf();
    let mut app = app_with_toc(&bytes);
    app.rebuild_layout(400.0);
    app.last_view_size = (400.0, 300.0);
    let ctx = egui::Context::default();

    click_toc_row(&mut app, &ctx, 1);
    assert_eq!(app.current_page, 2);
    assert_eq!(app.scroll.position, 2.0);
}

#[test]
fn toc_position_share_converts_pdf_top_to_a_share_from_the_top() {
    let mut app = PdfReaderApp {
        page_sizes: vec![(200.0, 300.0)],
        ..Default::default()
    };
    assert_eq!(
        app.toc_position_share(0, Some(0.0), Some(300.0)),
        Some((0.0, 0.0))
    );
    assert_eq!(
        app.toc_position_share(0, Some(100.0), Some(150.0)),
        Some((0.5, 0.5))
    );
    assert_eq!(
        app.toc_position_share(0, None, Some(75.0)),
        Some((0.5, 0.75))
    );
    assert_eq!(
        app.toc_position_share(0, Some(400.0), Some(-30.0)),
        Some((1.0, 1.0))
    );
    assert_eq!(app.toc_position_share(0, None, None), None);
    assert_eq!(app.toc_position_share(1, None, Some(10.0)), None);
    app.page_sizes[0] = (200.0, 0.0);
    assert_eq!(app.toc_position_share(0, None, Some(10.0)), None);
}

#[test]
fn row_without_destination_does_not_jump() {
    let bytes = outlined_pdf();
    let mut app = app_with_toc(&bytes);
    let ctx = egui::Context::default();
    app.current_page = 1;
    app.scroll.position = 1.0;

    click_toc_row(&mut app, &ctx, 3);
    assert_eq!(app.current_page, 1);
    assert_eq!(app.scroll.position, 1.0);
    assert!(app.toc_open);
}
