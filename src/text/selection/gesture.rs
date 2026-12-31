use super::*;

impl PdfReaderApp {
    /// Desktop only: Android has no mode toggle, its long-press starts selections.
    #[cfg(not(target_os = "android"))]
    /// Turns the desktop text selection mode on or off. While on, drags on pages select text instead of scrolling.
    /// An existing selection is kept, so its highlight and Ctrl+C still work. A drag in progress ends.
    pub(crate) fn set_text_selection_mode(&mut self, on: bool) {
        self.text_selection_mode = on;
        if let Some(selection) = self.selection.as_mut() {
            selection.dragging = false;
        }
    }

    pub(super) fn begin_selection(&mut self, anchor: TextPoint) {
        self.selection = Some(TextSelection::new(anchor));
        self.ensure_text_session();
    }

    /// Feeds the touch long-press state machine (see long_press.rs). Runs after the pages, when this frame's page rects are known.
    /// A touch that starts on a page and is held still for the hold time selects text from there. While the finger
    /// stays down, the focus follows it (`update_selection_drag`). Mouse presses never start a long-press.
    pub(crate) fn update_long_press(&mut self, ctx: &egui::Context) {
        // A second finger means a pinch zoom, which owns the touch. Any press in progress is cancelled.
        if ctx.input(|input| input.multi_touch().is_some()) {
            self.long_press.cancel();
            if let Some(selection) = self.selection.as_mut() {
                selection.dragging = false;
            }
            return;
        }
        let (held, pos, now, origin, started, touch) = ctx.input(|input| {
            (
                input.pointer.primary_down(),
                input.pointer.latest_pos(),
                input.time,
                input.pointer.press_origin(),
                input.pointer.press_start_time(),
                input.any_touches(),
            )
        });
        if touch
            && held
            && let (Some(origin), Some(started)) = (origin, started)
            && page_containing(&self.page_rects, origin).is_some()
            && !self.on_toolbar_overlay(origin)
            && !self.on_selection_chrome(origin)
            && !self.selection_handle_grabbed()
        {
            self.long_press.begin(origin, started);
        }
        match self.long_press.update(held, pos, now) {
            LongPressEvent::Fired(origin) => {
                let page = page_containing(&self.page_rects, origin);
                let rect = page.and_then(|page| self.page_rects.get(&page).copied());
                let size = page.and_then(|page| self.page_sizes.get(page).copied());
                if let (Some(page), Some(rect), Some(size), Some(pos)) = (page, rect, size, pos)
                    && size.0 > 0.0
                    && size.1 > 0.0
                {
                    // The page scrolls with the finger, so the content under the finger now is the one pressed.
                    let anchor = TextPoint {
                        page,
                        point: pdf_point_in_view(pos, rect, size, self.view_rotation),
                    };
                    self.begin_selection(anchor);
                    if let Some(selection) = self.selection.as_mut() {
                        selection.dragging = true;
                        selection.pointer = Some(pos);
                    }
                }
            }
            LongPressEvent::Released => {
                if let Some(selection) = self.selection.as_mut() {
                    selection.dragging = false;
                }
            }
            LongPressEvent::None => {}
        }
        if self.long_press.is_fired()
            && let Some(pos) = pos
            && let Some(selection) = self.selection.as_mut()
            && selection.dragging
        {
            selection.pointer = Some(pos);
        }
    }

