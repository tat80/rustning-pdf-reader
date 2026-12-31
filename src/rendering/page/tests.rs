use super::*;
use crate::rendering::load_progress::READ_SHARE;

#[test]
fn rendered_width_matches_requested_width() {
    for page_width in [595.276_f32, 612.0, 841.89, 419.53, 396.0, 720.0] {
        for target_width in 1..=1600 {
            let scale = render_scale(target_width, page_width);
            let rendered = (page_width * scale) as u16;
            assert_eq!(usize::from(rendered), target_width, "page {page_width}");
        }
    }
}

/// A 200x300 page with a red rectangle (PDF coords x 20..70, y 30..90 from the bottom).
fn red_rect_pdf() -> Pdf {
    let content = "1 0 0 rg 20 30 50 60 re f";
    let objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R >>".to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    Pdf::new(crate::test_pdf::pdf_from_objects(&objects)).expect("test PDF opens")
}

#[test]
fn tile_render_matches_the_same_region_of_a_full_render() {
    let pdf = red_rect_pdf();
    let cache = RenderCache::new();
    let page = &pdf.pages()[0];
    let scale = render_scale(400, 200.0);
    let full = hayro::render(
        page,
        &cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    assert_eq!((full.width(), full.height()), (400, 600));
    // Tile crossing the rectangle's corner: rect is at image x 40..140, y 420..540.
    let spec = TileSpec {
        full_width: 400,
        full_height: 600,
        x: 100,
        y: 500,
        width: 120,
        height: 90,
    };
    let (rgba, _) = render_tile(&pdf, &cache, 0, spec).expect("tile renders");
    assert_eq!(rgba.len(), spec.width * spec.height * 4);
    let full_data = full.data_as_u8_slice();
    let mut differing = 0usize;
    for row in 0..spec.height {
        for col in 0..spec.width {
            let tile_px = &rgba[(row * spec.width + col) * 4..][..4];
            let full_px = &full_data[((spec.y + row) * 400 + spec.x + col) * 4..][..4];
            if tile_px != full_px {
                differing += 1;
            }
        }
    }
    assert!(
        differing * 100 < spec.width * spec.height,
        "{differing} of {} pixels differ from the full render crop",
        spec.width * spec.height
    );
    // The tile's top-left is inside the red rectangle, its bottom-right is white page.
    assert_eq!(&rgba[..4], &[255, 0, 0, 255]);
    assert_eq!(&rgba[rgba.len() - 4..], &[255, 255, 255, 255]);
}

#[test]
fn read_progress_from_another_generation_is_dropped() {
    let mut app = PdfReaderApp {
        generation: 7,
        ..PdfReaderApp::default()
    };
    assert_eq!(app.load_progress.update(0.0, true, false), Some(0.0));
    // A complete read of generation 6 would move the bar to READ_SHARE if it were not dropped.
    app.apply_read_progress(6, 1, 1000, 1000, true);
    assert_eq!(app.load_progress.update(0.0, true, false), Some(0.0));
    app.apply_read_progress(7, 1, 500, 1000, false);
    let fraction = app.load_progress.update(0.0, true, false).expect("visible");
    assert!((fraction - READ_SHARE * 0.5).abs() < 1e-6);
}

#[test]
fn gives_up_on_page_after_max_render_attempts() {
    let mut app = PdfReaderApp::default();
    for _ in 1..MAX_RENDER_ATTEMPTS {
        app.record_render_failure(4, "test");
        assert!(!app.unrenderable_pages.contains(&4));
    }
    app.record_render_failure(4, "test");
    assert!(app.unrenderable_pages.contains(&4));
    assert!(!app.unrenderable_pages.contains(&3));
}

#[test]
fn renders_fixture_first_page_when_available() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/dummy-document.pdf"
    );
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("skipping: {path} not found (tests/fixtures is git-ignored)");
        return;
    };
    let pdf = Pdf::new(bytes).expect("fixture should open");
    let cache = RenderCache::new();
    let (width, height, compressed, _, _) =
        render_page(&pdf, &cache, 0, 800, None).expect("first page should render");
    assert_eq!(width, 800);
    assert!(height > 0);
    assert_ne!(compressed.len(), 0);
}
