//! デバッグ用オーバーレイ（実行時の設定 `memory_overlay` で表示する。Cargo feature は不要）。
//!
//! 表示するもの:
//! - 左下の統計パネル: GPU テクスチャ・先読み在庫・圧縮キャッシュのメモリ使用量と上限（設定と同じ並び）、保持ページ数、描画スレッドごとの処理中ページ。
//! - 各ページの左上に赤字で出す圧縮形式（`未決定` / `LZ4` / `JPEG`）と、計測済みの段階別所要時間（描画／圧縮／展開／表示／タイル）。
//!
//! 開発者向けの道具なので文言は日本語固定で、数値の整形は関数の中で行う。

use std::time::Duration;

use eframe::egui;

use crate::app::PdfReaderApp;
use crate::rendering::page::StageTimings;
use crate::rendering::page_codec::{CompressedPage, PageCodec};
use crate::rendering::pool::RenderPool;

const BYTES_PER_MB: f64 = 1024.0 * 1024.0;
/// 描画中はスレッドの状態が画面に出るよう、この間隔で再描画を予約する（描画がない間は予約しない）。
const SLOT_REFRESH: Duration = Duration::from_millis(100);

/// バイト数を `12.3 MB` の形にする。
pub(crate) fn format_mb(bytes: usize) -> String {
    format!("{:.1} MB", bytes as f64 / BYTES_PER_MB)
}

/// `使用量 / 上限` の形にする。
pub(crate) fn format_usage(used: usize, limit: usize) -> String {
    format!("{} / {}", format_mb(used), format_mb(limit))
}

/// 描画スレッドの 1 セルの文字。処理中なら 1 始まりのページ番号（画面のページ表示と同じ）、なければ `idle`。
pub(crate) fn slot_label(slot: Option<usize>) -> String {
    match slot {
        Some(index) => (index + 1).to_string(),
        None => "idle".to_string(),
    }
}

/// ページの圧縮形式の表示。決まっていなければ `未決定`。
pub(crate) fn codec_label(codec: Option<PageCodec>) -> &'static str {
    match codec {
        None => "未決定",
        Some(PageCodec::Lz4) => "LZ4",
        Some(PageCodec::Jpeg) => "JPEG",
    }
}

/// 段階別所要時間の表示（例: `描画812ms 圧縮96ms 表示2040ms`）。計測済みの段階だけを並べ、
/// 何も無ければ `None`。
pub(crate) fn timing_label(timings: Option<&StageTimings>) -> Option<String> {
    let timings = timings?;
    let mut parts = Vec::new();
    if let Some(ms) = timings.render_ms {
        parts.push(format!("描画{ms}ms"));
    }
    if let Some(ms) = timings.compress_ms {
        parts.push(format!("圧縮{ms}ms"));
    }
    if let Some(ms) = timings.decode_ms {
        parts.push(format!("展開{ms}ms"));
    }
    if let Some(ms) = timings.display_ms {
        parts.push(format!("表示{ms}ms"));
    }
    if let Some(ms) = timings.tile_ms {
        parts.push(format!("タイル{ms}ms"));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// ページの圧縮形式の判定元。キャッシュ上の実体を優先し、無ければ文書内で決めた固定値（pin）を使う。
/// どちらも無ければ `None`（未決定）。
pub(crate) fn decided_codec(entry: Option<PageCodec>, pin: Option<PageCodec>) -> Option<PageCodec> {
    entry.or(pin)
}

impl PdfReaderApp {
    /// ページの圧縮形式。キャッシュ上の実体（[`CompressedPage::codec`]）を優先し、無ければ pin を見る。
    /// force LZ4 のときは pin が記録されないが、保存される実体は LZ4 なので実体側で判定できる。
    pub(crate) fn decided_codec_of(&self, index: usize) -> Option<PageCodec> {
        let entry = self.compressed_pages.get(&index).map(CompressedPage::codec);
        let pin = self
            .render_pool
            .as_ref()
            .and_then(|pool: &RenderPool| pool.pinned_codec(index));
        decided_codec(entry, pin)
    }

    /// 1 ページ分の圧縮形式ラベルを、ページ矩形の左上に赤字で描く。
    /// 計測済みの段階別所要時間があれば、その下に続けて出す。
    pub(crate) fn paint_codec_label(&self, ui: &egui::Ui, index: usize, page_rect: egui::Rect) {
        if !self.memory_overlay {
            return;
        }
        let mut text = codec_label(self.decided_codec_of(index)).to_string();
        if let Some(timings) = timing_label(self.page_timings.get(&index)) {
            text.push('\n');
            text.push_str(&timings);
        }
        ui.painter().text(
            page_rect.left_top() + egui::vec2(6.0, 6.0),
            egui::Align2::LEFT_TOP,
            text,
            egui::FontId::proportional(12.0),
            egui::Color32::RED,
        );
    }

    /// 左下の統計パネル。操作は受けない（`interactable(false)`）。
    pub(crate) fn show_debug_stats(&self, ctx: &egui::Context) {
        // Returns before any stats are read when the setting is off.
        if !self.memory_overlay {
            return;
        }
        let texture_limit = self.gpu_work_memory_mb.saturating_mul(1024 * 1024);
        let slots = self
            .render_pool
            .as_ref()
            .map(RenderPool::slot_snapshot)
            .unwrap_or_default();
        let text = |value: String| egui::RichText::new(value).size(11.0).monospace();
        // The labels are the settings dialog's own names, so the overlay and the
        // settings always agree on what each store is called.
        let lang = self.language;
        let gpu_label = lang.tr("ワークGPUメモリ", "GPU work memory");
        let cache_label = lang.tr("圧縮キャッシュ", "Compressed cache");
        let pages_word = lang.tr("ページ数", "Pages");

        egui::Area::new(egui::Id::unique("debug-stats"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(8.0, -8.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(text(format!(
                        "{}: {}",
                        gpu_label,
                        format_usage(self.gpu_work_memory_used_bytes, texture_limit)
                    )));
                    ui.label(text(format!(
                        "{}: {}",
                        cache_label,
                        format_usage(
                            self.compressed_bytes_total,
                            self.compressed_cache_limit_bytes
                        )
                    )));
                    ui.label(text(format!(
                        "{} ({}): {}",
                        pages_word,
                        gpu_label,
                        self.texture_bytes.len()
                    )));
                    if !self.tiles.is_empty() {
                        ui.label(text(format!(
                            "{} ({}): {}",
                            pages_word,
                            lang.tr("タイル", "Tiles"),
                            self.tiles.len()
                        )));
                    }
                    ui.label(text(format!(
                        "{} ({}): {}",
                        pages_word,
                        cache_label,
                        self.compressed_pages.len()
                    )));
                    ui.horizontal(|ui| {
                        ui.label(text("render".to_string()));
                        for slot in &slots {
                            ui.label(text(format!("[{}]", slot_label(*slot))));
                        }
                    });
                });
            });

        if !self.pending_renders.is_empty() {
            ctx.request_repaint_after(SLOT_REFRESH);
        }
    }
}

#[cfg(test)]
mod tests;
