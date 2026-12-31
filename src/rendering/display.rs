use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Instant;

use eframe::egui;

use crate::app::PdfReaderApp;
use crate::rendering::cache::is_wanted;
use crate::rendering::page_codec::CompressedPage;

/// Milliseconds since `started`, rounded to nearest (truncation showed sub-ms stages as 0).
pub(crate) fn rounded_ms(started: Instant) -> u32 {
    ((started.elapsed().as_micros() + 500) / 1000) as u32
}

pub(crate) enum DecodeCommand {
    Decode {
        generation: u64,
        page_index: usize,
        compressed: CompressedPage,
        width: usize,
        height: usize,
        /// Prefetch decodes travel on their own lane and are skipped once a wanted decode has bumped
        /// the epoch (see `spawn_decode_lanes`); wanted decodes travel on a dedicated lane.
        prefetch: bool,
        epoch: u64,
    },
}

pub(crate) enum DecodeResult {
    Decoded {
        generation: u64,
        page_index: usize,
        image: egui::ColorImage,
        /// How long decompressing the page took on the display thread.
        decode_ms: u32,
    },
    Failed {
        generation: u64,
        page_index: usize,
    },
    /// A prefetch decode dropped because a wanted decode superseded it. The page stays uncached as a
    /// texture and is decoded again if it is ever wanted.
    Skipped {
        generation: u64,
        page_index: usize,
    },
}

/// Spawns the two decode lanes, which share one result channel. Wanted decodes get a dedicated
/// thread, so a page the user is waiting for is decoded at once even while the prefetch lane is
/// inside a long speculative decode (a large JPEG can take several hundred milliseconds, and a
/// running decode cannot be interrupted). On the prefetch lane, the returned epoch counter is
/// bumped by every wanted decode; a prefetch decode carrying an older epoch is skipped when the
/// lane reaches it, which keeps its queue from delaying wanted pages that share a page with it.
/// The decode lanes' channels and shared counters, as returned by
/// [`spawn_decode_lanes`].
pub(crate) struct DecodeLanes {
    pub(crate) prefetch_tx: mpsc::Sender<DecodeCommand>,
    pub(crate) wanted_tx: mpsc::Sender<DecodeCommand>,
    pub(crate) result_rx: mpsc::Receiver<DecodeResult>,
    pub(crate) epoch: Arc<AtomicU64>,
    pub(crate) wanted_range: Arc<AtomicU64>,
}

pub(crate) fn spawn_decode_lanes(repaint: egui::Context) -> DecodeLanes {
    let (result_tx, result_rx) = mpsc::channel::<DecodeResult>();
    let epoch = Arc::new(AtomicU64::new(0));
    // The wanted page range, packed as (first << 32) | last and republished by
    // the view every frame. A decode whose page has scrolled out of the range
    // by the time the lane reaches it is skipped: at 100% base size one decode
    // is a multi-megabyte image, and a fast scroll otherwise queues a decode
    // for every page it passes, delaying the page it settles on by seconds.
    let wanted_range = Arc::new(AtomicU64::new(0));
    let (prefetch_tx, prefetch_rx) = mpsc::channel::<DecodeCommand>();
    thread::spawn({
        let result_tx = result_tx.clone();
        let repaint = repaint.clone();
        let epoch = Arc::clone(&epoch);
        let wanted_range = Arc::clone(&wanted_range);
        move || decode_loop(prefetch_rx, result_tx, repaint, Some(epoch), wanted_range)
    });
    let (wanted_tx, wanted_rx) = mpsc::channel::<DecodeCommand>();
    thread::spawn({
        let wanted_range = Arc::clone(&wanted_range);
        move || decode_loop(wanted_rx, result_tx, repaint, None, wanted_range)
    });
    DecodeLanes {
        prefetch_tx,
        wanted_tx,
        result_rx,
        epoch,
        wanted_range,
    }
}

/// Packs a wanted page range for the decode lanes (see `spawn_decode_lanes`).
pub(crate) fn pack_wanted_range(wanted: (usize, usize)) -> u64 {
    ((wanted.0 as u64) << 32) | (wanted.1 as u64 & 0xffff_ffff)
}

fn range_contains(packed: u64, page: usize) -> bool {
    let first = (packed >> 32) as usize;
    let last = (packed & 0xffff_ffff) as usize;
    (first..=last).contains(&page)
}

