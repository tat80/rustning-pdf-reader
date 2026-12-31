use super::*;

fn sample() -> SessionState {
    SessionState {
        paths: vec![PathBuf::from("/docs/a.pdf"), PathBuf::from("/docs/b=c.pdf")],
        position: 12.25,
        zoom: 1.5,
        rotation_quarters: 1,
        horizontal: true,
    }
}

#[test]
fn session_text_round_trips() {
    let state = sample();
    assert_eq!(SessionState::parse(&state.to_text()), Some(state));
}

#[test]
fn parse_skips_junk_and_requires_a_path() {
    assert_eq!(SessionState::parse("position=3.5\nzoom=2\n"), None);
    let parsed = SessionState::parse("junk line\nposition=-4\nzoom=nan\npath=/x.pdf\n")
        .expect("one path is enough");
    assert_eq!(parsed.position, 0.0);
    assert_eq!(parsed.zoom, 1.0);
    assert_eq!(parsed.paths, vec![PathBuf::from("/x.pdf")]);
}
