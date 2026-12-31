use super::*;
use crate::test_pdf::{page_objects, pdf_from_objects};
use crate::text::search::{SearchEvent, open_session};
use hayro::hayro_syntax::Pdf;
use std::time::Duration;

/// Page 1 (object 3) with `annots` in its `/Annots`; objects 5 and up are the annotations, in order.
/// Page 2 is object 4 and is the target of the internal links. Pages are 200 x 300 points.
fn annotated_objects(annots: &[&str]) -> Vec<String> {
    let mut objects = page_objects(2);
    objects[0] =
        "<< /Type /Catalog /Pages 2 0 R /Dests << /chapter [4 0 R /XYZ 0 100 0] >> >>".to_string();
    let refs: Vec<String> = (0..annots.len())
        .map(|i| format!("{} 0 R", 5 + i))
        .collect();
    objects[2] = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Annots [{}] >>",
        refs.join(" ")
    );
    objects.extend(annots.iter().map(|annot| annot.to_string()));
    objects
}

fn links_of(objects: &[String]) -> Vec<PageLink> {
    let pdf = Pdf::new(pdf_from_objects(objects)).expect("test PDF should open");
    let context = OutlineContext::new(&pdf).expect("test PDF has a catalog");
    let pages = pdf.pages();
    extract_page_links(pages.first().expect("page 1"), &context)
}

fn uri(url: &str) -> LinkTarget {
    LinkTarget::Uri(url.to_string())
}

fn dest(page_index: usize, left: Option<f32>, top: Option<f32>) -> LinkTarget {
    LinkTarget::Dest(Destination {
        page_index,
        left,
        top,
    })
}

#[test]
fn uri_and_destination_links_are_extracted_in_annotation_order() {
    let links = links_of(&annotated_objects(&[
        // URI action: rect [10 20 60 40] flips to top-left [10 260 60 280] on a 300-high page.
        "<< /Type /Annot /Subtype /Link /Rect [10 20 60 40] /A << /S /URI /URI (https://example.com/a) >> >>",
        // GoTo action with /XYZ: the page-2 position (left 0, top 150).
        "<< /Type /Annot /Subtype /Link /Rect [100 200 150 230] /A << /S /GoTo /D [4 0 R /XYZ 0 150 0] >> >>",
        // Named destination in /Dest, resolved through the catalog's /Dests.
        "<< /Type /Annot /Subtype /Link /Rect [0 0 50 50] /Dest (chapter) >>",
        // Explicit /Dest with /Fit: a page but no position.
        "<< /Type /Annot /Subtype /Link /Rect [120 10 180 30] /Dest [4 0 R /Fit] >>",
        // mailto is opened like http.
        "<< /Type /Annot /Subtype /Link /Rect [120 40 180 60] /A << /S /URI /URI (mailto:hello@example.com) >> >>",
    ]));
    assert_eq!(
        links,
        vec![
            PageLink {
                rect: [10.0, 260.0, 60.0, 280.0],
                target: uri("https://example.com/a"),
            },
            PageLink {
                rect: [100.0, 70.0, 150.0, 100.0],
                target: dest(1, Some(0.0), Some(150.0)),
            },
            PageLink {
                rect: [0.0, 250.0, 50.0, 300.0],
                target: dest(1, Some(0.0), Some(100.0)),
            },
            PageLink {
                rect: [120.0, 270.0, 180.0, 290.0],
                target: dest(1, None, None),
            },
            PageLink {
                rect: [120.0, 240.0, 180.0, 260.0],
                target: uri("mailto:hello@example.com"),
            },
        ]
    );
}

