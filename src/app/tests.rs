use super::*;

fn entry(id: u64, state: DocState) -> DocEntry {
    DocEntry {
        id,
        path: PathBuf::from(format!("doc{id}.pdf")),
        password: None,
        state,
    }
}

fn loaded(id: u64, pages: usize, toc_pages: &[Option<usize>]) -> DocEntry {
    entry(
        id,
        DocState::Loaded {
            sizes: vec![(100.0, 100.0); pages],
            toc: toc_pages
                .iter()
                .map(|page| TocEntry {
                    title: String::new(),
                    depth: 0,
                    page_index: *page,
                    dest_left: None,
                    dest_top: None,
                })
                .collect(),
        },
    )
}

fn session_state(paths: Vec<PathBuf>, position: f32) -> crate::session::SessionState {
    crate::session::SessionState {
        paths,
        position,
        zoom: 1.5,
        rotation_quarters: 1,
        horizontal: false,
    }
}

#[test]
fn pending_session_waits_for_its_page_then_applies() {
    let mut app = PdfReaderApp {
        documents: vec![entry(1, DocState::Queued)],
        session_pending: Some(session_state(vec![PathBuf::from("doc1.pdf")], 5.5)),
        ..Default::default()
    };
    app.apply_pending_session();
    assert!(app.session_pending.is_some(), "page 5 does not exist yet");

    app.documents = vec![loaded(1, 10, &[])];
    app.page_sizes = vec![(100.0, 100.0); 10];
    app.any_document_loaded = true;
    app.apply_pending_session();
    assert!(app.session_pending.is_none());
    assert_eq!(app.scroll.position, 5.5);
    assert_eq!(app.view_rotation.quarter_turns(), 1);
}

#[test]
fn pending_session_clamps_to_the_last_page_once_all_documents_resolved() {
    let mut app = PdfReaderApp {
        documents: vec![loaded(1, 3, &[]), entry(2, DocState::Failed)],
        page_sizes: vec![(100.0, 100.0); 3],
        any_document_loaded: true,
        session_pending: Some(session_state(vec![PathBuf::from("doc1.pdf")], 9.75)),
        ..Default::default()
    };
    app.apply_pending_session();
    assert!(app.session_pending.is_none());
    assert!((app.scroll.position - 2.999).abs() < 0.001);
}

#[test]
fn restore_drops_files_that_no_longer_exist() {
    let mut app = PdfReaderApp::default();
    app.restore_from_state(session_state(
        vec![PathBuf::from("/definitely/not/here.pdf")],
        3.0,
    ));
    assert!(app.documents.is_empty());
    assert!(app.session_pending.is_none());
    assert!(app.session_tracking);
}

#[test]
fn track_session_writes_set_changes_at_once_and_positions_once_settled() {
    let path =
        std::env::temp_dir().join(format!("tat-pdf-reader-session-{}.pdf", std::process::id()));
    std::fs::write(&path, b"%PDF-1.4 fake").expect("temp file written");
    let mut app = PdfReaderApp {
        session_tracking: true,
        documents: vec![entry(1, DocState::Queued)],
        ..Default::default()
    };
    app.documents[0].path = path.clone();
    app.track_session();
    let saved = app.session_saved.clone().expect("set change saved at once");
    assert_eq!(saved.paths, vec![path.clone()]);

    app.scroll.position = 4.25;
    app.track_session();
    assert_eq!(app.session_saved.as_ref().map(|s| s.position), Some(0.0));
    app.session_changed_at =
        Some(std::time::Instant::now() - SESSION_SAVE_DELAY - Duration::from_secs(1));
    app.track_session();
    assert_eq!(app.session_saved.as_ref().map(|s| s.position), Some(4.25));

    crate::session::clear();
    let _ = std::fs::remove_file(path);
}

#[test]
fn entry_offsets_skip_failed_and_unloaded_entries() {
    let entries = vec![
        loaded(1, 3, &[]),
        entry(2, DocState::Failed),
        loaded(3, 2, &[]),
        entry(4, DocState::Queued),
    ];
    assert_eq!(entry_offset(&entries, 0), 0);
    assert_eq!(entry_offset(&entries, 2), 3);
    assert_eq!(entry_offset(&entries, 3), 5);
    assert_eq!(entry_for_page(&entries, 0), Some(1));
    assert_eq!(entry_for_page(&entries, 2), Some(1));
    assert_eq!(entry_for_page(&entries, 3), Some(3));
    assert_eq!(entry_for_page(&entries, 4), Some(3));
    assert_eq!(entry_for_page(&entries, 5), None);
}

#[test]
fn merged_toc_shifts_pages_by_each_documents_offset() {
    let entries = vec![
        loaded(1, 3, &[Some(0), Some(2)]),
        entry(2, DocState::Failed),
        loaded(3, 2, &[Some(1), None]),
    ];
    let pages: Vec<Option<usize>> = merged_toc(&entries)
        .iter()
        .map(|item| item.page_index)
        .collect();
    assert_eq!(pages, vec![Some(0), Some(2), Some(4), None]);
    assert_eq!(merged_page_sizes(&entries).len(), 5);
}

#[test]
fn recognizes_pdf_extensions_case_insensitively() {
    assert!(is_pdf_path(Path::new("document.pdf")));
    assert!(is_pdf_path(Path::new("document.PDF")));
    assert!(!is_pdf_path(Path::new("document.txt")));
    assert!(!is_pdf_path(Path::new("document")));
}

#[test]
fn repaint_is_only_scheduled_after_active_input() {
    assert_eq!(repaint_delay(true), Duration::from_millis(16));
    assert_eq!(repaint_delay(false), Duration::ZERO);
}

#[test]
fn pointer_motion_alone_is_not_active_input() {
    let hover = [egui::Event::PointerMoved(egui::pos2(10.0, 10.0))];
    let none = egui::Vec2::ZERO;
    assert!(!is_active_input(&[], none, false, false));
    assert!(!is_active_input(&hover, none, false, false));
    assert!(!is_active_input(
        &[egui::Event::MouseMoved(egui::vec2(1.0, 0.0))],
        none,
        false,
        false,
    ));
    // Dragging with a held button keeps the follow-up frame.
    assert!(is_active_input(&hover, none, false, true));
    // Held button without any event does not keep the app busy.
    assert!(!is_active_input(&[], none, false, true));
    // Clicks, keys, wheel and dropped files are active.
    assert!(is_active_input(
        &[egui::Event::PointerGone],
        none,
        false,
        false,
    ));
    assert!(is_active_input(&hover, egui::vec2(0.0, 3.0), false, false));
    assert!(is_active_input(&hover, none, true, false));
}
