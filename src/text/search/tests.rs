use super::*;
use std::time::Duration;

fn glyph(ch: char, left: f32) -> PageChar {
    glyph_at(ch, left, 0.0)
}

fn glyph_at(ch: char, left: f32, top: f32) -> PageChar {
    PageChar {
        ch,
        rect: Some([left, top, left + 10.0, top + 12.0]),
    }
}

#[test]
fn matches_case_insensitively_and_across_virtual_spaces() {
    let chars = insert_virtual_spaces(vec![
        glyph('H', 0.0),
        glyph('i', 10.0),
        glyph_at('T', 0.0, 20.0),
        glyph_at('o', 10.0, 20.0),
    ]);
    let needle: Vec<char> = "hi to".chars().collect();
    let matches = find_matches(&chars, &needle, false);
    assert_eq!(matches.len(), 1);
}

#[test]
fn match_case_distinguishes_letter_case() {
    let chars = vec![glyph('H', 0.0), glyph('i', 10.0)];
    let lower: Vec<char> = "hi".chars().collect();
    let exact: Vec<char> = "Hi".chars().collect();
    assert_eq!(find_matches(&chars, &lower, true).len(), 0);
    assert_eq!(find_matches(&chars, &exact, true).len(), 1);
}

#[test]
fn merges_rects_on_the_same_line_only() {
    let same_line = merge_line_rects(vec![[0.0, 0.0, 10.0, 12.0], [10.0, 0.0, 20.0, 12.0]]);
    assert_eq!(same_line, vec![[0.0, 0.0, 20.0, 12.0]]);
    let next_line = merge_line_rects(vec![[0.0, 0.0, 10.0, 12.0], [0.0, 20.0, 10.0, 32.0]]);
    assert_eq!(next_line.len(), 2);
}

/// Glyphs laid out left to right on one line, one character per glyph.
fn line(text: &str) -> Vec<PageChar> {
    text.chars()
        .enumerate()
        .map(|(index, ch)| glyph(ch, index as f32 * 10.0))
        .collect()
}

fn count(chars: &[PageChar], query: &str, match_case: bool) -> usize {
    find_matches(chars, &needle_for(query, match_case), match_case).len()
}

#[test]
fn case_toggle_changes_counts_on_mixed_case_text() {
    let chars = line("Pdf PDF pdf");
    assert_eq!(count(&chars, "pdf", false), 3);
    assert_eq!(count(&chars, "PDF", false), 3);
    assert_eq!(count(&chars, "pdf", true), 1);
    assert_eq!(count(&chars, "PDF", true), 1);
    assert_eq!(count(&chars, "Pdf", true), 1);
    assert_eq!(count(&chars, "pDF", true), 0);
}

#[test]
fn final_sigma_matches_in_both_directions_when_case_is_ignored() {
    // Page text has word-final sigma as Σ/σ; the query may use any case or final form.
    let chars = line("ΟΔΟΣ οδος");
    assert_eq!(count(&chars, "ΟΔΟΣ", false), 2);
    assert_eq!(count(&chars, "οδος", false), 2);
    assert_eq!(count(&chars, "ΟΔΟΣ", true), 1);
    assert_eq!(count(&chars, "οδος", true), 1);
}

#[test]
fn japanese_matches_identically_in_both_modes() {
    let chars = line("日本語のテキスト");
    for match_case in [false, true] {
        assert_eq!(count(&chars, "テキスト", match_case), 1);
        assert_eq!(count(&chars, "日本語", match_case), 1);
        assert_eq!(count(&chars, "テキストX", match_case), 0);
    }
    let mixed = line("PDFの検索");
    assert_eq!(count(&mixed, "pdfの検索", false), 1);
    assert_eq!(count(&mixed, "pdfの検索", true), 0);
    assert_eq!(count(&mixed, "PDFの検索", true), 1);
}

