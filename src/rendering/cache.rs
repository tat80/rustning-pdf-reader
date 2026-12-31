//! Page image caches. A page moves through three stages, from the cheapest to show to the most expensive to get:
//!
//! - **Texture** (`textures`): the page as an RGBA GPU texture, ready to draw. Capped by `gpu_work_memory_mb`.
//!   Eviction is least-recently-used (a last-use stamp per texture), and pages in the wanted range
//!   (`wanted_pages`, the ones on screen) are never evicted, because evicting one blanks it in the same frame.
//! - **Compressed copy** (`compressed_pages`): the rendered page kept in RAM as LZ4 or JPEG. Turning it into a texture
//!   is a decode on the display thread, which is much cheaper than rendering the PDF again. Capped by
//!   `compressed_cache_limit_bytes`. Its eviction keeps the wanted range and drops the page farthest from it.
//! - **Render** (`render_pool`): the PDF page is rendered on a worker thread when it has neither of the above. The
//!   result goes to the compressed cache. The decoded image (`decoded_images`) is the decode thread's output, waiting
//!   for the next frame to upload it as a texture.
//!
//! A page becomes a texture only after it has been on screen for `TEXTURE_UPLOAD_DWELL`, so pages a
//! fast scroll passes through are never transferred.
//!
//! Whole pages are rendered at most at their 100% true-size width (the base image): at higher zoom
//! the base is shown scaled up and the visible region is rendered as a tile over it (see `tile`), so
//! no cache here ever holds a zoom-squared page image.
//!
//! Idle prefetch (`prefetch_next_page`) works on the pages after the visible range, with several jobs in flight
//! at once but always one render slot short of the pool size, so visible renders start right away. It never
//! evicts: it proceeds only while the compressed cache has room.
use std::sync::atomic::Ordering;
use std::time::Instant;

use eframe::egui;

use crate::app::PdfReaderApp;
use crate::rendering::display::DecodeCommand;

const MB: usize = 1024 * 1024;
const MIN_COMPRESSED_CACHE_BYTES: usize = MIN_COMPRESSED_CACHE_MB * MB;

#[cfg(target_os = "android")]
pub(crate) const DEFAULT_GPU_WORK_MEMORY_MB: usize = 100;
#[cfg(not(target_os = "android"))]
pub(crate) const DEFAULT_GPU_WORK_MEMORY_MB: usize = 200;
pub(crate) const DEFAULT_COMPRESSED_CACHE_MB: usize = 100;
pub(crate) const MIN_GPU_WORK_MEMORY_MB: usize = 64;
pub(crate) const MIN_COMPRESSED_CACHE_MB: usize = 10;
const FALLBACK_MEMORY_BYTES: usize = 4096 * MB;

/// Device-pixel width of the page on screen, capped so neither side exceeds the GPU texture limit.
fn target_render_width(
    display_width: f32,
    pixels_per_point: f32,
    max_side: f32,
    aspect: f32,
) -> usize {
    let width_limit = (max_side / aspect.max(1.0)).floor();
    (display_width * pixels_per_point)
        .round()
        .clamp(1.0, width_limit) as usize
}

/// Device-pixel width of a page of `pdf_width` PDF points for the base
/// image: 100% true size is `points_per_inch` egui points per inch (the
/// display density setting, the same value the zoom percent uses),
/// times `pixels_per_point`, scaled by the prefetch basis. The basis
/// percent is an area ratio, so the width scales by its square root:
/// 25% renders at half width, a quarter of the pixels. Capped so
/// neither side exceeds the GPU texture limit, like
/// `target_render_width`. Whole pages are never rendered wider than
/// this.
fn base_render_width(
    pdf_width: f32,
    points_per_inch: f32,
    pixels_per_point: f32,
    max_side: f32,
    aspect: f32,
    basis_percent: usize,
) -> usize {
    let width_limit = (max_side / aspect.max(1.0)).floor();
    let basis_scale = (basis_percent as f32 / 100.0).sqrt();
    let width = pdf_width * (points_per_inch / 72.0) * pixels_per_point * basis_scale;
    width.round().clamp(1.0, width_limit.max(1.0)) as usize
}

