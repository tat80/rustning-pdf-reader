use super::*;
use crate::test_pdf::{page_objects, pdf_from_objects};

#[test]
fn decodes_utf16_and_utf8_pdf_text_strings() {
    assert_eq!(decode_pdf_text(&[0xFE, 0xFF, 0x30, 0x42]), "あ");
    assert_eq!(decode_pdf_text(&[0xEF, 0xBB, 0xBF, b'a']), "a");
    assert_eq!(decode_pdf_text(b"Intro"), "Intro");
}

/// Three pages with an outline: a top-level entry, a nested child, and an external link.
fn outlined_objects() -> Vec<String> {
    let mut objects = page_objects(3);
    objects[0] = "<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R >>".to_string();
    objects.extend([
        "<< /Type /Outlines /First 7 0 R /Last 9 0 R /Count 4 >>".to_string(),
        "<< /Title (Intro) /Parent 6 0 R /Next 8 0 R /Dest [3 0 R /Fit] >>".to_string(),
        "<< /Title (Middle) /Parent 6 0 R /Prev 7 0 R /Next 9 0 R /First 10 0 R /Last 10 0 R /A << /S /GoTo /D [4 0 R /XYZ 0 300 0] >> >>".to_string(),
        "<< /Title (External) /Parent 6 0 R /Prev 8 0 R /A << /S /URI /URI (https://example.com) >> >>".to_string(),
        "<< /Title <FEFF30423044> /Parent 8 0 R /Dest [5 0 R /XYZ 0 300 0] >>".to_string(),
    ]);
    objects
}

fn toc_of(objects: &[String]) -> Vec<TocEntry> {
    let bytes = pdf_from_objects(objects);
    let pdf = Pdf::new(bytes).expect("test PDF should open");
    collect_toc(&pdf)
}

#[test]
fn outline_yields_titles_depths_and_destination_pages() {
    let toc = toc_of(&outlined_objects());
    let summary: Vec<(&str, usize, Option<usize>)> = toc
        .iter()
        .map(|entry| (entry.title.as_str(), entry.depth, entry.page_index))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("Intro", 0, Some(0)),
            ("Middle", 0, Some(1)),
            ("あい", 1, Some(2)),
            ("External", 0, None),
        ]
    );
    // Intro is /Fit (no position); Middle and あい are /XYZ 0 300 0 (left 0, top 300).
    let positions: Vec<(Option<f32>, Option<f32>)> = toc
        .iter()
        .map(|entry| (entry.dest_left, entry.dest_top))
        .collect();
    assert_eq!(
        positions,
        vec![
            (None, None),
            (Some(0.0), Some(300.0)),
            (Some(0.0), Some(300.0)),
            (None, None),
        ]
    );
}

#[test]
fn named_destinations_resolve_through_dests_and_name_tree() {
    let mut objects = page_objects(3);
    objects[0] =
        "<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R /Dests 9 0 R /Names 10 0 R >>".to_string();
    objects.extend([
        "<< /Type /Outlines /First 7 0 R /Last 8 0 R /Count 2 >>".to_string(),
        "<< /Title (Dict dest) /Parent 6 0 R /Next 8 0 R /Dest (chap2) >>".to_string(),
        "<< /Title (Tree dest) /Parent 6 0 R /Prev 7 0 R /Dest /chap3 >>".to_string(),
        "<< /chap2 [4 0 R /Fit] >>".to_string(),
        "<< /Dests 11 0 R >>".to_string(),
        "<< /Kids [12 0 R] >>".to_string(),
        "<< /Limits [(chap3) (chap3)] /Names [(chap3) 13 0 R] >>".to_string(),
        "[5 0 R /Fit]".to_string(),
    ]);
    let toc = toc_of(&objects);
    let pages: Vec<Option<usize>> = toc.iter().map(|entry| entry.page_index).collect();
    assert_eq!(pages, vec![Some(1), Some(2)]);
}

#[test]
fn destination_positions_follow_the_fit_type() {
    let dests = [
        "[3 0 R /XYZ null null 0]",
        "[4 0 R /XYZ 10 20 0]",
        "[4 0 R /FitH 150]",
        "[4 0 R /FitBH 150]",
        "[4 0 R /FitR 1 2 3 4]",
        "[4 0 R /Fit]",
        "[4 0 R /FitV 5]",
        "[4 0 R /FitH null]",
        "[4 0 R /XYZ (abc) 20 0]",
        "[4 0 R /XYZ 10]",
        "[4 0 R /Bogus 1 2]",
        "(chapter)",
    ];
    let mut objects = page_objects(3);
    objects[0] = "<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R /Dests << /chapter [4 0 R /XYZ 0 100 0] >> >>"
        .to_string();
    let last = 7 + dests.len() - 1;
    objects.push("<< /Type /Outlines /First 7 0 R /Last 18 0 R /Count 12 >>".to_string());
    for (index, dest) in dests.iter().enumerate() {
        let id = 7 + index;
        let prev = if index > 0 {
            format!("/Prev {} 0 R ", id - 1)
        } else {
            String::new()
        };
        let next = if id < last {
            format!("/Next {} 0 R ", id + 1)
        } else {
            String::new()
        };
        objects.push(format!(
            "<< /Title (T{index}) /Parent 6 0 R {prev}{next}/Dest {dest} >>"
        ));
    }
    let toc = toc_of(&objects);
    let positions: Vec<(Option<f32>, Option<f32>)> = toc
        .iter()
        .map(|entry| (entry.dest_left, entry.dest_top))
        .collect();
    assert_eq!(
        positions,
        vec![
            (None, None),
            (Some(10.0), Some(20.0)),
            (None, Some(150.0)),
            (None, Some(150.0)),
            (Some(1.0), Some(4.0)),
            (None, None),
            (None, None),
            (None, None),
            (None, Some(20.0)),
            (Some(10.0), None),
            (None, None),
            (Some(0.0), Some(100.0)),
        ]
    );
}

#[test]
fn pdf_without_outline_has_empty_toc() {
    let toc = toc_of(&page_objects(2));
    assert!(toc.is_empty());
}
