use eframe::egui;
use hayro::RenderCache;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RenderContext};
use hayro::{PixmapSettings, RenderSettings};

use crate::app::{DocState, PasswordPrompt, PdfReaderApp, entry_for_page, entry_offset};
use crate::rendering::display::spawn_decode_lanes;
use crate::rendering::page_codec::{CompressedPage, PageCodec};
use crate::rendering::pool::RenderPool;
use crate::rendering::tile::TileSpec;
use crate::text::outline::TocEntry;

/// Failed renders of one page before it is given up on.
pub(crate) const MAX_RENDER_ATTEMPTS: u32 = 3;

pub(crate) struct RenderedPage {
    pub(crate) generation: u64,
    pub(crate) page_index: usize,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) compressed: CompressedPage,
    /// How long hayro's rasterization of this page took.
    pub(crate) render_ms: u32,
    /// How long compressing the rendered bitmap took.
    pub(crate) compress_ms: u32,
}

/// Last measured per-stage durations for one page, shown by the memory overlay
/// next to the codec label so a slow page can be attributed to a stage.
#[derive(Clone, Copy, Default)]
pub(crate) struct StageTimings {
    pub(crate) render_ms: Option<u32>,
    pub(crate) compress_ms: Option<u32>,
    /// How long decompressing the compressed copy took on the display thread.
    pub(crate) decode_ms: Option<u32>,
    /// From the page first being wanted without a texture to its texture being uploaded: every
    /// queue in between included, so it is the wait the user actually felt for that page.
    pub(crate) display_ms: Option<u32>,
    /// How long rendering the visible-region tile took (zoom above 100% only).
    pub(crate) tile_ms: Option<u32>,
}

pub(crate) enum WorkerResult {
    /// Bytes of the document file read so far, for the load bar. Sent by the open's read, before `Opened`.
    /// `complete` is set once, on the last report, when the whole file has been read.
    ReadProgress {
        generation: u64,
        id: u64,
        bytes_read: u64,
        file_size: u64,
        complete: bool,
    },
    Opened {
        generation: u64,
        id: u64,
        page_sizes: Vec<(f32, f32)>,
        toc: Vec<TocEntry>,
    },
    PasswordRequired {
        generation: u64,
        id: u64,
    },
    Rendered(RenderedPage),
    /// A finished visible-region tile: raw RGBA of `spec.width` x `spec.height`.
    RenderedTile {
        generation: u64,
        page_index: usize,
        spec: TileSpec,
        stamp: u64,
        rgba: Vec<u8>,
        render_ms: u32,
    },
    /// A tile job dropped before rendering (superseded stamp, or page left the view).
    TileSkipped {
        generation: u64,
        page_index: usize,
        stamp: u64,
    },
    /// A tile render failed. Unlike a page render error this does not count
    /// toward giving up on the page; the base image still shows.
    TileFailed {
        generation: u64,
        page_index: usize,
        stamp: u64,
    },
    Skipped {
        generation: u64,
        page_index: usize,
    },
    Error {
        generation: u64,
        page_index: Option<usize>,
        message: String,
    },
    /// A render thread panicked while working on `page_index` (`None` while opening).
    /// The pool replaces that thread, so the other threads keep working.
    Crashed {
        generation: u64,
        page_index: Option<usize>,
        message: String,
    },
}

/// hayro truncates the output width, and f32 rounding can land just under `target_width`.
/// Aiming at the middle of the target pixel keeps the rendered width equal to `target_width`,
/// otherwise the page never matches its requested width and is re-rendered every frame.
fn render_scale(target_width: usize, page_width: f32) -> f32 {
    (target_width as f32 + 0.5) / page_width
}

