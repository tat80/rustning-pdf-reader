use super::*;

#[test]
fn formats_bytes_as_megabytes_with_one_decimal() {
    assert_eq!(format_mb(0), "0.0 MB");
    assert_eq!(format_mb(1024 * 1024), "1.0 MB");
    assert_eq!(format_mb(1024 * 1024 * 3 / 2), "1.5 MB");
    assert_eq!(format_mb(100 * 1024 * 1024 + 512 * 1024), "100.5 MB");
}

#[test]
fn formats_usage_against_limit() {
    let limit = 200 * 1024 * 1024;
    assert_eq!(format_usage(12 * 1024 * 1024, limit), "12.0 MB / 200.0 MB");
    assert_eq!(format_usage(0, 0), "0.0 MB / 0.0 MB");
}

#[test]
fn slot_label_shows_one_based_page_or_idle() {
    assert_eq!(slot_label(Some(0)), "1");
    assert_eq!(slot_label(Some(11)), "12");
    assert_eq!(slot_label(None), "idle");
}

#[test]
fn codec_label_marks_undecided_pages() {
    assert_eq!(codec_label(None), "未決定");
    assert_eq!(codec_label(Some(PageCodec::Lz4)), "LZ4");
    assert_eq!(codec_label(Some(PageCodec::Jpeg)), "JPEG");
}

#[test]
fn timing_label_lists_only_measured_stages() {
    assert_eq!(timing_label(None), None);
    assert_eq!(timing_label(Some(&StageTimings::default())), None);
    let timings = StageTimings {
        render_ms: Some(812),
        compress_ms: Some(96),
        decode_ms: None,
        display_ms: None,
        tile_ms: None,
    };
    assert_eq!(
        timing_label(Some(&timings)).as_deref(),
        Some("描画812ms 圧縮96ms")
    );
    let timings = StageTimings {
        render_ms: None,
        compress_ms: None,
        decode_ms: Some(12),
        display_ms: Some(2040),
        tile_ms: Some(45),
    };
    assert_eq!(
        timing_label(Some(&timings)).as_deref(),
        Some("展開12ms 表示2040ms タイル45ms")
    );
}

#[test]
fn decided_codec_prefers_cached_entry_over_pin() {
    assert_eq!(decided_codec(None, None), None);
    assert_eq!(
        decided_codec(None, Some(PageCodec::Jpeg)),
        Some(PageCodec::Jpeg)
    );
    assert_eq!(
        decided_codec(Some(PageCodec::Lz4), None),
        Some(PageCodec::Lz4)
    );
    assert_eq!(
        decided_codec(Some(PageCodec::Lz4), Some(PageCodec::Jpeg)),
        Some(PageCodec::Lz4),
    );
}
