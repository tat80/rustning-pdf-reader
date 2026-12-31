use super::*;

#[test]
fn progress_shows_only_while_committed_with_no_hits_and_unfinished() {
    // Idle: nothing committed.
    assert!(!search_progress_visible(false, 0, false));
    // Committed, first results not yet in: shown.
    assert!(search_progress_visible(true, 0, false));
    // First hit arrives: hidden, the counter takes over.
    assert!(!search_progress_visible(true, 1, false));
    assert!(!search_progress_visible(true, 5, false));
    // Finished with hits: hidden.
    assert!(!search_progress_visible(false, 3, true));
    // Finished with zero hits: hidden, the zero-result display takes over.
    assert!(!search_progress_visible(false, 0, true));
}

#[test]
fn a_new_commit_shows_the_progress_again_after_a_finished_search() {
    // Finished search with hits, then a new commit clears hits and finished.
    assert!(!search_progress_visible(false, 2, true));
    assert!(search_progress_visible(true, 0, false));
    // Streaming hits for the new search hide it again, then it stays hidden until the next commit.
    assert!(!search_progress_visible(true, 1, false));
}

#[test]
fn progress_label_is_absent_until_a_report_arrives() {
    assert_eq!(search_progress_label(Language::Japanese, None), None);
    assert_eq!(search_progress_label(Language::English, None), None);
}

#[test]
fn progress_label_names_the_page_being_searched() {
    let first = Some(SearchProgress {
        page_index: 0,
        total_pages: 240,
    });
    assert_eq!(
        search_progress_label(Language::Japanese, first).as_deref(),
        Some("検索中: 1 / 240 ページ")
    );
    assert_eq!(
        search_progress_label(Language::English, first).as_deref(),
        Some("Searching: page 1 of 240")
    );
}

#[test]
fn stale_progress_does_not_overwrite_the_current_search() {
    let report = |page_index| SearchProgress {
        page_index,
        total_pages: 10,
    };
    let mut stored = None;
    // Search 2 is committed; search 1's report arrives late and is ignored.
    accept_search_progress(&mut stored, 2, 1, report(7));
    assert_eq!(stored, None);
    // Search 2's own report is stored.
    accept_search_progress(&mut stored, 2, 2, report(3));
    assert_eq!(stored, Some(report(3)));
    // A late report from search 1 must not replace it.
    accept_search_progress(&mut stored, 2, 1, report(8));
    assert_eq!(stored, Some(report(3)));
    // A new commit (id 3) clears nothing by itself, but the cleared state stays empty for old ids.
    stored = None;
    accept_search_progress(&mut stored, 3, 2, report(9));
    assert_eq!(stored, None);
}

#[test]
fn stepping_moves_through_hits_and_wraps_at_both_ends() {
    assert_eq!(step_index(0, 3, true), 1);
    assert_eq!(step_index(1, 3, true), 2);
    assert_eq!(
        step_index(2, 3, true),
        0,
        "next wraps from the last hit to the first"
    );
    assert_eq!(
        step_index(0, 3, false),
        2,
        "previous wraps from the first hit to the last"
    );
    assert_eq!(step_index(2, 3, false), 1);
    assert_eq!(step_index(0, 1, true), 0, "a single hit stays put");
    assert_eq!(step_index(0, 1, false), 0);
}
