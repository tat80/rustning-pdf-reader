use super::*;

/// 白地に細い黒い線と文字状の塊を置いた、テキストページ風の画像。
fn text_like(width: usize, height: usize) -> Vec<u8> {
    let mut rgba = [255_u8, 255, 255, 255].repeat(width * height);
    for y in (20..height).step_by(40) {
        for x in 10..width - 10 {
            let index = (y * width + x) * 4;
            rgba[index..index + 3].fill(0);
        }
    }
    for y in 30..height / 2 {
        for x in (40..width / 3).step_by(12) {
            let index = (y * width + x) * 4;
            rgba[index..index + 3].fill(20);
        }
    }
    rgba
}

/// 滑らかな階調に画素ごとのノイズを重ねた、写真風の画像。
fn photo_like(width: usize, height: usize) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(width * height * 4);
    let mut seed: u32 = 0x1234_5678;
    for y in 0..height {
        for x in 0..width {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 27) as i32 - 16;
            let r = (x * 255 / width) as i32 + noise;
            let g = (y * 255 / height) as i32 + noise;
            let b = ((x + y) * 127 / (width + height)) as i32 + 60 + noise;
            rgba.extend_from_slice(&[
                r.clamp(0, 255) as u8,
                g.clamp(0, 255) as u8,
                b.clamp(0, 255) as u8,
                255,
            ]);
        }
    }
    rgba
}

fn mean_absolute_error(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let total: u64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    total as f64 / a.len() as f64
}

#[test]
fn text_like_page_stays_lz4_and_roundtrips_exactly() {
    let (width, height) = (300, 400);
    let rgba = text_like(width, height);
    let page = CompressedPage::compress(&rgba, width, height);
    assert!(matches!(page, CompressedPage::Lz4(_)));
    assert!(page.len() * LOSSY_TRIGGER_RATIO < rgba.len());
    assert_eq!(page.decode_rgba(width, height).unwrap(), rgba);
}

#[test]
fn photo_like_page_is_stored_as_jpeg_and_decodes_close_to_original() {
    let (width, height) = (320, 240);
    let rgba = photo_like(width, height);
    let lz4_len = compress_prepend_size(&rgba).len();
    assert!(
        lz4_len * LOSSY_TRIGGER_RATIO >= rgba.len(),
        "LZ4 should be poor here"
    );

    let page = CompressedPage::compress(&rgba, width, height);
    assert!(matches!(page, CompressedPage::Jpeg(_)), "got {page:?}");
    assert!(page.len() < lz4_len);

    let decoded = page.decode_rgba(width, height).unwrap();
    assert_eq!(decoded.len(), rgba.len());
    let mae = mean_absolute_error(&rgba, &decoded);
    assert!(mae < 4.0, "mean absolute error too large: {mae}");
}

#[test]
fn lossy_form_that_is_not_smaller_keeps_lz4() {
    let (width, height) = (320, 240);
    let rgba = photo_like(width, height);
    let lz4 = compress_prepend_size(&rgba);
    let mut tried = false;
    let page = CompressedPage::compress_with(&rgba, width, height, |_, _, _| {
        tried = true;
        Some(vec![0; lz4.len()])
    });
    assert!(
        tried,
        "the lossy codec should be tried for a poorly compressing page"
    );
    assert_eq!(page, CompressedPage::Lz4(lz4.into()));
}

#[test]
fn lossy_codec_failure_keeps_lz4() {
    let (width, height) = (320, 240);
    let rgba = photo_like(width, height);
    let page = CompressedPage::compress_with(&rgba, width, height, |_, _, _| None);
    assert!(matches!(page, CompressedPage::Lz4(_)));
}

#[test]
fn non_opaque_page_skips_lossy_codec() {
    let (width, height) = (320, 240);
    let mut rgba = photo_like(width, height);
    rgba[3] = 128;
    let page = CompressedPage::compress_with(&rgba, width, height, |_, _, _| {
        panic!("lossy codec must not run for translucent pages")
    });
    assert!(matches!(page, CompressedPage::Lz4(_)));
}

#[test]
fn corrupt_jpeg_entry_decodes_to_error_without_panicking() {
    let page = CompressedPage::Jpeg(vec![0xFF, 0xD8, 0x00, 0x01, 0x02].into());
    assert!(page.decode_rgba(16, 16).is_err());
}

#[test]
fn jpeg_size_mismatch_is_an_error() {
    let rgba = photo_like(64, 32);
    let page = CompressedPage::compress(&rgba, 64, 32);
    assert!(matches!(page, CompressedPage::Jpeg(_)));
    assert!(page.decode_rgba(32, 64).is_err());
}
#[test]
fn pinned_lz4_keeps_photo_like_page_lossless() {
    let (width, height) = (320, 400);
    let rgba = photo_like(width, height);
    let page = CompressedPage::compress_pinned(&rgba, width, height, Some(PageCodec::Lz4));
    assert_eq!(page.codec(), PageCodec::Lz4);
    assert_eq!(page.decode_rgba(width, height).unwrap(), rgba);
}

#[test]
fn pinned_jpeg_keeps_text_like_page_lossy() {
    let (width, height) = (320, 400);
    let rgba = text_like(width, height);
    let page = CompressedPage::compress_pinned(&rgba, width, height, Some(PageCodec::Jpeg));
    assert_eq!(page.codec(), PageCodec::Jpeg);
    let decoded = page.decode_rgba(width, height).unwrap();
    assert_eq!(decoded.len(), rgba.len());
}