pub(crate) fn is_wanted(page: usize, wanted: (usize, usize)) -> bool {
    (wanted.0..=wanted.1).contains(&page)
}

/// How long a page must stay on screen before its texture upload starts. A page that leaves
/// the screen within this time is never uploaded, so pages a fast scroll merely passes
/// through cannot crowd out the pages the scroll settles on.
pub(crate) const TEXTURE_UPLOAD_DWELL: std::time::Duration = std::time::Duration::from_millis(50);

/// Most texture uploads started in one frame, counted in pages.
const MAX_TEXTURE_UPLOADS_PER_FRAME: usize = 4;

pub(crate) fn system_memory_bytes() -> usize {
    let Ok(mut system) = sysinfo::System::new() else {
        return FALLBACK_MEMORY_BYTES;
    };
    system.refresh_memory();
    match system.total_memory() as usize {
        0 => FALLBACK_MEMORY_BYTES,
        total => total,
    }
}

/// Caps the GPU work memory at a quarter of physical memory.
pub(crate) fn max_gpu_work_memory_mb(memory_bytes: usize) -> usize {
    (memory_bytes / 4 / MB).max(MIN_GPU_WORK_MEMORY_MB)
}

/// Byte limit of the compressed cache for a size given in MB, with the long-standing floor.
pub(crate) fn compressed_cache_limit_for_mb(mb: usize) -> usize {
    mb.saturating_mul(MB).max(MIN_COMPRESSED_CACHE_BYTES)
}

impl PdfReaderApp {
    pub(crate) fn clear_textures(&mut self) {
        self.textures.clear();
        self.texture_last_used.clear();
        self.texture_bytes.clear();
        self.gpu_work_memory_used_bytes = 0;
        self.compressed_pages.clear();
        self.compressed_page_sizes.clear();
        self.compressed_dimensions.clear();
        self.compressed_bytes_total = 0;
        self.pending_renders.clear();
        self.pending_prefetch.clear();
        self.pending_decodes.clear();
        self.decoded_images.clear();
        self.prefetch_uploads.clear();
        self.page_shown_since.clear();
        self.clear_tiles();
    }

    pub(crate) fn enforce_compressed_cache_limit(&mut self) {
        if self.compressed_bytes_total <= self.compressed_cache_limit_bytes {
            return;
        }
        // Victims are the pages farthest from the wanted range. Sorting the
        // candidates once beats rescanning the whole map per evicted page
        // when the cache holds hundreds of pages.
        let center = (self.wanted_pages.0 + self.wanted_pages.1) / 2;
        let mut candidates: Vec<usize> = self
            .compressed_pages
            .keys()
            .copied()
            .filter(|index| !is_wanted(*index, self.wanted_pages))
            .collect();
        candidates.sort_unstable_by_key(|index| std::cmp::Reverse(index.abs_diff(center)));
        for victim in candidates {
            if self.compressed_bytes_total <= self.compressed_cache_limit_bytes {
                break;
            }
            if let Some(compressed) = self.compressed_pages.remove(&victim) {
                self.compressed_bytes_total =
                    self.compressed_bytes_total.saturating_sub(compressed.len());
            }
            self.compressed_page_sizes.remove(&victim);
        }
    }

    pub(crate) fn gpu_work_memory_limit_bytes(&self) -> usize {
        self.gpu_work_memory_mb.saturating_mul(MB)
    }

