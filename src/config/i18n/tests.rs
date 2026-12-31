use super::*;

#[test]
fn language_text_roundtrips() {
    for language in [Language::Japanese, Language::English] {
        assert_eq!(Language::from_text(language.to_text()), Some(language));
    }
    assert_eq!(Language::from_text("fr"), None);
}
