//! Region (tile) rendering for zoom above 100% of true size.
//!
//! A whole page is never rendered wider than its 100% true-size width (the base
//! image, see `cache::base_render_width`); that base image is what the compressed
//! cache, idle prefetch and the texture LRU hold, and it is shown scaled up as a
//! fallback. Above 100% the visible window region of the page (plus a margin) is
//! rendered separately at full display scale as one tile texture per page and
//! drawn over the base, so memory and render work stay bounded by the viewport
//! instead of growing with zoom squared. Scrolling inside the margin reuses the
//! tile; scrolling past it requests a new tile while the old tile (or the base)
//! stays on screen, so the page never blanks.

use std::time::{Duration, Instant};

use eframe::egui;

use crate::app::{PdfReaderApp, entry_for_page};
use crate::rendering::cache::{TEXTURE_UPLOAD_DWELL, is_wanted};

/// Margin added around the visible region, as a fraction of the visible size on
/// each side. A quarter keeps the tile at most 1.5x the viewport per dimension
/// (2.25x its pixels) while absorbing ordinary scroll steps.
pub(crate) const TILE_MARGIN_FRACTION: f32 = 0.25;

/// Tile full widths are quantized to this step, so small pinch changes reuse the
/// current tile instead of queueing a render per frame. The tile is drawn scaled
/// to its page shares, so a few percent of scale error is invisible.
const TILE_WIDTH_STEP: usize = 64;

/// Least time between tile requests for one page. Bounds queue churn while a fast
/// scroll crosses tile margins repeatedly; the stamp check in the render pool
/// drops superseded queued jobs, this bounds how often new ones are issued.
const TILE_REQUEST_INTERVAL: Duration = Duration::from_millis(100);

/// One tile render job: a pixel rect of the page rendered at `full_width` (the
/// width the whole page would have at the current zoom), without rendering the
/// rest of the page. Coordinates are in that full-resolution pixel space, in
/// page orientation (unturned), matching the base texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TileSpec {
    pub(crate) full_width: usize,
    pub(crate) full_height: usize,
    pub(crate) x: usize,
    pub(crate) y: usize,
    pub(crate) width: usize,
    pub(crate) height: usize,
}

impl TileSpec {
    /// Page shares (0..1) this tile covers: `(x0, y0, x1, y1)` in page orientation.
    pub(crate) fn shares(&self) -> (f32, f32, f32, f32) {
        (
            self.x as f32 / self.full_width.max(1) as f32,
            self.y as f32 / self.full_height.max(1) as f32,
            (self.x + self.width) as f32 / self.full_width.max(1) as f32,
            (self.y + self.height) as f32 / self.full_height.max(1) as f32,
        )
    }

    /// Whether this tile fully covers the visible pixel rect `(x0, y0, x1, y1)`
    /// of a page rendered `full_width` wide. A different full width means the
    /// zoom moved on, so the tile no longer counts as covering.
    pub(crate) fn covers(&self, full_width: usize, visible: (f32, f32, f32, f32)) -> bool {
        self.full_width == full_width
            && (self.x as f32) <= visible.0
            && (self.y as f32) <= visible.1
            && ((self.x + self.width) as f32) >= visible.2
            && ((self.y + self.height) as f32) >= visible.3
    }
}

/// A tile texture held for one page, with the spec it was rendered from.
pub(crate) struct TileTexture {
    pub(crate) texture: egui::TextureHandle,
    pub(crate) spec: TileSpec,
    pub(crate) bytes: usize,
}

/// Full page height in pixels for a page rendered `full_width` wide, matching
/// hayro's truncation of `page_height * scale` (see `render::render_scale`).
pub(crate) fn full_height_for(full_width: usize, pdf_size: (f32, f32)) -> usize {
    if pdf_size.0 <= 0.0 {
        return full_width.max(1);
    }
    let scale = (full_width as f32 + 0.5) / pdf_size.0;
    ((pdf_size.1 * scale) as usize).max(1)
}

/// Quantizes a full width to `TILE_WIDTH_STEP` (see its doc).
pub(crate) fn quantized_full_width(full_width: usize) -> usize {
    ((full_width + TILE_WIDTH_STEP / 2) / TILE_WIDTH_STEP * TILE_WIDTH_STEP).max(TILE_WIDTH_STEP)
}

