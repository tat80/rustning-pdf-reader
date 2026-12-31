use super::*;
use crate::app::PdfReaderApp;
use crate::rendering::pool::RenderPool;
use crate::test_pdf::{page_objects, pdf_from_objects};

#[test]
fn prefetch_budget_keeps_one_slot_free() {
    assert_eq!(prefetch_budget(0), 1);
    assert_eq!(prefetch_budget(1), 1);
    assert_eq!(prefetch_budget(2), 1);
    assert_eq!(prefetch_budget(4), 3);
    assert_eq!(prefetch_budget(8), 7);
}

#[test]
fn prefetch_fills_all_but_one_slot_in_parallel() {
    let path = std::env::temp_dir().join(format!(
        "tat-pdf-reader-prefetch-{}.pdf",
        std::process::id()
    ));
    std::fs::write(&path, pdf_from_objects(&page_objects(10))).expect("temp PDF written");
    let ctx = egui::Context::default();
    let mut pool = RenderPool::new(ctx.clone(), 4, None);
    pool.begin_set(1);
    assert!(pool.open_document(1, 1, path.clone(), None, 0));
    let mut app = PdfReaderApp {
        generation: 1,
        documents: vec![crate::app::DocEntry {
            id: 1,
            path: path.clone(),
            password: None,
            state: crate::app::DocState::Loaded {
                sizes: vec![(612.0, 792.0); 10],
                toc: Vec::new(),
            },
        }],
        any_document_loaded: true,
        page_sizes: vec![(612.0, 792.0); 10],
        wanted_pages: (0, 1),
        last_page_width: 600.0,
        render_pool: Some(pool),
        ..Default::default()
    };
    app.prefetch_next_page(&ctx);
    let mut issued: Vec<usize> = app.pending_prefetch.iter().copied().collect();
    issued.sort_unstable();
    assert_eq!(issued, vec![2, 3, 4], "budget of a 4-thread pool is 3");
    // The budget is full, so a second call issues nothing more.
    app.prefetch_next_page(&ctx);
    assert_eq!(app.pending_prefetch.len(), 3);
    let _ = std::fs::remove_file(&path);
}
use lz4_flex::block::{compress_prepend_size, decompress_size_prepended};

#[test]
fn compressed_cache_limit_scales_with_mb_and_has_a_floor() {
    assert_eq!(compressed_cache_limit_for_mb(0), 10 * MB);
    assert_eq!(compressed_cache_limit_for_mb(10), 10 * MB);
    assert_eq!(compressed_cache_limit_for_mb(100), 100 * MB);
    assert_eq!(compressed_cache_limit_for_mb(614), 614 * MB);
}

#[test]
fn texture_cache_max_scales_with_memory_and_has_floor() {
    assert_eq!(max_gpu_work_memory_mb(4096 * MB), 1024);
    assert_eq!(max_gpu_work_memory_mb(128 * MB), MIN_GPU_WORK_MEMORY_MB);
    assert_eq!(max_gpu_work_memory_mb(512 * MB), 128);
}

#[test]
fn target_render_width_matches_device_pixels() {
    assert_eq!(target_render_width(800.0, 1.0, 16384.0, 1.0), 800);
    assert_eq!(target_render_width(800.0, 1.5, 16384.0, 1.0), 1200);
    assert_eq!(target_render_width(800.0, 2.0, 16384.0, 1.0), 1600);
}

#[test]
fn base_render_width_is_true_size_in_device_pixels() {
    // A4 width 595pt at 96dpi is 793.3 egui points; at ppp 1 that is the
    // base width, at ppp 2 (retina / phone) twice that.
    assert_eq!(
        base_render_width(595.0, 96.0, 1.0, 16384.0, 842.0 / 595.0, 100),
        793
    );
    assert_eq!(
        base_render_width(595.0, 96.0, 2.0, 16384.0, 842.0 / 595.0, 100),
        1587
    );
    // US Letter 612pt -> 816 points exactly.
    assert_eq!(
        base_render_width(612.0, 96.0, 1.0, 16384.0, 792.0 / 612.0, 100),
        816
    );
    // At a phone's density (160 points per inch) the base is wider.
    assert_eq!(
        base_render_width(595.0, 160.0, 1.0, 16384.0, 842.0 / 595.0, 100),
        1322
    );
    // The texture side limit still caps tall pages.
    assert_eq!(base_render_width(595.0, 96.0, 8.0, 8192.0, 2.0, 100), 4096);
    // The prefetch basis is an area ratio: 25% halves the width.
    assert_eq!(
        base_render_width(595.0, 192.0, 1.0, 16384.0, 842.0 / 595.0, 25),
        base_render_width(595.0, 96.0, 1.0, 16384.0, 842.0 / 595.0, 100)
    );
}

#[test]
fn target_render_width_keeps_tall_pages_within_texture_limit() {
    assert_eq!(target_render_width(5000.0, 1.0, 8192.0, 2.0), 4096);
    assert_eq!(target_render_width(5000.0, 1.0, 8192.0, 0.5), 5000);
}

fn app_with_textures(count: usize, bytes_per_page: usize) -> PdfReaderApp {
    let ctx = egui::Context::default();
    let mut app = PdfReaderApp::default();
    for page in 0..count {
        let texture = ctx.load_texture(
            format!("test-page-{page}"),
            egui::ColorImage::new([1, 1], vec![egui::Color32::WHITE]),
            egui::TextureOptions::default(),
        );
        app.textures.insert(page, texture);
        app.texture_last_used.insert(page, page as u64);
        app.texture_bytes.insert(page, bytes_per_page);
    }
    app.gpu_work_memory_used_bytes = count * bytes_per_page;
    app
}

#[test]
fn texture_cache_keeps_pages_below_memory_limit_regardless_of_count() {
    let mut app = app_with_textures(13, 1024 * 1024);
    app.wanted_pages = (usize::MAX, usize::MAX);

    app.enforce_gpu_work_memory_limit();

    assert_eq!(app.textures.len(), 13);
    assert_eq!(app.gpu_work_memory_used_bytes, 13 * 1024 * 1024);
}

#[test]
fn texture_cache_evicts_oldest_unwanted_pages_to_fit_memory_limit() {
    let bytes_per_page = 8 * MB;
    let page_count = DEFAULT_GPU_WORK_MEMORY_MB * MB / bytes_per_page + 1;
    let mut app = app_with_textures(page_count, bytes_per_page);
    app.gpu_work_memory_mb = DEFAULT_GPU_WORK_MEMORY_MB;
    app.wanted_pages = (0, 0);

    app.enforce_gpu_work_memory_limit();

    assert!(app.gpu_work_memory_used_bytes <= DEFAULT_GPU_WORK_MEMORY_MB * MB);
    assert!(app.textures.contains_key(&0));
    assert!(!app.textures.contains_key(&1));
}

#[test]
fn lz4_render_cache_roundtrip() {
    let rgba = [1_u8, 2, 3, 255].repeat(1024);
    let compressed = compress_prepend_size(&rgba);
    let decompressed = decompress_size_prepended(&compressed).unwrap();
    assert!(compressed.len() < rgba.len());
    assert_eq!(rgba, decompressed);
}
