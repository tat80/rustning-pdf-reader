use super::*;

#[test]
fn fraction_starts_at_zero_and_treats_negative_time_as_zero() {
    assert_eq!(load_fraction(0.0), 0.0);
    assert_eq!(load_fraction(-3.0), 0.0);
}

#[test]
fn fraction_grows_monotonically() {
    // Strictly growing over the first 10 s; later steps are below f32 resolution, so only non-decreasing.
    let mut previous = load_fraction(0.0);
    for step in 1..=2000 {
        let current = load_fraction(step as f64 * 0.005);
        assert!(current >= previous, "shrinking at step {step}");
        if step <= 200 {
            assert!(current > previous, "not growing at step {step}");
        }
        previous = current;
    }
    for secs in [20.0, 100.0, 1.0e6] {
        assert!(load_fraction(secs) >= previous);
        previous = load_fraction(secs);
    }
}

#[test]
fn fraction_is_capped_and_approaches_the_cap() {
    for secs in [0.1, 1.0, 10.0] {
        assert!(load_fraction(secs) < LOAD_CAP);
    }
    // Huge times may round up to the cap in f32, but never above it.
    assert!(load_fraction(1.0e6) <= LOAD_CAP);
    // After 10 time constants the gap to the cap is e^-10 of the cap, far below 0.001.
    assert!((LOAD_CAP - load_fraction(20.0)).abs() < 0.001);
    assert!(load_fraction(1.0e6) <= LOAD_CAP);
}

#[test]
fn fraction_matches_the_stated_curve_at_one_time_constant() {
    let expected = LOAD_CAP * (1.0 - (-1.0f32).exp());
    assert!((load_fraction(LOAD_TIME_CONSTANT_SECS) - expected).abs() < 1e-6);
}

#[test]
fn read_phase_is_exact_at_the_start_middle_and_end() {
    assert_eq!(two_phase_target(0.0, None), 0.0);
    assert!((two_phase_target(0.5, None) - READ_SHARE / 2.0).abs() < 1e-6);
    assert_eq!(two_phase_target(1.0, None), READ_SHARE);
}

#[test]
fn read_phase_clamps_fractions_outside_the_file() {
    assert_eq!(two_phase_target(-0.5, None), 0.0);
    assert_eq!(two_phase_target(1.5, None), READ_SHARE);
    assert_eq!(read_fraction(2000, 1000), 1.0);
    assert_eq!(read_fraction(0, 0), 1.0);
    assert!((read_fraction(250, 1000) - 0.25).abs() < 1e-6);
}

#[test]
fn parse_phase_starts_at_the_read_share_and_respects_the_cap() {
    assert_eq!(two_phase_target(1.0, Some(0.0)), READ_SHARE);
    assert_eq!(two_phase_target(1.0, Some(-1.0)), READ_SHARE);
    for secs in [0.1, 1.0, 10.0, 1.0e6] {
        let target = two_phase_target(1.0, Some(secs));
        assert!(
            (READ_SHARE..=PARSE_CAP).contains(&target),
            "{secs}s -> {target}"
        );
    }
    assert!(two_phase_target(1.0, Some(1.0e6)) <= PARSE_CAP);
    assert!((PARSE_CAP - two_phase_target(1.0, Some(20.0))).abs() < 0.001);
}

#[test]
fn two_phase_target_is_monotonic_across_the_phase_boundary() {
    let mut previous = 0.0;
    for step in 0..=1000 {
        let target = two_phase_target(step as f32 / 1000.0, None);
        assert!(target >= previous, "read phase shrinks at {step}");
        previous = target;
    }
    for step in 0..=2000 {
        let target = two_phase_target(1.0, Some(step as f64 * 0.01));
        assert!(target >= previous, "parse phase shrinks at {step}");
        previous = target;
    }
}

#[test]
fn bar_follows_the_read_then_eases_to_the_parse_cap() {
    let mut progress = LoadProgress::default();
    assert_eq!(progress.update(0.0, true, false), Some(0.0));
    progress.report_read(0, 4000, false);
    progress.report_read(1000, 4000, false);
    let halfway = progress.update(0.3, true, false).expect("visible");
    assert!((halfway - READ_SHARE / 4.0).abs() < 1e-6);
    progress.report_read(4000, 4000, true);
    // The read ended at 0.3 s on the frame clock; the parse eases from READ_SHARE from there.
    let parse_start = progress.update(0.4, true, false).expect("visible");
    assert!((parse_start - READ_SHARE).abs() < 1e-6);
    let later = progress.update(4.4, true, false).expect("visible");
    assert!(later > parse_start && later <= PARSE_CAP);
    assert_eq!(progress.update(5.0, false, true), Some(1.0));
}

#[test]
fn a_late_small_report_never_pulls_the_bar_back() {
    let mut progress = LoadProgress::default();
    progress.update(0.0, true, false);
    progress.report_read(4000, 4000, true);
    let high = progress.update(3.0, true, false).expect("visible");
    // A stray report with less data must not move the fill backwards.
    progress.report_read(10, 4000, false);
    assert_eq!(progress.update(3.1, true, false), Some(high));
}

#[test]
fn without_read_reports_the_fill_is_the_time_only_fallback() {
    let mut progress = LoadProgress::default();
    progress.update(0.0, true, false);
    let later = progress.update(2.0, true, false).expect("visible");
    assert!((later - load_fraction(2.0)).abs() < 1e-6);
    assert!(later < LOAD_CAP);
}

#[test]
fn bar_is_hidden_until_an_open_is_in_flight() {
    let mut progress = LoadProgress::default();
    assert_eq!(progress.update(0.0, false, false), None);
}

#[test]
fn bar_grows_while_in_flight_from_the_first_frame_seen() {
    let mut progress = LoadProgress::default();
    assert_eq!(progress.update(5.0, true, false), Some(0.0));
    let later = progress.update(7.0, true, false).expect("visible");
    assert!((later - load_fraction(2.0)).abs() < 1e-6);
}

#[test]
fn loaded_document_completes_to_full_then_disappears() {
    let mut progress = LoadProgress::default();
    progress.update(0.0, true, false);
    progress.update(1.0, true, false);
    assert_eq!(progress.update(1.5, false, true), Some(1.0));
    assert_eq!(
        progress.update(1.5 + FINISH_SECS / 2.0, false, true),
        Some(1.0)
    );
    assert_eq!(progress.update(1.5 + FINISH_SECS + 0.01, false, true), None);
    assert_eq!(progress.update(3.0, false, true), None);
}

#[test]
fn error_or_password_prompt_hides_the_bar_at_once() {
    let mut progress = LoadProgress::default();
    progress.update(0.0, true, false);
    assert_eq!(progress.update(0.5, false, false), None);
}

#[test]
fn a_new_open_starts_the_ease_again() {
    let mut progress = LoadProgress::default();
    progress.update(0.0, true, false);
    progress.update(4.0, false, false);
    assert_eq!(progress.update(10.0, true, false), Some(0.0));
}