/// Visible pixel rect `(x0, y0, x1, y1)` for page shares `(x0, y0, x1, y1)`
/// of a page rendered `full_width` x `full_height`.
pub(crate) fn visible_px_rect(
    full_width: usize,
    full_height: usize,
    shares: (f32, f32, f32, f32),
) -> (f32, f32, f32, f32) {
    (
        shares.0.clamp(0.0, 1.0) * full_width as f32,
        shares.1.clamp(0.0, 1.0) * full_height as f32,
        shares.2.clamp(0.0, 1.0) * full_width as f32,
        shares.3.clamp(0.0, 1.0) * full_height as f32,
    )
}

/// Tile spec covering the visible shares plus `TILE_MARGIN_FRACTION` of margin,
/// clamped to the page and to `max_side` per dimension. `None` when nothing of
/// the page is visible.
pub(crate) fn tile_spec_for_visible(
    full_width: usize,
    full_height: usize,
    shares: (f32, f32, f32, f32),
    max_side: usize,
) -> Option<TileSpec> {
    let visible = visible_px_rect(full_width, full_height, shares);
    if visible.2 <= visible.0 || visible.3 <= visible.1 {
        return None;
    }
    let margin_x = (visible.2 - visible.0) * TILE_MARGIN_FRACTION;
    let margin_y = (visible.3 - visible.1) * TILE_MARGIN_FRACTION;
    let x0 = (visible.0 - margin_x).floor().max(0.0) as usize;
    let y0 = (visible.1 - margin_y).floor().max(0.0) as usize;
    let x1 = ((visible.2 + margin_x).ceil() as usize).min(full_width);
    let y1 = ((visible.3 + margin_y).ceil() as usize).min(full_height);
    // Keep the visible rect inside even when the margin would exceed the
    // texture side limit: shrink the margin, never the coverage.
    let width = (x1 - x0).min(max_side.max(1));
    let height = (y1 - y0).min(max_side.max(1));
    let x = x0.min(full_width.saturating_sub(width));
    let y = y0.min(full_height.saturating_sub(height));
    Some(TileSpec {
        full_width,
        full_height,
        x,
        y,
        width: width.max(1),
        height: height.max(1),
    })
}

impl PdfReaderApp {
    /// Tile to draw over page `index`'s base image this frame, if any. Above
    /// 100% this also requests a fresh tile when the held one no longer covers
    /// the visible region; the held tile (drawn scaled to its shares) is
    /// returned meanwhile so the page never blanks. At or below 100% there is
    /// no tile and the base image is the final image.
    pub(crate) fn tile_for_page(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        page_width: f32,
        page_rect: egui::Rect,
        clip_rect: egui::Rect,
    ) -> Option<(egui::TextureHandle, TileSpec)> {
        let full_width = quantized_full_width(self.full_render_width(ctx, index, page_width));
        let base_width = self.base_render_width(ctx, index);
        let held = self
            .tiles
            .get(&index)
            .map(|tile| (tile.texture.clone(), tile.spec));
        if full_width <= base_width {
            return None;
        }
        let Some(pdf_size) = self.page_sizes.get(index).copied() else {
            return held;
        };
        let visible_rect = page_rect.intersect(clip_rect);
        if visible_rect.is_negative() || page_rect.width() <= 0.0 || page_rect.height() <= 0.0 {
            return held;
        }
        // Visible shares in displayed orientation, mapped back to page shares.
        let display_shares = (
            (visible_rect.min.x - page_rect.min.x) / page_rect.width(),
            (visible_rect.min.y - page_rect.min.y) / page_rect.height(),
            (visible_rect.max.x - page_rect.min.x) / page_rect.width(),
            (visible_rect.max.y - page_rect.min.y) / page_rect.height(),
        );
        let a = self
            .view_rotation
            .display_to_pdf_share((display_shares.0, display_shares.1));
        let b = self
            .view_rotation
            .display_to_pdf_share((display_shares.2, display_shares.3));
        let shares = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
        let full_height = full_height_for(full_width, pdf_size);
        let visible = visible_px_rect(full_width, full_height, shares);
        if let Some((_, spec)) = &held
            && spec.covers(full_width, visible)
        {
            self.touch_tile(index);
            return held;
        }
        self.request_tile(ctx, index, full_width, full_height, shares);
        held
    }

