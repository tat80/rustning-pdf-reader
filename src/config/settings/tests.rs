use super::{
    default_render_threads, legacy_render_threads, recommended_for, recommended_render_threads,
};

#[test]
fn render_threads_parse_as_a_count_with_legacy_words() {
    let parsed = AppSettings::parse("render_threads=6\n", 8 * GB);
    assert_eq!(parsed.render_threads, 6);
    let parsed = AppSettings::parse("render_threads=two\n", 8 * GB);
    assert_eq!(parsed.render_threads, 2);
    let parsed = AppSettings::parse("render_threads=half\n", 8 * GB);
    assert_eq!(
        parsed.render_threads,
        legacy_render_threads("half").expect("half resolves")
    );
    assert_eq!(
        default_render_threads(),
        recommended_render_threads().unwrap_or(4)
    );
}

#[test]
fn recommended_render_threads_is_half_the_cores_at_least_two() {
    assert_eq!(recommended_for(16), 8);
    assert_eq!(recommended_for(8), 4);
    assert_eq!(recommended_for(4), 2);
    assert_eq!(recommended_for(3), 2);
    assert_eq!(recommended_for(2), 2);
    assert_eq!(recommended_for(1), 2);
}

use super::*;

const GB: usize = 1024 * 1024 * 1024;

#[test]
fn roundtrips_through_text() {
    let settings = AppSettings {
        gpu_work_memory_mb: 300,
        compressed_cache_mb: 200,
        theme: ThemePreference::Dark,
        force_lz4: true,
        language: Language::English,
        toolbar_autohide: false,
        reverse_horizontal: true,
        page_snap_scroll: false,
        memory_overlay: false,
        toolbar_icon_size: ToolbarIconSize::ExtraLarge,
        render_threads: 6,
        display_dpi: Some(160.0),
        always_show_scrollbar: true,
        double_tap_zoom_percent: 200,
        prefetch_basis_percent: Some(36),
    };
    assert_eq!(
        AppSettings::from_text(&settings.to_text(), 8 * GB),
        settings
    );
}

#[test]
fn toolbar_autohide_defaults_to_on_and_roundtrips() {
    assert!(AppSettings::from_text("", 8 * GB).toolbar_autohide);
    assert!(!AppSettings::from_text("toolbar_autohide=false", 8 * GB).toolbar_autohide);
    assert!(AppSettings::from_text("toolbar_autohide=maybe", 8 * GB).toolbar_autohide);
}

#[test]
fn reverse_horizontal_defaults_to_off_and_roundtrips() {
    assert!(!AppSettings::from_text("", 8 * GB).reverse_horizontal);
    assert!(AppSettings::from_text("reverse_horizontal=true", 8 * GB).reverse_horizontal);
    assert!(!AppSettings::from_text("reverse_horizontal=maybe", 8 * GB).reverse_horizontal);
}

#[test]
fn memory_overlay_defaults_to_off_and_roundtrips() {
    assert!(!AppSettings::from_text("", 8 * GB).memory_overlay);
    assert!(AppSettings::from_text("debug_mode=true", 8 * GB).memory_overlay);
    assert!(!AppSettings::from_text("debug_mode=maybe", 8 * GB).memory_overlay);
    let on = AppSettings::from_text("debug_mode=true", 8 * GB);
    assert!(AppSettings::from_text(&on.to_text(), 8 * GB).memory_overlay);
    assert!(on.to_text().contains("debug_mode=true\n"));
}

#[test]
fn toolbar_icon_size_defaults_to_medium_and_roundtrips() {
    assert_eq!(
        AppSettings::from_text("", 8 * GB).toolbar_icon_size,
        ToolbarIconSize::Medium
    );
    for size in ToolbarIconSize::ALL {
        let settings = AppSettings {
            toolbar_icon_size: size,
            ..AppSettings::defaults(8 * GB)
        };
        let text = settings.to_text();
        assert!(text.contains(&format!("toolbar_icon_size={}\n", size.to_text())));
        assert_eq!(AppSettings::from_text(&text, 8 * GB), settings);
    }
}

#[test]
fn invalid_toolbar_icon_size_falls_back_to_medium() {
    for text in [
        "toolbar_icon_size=huge",
        "toolbar_icon_size=",
        "toolbar_icon_size=Small",
    ] {
        assert_eq!(
            AppSettings::from_text(text, 8 * GB).toolbar_icon_size,
            ToolbarIconSize::Medium,
            "{text}"
        );
    }
}

#[test]
fn toolbar_icon_scales_grow_from_small_to_extra_large() {
    let scales: Vec<f32> = ToolbarIconSize::ALL
        .iter()
        .map(|size| size.scale())
        .collect();
    assert_eq!(scales, vec![1.0, 1.3, 1.6, 2.0]);
}

#[test]
fn unknown_theme_falls_back_to_system() {
    let settings = AppSettings::from_text("theme=purple", 8 * GB);
    assert_eq!(settings.theme, ThemePreference::System);
}

#[test]
fn corrupt_text_falls_back_to_defaults() {
    assert_eq!(
        AppSettings::from_text("garbage\n=\nkey=notanumber", 8 * GB),
        AppSettings::defaults(8 * GB),
    );
}

#[test]
fn out_of_range_values_are_clamped() {
    let settings =
        AppSettings::from_text("gpu_work_memory_mb=999999\ncompressed_cache_mb=0", 8 * GB);
    assert_eq!(settings.gpu_work_memory_mb, max_gpu_work_memory_mb(8 * GB));
    assert_eq!(settings.compressed_cache_mb, MIN_COMPRESSED_CACHE_MB);
}

#[test]
fn legacy_percent_setting_migrates_to_mb_at_the_same_size() {
    // 1% of 8 GB is 81 MB whole; the converted value replaces the percent.
    let settings = AppSettings::from_text("compressed_cache_percent=1", 8 * GB);
    assert_eq!(settings.compressed_cache_mb, 81);
    // An explicit MB value wins over the legacy percent.
    let settings = AppSettings::from_text(
        "compressed_cache_mb=250\ncompressed_cache_percent=1",
        8 * GB,
    );
    assert_eq!(settings.compressed_cache_mb, 250);
}

#[test]
fn dialog_ranges_stay_within_budget() {
    let budget = budget_mb(8 * GB);
    for mb in [10, 100, 500, 2000] {
        let gpu = gpu_work_memory_max_mb(8 * GB, mb);
        assert!(gpu + mb <= budget);
    }
    let compressed = compressed_max_mb(8 * GB, 2048);
    assert!(2048 + compressed <= budget);
}

#[test]
fn combined_caches_are_capped_at_half_memory() {
    let settings =
        AppSettings::from_text("gpu_work_memory_mb=2048\ncompressed_cache_mb=3000", 4 * GB);
    assert!(settings.gpu_work_memory_mb + settings.compressed_cache_mb <= 2 * GB / MB);
}

#[test]
fn legacy_store_key_names_still_load() {
    // Settings files written before the stores were renamed to match the
    // settings dialog (texture_cache_limit_mb). The removed work memory's
    // keys (work_memory_mb / prefetch_stock_mb) are ignored.
    let settings = AppSettings::from_text(
        "texture_cache_limit_mb=150\nprefetch_stock_mb=42\nwork_memory_mb=400",
        8 * GB,
    );
    assert_eq!(settings.gpu_work_memory_mb, 150);
}