    /// Pointer gesture for text selection on one page image. This is the single entry point for selection gestures.
    /// Pages only sense drags in desktop selection mode, so the view scrolls on other drags. In that mode, a primary drag
    /// starting on a page selects from the press point to wherever the pointer goes, across pages.
    /// A click without drag clears the selection, except the release that ends a fired touch long-press.
    pub(crate) fn handle_selection_gesture(
        &mut self,
        ctx: &egui::Context,
        page_index: usize,
        image_rect: egui::Rect,
        response: &egui::Response,
    ) {
        let Some(page_size) = self.page_sizes.get(page_index).copied() else {
            return;
        };
        if page_size.0 <= 0.0 || page_size.1 <= 0.0 {
            return;
        }
        let pinching = ctx.input(|input| input.multi_touch().is_some());
        if response.drag_started_by(egui::PointerButton::Primary)
            && !pinching
            && let Some(origin) = ctx.input(|input| input.pointer.press_origin())
        {
            surrender_text_focus(ctx);
            let anchor = TextPoint {
                page: page_index,
                point: pdf_point_in_view(origin, image_rect, page_size, self.view_rotation),
            };
            self.begin_selection(anchor);
        }
        // The widget where the drag started keeps receiving the drag even when the pointer leaves it.
        if let Some(selection) = self.selection.as_mut()
            && selection.anchor.page == page_index
        {
            if response.dragged_by(egui::PointerButton::Primary)
                && let Some(pos) = response.interact_pointer_pos()
            {
                selection.dragging = true;
                selection.pointer = Some(pos);
            }
            if response.drag_stopped_by(egui::PointerButton::Primary) {
                selection.dragging = false;
            }
        }
        if response.clicked_by(egui::PointerButton::Primary)
            && !self.long_press.is_fired()
            && !response
                .interact_pointer_pos()
                .is_some_and(|pos| self.on_selection_chrome(pos))
        {
            self.selection = None;
            self.release_text_session_if_unused();
        }
    }

    /// Moves the focus to the page under the drag pointer. Runs after the page view, when every visible page's rect is known.
    pub(crate) fn update_selection_drag(&mut self, ctx: &egui::Context) {
        // During a pinch the first finger still drives the pointer, so it does not count as a held selection drag.
        let held = ctx.input(|input| input.pointer.primary_down() && input.multi_touch().is_none());
        let Some(selection) = self.selection.as_mut() else {
            return;
        };
        if !selection.dragging {
            return;
        }
        if !held {
            selection.dragging = false;
            return;
        }
        let Some(pos) = selection.pointer else {
            return;
        };
        let Some(page) = page_at(&self.page_rects, pos) else {
            return;
        };
        let (Some(image_rect), Some(&page_size)) =
            (self.page_rects.get(&page), self.page_sizes.get(page))
        else {
            return;
        };
        if page_size.0 <= 0.0 || page_size.1 <= 0.0 {
            return;
        }
        let focus = TextPoint {
            page,
            point: pdf_point_in_view(pos, *image_rect, page_size, self.view_rotation),
        };
        if let Some(selection) = self.selection.as_mut() {
            selection.focus = focus;
        }
        self.request_selection_pages();
    }

    /// Asks the text thread for the glyph boxes of every page the selection touches that is not requested yet.
    /// Answers arrive in `poll_search`. Until a page arrives, it contributes nothing to highlights or text.
    pub(crate) fn request_selection_pages(&mut self) {
        let Some(selection) = self.selection.as_ref() else {
            return;
        };
        let (first, last) = ordered_points(selection.anchor, selection.focus);
        // Most frames have nothing new to ask for, so check before allocating the list of pages.
        if (first.page..=last.page).all(|page| selection.requested.contains(&page)) {
            return;
        }
        let missing: Vec<usize> = (first.page..=last.page)
            .filter(|page| !selection.requested.contains(page))
            .collect();
        self.ensure_text_session();
        let mut failed = false;
        for page in missing {
            let sent = self
                .text_session
                .as_ref()
                .is_some_and(|session| session.requests.send(TextRequest::Page(page)).is_ok());
            failed |= !sent;
            if let Some(selection) = self.selection.as_mut() {
                selection.requested.insert(page);
            }
        }
        if failed {
            self.text_session = None;
            self.set_status("テキストを取得できませんでした".to_string(), false);
        }
    }

    /// Text of the current selection across pages. Empty while the boxes of the pages involved are still loading.
    pub(crate) fn selected_text(&self) -> Option<String> {
        let selection = self.selection.as_ref()?;
        let (first, last) = ordered_points(selection.anchor, selection.focus);
        let spans = selected_spans(first, last, &selection.pages);
        Some(selected_text_across(&spans, &selection.pages))
    }

    /// The text to copy, or None when there is nothing to copy. Ctrl+C and the touch copy menu both use it.
    pub(crate) fn selection_copy_text(&self) -> Option<String> {
        self.selected_text().filter(|text| !text.is_empty())
    }