pub(crate) fn render_page<'a>(
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    page_index: usize,
    target_width: usize,
    pinned_codec: Option<PageCodec>,
) -> Result<(usize, usize, CompressedPage, u32, u32), String> {
    let page_number = page_index.saturating_add(1);
    let page = pdf
        .pages()
        .get(page_index)
        .ok_or_else(|| format!("ページ{page_number}を取得できませんでした"))?;
    let (page_width, _) = page.render_dimensions();
    if page_width.is_nan() || page_width <= 0.0 {
        return Err(format!("ページ{page_number}の大きさが不正です"));
    }
    let scale = render_scale(target_width, page_width);
    // 白背景で描くと出力は不透明になり、premultiplied のまま RGBA として扱える。
    let render_started = std::time::Instant::now();
    let pixmap = hayro::render(
        page,
        cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let render_ms = render_started.elapsed().as_millis() as u32;
    let width = usize::from(pixmap.width());
    let height = usize::from(pixmap.height());
    let compress_started = std::time::Instant::now();
    let compressed =
        CompressedPage::compress_pinned(pixmap.data_as_u8_slice(), width, height, pinned_codec);
    let compress_ms = compress_started.elapsed().as_millis() as u32;
    Ok((width, height, compressed, render_ms, compress_ms))
}

/// Renders only the tile rect of a page at full display scale, via
/// `hayro::render_into` with the transform translated by the tile origin.
/// The interpreter still walks the whole page, but rasterization and the
/// bitmap are bounded by the tile (viewport) size. Returns raw RGBA.
pub(crate) fn render_tile<'a>(
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    page_index: usize,
    spec: TileSpec,
) -> Result<(Vec<u8>, u32), String> {
    let page_number = page_index.saturating_add(1);
    let page = pdf
        .pages()
        .get(page_index)
        .ok_or_else(|| format!("ページ{page_number}を取得できませんでした"))?;
    let (page_width, _) = page.render_dimensions();
    if page_width.is_nan() || page_width <= 0.0 {
        return Err(format!("ページ{page_number}の大きさが不正です"));
    }
    let scale = render_scale(spec.full_width, page_width);
    let render_started = std::time::Instant::now();
    let mut ctx = RenderContext::new(spec.width as u16, spec.height as u16);
    let transform = Affine::translate((-(spec.x as f64), -(spec.y as f64)))
        * Affine::scale_non_uniform(scale as f64, scale as f64)
        * page.initial_transform(true).to_kurbo();
    hayro::render_into(
        page,
        cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &mut ctx,
        transform,
    );
    ctx.flush();
    let mut pixmap = Pixmap::new(ctx.width(), ctx.height());
    ctx.render_with(
        &mut pixmap,
        &mut hayro::vello_cpu::Resources::default(),
        hayro::vello_cpu::RasterizerSettings {
            target_init: hayro::vello_cpu::TargetInit::Clear(WHITE),
            ..Default::default()
        },
    );
    let render_ms = render_started.elapsed().as_millis() as u32;
    Ok((pixmap.data_as_u8_slice().to_vec(), render_ms))
}

impl PdfReaderApp {
    /// Starts the render pool on first use. Returns `false` until the UI context is known.
    /// Pushes the current "force LZ4" setting into the render pool, if it exists.
    pub(crate) fn apply_force_lz4(&mut self) {
        if let Some(pool) = &self.render_pool {
            pool.set_force_lz4(self.force_lz4);
        }
    }

    pub(crate) fn ensure_render_pool(&mut self) -> bool {
        if self.render_pool.is_some() {
            return true;
        }
        let Some(repaint) = self.repaint_ctx.clone() else {
            return false;
        };
        self.render_pool = Some(RenderPool::new(repaint.clone(), self.render_threads, None));
        self.apply_force_lz4();
        if self.decode_tx.is_none() {
            let lanes = spawn_decode_lanes(repaint);
            self.decode_tx = Some(lanes.prefetch_tx);
            self.decode_wanted_tx = Some(lanes.wanted_tx);
            self.decode_rx = Some(lanes.result_rx);
            self.decode_epoch = Some(lanes.epoch);
            self.decode_wanted_range = Some(lanes.wanted_range);
            self.publish_wanted_range();
        }
        true
    }

    /// Recreates the render pool (after the thread-count setting changed) and re-registers
    /// the documents that were open, so the new count applies at once. The page caches live
    /// on the app side and survive; renders in flight in the old pool are forgotten and
    /// re-requested by the next draw.
    pub(crate) fn rebuild_render_pool(&mut self) {
        self.render_pool = None;
        self.pending_renders.clear();
        self.pending_prefetch.clear();
        self.pending_tiles.clear();
        if self.documents.is_empty() {
            return;
        }
        if !self.ensure_render_pool() {
            return;
        }
        let generation = self.generation;
        if let Some(pool) = self.render_pool.as_mut() {
            pool.begin_set(generation);
        }
        // Documents that finished loading re-register directly; their re-arriving
        // `Opened` results just refresh the same sizes and outline.
        for index in 0..self.documents.len() {
            if !matches!(self.documents[index].state, DocState::Loaded { .. }) {
                continue;
            }
            let offset = entry_offset(&self.documents, index);
            let (id, path, password) = {
                let entry = &self.documents[index];
                (entry.id, entry.path.clone(), entry.password.clone())
            };
            let _ = self
                .render_pool
                .as_mut()
                .is_some_and(|pool| pool.open_document(generation, id, path, password, offset));
        }
        // A document that was mid-load restarts through the normal sequence.
        if let Some(id) = self.loading_doc.take()
            && let Some(entry) = self.documents.iter_mut().find(|entry| entry.id == id)
        {
            entry.state = DocState::Queued;
        }
        self.open_next_entry();
    }