    pub(crate) fn enforce_gpu_work_memory_limit(&mut self) {
        let limit = self.gpu_work_memory_limit_bytes();
        while self.gpu_work_memory_used_bytes > limit {
            // Tiles go first: they are re-rendered on demand and the base image
            // under them keeps the page visible. Pages on screen must keep
            // their texture; evicting them blanks them in the same frame.
            if self.evict_oldest_tile() {
                continue;
            }
            let Some(oldest) = self
                .texture_last_used
                .iter()
                .filter(|(index, _)| !is_wanted(**index, self.wanted_pages))
                .min_by_key(|(_, stamp)| **stamp)
                .map(|(index, _)| *index)
            else {
                break;
            };
            self.texture_last_used.remove(&oldest);
            if let Some(bytes) = self.texture_bytes.remove(&oldest) {
                self.gpu_work_memory_used_bytes =
                    self.gpu_work_memory_used_bytes.saturating_sub(bytes);
            }
            if let Some(mut texture) = self.textures.remove(&oldest) {
                texture.set(
                    egui::ColorImage::new([1, 1], vec![egui::Color32::WHITE]),
                    egui::TextureOptions::default(),
                );
            }
        }
    }

    /// Marks a page texture (or tile) as just used for LRU eviction.
    pub(crate) fn touch_texture(&mut self, index: usize) {
        self.gpu_lru_counter = self.gpu_lru_counter.wrapping_add(1);
        let stamp = self.gpu_lru_counter;
        self.texture_last_used.insert(index, stamp);
    }

    fn store_texture(&mut self, index: usize, texture: egui::TextureHandle, bytes: usize) {
        self.touch_texture(index);
        if let Some(old_bytes) = self.texture_bytes.insert(index, bytes) {
            self.gpu_work_memory_used_bytes =
                self.gpu_work_memory_used_bytes.saturating_sub(old_bytes);
        }
        self.textures.insert(index, texture);
        self.gpu_work_memory_used_bytes = self.gpu_work_memory_used_bytes.saturating_add(bytes);
        self.enforce_gpu_work_memory_limit();
    }

    fn page_aspect(&self, index: usize) -> f32 {
        self.page_sizes.get(index).map_or(1.0, |&(width, height)| {
            height / width.max(f32::MIN_POSITIVE)
        })
    }

    /// Pixel width the whole page would be rendered at for a page drawn
    /// `display_width` wide, without the base cap. Textures are rendered in
    /// page space, so the width is the on-screen length of the page's unturned
    /// width (see `ViewRotation::page_x_extent_at_width`). Above 100% this is
    /// the tile layer's full width; the whole page is never rendered this wide.
    pub(crate) fn full_render_width(
        &self,
        ctx: &egui::Context,
        index: usize,
        display_width: f32,
    ) -> usize {
        let extent = self
            .page_sizes
            .get(index)
            .map_or(display_width, |&pdf_size| {
                self.view_rotation
                    .page_x_extent_at_width(pdf_size, display_width)
            });
        target_render_width(
            extent,
            ctx.pixels_per_point(),
            ctx.input(|input| input.max_texture_side) as f32,
            self.page_aspect(index),
        )
    }

    /// Pixel width of page `index` for the base image (100% true size
    /// scaled by the prefetch basis).
    pub(crate) fn base_render_width(&self, ctx: &egui::Context, index: usize) -> usize {
        let pdf_width = self.page_sizes.get(index).map_or(0.0, |size| size.0);
        if pdf_width <= 0.0 {
            return usize::MAX;
        }
        base_render_width(
            pdf_width,
            self.points_per_inch(),
            ctx.pixels_per_point(),
            ctx.input(|input| input.max_texture_side) as f32,
            self.page_aspect(index),
            self.prefetch_basis_percent(),
        )
    }

    /// Pixel width to render the whole page `index` at: always the base
    /// width, whatever the zoom, so the compressed cache only ever holds
    /// base pages and zooming never invalidates it. Below the base scale
    /// the base texture is
    /// scaled down for display; above 100% it is the fallback under the tile.
    /// `display_width` is only the fallback for a page whose size is unknown.
    fn render_width(&self, ctx: &egui::Context, index: usize, display_width: f32) -> usize {
        let base = self.base_render_width(ctx, index);
        if base == usize::MAX {
            self.full_render_width(ctx, index, display_width)
        } else {
            base
        }
    }

