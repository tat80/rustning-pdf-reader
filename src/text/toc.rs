//! Table of contents window. Clicking a row jumps to its destination page and position.

use eframe::egui;

use crate::app::PdfReaderApp;
use crate::text::outline::TocEntry;

impl PdfReaderApp {
    /// Floating window listing the document's table of contents; clicking one jumps to its page.
    pub(crate) fn toc_window(&mut self, ctx: &egui::Context) {
        if !self.toc_open {
            return;
        }
        let mut open = self.toc_open;
        let mut target: Option<(usize, Option<f32>, Option<f32>)> = None;
        egui::Window::new(self.language.tr("目次", "Contents"))
            // A fresh id per document set, so a resized window is forgotten
            // when the next file opens.
            .id(egui::Id::unique(("toc-window", self.generation)))
            .open(&mut open)
            .collapsible(false)
            .default_width(280.0)
            .order(egui::Order::Foreground)
            .constrain_to(self.dialog_bounds(ctx))
            .show(ctx, |ui| {
                if self.toc.is_empty() {
                    ui.label(self.language.tr("目次はありません", "No table of contents"));
                    return;
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (index, entry) in self.toc.iter().enumerate() {
                        let response = toc_row(ui, index, entry);
                        if response.clicked()
                            && let Some(page) = entry.page_index
                        {
                            target = Some((page, entry.dest_left, entry.dest_top));
                        }
                    }
                });
            });
        self.toc_open = open;
        if let Some((page, dest_left, dest_top)) = target {
            self.go_to_destination(page, dest_left, dest_top);
        }
    }

    /// Jumps to a destination the way a TOC entry does: centred on its position when it has one, else on the page.
    /// Internal links use it too.
    pub(crate) fn go_to_destination(
        &mut self,
        page: usize,
        dest_left: Option<f32>,
        dest_top: Option<f32>,
    ) {
        self.record_jump_history();
        match self.toc_position_share(page, dest_left, dest_top) {
            Some((share_x, share_y)) => self.go_to_page_at(page, share_x, share_y),
            None => self.go_to_page(page),
        }
    }

    /// Where inside a page a TOC entry's destination sits, as (x, y) shares of the unturned page (y from the top). `go_to_page_at` maps them onto the turned view.
    /// `None` when the destination has no top position or the page size is unknown.
    fn toc_position_share(
        &self,
        page_index: usize,
        dest_left: Option<f32>,
        dest_top: Option<f32>,
    ) -> Option<(f32, f32)> {
        let top = dest_top?;
        let &(pdf_width, pdf_height) = self.page_sizes.get(page_index)?;
        if pdf_height <= 0.0 {
            return None;
        }
        let share_y = ((pdf_height - top) / pdf_height).clamp(0.0, 1.0);
        let share_x = match dest_left {
            Some(left) if pdf_width > 0.0 => (left / pdf_width).clamp(0.0, 1.0),
            _ => 0.5,
        };
        Some((share_x, share_y))
    }
}

pub(crate) fn toc_row_id(index: usize) -> egui::Id {
    egui::Id::unique(("toc-row", index))
}

/// One table-of-contents row spanning the full width, indented by depth.
/// Rows without a page get no hover feedback and do not respond to clicks.
fn toc_row(ui: &mut egui::Ui, index: usize, entry: &TocEntry) -> egui::Response {
    let enabled = entry.page_index.is_some();
    let height = ui.spacing().interact_size.y;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    // A fixed id per row lets tests read the row rect with `Context::read_response`.
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let response = ui.interact(rect, toc_row_id(index), sense);
    let text_color = if enabled {
        if response.hovered() || response.is_pointer_button_down_on() {
            let visuals = ui.style().interact(&response);
            ui.painter()
                .rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
        }
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(ui.spacing().button_padding.x, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.add_space(entry.depth as f32 * 16.0);
    row.add(
        egui::Label::new(egui::RichText::new(entry.title.as_str()).color(text_color)).truncate(),
    );
    response
}

#[cfg(test)]
mod tests;