#[test]
fn malformed_and_unsupported_annotations_are_skipped() {
    let links = links_of(&annotated_objects(&[
        // Other schemes are ignored silently.
        "<< /Type /Annot /Subtype /Link /Rect [1 1 2 2] /A << /S /URI /URI (javascript:alert(1)) >> >>",
        "<< /Type /Annot /Subtype /Link /Rect [1 1 2 2] /A << /S /URI /URI (ftp://example.com) >> >>",
        // A JavaScript action has no destination either.
        "<< /Type /Annot /Subtype /Link /Rect [1 1 2 2] /A << /S /JavaScript /JS (app.alert(1)) >> >>",
        // Not a link.
        "<< /Type /Annot /Subtype /Text /Rect [1 1 20 20] /Dest [4 0 R /Fit] >>",
        // Rect with three numbers, and a zero-width rect.
        "<< /Type /Annot /Subtype /Link /Rect [1 2 3] /Dest [4 0 R /Fit] >>",
        "<< /Type /Annot /Subtype /Link /Rect [5 5 5 20] /Dest [4 0 R /Fit] >>",
        // A non-numeric rect entry.
        "<< /Type /Annot /Subtype /Link /Rect [1 (x) 3 4] /Dest [4 0 R /Fit] >>",
        // A destination on a page that is not in the document.
        "<< /Type /Annot /Subtype /Link /Rect [1 1 5 5] /Dest [99 0 R /Fit] >>",
        // A URI action without a /URI string.
        "<< /Type /Annot /Subtype /Link /Rect [1 1 5 5] /A << /S /URI >> >>",
        // A link with no target at all.
        "<< /Type /Annot /Subtype /Link /Rect [1 1 5 5] >>",
        "<< /Type /Annot /Subtype /Link /Rect [30 30 60 60] /Dest [4 0 R /Fit] >>",
    ]));
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].rect, [30.0, 240.0, 60.0, 270.0]);
}

#[test]
fn page_without_annots_has_no_links() {
    let links = links_of(&page_objects(2));
    assert!(links.is_empty());
}

#[test]
fn rect_flips_from_bottom_left_origin_to_top_left() {
    // Flipping y on a 300-high page: y' = 300 - y.
    let flip = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 300.0]);
    assert_eq!(
        page_rect([10.0, 20.0, 60.0, 40.0], flip),
        Some([10.0, 260.0, 60.0, 280.0])
    );
}

#[test]
fn rect_follows_the_transform_for_rotated_pages() {
    // Swapping x and y turns a 50 x 20 rect into a 20 x 50 one.
    let swap = Affine::new([0.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
    assert_eq!(
        page_rect([10.0, 20.0, 60.0, 40.0], swap),
        Some([20.0, 10.0, 40.0, 60.0])
    );
}

#[test]
fn empty_or_non_finite_rects_are_rejected() {
    let flip = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 300.0]);
    assert_eq!(page_rect([5.0, 5.0, 5.0, 20.0], flip), None);
    assert_eq!(page_rect([f32::NAN, 0.0, 1.0, 1.0], flip), None);
}

#[test]
fn rect_is_read_with_the_crop_box_offset_applied() {
    // The displayed page is the crop box [5 50 200 250] (195 x 200): x' = x - 5 and y' = 250 - y.
    let mut objects = annotated_objects(&[
        "<< /Type /Annot /Subtype /Link /Rect [10 60 60 90] /A << /S /URI /URI (https://example.com) >> >>",
    ]);
    objects[2] = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /CropBox [5 50 200 250] /Annots [5 0 R] >>"
        .to_string();
    let pdf = Pdf::new(pdf_from_objects(&objects)).expect("test PDF should open");
    let context = OutlineContext::new(&pdf).expect("test PDF has a catalog");
    let pages = pdf.pages();
    let page = pages.first().expect("page 1");
    assert_eq!(page.render_dimensions(), (195.0, 200.0));
    let links = extract_page_links(page, &context);
    assert_eq!(links[0].rect, [5.0, 160.0, 55.0, 190.0]);
}

