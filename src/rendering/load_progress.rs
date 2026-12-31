//! Light-blue bar under the toolbar while a document is opening.
//!
//! The first `READ_SHARE` of the bar is real progress: `bytes_read / file_size` of the file read
//! reported by the render pool. Once the read completes, the fill eases from `READ_SHARE` toward
//! `PARSE_CAP` while hayro parses, because hayro gives no parse progress. If the file size is
//! unknown no read reports arrive, and the fill eases toward `LOAD_CAP` on time alone.
//!
//! The bar is shown only while an open is in flight (a document of the set queued or loading,
//! no password prompt, no error). When the set has loaded it jumps to full for a moment and disappears.

use std::time::Duration;

use eframe::egui;

use crate::app::{DocState, PdfReaderApp};
use crate::platform::top_inset::top_inset_points;

pub(crate) const BAR_COLOR: egui::Color32 = egui::Color32::from_rgb(79, 195, 247);
pub(crate) const BAR_HEIGHT: f32 = 3.0;
/// Time-only fallback: the fill never reaches this fraction of the width. Used when the file size is unknown.
pub(crate) const LOAD_CAP: f32 = 0.9;
/// The file read owns the fill up to this fraction; the read's end leaves the fill here.
pub(crate) const READ_SHARE: f32 = 0.85;
/// After the read, the parse phase eases from `READ_SHARE` toward this fraction and never reaches it.
pub(crate) const PARSE_CAP: f32 = 0.98;
/// Time constant of the ease: after this many seconds the eased part is `1 - 1/e` of its cap (about 57%).
const LOAD_TIME_CONSTANT_SECS: f64 = 2.0;
/// How long the full bar stays after the document loads.
const FINISH_SECS: f64 = 0.2;
/// Repaint interval while the bar is visible; the app otherwise sleeps.
pub(crate) const REPAINT_INTERVAL: Duration = Duration::from_millis(16);

/// Fill fraction after `elapsed_secs` of loading: `LOAD_CAP * (1 - exp(-t / tau))`.
/// Monotonic, starts at 0, approaches `LOAD_CAP` asymptotically and never reaches it.
/// Negative elapsed times count as 0.
pub(crate) fn load_fraction(elapsed_secs: f64) -> f32 {
    let elapsed = elapsed_secs.max(0.0);
    (LOAD_CAP as f64 * (1.0 - (-elapsed / LOAD_TIME_CONSTANT_SECS).exp())) as f32
}

/// Fill target of the two-phase bar.
///
/// * While reading (`parse_elapsed_secs` is `None`): `READ_SHARE * read_fraction`, with `read_fraction`
///   clamped to `[0, 1]`. Exact: 0 at the start, half of `READ_SHARE` at half the file, `READ_SHARE` at the end.
/// * After the read (`Some(seconds since the read completed)`): `READ_SHARE` at 0 seconds, then the same ease
///   as `load_fraction` toward `PARSE_CAP`. Never above `PARSE_CAP`.
///
/// The two phases meet at `READ_SHARE`, so the target never falls across the boundary.
pub(crate) fn two_phase_target(read_fraction: f32, parse_elapsed_secs: Option<f64>) -> f32 {
    match parse_elapsed_secs {
        None => READ_SHARE * read_fraction.clamp(0.0, 1.0),
        Some(elapsed) => {
            let elapsed = elapsed.max(0.0);
            let eased = 1.0 - (-elapsed / LOAD_TIME_CONSTANT_SECS).exp();
            (READ_SHARE + (PARSE_CAP - READ_SHARE) * eased as f32).min(PARSE_CAP)
        }
    }
}

/// `bytes_read / file_size` clamped to `[0, 1]`. An empty file counts as fully read.
pub(crate) fn read_fraction(bytes_read: u64, file_size: u64) -> f32 {
    if file_size == 0 {
        return 1.0;
    }
    (bytes_read as f64 / file_size as f64).min(1.0) as f32
}