    /// Puts the selected text on the clipboard. The selection itself is left as it is.
    pub(crate) fn copy_selection(&self, ctx: &egui::Context) {
        if let Some(text) = self.selection_copy_text() {
            copy_to_clipboard(ctx, text);
        }
    }

    /// Ctrl+C copies the selected text. Skipped while a text field has focus so its own copy keeps working.
    pub(crate) fn handle_selection_copy(&mut self, ctx: &egui::Context) {
        let text_focused = ctx.text_edit_focused();
        let copy_requested =
            ctx.input(|input| selection_copy_requested(&input.events, text_focused));
        if copy_requested {
            self.copy_selection(ctx);
        }
    }

    /// Desktop only: selects the text from the first page's first glyph through the last page's last glyph.
    /// The endpoints start at the page corners and move onto the glyphs once `snap_selection_to_glyphs` sees their boxes.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn select_pages(&mut self, first_page: usize, last_page: usize) {
        let Some(&(width, height)) = self.page_sizes.get(last_page) else {
            return;
        };
        let mut selection = TextSelection::new(TextPoint {
            page: first_page,
            point: [0.0, 0.0],
        });
        selection.focus = TextPoint {
            page: last_page,
            point: [width, height],
        };
        selection.snap_to_glyphs = true;
        self.selection = Some(selection);
        self.ensure_text_session();
        self.request_selection_pages();
    }

    /// Moves a pending select-all's endpoints onto the first and last glyph, once both pages' glyph boxes have arrived.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn snap_selection_to_glyphs(&mut self) {
        let Some(selection) = self.selection.as_mut() else {
            return;
        };
        if !selection.snap_to_glyphs {
            return;
        }
        let (Some(first), Some(last)) = (
            selection.pages.get(&selection.anchor.page),
            selection.pages.get(&selection.focus.page),
        ) else {
            return;
        };
        let (anchor, focus) = whole_text_points(selection.anchor, selection.focus, first, last);
        selection.anchor = anchor;
        selection.focus = focus;
        selection.snap_to_glyphs = false;
    }

    /// Items of the right-click menu on a page (desktop selection mode). Copy is disabled without selected text.
    /// Copy uses the Ctrl+C path. The two select-all items select the whole document or the clicked page.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn selection_context_menu(&mut self, ui: &mut egui::Ui, page_index: usize) {
        let language = self.language;
        let last_page = self.page_sizes.len().saturating_sub(1);
        let has_text = self.selection_copy_text().is_some();
        if ui
            .add_enabled(has_text, egui::Button::new(language.tr("コピー", "Copy")))
            .clicked()
        {
            self.copy_selection(ui.ctx());
            ui.close();
        }
        if ui.button(language.tr("全て選択", "Select all")).clicked() {
            self.select_pages(0, last_page);
            ui.close();
        }
        if ui
            .button(language.tr("このページを全選択", "Select all on this page"))
            .clicked()
        {
            self.select_pages(page_index, page_index);
            ui.close();
        }
    }

    /// Paints this page's part of the selection, in the same way as the search highlights.
    pub(crate) fn paint_selection(&self, ui: &egui::Ui, page_index: usize, image_rect: egui::Rect) {
        let Some(selection) = self.selection.as_ref() else {
            return;
        };
        let (first, last) = ordered_points(selection.anchor, selection.focus);
        if page_index < first.page || page_index > last.page {
            return;
        }
        let (Some(chars), Some(&(pdf_width, pdf_height))) = (
            selection.pages.get(&page_index),
            self.page_sizes.get(page_index),
        ) else {
            return;
        };
        if pdf_width <= 0.0 || pdf_height <= 0.0 {
            return;
        }
        let Some(range) = span_on_page(first, last, page_index, chars) else {
            return;
        };
        for rect_pdf in selection_rects(chars, range) {
            let rect = self.view_rotation.pdf_rect_to_screen(
                rect_pdf,
                (pdf_width, pdf_height),
                image_rect,
            );
            ui.painter().rect_filled(rect, 0.0, SELECTION_COLOR);
        }
    }
}