    /// True while the average compressed page still fits under the compressed cache limit.
    fn compressed_has_room(&self) -> bool {
        let average = self
            .compressed_bytes_total
            .checked_div(self.compressed_pages.len())
            .unwrap_or(0);
        self.compressed_bytes_total.saturating_add(average) <= self.compressed_cache_limit_bytes
    }

    fn request_prefetch_render(&mut self, index: usize, target_width: usize) -> bool {
        if self.unrenderable_pages.contains(&index) || self.pending_renders.contains(&index) {
            return false;
        }
        let Some(id) = crate::app::entry_for_page(&self.documents, index) else {
            return false;
        };
        let Some(pool) = self.render_pool.as_mut() else {
            return false;
        };
        if pool.request_prefetch(id, index, target_width) {
            self.pending_renders.insert(index);
            self.pending_prefetch.insert(index);
            true
        } else {
            false
        }
    }

    /// Returns a page image at the current width. While it is being rendered, an older-width image is returned so the page never blanks.
    pub(crate) fn texture_for_page(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        display_width: f32,
    ) -> Option<egui::TextureHandle> {
        let target_width = self.render_width(ctx, index, display_width);
        // First appearance of this page on screen; the dwell gate below reads it. The stamp
        // is pruned when the page leaves the screen (see `prune_display_stamps`).
        self.page_shown_since
            .entry(index)
            .or_insert_with(Instant::now);
        let current = self.textures.get(&index).cloned();
        if let Some(texture) = &current
            && texture.resolution()[0] == target_width
        {
            self.touch_texture(index);
            return current;
        }

        // A decoded image at the wrong width is stale once a texture is showing;
        // with no texture at all it is still worth uploading as a fallback (the
        // base image at another zoom), so the page is not blank while the
        // target-width render is on its way.
        if current.is_some()
            && self
                .decoded_images
                .get(&index)
                .is_some_and(|image| image.resolution()[0] != target_width)
        {
            self.decoded_images.remove(&index);
        }
        if self.decoded_images.contains_key(&index) {
            // The display wait was stamped when the page first wanted a texture; it is
            // recorded at upload below. Stamp here only if that stamp was pruned while
            // the page was off screen (the image was already decoded, so the wait is
            // just the dwell).
            self.decode_wait_started
                .entry(index)
                .or_insert_with(Instant::now);
            // Dwell gate: the upload starts only once the page has been on screen for
            // TEXTURE_UPLOAD_DWELL. Leaving the screen prunes the stamp and cancels the
            // upload; while dwelling, any older texture keeps showing.
            let elapsed = self
                .page_shown_since
                .get(&index)
                .map(|since| since.elapsed())
                .unwrap_or(TEXTURE_UPLOAD_DWELL);
            if elapsed < TEXTURE_UPLOAD_DWELL {
                ctx.request_repaint_after(TEXTURE_UPLOAD_DWELL - elapsed);
                return current;
            }
            if self.texture_uploads_this_frame >= MAX_TEXTURE_UPLOADS_PER_FRAME {
                ctx.request_repaint();
                return current;
            }
            let image = self
                .decoded_images
                .remove(&index)
                .expect("readiness checked");
            let bytes = image.pixels().len() * 4;
            let at_target_width = image.resolution()[0] == target_width;
            let texture = ctx.load_texture(
                format!("pdf-page-{index}-{}", image.resolution()[0]),
                image,
                egui::TextureOptions::default(),
            );
            self.texture_uploads_this_frame += 1;
            self.store_texture(index, texture.clone(), bytes);
            // A fallback-width upload keeps the stamp: the wait ends at the
            // target-width texture, not at the placeholder.
            if at_target_width && let Some(started) = self.decode_wait_started.remove(&index) {
                self.page_timings.entry(index).or_default().display_ms =
                    Some(crate::rendering::display::rounded_ms(started));
            }
            return Some(texture);
        }

        // A page that has just become wanted invalidates the prefetch decodes queued on the display
        // thread, including its own if one is already in flight as prefetch: without this, the bump in
        // `request_decode` never happens for such a page (no new decode is sent) and it waits behind
        // the whole speculative backlog.
        if let std::collections::hash_map::Entry::Vacant(entry) =
            self.decode_wait_started.entry(index)
        {
            entry.insert(Instant::now());
            if let Some(epoch) = &self.decode_epoch {
                epoch.fetch_add(1, Ordering::SeqCst);
            }
        }
        if self.pending_decodes.contains(&index) {
            return current;
        }
        if self.request_decode(index, target_width, false) {
            return current;
        }
        if current.is_none() && self.request_decode_any_width(index) {
            // Fallback decode of the compressed copy at its stored width; the
            // target-width render proceeds in parallel and replaces it.
            self.request_page_render(index, target_width);
            return current;
        }

        self.request_page_render(index, target_width);
        current
    }