    pub(crate) fn request_page_render(&mut self, index: usize, target_width: usize) {
        if self.unrenderable_pages.contains(&index) || self.pending_renders.contains(&index) {
            return;
        }
        let Some(id) = entry_for_page(&self.documents, index) else {
            return;
        };
        let Some(pool) = self.render_pool.as_mut() else {
            return;
        };
        if pool.request_render(id, index, target_width, self.wanted_pages) {
            self.pending_renders.insert(index);
        }
    }

    /// Counts a failed render of `index`. Each failure leaves the page pending-free, so a visible page is requested
    /// again on the next frame until [`MAX_RENDER_ATTEMPTS`] is reached.
    fn record_render_failure(&mut self, index: usize, message: &str) {
        self.pending_renders.remove(&index);
        self.pending_prefetch.remove(&index);
        // A crash or load error during a tile job also lands here; without
        // this the tile would stay pending and never be requested again.
        self.pending_tiles.remove(&index);
        let attempts = self.render_failures.entry(index).or_insert(0);
        *attempts += 1;
        if *attempts >= MAX_RENDER_ATTEMPTS {
            self.unrenderable_pages.insert(index);
            // The page is given up on, so its display wait will never resolve;
            // clear the stamp or it would block prefetch for as long as the
            // page stays on screen (see `prefetch_next_page`).
            self.decode_wait_started.remove(&index);
        }
        self.set_status(
            match self.language {
                crate::config::i18n::Language::Japanese => {
                    format!("ページ{}の描画に失敗しました（{message}）", index + 1)
                }
                crate::config::i18n::Language::English => {
                    format!("Failed to render page {} ({message})", index + 1)
                }
            },
            false,
        );
    }

    /// Applies the results the render pool has posted since the last frame. A result tagged with an older
    /// generation belongs to a document that has since been replaced, so it is dropped.
    pub(crate) fn poll_render_results(&mut self, ctx: &egui::Context) {
        let Some(pool) = self.render_pool.as_ref() else {
            return;
        };
        let events = pool.try_results();
        let mut rendered_any = false;
        for event in events {
            match event {
                WorkerResult::ReadProgress {
                    generation,
                    id,
                    bytes_read,
                    file_size,
                    complete,
                } => self.apply_read_progress(generation, id, bytes_read, file_size, complete),
                WorkerResult::Opened {
                    generation,
                    id,
                    page_sizes,
                    toc,
                } => {
                    if generation == self.generation {
                        self.entry_opened(ctx, id, page_sizes, toc);
                    }
                }
                WorkerResult::PasswordRequired { generation, id } => {
                    if generation == self.generation && self.loading_doc == Some(id) {
                        self.ask_for_password(ctx, id);
                    }
                }
                WorkerResult::Rendered(rendered) => {
                    if rendered.generation == self.generation {
                        self.store_rendered_page(rendered);
                        rendered_any = true;
                    }
                }
                WorkerResult::Skipped {
                    generation,
                    page_index,
                } => {
                    if generation == self.generation {
                        self.pending_renders.remove(&page_index);
                        self.pending_prefetch.remove(&page_index);
                    }
                }
                WorkerResult::RenderedTile {
                    generation,
                    page_index,
                    spec,
                    stamp,
                    rgba,
                    render_ms,
                } => {
                    if generation == self.generation {
                        self.store_rendered_tile(ctx, page_index, spec, stamp, rgba, render_ms);
                        rendered_any = true;
                    }
                }
                WorkerResult::TileSkipped {
                    generation,
                    page_index,
                    stamp,
                } => {
                    if generation == self.generation
                        && self
                            .pending_tiles
                            .get(&page_index)
                            .is_some_and(|&(_, pending)| pending == stamp)
                    {
                        self.pending_tiles.remove(&page_index);
                    }
                }
                WorkerResult::TileFailed {
                    generation,
                    page_index,
                    stamp,
                } => {
                    if generation == self.generation
                        && self
                            .pending_tiles
                            .get(&page_index)
                            .is_some_and(|&(_, pending)| pending == stamp)
                    {
                        self.pending_tiles.remove(&page_index);
                        *self.tile_failures.entry(page_index).or_insert(0) += 1;
                    }
                }
                WorkerResult::Error {
                    generation,
                    page_index,
                    message,
                } => {
                    if generation == self.generation {
                        match page_index {
                            Some(index) => self.render_error(ctx, index, message),
                            // An error without a page belongs to the document being opened.
                            None => {
                                if let Some(id) = self.loading_doc {
                                    self.entry_failed(id, message);
                                    ctx.request_repaint();
                                }
                            }
                        }
                    }
                }
                WorkerResult::Crashed {
                    generation,
                    page_index,
                    message,
                } => {
                    if generation == self.generation {
                        match page_index {
                            Some(index) => self.render_crashed(ctx, index, &message),
                            None => {
                                if let Some(id) = self.loading_doc {
                                    // 読み込み中の異常は自動再試行しない（同じ文書で繰り返し落ちるのを防ぐ）。
                                    let message = match self.language {
                                        crate::config::i18n::Language::Japanese => format!(
                                            "文書の読み込み中に描画処理が異常終了しました（{message}）"
                                        ),
                                        crate::config::i18n::Language::English => format!(
                                            "The renderer crashed while loading the document ({message})"
                                        ),
                                    };
                                    self.entry_failed(id, message);
                                    ctx.request_repaint();
                                }
                            }
                        }
                    }
                }
            }
        }
        if rendered_any {
            ctx.request_repaint();
        }
    }

