//! Search bar actions and the hit highlights. The text search engine itself is in `search.rs`.

use eframe::egui;

use std::path::PathBuf;

use crate::app::{DocState, PdfReaderApp};
use crate::config::i18n::Language;
use crate::text::search::{self, SearchEvent, SearchProgress, SearchRequest, TextRequest};

const CURRENT_HIT_COLOR: egui::Color32 = egui::Color32::from_rgba_premultiplied(150, 82, 0, 150);
const OTHER_HIT_COLOR: egui::Color32 = egui::Color32::from_rgba_premultiplied(90, 81, 0, 90);

/// Whether the search cluster shows its progress spinner: a search is committed, no hit has arrived yet,
/// and that search has not finished. Once the first hit arrives the counter takes over; a search that
/// finishes with zero hits hides the spinner and leaves the existing zero-result display.
pub(crate) fn search_progress_visible(pending: bool, hit_count: usize, finished: bool) -> bool {
    pending && hit_count == 0 && !finished
}

/// Text beside the spinner naming the page being scanned, or `None` while no report has arrived.
/// Pages are shown from 1 to match the page numbers elsewhere in the app.
pub(crate) fn search_progress_label(
    language: Language,
    progress: Option<SearchProgress>,
) -> Option<String> {
    let progress = progress?;
    let page = progress.page_index + 1;
    Some(match language {
        Language::Japanese => format!("検索中: {page} / {} ページ", progress.total_pages),
        Language::English => format!("Searching: page {page} of {}", progress.total_pages),
    })
}

/// Stores a progress report if it belongs to the current search. Reports from a superseded search
/// (an older `search_id`, after a new commit, cancel or document open) are dropped.
pub(crate) fn accept_search_progress(
    stored: &mut Option<SearchProgress>,
    current_id: u64,
    event_id: u64,
    progress: SearchProgress,
) {
    if event_id == current_id {
        *stored = Some(progress);
    }
}

/// Index of the hit after (or before) `current`, wrapping past either end. `count` must be non-zero.
fn step_index(current: usize, count: usize, forward: bool) -> usize {
    if forward {
        (current + 1) % count
    } else {
        (current + count - 1) % count
    }
}

impl PdfReaderApp {
    /// Opens or closes the search session; the search thread exists only while search is open.
    pub(crate) fn set_search_open(&mut self, open: bool) {
        self.search_open = open;
        if open {
            self.ensure_text_session();
            return;
        }
        self.release_text_session_if_unused();
        self.search_hits.clear();
        self.search_current = 0;
        self.search_pending = false;
        self.search_progress = None;
        self.search_id = self.search_id.wrapping_add(1);
    }

    /// Spawns the text thread with its own copies of the loaded documents when a PDF is loaded
    /// and search or selection needs it. The session is dropped whenever the set changes, so
    /// it always covers exactly the documents loaded at this point.
    pub(crate) fn ensure_text_session(&mut self) {
        if self.text_session.is_some() || !self.any_document_loaded {
            return;
        }
        let documents: Vec<(PathBuf, Option<String>)> = self
            .documents
            .iter()
            .filter(|entry| matches!(entry.state, DocState::Loaded { .. }))
            .map(|entry| (entry.path.clone(), entry.password.clone()))
            .collect();
        if documents.is_empty() {
            return;
        }
        self.text_session = Some(search::open_session(
            documents,
            self.repaint_ctx.clone().unwrap_or_default(),
        ));
        // Links of the previous session are kept, but its requests died with it.
        self.page_links.forget_requests();
    }

    /// The text thread keeps the whole PDF in memory, so it is dropped once neither search nor selection uses it.
    /// While a document is open it stays, because the links of the visible pages come from it.
    pub(crate) fn release_text_session_if_unused(&mut self) {
        if !self.search_open && self.selection.is_none() && !self.any_document_loaded {
            self.text_session = None;
        }
    }

    /// Previous/Next (and Enter / Shift+Enter): a changed query runs
    /// a fresh search; an unchanged one steps through the hits.
    pub(crate) fn search_or_step(&mut self, forward: bool) {
        if self.search_query_dirty || self.search_hits.is_empty() {
            self.start_search();
        } else {
            self.step_search_hit(forward);
        }
    }