    /// Sends the compressed copy of `index` at `target_width` to the display thread. Returns false when there is
    /// no such copy, a decode is already pending, or the display thread is gone.
    pub(crate) fn request_decode(
        &mut self,
        index: usize,
        target_width: usize,
        prefetch: bool,
    ) -> bool {
        if self.pending_decodes.contains(&index) {
            return false;
        }
        let Some((width, _)) = self.compressed_dimensions.get(&index).copied() else {
            return false;
        };
        if width != target_width {
            return false;
        }
        self.send_decode(index, prefetch)
    }

    /// Like `request_decode`, but accepts the compressed copy at whatever width
    /// it was stored. Used for the fallback image while a target-width render
    /// is in flight, so a page with a cached copy is never blank.
    fn request_decode_any_width(&mut self, index: usize) -> bool {
        if self.pending_decodes.contains(&index) || !self.compressed_dimensions.contains_key(&index)
        {
            return false;
        }
        self.send_decode(index, false)
    }

    fn send_decode(&mut self, index: usize, prefetch: bool) -> bool {
        let (Some(compressed), Some((width, height))) = (
            self.compressed_pages.get(&index),
            self.compressed_dimensions.get(&index).copied(),
        ) else {
            return false;
        };
        // Wanted decodes take the dedicated lane; prefetch decodes take the prefetch lane.
        let lane = if prefetch {
            &self.decode_tx
        } else {
            &self.decode_wanted_tx
        };
        let Some(tx) = lane else {
            return false;
        };
        // A wanted decode bumps the epoch, which makes the prefetch lane skip prefetch decodes that
        // were queued before it. A prefetch decode just carries the current epoch.
        let epoch = match &self.decode_epoch {
            Some(epoch) if prefetch => epoch.load(Ordering::SeqCst),
            Some(epoch) => epoch.fetch_add(1, Ordering::SeqCst) + 1,
            None => 0,
        };
        let command = DecodeCommand::Decode {
            generation: self.generation,
            page_index: index,
            compressed: compressed.clone(),
            width,
            height,
            prefetch,
            epoch,
        };
        if tx.send(command).is_err() {
            return false;
        }
        self.pending_decodes.insert(index);
        true
    }

    /// Per-frame housekeeping for the dwell gate: the dwell and display-wait stamps of
    /// pages that left the screen are pruned, which cancels their pending upload.
    pub(crate) fn prune_display_stamps(&mut self) {
        let wanted = self.wanted_pages;
        self.page_shown_since
            .retain(|page, _| is_wanted(*page, wanted));
        // A display wait only measures time on screen; leaving cancels it like the dwell.
        self.decode_wait_started
            .retain(|page, _| is_wanted(*page, wanted));
    }