/// One decode lane. With an epoch (the prefetch lane), commands whose epoch has been superseded
/// by a wanted decode are reported as skipped instead of decoded; without one (the wanted lane)
/// every command is decoded in order.
fn decode_loop(
    command_rx: mpsc::Receiver<DecodeCommand>,
    result_tx: mpsc::Sender<DecodeResult>,
    repaint: egui::Context,
    epoch: Option<Arc<AtomicU64>>,
    wanted_range: Arc<AtomicU64>,
) {
    for command in command_rx {
        let DecodeCommand::Decode {
            generation,
            page_index,
            compressed,
            width,
            height,
            prefetch,
            epoch: command_epoch,
        } = command;
        let stale = !prefetch && !range_contains(wanted_range.load(Ordering::SeqCst), page_index);
        if stale
            || (prefetch
                && epoch
                    .as_ref()
                    .is_some_and(|epoch| command_epoch != epoch.load(Ordering::SeqCst)))
        {
            if result_tx
                .send(DecodeResult::Skipped {
                    generation,
                    page_index,
                })
                .is_err()
            {
                return;
            }
            repaint.request_repaint();
            continue;
        }
        let decode_started = Instant::now();
        let result = match compressed.decode_rgba(width, height) {
            Ok(rgba) => {
                let image = egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba);
                DecodeResult::Decoded {
                    generation,
                    page_index,
                    image,
                    decode_ms: rounded_ms(decode_started),
                }
            }
            Err(_) => DecodeResult::Failed {
                generation,
                page_index,
            },
        };
        if result_tx.send(result).is_err() {
            return;
        }
        repaint.request_repaint();
    }
}

impl PdfReaderApp {
    /// Republishes the wanted page range for the decode lanes' stale check.
    pub(crate) fn publish_wanted_range(&self) {
        if let Some(range) = &self.decode_wanted_range {
            range.store(pack_wanted_range(self.wanted_pages), Ordering::SeqCst);
        }
    }

    pub(crate) fn poll_decoded_pages(&mut self, ctx: &egui::Context) {
        // Decoded images for pages that left the view are dead weight
        // (full RGBA each); the compressed copy remains.
        let wanted = self.wanted_pages;
        self.decoded_images
            .retain(|page, _| is_wanted(*page, wanted));
        // Runs once per frame before the view draws; the texture-upload page cap counts from here.
        self.texture_uploads_this_frame = 0;
        let Some(receiver) = &self.decode_rx else {
            return;
        };
        let events: Vec<DecodeResult> = receiver.try_iter().collect();
        for event in events {
            match event {
                DecodeResult::Decoded {
                    generation,
                    page_index,
                    image,
                    decode_ms,
                } => {
                    if generation != self.generation || !self.pending_decodes.remove(&page_index) {
                        continue;
                    }
                    self.page_timings.entry(page_index).or_default().decode_ms = Some(decode_ms);
                    // The display wait is recorded at texture upload (see `texture_for_page`),
                    // so it covers render, decode, dwell, and upload queueing alike.
                    self.pending_prefetch.remove(&page_index);
                    if is_wanted(page_index, self.wanted_pages) {
                        self.decoded_images.insert(page_index, image);
                    } else if page_index > self.wanted_pages.1 {
                        // A prefetch decode: queue it for texture upload while idle
                        // (see `prefetch_next_page`), so the page is already a GPU
                        // texture when it scrolls into view.
                        self.prefetch_uploads
                            .retain(|(page, _)| *page != page_index);
                        self.prefetch_uploads.push((page_index, image));
                    }
                    // A wanted decode whose page scrolled behind the view is
                    // dropped; the compressed copy remains.
                    ctx.request_repaint();
                }
                DecodeResult::Skipped {
                    generation,
                    page_index,
                } => {
                    if generation != self.generation || !self.pending_decodes.remove(&page_index) {
                        continue;
                    }
                    self.pending_prefetch.remove(&page_index);
                    ctx.request_repaint();
                }
                DecodeResult::Failed {
                    generation,
                    page_index,
                } => {
                    if generation != self.generation || !self.pending_decodes.remove(&page_index) {
                        continue;
                    }
                    self.pending_prefetch.remove(&page_index);
                    self.decode_wait_started.remove(&page_index);
                    // 壊れた圧縮データは捨て、次回の表示要求で描画し直させる。
                    self.compressed_pages.remove(&page_index);
                    self.compressed_dimensions.remove(&page_index);
                    if let Some(len) = self.compressed_page_sizes.remove(&page_index) {
                        self.compressed_bytes_total =
                            self.compressed_bytes_total.saturating_sub(len);
                    }
                    ctx.request_repaint();
                }
            }
        }
        // Per-frame housekeeping: prune dwell stamps of pages that left the screen.
        self.prune_display_stamps();
    }
}

#[cfg(test)]
mod tests;