/// What the read reports say about the open in flight.
#[derive(Clone, Copy, Default)]
enum ReadState {
    /// No read report: the size was unknown, so the time-only fallback applies.
    #[default]
    Untracked,
    /// Reading; the value is `bytes_read / file_size`.
    Reading(f32),
    /// The whole file has been read; the parse phase is running.
    Complete,
}

/// Per-frame state of the bar: when the current load started and when it finished, plus the read reports.
#[derive(Default)]
pub(crate) struct LoadProgress {
    started: Option<f64>,
    finished: Option<f64>,
    read: ReadState,
    /// Frame time at which the read was seen to be complete, the start of the parse phase.
    parse_started: Option<f64>,
    /// The fill last returned. The target never pulls it back, so the bar is monotonic.
    shown: f32,
}

impl LoadProgress {
    /// Records a read report of the open in flight. `complete` marks the end of the read.
    pub(crate) fn report_read(&mut self, bytes_read: u64, file_size: u64, complete: bool) {
        self.read = if complete {
            ReadState::Complete
        } else {
            ReadState::Reading(read_fraction(bytes_read, file_size))
        };
    }

    /// Advances the bar to frame time `now` (seconds). `in_flight` is the open-in-progress
    /// condition; `loaded` is `any_document_loaded`. Returns the fill fraction to draw, or `None` when hidden.
    pub(crate) fn update(&mut self, now: f64, in_flight: bool, loaded: bool) -> Option<f32> {
        if in_flight {
            self.finished = None;
            let started = *self.started.get_or_insert(now);
            let target = match self.read {
                ReadState::Untracked => load_fraction(now - started),
                ReadState::Reading(fraction) => two_phase_target(fraction, None),
                ReadState::Complete => {
                    let parse_started = *self.parse_started.get_or_insert(now);
                    two_phase_target(1.0, Some(now - parse_started))
                }
            };
            self.shown = self.shown.max(target);
            return Some(self.shown);
        }
        if loaded && self.started.is_some() {
            let finished = *self.finished.get_or_insert(now);
            if now - finished < FINISH_SECS {
                return Some(1.0);
            }
        }
        // Errors, password prompts and finished bars all end here; the next open starts afresh.
        *self = Self::default();
        None
    }
}

/// Paints the bar `BAR_HEIGHT` tall with its top edge at `top_y`, filling `fraction` of the window width.
pub(crate) fn paint(ctx: &egui::Context, top_y: f32, fraction: f32) {
    let content = ctx.content_rect();
    let rect = egui::Rect::from_min_size(
        egui::pos2(content.left(), top_y),
        egui::vec2(content.width() * fraction.clamp(0.0, 1.0), BAR_HEIGHT),
    );
    let layer = egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("load-progress-bar"),
    );
    ctx.layer_painter(layer).rect_filled(rect, 0.0, BAR_COLOR);
}

impl PdfReaderApp {
    /// Draws the load bar under the toolbar, or nothing. `overlay` is whether the toolbar is the
    /// auto-hide overlay (its rect is in `toolbar_rect`) or sits in the layout (`in_flow_toolbar_bottom`).
    pub(crate) fn load_progress_bar(&mut self, ctx: &egui::Context, overlay: bool) {
        // A set loads while any of its documents is queued or in flight, including appends
        // behind an already readable set.
        let in_flight = self
            .documents
            .iter()
            .any(|entry| matches!(entry.state, DocState::Queued | DocState::Loading))
            && self.password_prompt.is_none()
            && self.error.is_none();
        let now = ctx.input(|input| input.time);
        let Some(fraction) = self
            .load_progress
            .update(now, in_flight, self.any_document_loaded)
        else {
            return;
        };
        let bottom = if overlay {
            // A hidden overlay leaves its slot at the top, just below the status-bar inset.
            self.toolbar_rect
                .map_or(top_inset_points(ctx), |rect| rect.max.y)
        } else {
            self.in_flow_toolbar_bottom
        };
        paint(ctx, bottom, fraction);
        ctx.request_repaint_after(REPAINT_INTERVAL);
    }
}

#[cfg(test)]
mod tests;