    fn has_texture_at_width(&self, index: usize, target_width: usize) -> bool {
        self.textures
            .get(&index)
            .is_some_and(|texture| texture.resolution()[0] == target_width)
    }

    fn has_compressed_at_width(&self, index: usize, target_width: usize) -> bool {
        self.compressed_dimensions
            .get(&index)
            .is_some_and(|(width, _)| *width == target_width)
    }

    fn has_page_at_width(&self, index: usize, target_width: usize) -> bool {
        self.has_texture_at_width(index, target_width)
            || self.has_compressed_at_width(index, target_width)
    }

    pub(crate) fn request_range_render(
        &mut self,
        ctx: &egui::Context,
        first: usize,
        last: usize,
        page_width: f32,
    ) {
        for index in first..=last {
            let target_width = self.render_width(ctx, index, page_width);
            if self.has_page_at_width(index, target_width) || self.pending_renders.contains(&index)
            {
                continue;
            }
            self.request_page_render(index, target_width);
        }
    }

    /// Prefetches pages after the visible range while idle, keeping several jobs in flight at once.
    /// While the GPU work memory has headroom, pages are decoded from the compressed cache and
    /// uploaded as textures ahead of the view; once it is full, prefetch renders further pages
    /// into the compressed cache while that has room. Prefetch never evicts to make room.
    /// In-flight jobs stay one short of the render pool's size, so a visible render always has
    /// a slot that can start right away, and prefetch decodes ride their own lane, which a
    /// wanted decode supersedes.
    pub(crate) fn prefetch_next_page(&mut self, ctx: &egui::Context) {
        if !self.any_document_loaded {
            return;
        }
        self.upload_prefetched_textures(ctx);
        let budget = self
            .render_pool
            .as_ref()
            .map_or(1, |pool| prefetch_budget(pool.thread_count()));
        while self.pending_prefetch.len() < budget {
            if !self.issue_one_prefetch(ctx) {
                break;
            }
        }
    }

    /// Uploads prefetch-decoded pages as GPU textures, a few per frame and only
    /// while they fit in the GPU work memory headroom. Pages that fell behind
    /// the view or already have a texture are dropped from the queue.
    fn upload_prefetched_textures(&mut self, ctx: &egui::Context) {
        let wanted = self.wanted_pages;
        let textured: rustc_hash::FxHashSet<usize> = self
            .prefetch_uploads
            .iter()
            .filter(|(page, image)| self.has_texture_at_width(*page, image.resolution()[0]))
            .map(|(page, _)| *page)
            .collect();
        self.prefetch_uploads.retain(|(page, _)| {
            !(*page >= wanted.0 && *page <= wanted.1) && !textured.contains(page)
        });
        let mut uploaded = 0;
        while uploaded < MAX_PREFETCH_UPLOADS_PER_FRAME {
            let Some((_, image)) = self.prefetch_uploads.first() else {
                break;
            };
            let bytes = image.pixels().len() * 4;
            if !gpu_prefetch_fits(
                self.gpu_work_memory_used_bytes,
                self.gpu_work_memory_limit_bytes(),
                bytes,
            ) {
                break;
            }
            let (page, image) = self.prefetch_uploads.remove(0);
            let texture = ctx.load_texture(
                format!("pdf-page-{page}-{}", image.resolution()[0]),
                image,
                egui::TextureOptions::default(),
            );
            self.store_texture(page, texture, bytes);
            uploaded += 1;
        }
    }