    /// Feeds a read report to the load bar. Reports of an older generation, or of a document
    /// that is not the one loading, are dropped like any other stale result.
    fn apply_read_progress(
        &mut self,
        generation: u64,
        id: u64,
        bytes_read: u64,
        file_size: u64,
        complete: bool,
    ) {
        if generation == self.generation && self.loading_doc.is_none_or(|loading| loading == id) {
            self.load_progress
                .report_read(bytes_read, file_size, complete);
        }
    }

    /// One document of the set was read: store its page sizes and outline, rebuild the flat
    /// page list, and start the next queued document. The first document of a fresh set lands
    /// on page 1; an appended document leaves the view where it is.
    fn entry_opened(
        &mut self,
        ctx: &egui::Context,
        id: u64,
        page_sizes: Vec<(f32, f32)>,
        toc: Vec<TocEntry>,
    ) {
        let Some(index) = self.documents.iter().position(|entry| entry.id == id) else {
            return;
        };
        if page_sizes.is_empty() {
            let message = self
                .language
                .tr("ページがありません", "No pages")
                .to_string();
            self.entry_failed(id, message);
            ctx.request_repaint();
            return;
        }
        self.documents[index].state = DocState::Loaded {
            sizes: page_sizes,
            toc,
        };
        if self.loading_doc == Some(id) {
            self.loading_doc = None;
        }
        self.rebuild_page_sizes();
        self.any_document_loaded = true;
        self.invalidate_text_session();
        if self.search_open {
            self.ensure_text_session();
        }
        self.rebuild_layout(self.last_page_width);
        if self.replace_set_pending {
            self.replace_set_pending = false;
            self.jump_to_page(0);
        }
        let total = self.page_sizes.len();
        self.set_status(
            match self.language {
                crate::config::i18n::Language::Japanese => {
                    format!("{total}ページを読み込みました")
                }
                crate::config::i18n::Language::English => {
                    format!("Loaded {total} pages")
                }
            },
            true,
        );
        ctx.request_repaint();
        self.open_next_entry();
    }