#[test]
fn rect_on_a_rotated_page_uses_the_displayed_dimensions() {
    let mut objects = annotated_objects(&[
        "<< /Type /Annot /Subtype /Link /Rect [10 20 60 40] /A << /S /URI /URI (https://example.com) >> >>",
    ]);
    objects[2] =
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Rotate 90 /Annots [5 0 R] >>"
            .to_string();
    let pdf = Pdf::new(pdf_from_objects(&objects)).expect("test PDF should open");
    let context = OutlineContext::new(&pdf).expect("test PDF has a catalog");
    let pages = pdf.pages();
    let page = pages.first().expect("page 1");
    let (width, height) = page.render_dimensions();
    assert_eq!((width, height), (300.0, 200.0));
    let [left, top, right, bottom] = extract_page_links(page, &context)[0].rect;
    // The 50 x 20 rect turns into 20 x 50 on the displayed page, inside its bounds.
    assert!((right - left - 20.0).abs() < 1e-3);
    assert!((bottom - top - 50.0).abs() < 1e-3);
    assert!(left >= 0.0 && top >= 0.0 && right <= width && bottom <= height);
}

#[test]
fn only_http_https_and_mailto_uris_are_openable() {
    assert_eq!(
        openable_uri("https://example.com/a?b=c"),
        Some("https://example.com/a?b=c".to_string())
    );
    assert_eq!(
        openable_uri("  HTTP://Example.com  "),
        Some("HTTP://Example.com".to_string())
    );
    assert_eq!(
        openable_uri("mailto:hello@example.com"),
        Some("mailto:hello@example.com".to_string())
    );
    for rejected in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "ftp://example.com",
        "intent://example",
        "https://",
        "mailto:",
        "https://example.com/\nX",
        "",
    ] {
        assert_eq!(openable_uri(rejected), None, "{rejected:?} should not open");
    }
}

#[test]
fn overlapping_links_go_to_the_one_drawn_last() {
    let links = vec![
        PageLink {
            rect: [0.0, 0.0, 100.0, 100.0],
            target: uri("https://first.example"),
        },
        PageLink {
            rect: [40.0, 40.0, 60.0, 60.0],
            target: uri("https://second.example"),
        },
    ];
    // Inside both: the later one (drawn on top) wins.
    assert_eq!(
        link_at(&links, [50.0, 50.0]).map(|link| &link.target),
        Some(&uri("https://second.example"))
    );
    // Only inside the first.
    assert_eq!(
        link_at(&links, [10.0, 10.0]).map(|link| &link.target),
        Some(&uri("https://first.example"))
    );
}

#[test]
fn hit_test_counts_edges_as_inside_and_misses_outside() {
    let links = vec![PageLink {
        rect: [10.0, 20.0, 30.0, 40.0],
        target: uri("https://example.com"),
    }];
    assert!(link_at(&links, [10.0, 20.0]).is_some());
    assert!(link_at(&links, [30.0, 40.0]).is_some());
    assert!(link_at(&links, [9.9, 30.0]).is_none());
    assert!(link_at(&links, [20.0, 40.1]).is_none());
    assert!(link_at(&[], [20.0, 30.0]).is_none());
}

#[test]
fn text_thread_sends_links_with_each_page_of_text() {
    // Page 1 has a link, page 2 (object 4) has none. Both pages answer with their text data and their links.
    let objects = annotated_objects(&[
        "<< /Type /Annot /Subtype /Link /Rect [10 20 60 40] /A << /S /URI /URI (https://example.com) >> >>",
    ]);
    let path = std::env::temp_dir().join(format!("links-test-{}.pdf", std::process::id()));
    std::fs::write(&path, pdf_from_objects(&objects)).unwrap();
    let session = open_session(vec![(path.clone(), None)], egui::Context::default());
    for page_index in [0usize, 1] {
        session
            .requests
            .send(TextRequest::Page(page_index))
            .unwrap();
    }
    let mut counts = HashMap::default();
    while counts.len() < 2 {
        match session
            .events
            .recv_timeout(Duration::from_secs(30))
            .expect("the text thread answers each page")
        {
            SearchEvent::PageChars {
                page_index, links, ..
            } => {
                counts.insert(page_index, links.len());
            }
            SearchEvent::Unavailable => panic!("the test PDF could not be read"),
            SearchEvent::Finished { .. } | SearchEvent::Progress { .. } => {}
        }
    }
    let _ = std::fs::remove_file(&path);
    assert_eq!(counts, [(0, 1), (1, 0)].into_iter().collect());
}