    /// Issues the next single prefetch job. Returns false when there is nothing
    /// (more) to prefetch right now.
    fn issue_one_prefetch(&mut self, ctx: &egui::Context) -> bool {
        let len = self.page_sizes.len();
        // Both directions, weighted forward: three pages ahead,
        // one behind, widening outward.
        let order = prefetch_order(self.wanted_pages, len);
        let display_width = self.last_page_width;
        // First page ahead without a base texture: decode it into the GPU work
        // memory if its compressed copy exists and fits, render it into the
        // compressed cache if it has no copy yet.
        let next = order.iter().copied().find(|&index| {
            let target_width = self.render_width(ctx, index, display_width);
            !self.has_texture_at_width(index, target_width)
                && !self.unrenderable_pages.contains(&index)
                && !self.pending_prefetch.contains(&index)
                && !self.pending_renders.contains(&index)
                && !self.pending_decodes.contains(&index)
                && !self.prefetch_uploads.iter().any(|(page, _)| *page == index)
        });
        if let Some(index) = next {
            let target_width = self.render_width(ctx, index, display_width);
            if self.has_compressed_at_width(index, target_width) {
                let estimate = self
                    .compressed_dimensions
                    .get(&index)
                    .map_or(0, |&(width, height)| width * height * 4);
                // Queued uploads are decoded RGBA waiting for the GPU:
                // count them against the headroom, or every completed
                // decode frees the pending slot for another while the
                // queue itself grows without bound (the used-bytes
                // total only moves at upload time).
                let queued_bytes: usize = self
                    .prefetch_uploads
                    .iter()
                    .map(|(_, image)| image.pixels().len() * 4)
                    .sum();
                if gpu_prefetch_fits(
                    self.gpu_work_memory_used_bytes.saturating_add(queued_bytes),
                    self.gpu_work_memory_limit_bytes(),
                    estimate,
                ) && self.request_decode(index, target_width, true)
                {
                    self.pending_prefetch.insert(index);
                    return true;
                }
                // GPU work memory is full: fall through to filling the
                // compressed cache further ahead instead.
            } else if self.compressed_has_room() {
                return self.request_prefetch_render(index, target_width);
            } else {
                return false;
            }
        }
        // Every page ahead has a texture or a compressed copy that does not fit
        // in the GPU headroom: render the first page without data into the
        // compressed cache.
        if !self.compressed_has_room() {
            return false;
        }
        let next = order.iter().copied().find(|&index| {
            let target_width = self.render_width(ctx, index, display_width);
            !self.has_page_at_width(index, target_width)
                && !self.unrenderable_pages.contains(&index)
                && !self.pending_prefetch.contains(&index)
                && !self.pending_renders.contains(&index)
        });
        match next {
            Some(index) => {
                let target_width = self.render_width(ctx, index, display_width);
                self.request_prefetch_render(index, target_width)
            }
            None => false,
        }
    }
}

/// Prefetch candidate order around the wanted range: three pages
/// ahead, one behind, widening outward (forward is the usual
/// reading direction, but going back should be warm too).
fn prefetch_order(wanted: (usize, usize), len: usize) -> Vec<usize> {
    let mut order = Vec::new();
    let mut ahead = wanted.1 + 1;
    let mut behind = wanted.0;
    loop {
        let mut progressed = false;
        for _ in 0..3 {
            if ahead < len {
                order.push(ahead);
                ahead += 1;
                progressed = true;
            }
        }
        if behind > 0 {
            behind -= 1;
            order.push(behind);
            progressed = true;
        }
        if !progressed {
            return order;
        }
    }
}

/// Most prefetch texture uploads started in one frame, counted in pages.
const MAX_PREFETCH_UPLOADS_PER_FRAME: usize = 2;

/// Whether a prefetched texture of `estimate` bytes fits in the GPU work
/// memory headroom. Prefetch never evicts to make room.
fn gpu_prefetch_fits(used_bytes: usize, limit_bytes: usize, estimate: usize) -> bool {
    used_bytes.saturating_add(estimate) <= limit_bytes
}

/// How many prefetch jobs may be in flight at once: all render slots but one, so a visible render
/// always has a slot free. A single-thread pool still gets one, or prefetch would never run.
fn prefetch_budget(pool_threads: usize) -> usize {
    pool_threads.saturating_sub(1).max(1)
}

#[cfg(test)]
mod tests;