    /// Queues a tile render for the visible shares unless one is already pending
    /// for the same spec, the page has not dwelled on screen yet (fast-scroll
    /// pass-through), or the last request was too recent.
    fn request_tile(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        full_width: usize,
        full_height: usize,
        shares: (f32, f32, f32, f32),
    ) {
        if self.unrenderable_pages.contains(&index)
            || self
                .tile_failures
                .get(&index)
                .is_some_and(|&n| n >= crate::rendering::page::MAX_RENDER_ATTEMPTS)
        {
            return;
        }
        let max_side = ctx.input(|input| input.max_texture_side);
        let Some(spec) = tile_spec_for_visible(full_width, full_height, shares, max_side) else {
            return;
        };
        if self
            .pending_tiles
            .get(&index)
            .is_some_and(|&(pending, _)| pending == spec)
        {
            return;
        }
        // The dwell gate mirrors texture uploads: a page a fast scroll merely
        // passes through never starts a tile render.
        let shown_for = self
            .page_shown_since
            .get(&index)
            .map(|since| since.elapsed())
            .unwrap_or(TEXTURE_UPLOAD_DWELL);
        if shown_for < TEXTURE_UPLOAD_DWELL {
            ctx.request_repaint_after(TEXTURE_UPLOAD_DWELL - shown_for);
            return;
        }
        if let Some(&last) = self.tile_requested_at.get(&index) {
            let since = last.elapsed();
            if since < TILE_REQUEST_INTERVAL {
                ctx.request_repaint_after(TILE_REQUEST_INTERVAL - since);
                return;
            }
        }
        let Some(id) = entry_for_page(&self.documents, index) else {
            return;
        };
        self.tile_stamp_counter = self.tile_stamp_counter.wrapping_add(1);
        let stamp = self.tile_stamp_counter;
        let wanted = self.wanted_pages;
        let Some(pool) = self.render_pool.as_mut() else {
            return;
        };
        if pool.request_tile(id, index, spec, stamp, wanted) {
            self.pending_tiles.insert(index, (spec, stamp));
            self.tile_requested_at.insert(index, Instant::now());
        }
    }

    fn touch_tile(&mut self, index: usize) {
        self.gpu_lru_counter = self.gpu_lru_counter.wrapping_add(1);
        let stamp = self.gpu_lru_counter;
        self.tile_last_used.insert(index, stamp);
    }

    /// Stores a finished tile, replacing the page's previous tile. Counted in
    /// the GPU work-memory budget like page textures.
    pub(crate) fn store_tile(
        &mut self,
        index: usize,
        texture: egui::TextureHandle,
        spec: TileSpec,
    ) {
        let bytes = spec.width * spec.height * 4;
        if let Some(old) = self.tiles.insert(
            index,
            TileTexture {
                texture,
                spec,
                bytes,
            },
        ) {
            self.gpu_work_memory_used_bytes =
                self.gpu_work_memory_used_bytes.saturating_sub(old.bytes);
        }
        self.gpu_work_memory_used_bytes = self.gpu_work_memory_used_bytes.saturating_add(bytes);
        self.touch_tile(index);
        self.enforce_gpu_work_memory_limit();
    }

    /// Evicts the oldest tile whose page is off screen. Returns false when no
    /// tile can go (all held tiles belong to wanted pages, or there are none).
    pub(crate) fn evict_oldest_tile(&mut self) -> bool {
        let Some(oldest) = self
            .tile_last_used
            .iter()
            .filter(|(index, _)| !is_wanted(**index, self.wanted_pages))
            .min_by_key(|(_, stamp)| **stamp)
            .map(|(index, _)| *index)
        else {
            return false;
        };
        self.tile_last_used.remove(&oldest);
        if let Some(mut tile) = self.tiles.remove(&oldest) {
            self.gpu_work_memory_used_bytes =
                self.gpu_work_memory_used_bytes.saturating_sub(tile.bytes);
            tile.texture.set(
                egui::ColorImage::new([1, 1], vec![egui::Color32::WHITE]),
                egui::TextureOptions::default(),
            );
        }
        true
    }

    /// Drops every tile and pending tile job (document set replaced).
    pub(crate) fn clear_tiles(&mut self) {
        for (_, tile) in self.tiles.drain() {
            self.gpu_work_memory_used_bytes =
                self.gpu_work_memory_used_bytes.saturating_sub(tile.bytes);
        }
        self.tile_last_used.clear();
        self.pending_tiles.clear();
        self.tile_failures.clear();
        self.tile_requested_at.clear();
    }
}

#[cfg(test)]
mod tests;