    pub(crate) fn start_search(&mut self) {
        let query = self.search_query.trim().to_string();
        if query.is_empty() || !self.any_document_loaded {
            return;
        }
        self.ensure_text_session();
        self.search_query_dirty = false;
        self.search_id = self.search_id.wrapping_add(1);
        self.search_hits.clear();
        self.search_current = 0;
        self.search_finished = false;
        self.search_progress = None;
        // No status banner for searching or the hit count: the search
        // cluster itself shows progress and the n/m counter.
        let request = TextRequest::Search(SearchRequest {
            search_id: self.search_id,
            query,
            match_case: self.search_match_case,
        });
        let sent = self
            .text_session
            .as_ref()
            .is_some_and(|session| session.requests.send(request).is_ok());
        self.search_pending = sent;
        if !sent {
            self.text_session = None;
            self.set_status(
                self.language
                    .tr("検索を開始できませんでした", "Could not start search")
                    .to_string(),
                false,
            );
        }
    }

    /// Applies search results that match the latest request.
    pub(crate) fn poll_search(&mut self, ctx: &egui::Context) {
        let events: Vec<SearchEvent> = match self.text_session.as_ref() {
            Some(session) => session.events.try_iter().collect(),
            None => return,
        };
        for event in events {
            match event {
                SearchEvent::Progress {
                    search_id,
                    progress,
                } => {
                    accept_search_progress(
                        &mut self.search_progress,
                        self.search_id,
                        search_id,
                        progress,
                    );
                }
                SearchEvent::Finished { search_id, hits } => {
                    if search_id != self.search_id {
                        continue;
                    }
                    self.search_pending = false;
                    self.search_finished = true;
                    self.search_current = 0;
                    let first_page = hits.first().map(|hit| hit.page_index);
                    self.search_hits = hits;
                    if let Some(page) = first_page {
                        self.record_jump_history();
                        self.go_to_page(page);
                    }
                }
                SearchEvent::Unavailable => {
                    if self.search_pending {
                        self.set_status(
                            self.language
                                .tr("PDFを検索できませんでした", "Could not search the PDF")
                                .to_string(),
                            false,
                        );
                    }
                    self.search_pending = false;
                }
                SearchEvent::PageChars {
                    page_index,
                    chars,
                    links,
                } => {
                    self.page_links.insert(page_index, links);
                    if self.text_window_open {
                        self.text_window_cache
                            .insert(page_index, crate::text::text_window::chars_to_text(&chars));
                    }
                    if let Some(selection) = self.selection.as_mut() {
                        selection.pages.insert(page_index, chars);
                    }
                }
            }
            ctx.request_repaint();
        }
    }

    /// Moves to the next or previous search hit, wrapping at the ends.
    pub(crate) fn step_search_hit(&mut self, forward: bool) {
        let count = self.search_hits.len();
        if count == 0 {
            return;
        }
        self.record_jump_history();
        self.search_current = step_index(self.search_current, count, forward);
        let hit = &self.search_hits[self.search_current];
        let page_index = hit.page_index;
        let rect = hit.rects.first().copied();
        match (rect, self.page_sizes.get(page_index).copied()) {
            (Some([left, top, right, bottom]), Some((pdf_width, pdf_height)))
                if pdf_width > 0.0 && pdf_height > 0.0 =>
            {
                self.go_to_page_at(
                    page_index,
                    (left + right) * 0.5 / pdf_width,
                    (top + bottom) * 0.5 / pdf_height,
                );
            }
            _ => self.go_to_page(page_index),
        }
    }

    /// Paints search hit rectangles over a page image.
    pub(crate) fn paint_search_highlights(
        &self,
        ui: &egui::Ui,
        page_index: usize,
        image_rect: egui::Rect,
    ) {
        if self.search_hits.is_empty() {
            return;
        }
        let Some(&(pdf_width, pdf_height)) = self.page_sizes.get(page_index) else {
            return;
        };
        if pdf_width <= 0.0 || pdf_height <= 0.0 {
            return;
        }
        for (hit_index, hit) in self.search_hits.iter().enumerate() {
            if hit.page_index != page_index {
                continue;
            }
            let color = if hit_index == self.search_current {
                CURRENT_HIT_COLOR
            } else {
                OTHER_HIT_COLOR
            };
            for &rect_pdf in &hit.rects {
                let rect = self.view_rotation.pdf_rect_to_screen(
                    rect_pdf,
                    (pdf_width, pdf_height),
                    image_rect,
                );
                ui.painter().rect_filled(rect, 0.0, color);
            }
        }
    }
}

#[cfg(test)]
mod tests;
