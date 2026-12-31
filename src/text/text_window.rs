use eframe::egui;

use crate::app::{PdfReaderApp, ScrollMode};
use crate::text::search::{PageChar, TextRequest};

/// Page chars as flowing text: a new line when the glyph row
/// changes, a blank line when the row gap is large.
pub(crate) fn chars_to_text(chars: &[PageChar]) -> String {
    let mut text = String::new();
    let mut last_top: Option<f32> = None;
    let mut last_height = 0.0f32;
    for page_char in chars {
        if let Some([_, top, _, bottom]) = page_char.rect {
            if let Some(previous) = last_top {
                let gap = top - previous;
                if gap > last_height * 0.5 {
                    if gap > last_height * 1.8 && !text.ends_with("\n\n") {
                        text.push('\n');
                    }
                    text.push('\n');
                }
            }
            last_top = Some(top);
            last_height = (bottom - top).max(1.0);
        }
        text.push(page_char.ch);
    }
    text
}

/// Scroll offset that puts the text at continuous reading
/// position `pos` (page + fraction through it) a quarter of the
/// viewport down the text window, mapped through the measured
/// page-block tops and heights. `None` while nothing has been
/// measured yet.
fn follow_offset(tops: &[(usize, f32, f32)], pos: f32, viewport_h: f32) -> Option<f32> {
    let &(first_page, first_top, _) = tops.first()?;
    let &(last_page, last_top, last_height) = tops.last()?;
    let y = if pos <= first_page as f32 {
        first_top
    } else if pos >= (last_page + 1) as f32 {
        last_top + last_height
    } else {
        let page = pos.floor() as usize;
        let &(block_page, top, height) = tops
            .iter()
            .find(|&&(p, _, _)| p == page)
            .unwrap_or(tops.last().unwrap());
        top + (pos - block_page as f32).clamp(0.0, 1.0) * height
    };
    Some((y - viewport_h * 0.25).max(0.0))
}

impl PdfReaderApp {
    /// Extracted text around the current page (centre page
    /// plus one on each side), reflowed to the window width.
    /// Extraction runs only while the window is open, after
    /// the centre page has been stable for one second. The
    /// text scroll follows the reading position in realtime
    /// while the document scrolls; while the document is
    /// still, the reader may scroll the text by hand.
    pub(crate) fn text_window(&mut self, ctx: &egui::Context) {
        if !self.text_window_open || self.page_sizes.is_empty() {
            return;
        }
        let centre = self.current_page.min(self.page_sizes.len() - 1);
        let now = ctx.input(|input| input.time);
        if self.text_window_page != Some(centre) {
            if self.text_window_page.is_some() {
                self.text_window_changed_at = now;
            }
            self.text_window_page = Some(centre);
        }
        let settled =
            now - self.text_window_changed_at >= 1.0 || self.text_window_changed_at == 0.0;
        let first = centre.saturating_sub(1);
        let last = (centre + 1).min(self.page_sizes.len() - 1);
        if settled {
            self.ensure_text_session();
            for page in first..=last {
                if !self.text_window_cache.contains_key(&page) {
                    if let Some(session) = &self.text_session {
                        let _ = session.requests.send(TextRequest::Page(page));
                    }
                    // Placeholder so the request is sent once;
                    // replaced when the chars arrive.
                    self.text_window_cache.insert(page, String::new());
                }
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                1.0 - (now - self.text_window_changed_at),
            ));
        }
        // Continuous position of the viewport centre, in pages.
        let main_len = match self.scroll_mode {
            ScrollMode::Vertical => self.scroll.viewport_size.1,
            ScrollMode::Horizontal => self.scroll.viewport_size.0,
        };
        let pos = if main_len > 0.0 {
            self.position_of_offset(self.scroll.offset + main_len / 2.0)
                .clamp(0.0, self.page_sizes.len() as f32)
        } else {
            centre as f32 + 0.5
        };
        // A changed signature means block heights change this
        // draw (range shifted or text arrived): measure first,
        // follow on the next draw.
        let sig: Vec<(usize, usize)> = (first..=last)
            .map(|page| {
                (
                    page,
                    self.text_window_cache
                        .get(&page)
                        .map_or(usize::MAX, String::len),
                )
            })
            .collect();
        let sig_changed = sig != self.text_window_sig;
        if sig_changed {
            self.text_window_sig = sig;
            self.text_window_pending_follow = true;
        }
        let pos_changed = self
            .text_window_last_pos
            .is_none_or(|last_pos| (last_pos - pos).abs() > 0.0005);
        let mut target_offset = None;
        if !sig_changed && (self.text_window_pending_follow || pos_changed) {
            target_offset = follow_offset(&self.text_window_tops, pos, self.text_window_viewport_h);
            if target_offset.is_some() {
                self.text_window_last_pos = Some(pos);
                self.text_window_pending_follow = false;
            } else {
                self.text_window_pending_follow = true;
            }
        }
        let lang = self.language;
        let mut open = self.text_window_open;
        let mut measured: Vec<(usize, f32)> = Vec::new();
        let mut content_bottom = 0.0f32;
        let mut viewport_h = 0.0f32;
        let mut inner_top = 0.0f32;
        let mut state_offset_y = 0.0f32;
        let bounds = self.dialog_bounds(ctx);
        egui::Window::new(lang.tr("テキスト表示", "Text display"))
            .id(egui::Id::unique("extracted_text_window_3"))
            .open(&mut open)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .constrain_to(bounds)
            // Six tenths of the original 480 pt height, so the
            // page area keeps most of the screen. Initially
            // centred horizontally, flush with the bottom edge.
            .default_size([420.0, 288.0])
            .default_pos([
                (bounds.center().x - 210.0).max(bounds.min.x),
                (bounds.max.y - 288.0).max(bounds.min.y),
            ])
            .show(ctx, |ui| {
                let mut area = egui::ScrollArea::vertical();
                if let Some(offset) = target_offset {
                    area = area.vertical_scroll_offset(offset);
                }
                let output = area.show(ui, |ui| {
                    for page in first..=last {
                        measured.push((page, ui.cursor().min.y));
                        ui.strong(format!("{} {}", lang.tr("ページ", "Page"), page + 1));
                        match self.text_window_cache.get(&page) {
                            Some(text) if !text.is_empty() => {
                                ui.label(egui::RichText::new(text).size(16.0));
                            }
                            _ => {
                                ui.weak(lang.tr("読み込み中…", "Loading…"));
                            }
                        }
                        ui.separator();
                    }
                    content_bottom = ui.cursor().min.y;
                });
                viewport_h = output.inner_rect.height();
                inner_top = output.inner_rect.top();
                state_offset_y = output.state.unclamped_offset().y;
            });
        self.text_window_open = open;
        if !open {
            self.text_window_last_pos = None;
        }
        if viewport_h > 0.0 && !measured.is_empty() {
            // Screen tops to content-relative tops.
            let to_content = |screen_y: f32| screen_y - inner_top + state_offset_y;
            let bottom = to_content(content_bottom);
            self.text_window_tops = measured
                .iter()
                .enumerate()
                .map(|(index, &(page, screen_top))| {
                    let top = to_content(screen_top);
                    let next_top = measured
                        .get(index + 1)
                        .map_or(bottom, |&(_, next_screen_top)| to_content(next_screen_top));
                    (page, top, (next_top - top).max(0.0))
                })
                .collect();
            self.text_window_viewport_h = viewport_h;
        }
        if self.text_window_pending_follow {
            // One more draw to follow with fresh measurements,
            // even while the document is still.
            ctx.request_repaint();
        }
    }
}
