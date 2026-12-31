#[test]
fn japanese_font_is_embedded() {
    let font = include_bytes!("../../../fonts/NotoSansJP-VF.ttf");
    assert!(font.len() > 1_000_000);
    assert_eq!(font[0..4], [0x00, 0x01, 0x00, 0x00]);
}