    /// A document of the set could not be opened. When nothing of the set can be read at all
    /// this is the blocking error a single failed open has always shown; otherwise the file is
    /// skipped, the failure is reported on the status line, and the queue moves on.
    pub(crate) fn entry_failed(&mut self, id: u64, message: String) {
        let Some(index) = self.documents.iter().position(|entry| entry.id == id) else {
            return;
        };
        self.documents[index].state = DocState::Failed;
        if self.loading_doc == Some(id) {
            self.loading_doc = None;
        }
        if self
            .password_prompt
            .as_ref()
            .is_some_and(|prompt| prompt.doc_id == id)
        {
            self.password_prompt = None;
        }
        let any_loaded = self
            .documents
            .iter()
            .any(|entry| matches!(entry.state, DocState::Loaded { .. }));
        let any_queued = self
            .documents
            .iter()
            .any(|entry| matches!(entry.state, DocState::Queued));
        if !any_loaded && !any_queued {
            self.clear_status();
            self.error = Some(message);
        } else {
            let name = self.documents[index]
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.documents[index].path.display().to_string());
            self.set_status(
                match self.language {
                    crate::config::i18n::Language::Japanese => {
                        format!("{name} を開けませんでした")
                    }
                    crate::config::i18n::Language::English => format!("Could not open {name}"),
                },
                false,
            );
        }
        self.open_next_entry();
    }

    /// The loading document is encrypted. The prompt says the password was wrong when one was
    /// already tried for this document.
    fn ask_for_password(&mut self, ctx: &egui::Context, doc_id: u64) {
        let wrong = self
            .documents
            .iter()
            .find(|entry| entry.id == doc_id)
            .is_some_and(|entry| entry.password.is_some());
        self.clear_status();
        self.password_prompt = Some(PasswordPrompt {
            doc_id,
            input: String::new(),
            wrong,
        });
        ctx.request_repaint();
    }

    /// Uploads a finished tile as the page's tile texture. A tile whose stamp
    /// is no longer the pending one was superseded (scroll or zoom moved on)
    /// and is dropped; the newer request is already queued or held.
    fn store_rendered_tile(
        &mut self,
        ctx: &egui::Context,
        page_index: usize,
        spec: TileSpec,
        stamp: u64,
        rgba: Vec<u8>,
        render_ms: u32,
    ) {
        if self
            .pending_tiles
            .get(&page_index)
            .is_none_or(|&(_, pending)| pending != stamp)
        {
            return;
        }
        self.pending_tiles.remove(&page_index);
        self.tile_failures.remove(&page_index);
        if rgba.len() != spec.width * spec.height * 4 {
            return;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([spec.width, spec.height], &rgba);
        let texture = ctx.load_texture(
            format!("pdf-tile-{page_index}-{}x{}", spec.width, spec.height),
            image,
            egui::TextureOptions::default(),
        );
        self.store_tile(page_index, texture, spec);
        let timings = self.page_timings.entry(page_index).or_default();
        timings.tile_ms = Some(render_ms);
    }

    /// Stores a finished page in the compressed cache and counts its bytes. A page that is replaced is subtracted
    /// first, so the running total stays equal to the sum of the stored entries.
    fn store_rendered_page(&mut self, rendered: RenderedPage) {
        self.pending_renders.remove(&rendered.page_index);
        self.pending_prefetch.remove(&rendered.page_index);
        self.render_failures.remove(&rendered.page_index);
        let timings = self.page_timings.entry(rendered.page_index).or_default();
        timings.render_ms = Some(rendered.render_ms);
        timings.compress_ms = Some(rendered.compress_ms);
        let compressed_len = rendered.compressed.len();
        if let Some(old_len) = self
            .compressed_page_sizes
            .insert(rendered.page_index, compressed_len)
        {
            self.compressed_bytes_total = self.compressed_bytes_total.saturating_sub(old_len);
        }
        self.compressed_bytes_total = self.compressed_bytes_total.saturating_add(compressed_len);
        self.compressed_pages
            .insert(rendered.page_index, rendered.compressed);
        self.compressed_dimensions
            .insert(rendered.page_index, (rendered.width, rendered.height));
        self.enforce_compressed_cache_limit();
    }

    /// A render error on one page. It counts as a failed attempt on that page.
    fn render_error(&mut self, ctx: &egui::Context, index: usize, message: String) {
        self.record_render_failure(index, &message);
        ctx.request_repaint();
    }

    /// The render thread panicked on one page. A page crash counts as a failed attempt, so it is retried.
    fn render_crashed(&mut self, ctx: &egui::Context, index: usize, message: &str) {
        // 描画で落ちたページは pool がスレッドを作り直し済み。失敗回数に数えて再試行する。
        self.record_render_failure(index, &format!("異常終了: {message}"));
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests;