/// Writes a Helvetica PDF with one line of text per page. Page `i` is object `4 + 2 * i`.
fn sample_pdf(pages: &[&str]) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            (0..pages.len())
                .map(|i| format!("{} 0 R", 4 + 2 * i))
                .collect::<Vec<_>>()
                .join(" "),
            pages.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_string(),
    ];
    for (i, text) in pages.iter().enumerate() {
        let content = format!("BT /F1 24 Tf 72 700 Td ({text}) Tj ET");
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            5 + 2 * i
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A generated PDF opened through the real text thread. The file is removed on drop.
struct Sample {
    session: TextSession,
    path: PathBuf,
    next_id: u64,
}

impl Sample {
    fn open(name: &str, pages: &[&str]) -> Self {
        let path =
            std::env::temp_dir().join(format!("search-test-{}-{name}.pdf", std::process::id()));
        std::fs::write(&path, sample_pdf(pages)).unwrap();
        let session = open_session(vec![(path.clone(), None)], egui::Context::default());
        Self {
            session,
            path,
            next_id: 1,
        }
    }

    /// Runs one search through the text thread and returns the hits it reports.
    fn search(&mut self, query: &str, match_case: bool) -> Vec<SearchHit> {
        self.search_with_progress(query, match_case).0
    }

    /// Like `search`, and also returns the progress reports that came before `Finished`, in arrival order.
    fn search_with_progress(
        &mut self,
        query: &str,
        match_case: bool,
    ) -> (Vec<SearchHit>, Vec<SearchProgress>) {
        let search_id = self.next_id;
        self.next_id += 1;
        self.session
            .requests
            .send(TextRequest::Search(SearchRequest {
                search_id,
                query: query.to_string(),
                match_case,
            }))
            .unwrap();
        let mut progress = Vec::new();
        loop {
            let event = self
                .session
                .events
                .recv_timeout(Duration::from_secs(30))
                .expect("the text thread answers the search");
            match event {
                SearchEvent::Progress {
                    search_id: id,
                    progress: report,
                } if id == search_id => progress.push(report),
                SearchEvent::Finished {
                    search_id: id,
                    hits,
                } if id == search_id => {
                    return (hits, progress);
                }
                SearchEvent::Unavailable => panic!("the sample PDF could not be read"),
                _ => {}
            }
        }
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn hit_pages(hits: &[SearchHit]) -> Vec<usize> {
    hits.iter().map(|hit| hit.page_index).collect()
}

#[test]
fn document_search_finds_hits_in_page_order() {
    let mut sample = Sample::open(
        "hits",
        &["PDF reader pdf PDF Pdf", "Nothing here", "pdf again"],
    );
    let hits = sample.search("pdf", false);
    assert_eq!(hit_pages(&hits), vec![0, 0, 0, 0, 2]);
    assert!(hits.iter().all(|hit| !hit.rects.is_empty()));
    assert!(sample.search("absent", false).is_empty());
}

#[test]
fn search_reports_increasing_pages_before_finished() {
    let mut sample = Sample::open("progress", &["PDF one", "two pdf", "three", "four pdf"]);
    let (hits, progress) = sample.search_with_progress("pdf", false);
    assert_eq!(hit_pages(&hits), vec![0, 1, 3]);
    // One report per page, counted from the first page, each with the same total.
    let pages: Vec<usize> = progress.iter().map(|report| report.page_index).collect();
    assert_eq!(pages, vec![0, 1, 2, 3]);
    assert!(progress.iter().all(|report| report.total_pages == 4));
    // A second search reports its own pages again from the start.
    let (_, again) = sample.search_with_progress("absent", false);
    assert_eq!(again.first().map(|report| report.page_index), Some(0));
    assert_eq!(again.len(), 4);
}

#[test]
fn document_search_reruns_with_the_new_case_sensitivity() {
    let mut sample = Sample::open(
        "case",
        &["PDF reader pdf PDF Pdf", "Nothing here", "pdf again"],
    );
    // Same session, as when the toggle re-runs the current query.
    assert_eq!(sample.search("PDF", false).len(), 5);
    assert_eq!(sample.search("PDF", true).len(), 2);
    assert_eq!(sample.search("pdf", true).len(), 2);
    assert_eq!(sample.search("Pdf", true).len(), 1);
    assert_eq!(hit_pages(&sample.search("pdf", true)), vec![0, 2]);
    // Toggling back restores the case-insensitive count.
    assert_eq!(sample.search("pdf", false).len(), 5);
    assert_eq!(sample.search("READER", false).len(), 1);
    assert_eq!(sample.search("READER", true).len(), 0);
}
#[test]
fn search_and_page_requests_span_two_documents() {
    let dir = std::env::temp_dir();
    let path_a = dir.join(format!("search-test-{}-two-a.pdf", std::process::id()));
    let path_b = dir.join(format!("search-test-{}-two-b.pdf", std::process::id()));
    std::fs::write(&path_a, sample_pdf(&["alpha one", "alpha two"])).unwrap();
    std::fs::write(
        &path_b,
        sample_pdf(&["beta three", "beta four", "beta five"]),
    )
    .unwrap();
    let session = open_session(
        vec![(path_a.clone(), None), (path_b.clone(), None)],
        egui::Context::default(),
    );
    // "beta" only exists in the second document; its pages are global 2, 3, 4.
    session
        .requests
        .send(TextRequest::Search(SearchRequest {
            search_id: 1,
            query: "beta".to_string(),
            match_case: false,
        }))
        .unwrap();
    let mut progress = Vec::new();
    let hits = loop {
        match session
            .events
            .recv_timeout(Duration::from_secs(30))
            .expect("the text thread answers the search")
        {
            SearchEvent::Progress {
                progress: report, ..
            } => progress.push(report),
            SearchEvent::Finished { hits, .. } => break hits,
            SearchEvent::Unavailable => panic!("the sample PDFs could not be read"),
            _ => {}
        }
    };
    assert_eq!(hit_pages(&hits), vec![2, 3, 4]);
    // Progress covers the whole set: five pages, counted globally.
    assert_eq!(progress.len(), 5);
    assert_eq!(
        progress
            .last()
            .map(|report| (report.page_index, report.total_pages)),
        Some((4, 5))
    );
    // A page request for the second document's first page answers with the global index.
    session.requests.send(TextRequest::Page(2)).unwrap();
    loop {
        match session
            .events
            .recv_timeout(Duration::from_secs(30))
            .expect("the text thread answers the page request")
        {
            SearchEvent::PageChars {
                page_index, chars, ..
            } => {
                assert_eq!(page_index, 2);
                let text: String = chars.iter().map(|page_char| page_char.ch).collect();
                assert!(text.contains("beta"), "unexpected page text: {text}");
                assert!(text.contains("three"), "unexpected page text: {text}");
                break;
            }
            SearchEvent::Unavailable => panic!("the sample PDFs could not be read"),
            _ => {}
        }
    }
    let _ = std::fs::remove_file(&path_a);
    let _ = std::fs::remove_file(&path_b);
}
