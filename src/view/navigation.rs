use super::*;

impl PdfReaderApp {
    /// Animated navigation to a page (buttons, keyboard).
    pub(crate) fn go_to_page(&mut self, index: usize) {
        if let Some(page) = self.select_page(index) {
            self.scroll.navigate_to(page as f32);
            self.complete_jump_history();
        }
    }

    /// Animated navigation that centers a point in the view on both axes. The shares (0.0 to 1.0) are of the unturned
    /// page, as PDF coordinates give them; they are mapped onto the turned page here.
    pub(crate) fn go_to_page_at(&mut self, index: usize, share_x: f32, share_y: f32) {
        let Some(page) = self.select_page(index) else {
            return;
        };
        let (share_x, share_y) = self
            .view_rotation
            .pdf_share_to_display((share_x.clamp(0.0, 1.0), share_y.clamp(0.0, 1.0)));
        let Some((x, y)) = self.centered_offsets(page, share_x, share_y) else {
            self.scroll.navigate_to(page as f32);
            self.complete_jump_history();
            return;
        };
        let (main, cross) = split_main_cross(self.scroll_mode, x, y);
        self.scroll.navigate_to(self.position_of_offset(main));
        // The cross target can lie outside the bounds egui
        // measured on its last draw (the page is wider than
        // the view, so the cross range only exists once the
        // new layout draws). Applying it this frame clamped
        // it, flashed the view off to the side, and then it
        // came back; defer it until the layout has synced.
        self.scroll.deferred_cross_jump = Some(cross);
        self.complete_jump_history();
    }

    /// Scroll offsets (x, y) that center the point within the view.
    pub(super) fn centered_offsets(
        &self,
        page: usize,
        share_x: f32,
        share_y: f32,
    ) -> Option<(f32, f32)> {
        let (width, height) = self.layout.display_size(page)?;
        let share_x = share_x.clamp(0.0, 1.0);
        let share_y = share_y.clamp(0.0, 1.0);
        let (view_width, view_height) = self.last_view_size;
        let (x, y) = match self.scroll_mode {
            ScrollMode::Vertical => {
                let start = self.layout.vertical_offset_of_page(page)?;
                let content_width = view_width.max(width);
                let x = (content_width - width) * 0.5 + share_x * width;
                let y =
                    start + PAGE_SPACING.vertical_top + PAGE_SPACING.label_row + share_y * height;
                (x, y)
            }
            ScrollMode::Horizontal => {
                let start = self.layout.horizontal_offset_of_page(page)?;
                let x = start + PAGE_SPACING.horizontal_margin + share_x * width;
                let y = PAGE_SPACING.label_row + share_y * height;
                (x, y)
            }
        };
        Some((
            (x - view_width * 0.5).max(0.0),
            (y - view_height * 0.5).max(0.0),
        ))
    }

    /// Instant navigation to a page.
    pub(crate) fn jump_to_page(&mut self, index: usize) {
        if let Some(page) = self.select_page(index) {
            self.scroll.jump_to(page as f32);
            self.complete_jump_history();
        }
    }

    /// Instant navigation to a page, landing it `clearance` points below the
    /// top of the view so the auto-hide toolbar overlay does not cover the
    /// page top. Zero clearance is a plain `jump_to_page`.
    pub(crate) fn jump_to_page_below_toolbar(&mut self, index: usize, clearance: f32) {
        let Some(page) = self.select_page(index) else {
            return;
        };
        if clearance <= 0.0 || page == 0 {
            self.scroll.jump_to(page as f32);
            return;
        }
        // The clearance is measured against the previous page's slot, which is
        // the stretch of content the view top sits in after the jump.
        let slot_height = self
            .layout
            .vertical_offset_of_page(page)
            .zip(self.layout.vertical_offset_of_page(page - 1))
            .map(|(start, previous)| start - previous)
            .filter(|height| *height > 0.0);
        let position = match slot_height {
            Some(height) => (page as f32 - clearance / height).max(0.0),
            None => page as f32,
        };
        self.scroll.jump_to(position);
    }

    /// Remembers the position a deliberate jump is about to leave. Call it before the jump, and only for teleports:
    /// scrolling and page steps do not record. The jump itself registers the
    /// origin and destination as history points when it lands (see
    /// `complete_jump_history`). Does nothing without a document.
    pub(crate) fn record_jump_history(&mut self) {
        if !self.page_sizes.is_empty() {
            self.pending_jump_origin = Some(self.scroll.position);
        }
    }

    /// Registers a deliberate jump's origin and destination as history
    /// points, making the destination current. Called by the jump entry
    /// points once the destination position is set; a no-op for jumps that
    /// did not call `record_jump_history` first (page steps, arrow keys).
    pub(super) fn complete_jump_history(&mut self) {
        if let Some(origin) = self.pending_jump_origin.take() {
            self.history.record_jump(origin, self.scroll.position);
        }
    }

    /// Back (`backward`) or forward through the registered jump points.
    pub(crate) fn navigate_history(&mut self, backward: bool) {
        // After manual scrolling away from the current jump point, the
        // first back press returns to that point; only the next one moves
        // between points. Forward always moves to the next point.
        let target = if backward {
            self.history
                .take_deviation()
                .or_else(|| self.history.go_back())
        } else {
            self.history.go_forward()
        };
        if let Some(position) = target {
            // History lands at an arbitrary position, not a page top, so
            // stepping afterwards resumes from the label.
            self.step_anchor = None;
            self.scroll.navigate_to(position);
        }
    }

    /// Start offset of `page` on the active axis. `page` may be the
    /// page count, giving the content end: the virtual start after
    /// the last page, so positions inside it use its real span.
    pub(super) fn page_start(&self, page: usize) -> f32 {
        if page == self.page_sizes.len() {
            let (width, height) = self.layout.content_size();
            return match self.scroll_mode {
                ScrollMode::Vertical => height,
                // Right-to-left, the last page is leftmost, so the
                // virtual start after it is one block left of zero.
                ScrollMode::Horizontal if self.reverse_horizontal => width,
                ScrollMode::Horizontal => -width / self.page_sizes.len().max(1) as f32,
            };
        }
        match self.scroll_mode {
            ScrollMode::Vertical => self.layout.vertical_offset_of_page(page),
            ScrollMode::Horizontal => self.layout.horizontal_offset_of_page(page),
        }
        .unwrap_or(0.0)
    }

    /// Scroll offset for a page position such as 5.4 (40% into the
    /// sixth page). Positions inside the last page extrapolate past
    /// its start (see `pinch::anchor_offset`); snapping them to the
    /// last page's start would jump the view back to its head on
    /// every zoom or resize reapply.
    pub(crate) fn offset_of_position(&self, position: f32) -> f32 {
        anchor_offset(
            self.page_sizes.len() + 1,
            |page| self.page_start(page),
            position,
        )
    }

    /// Page position for a scroll offset on the active axis,
    /// extrapolated inside the first and last pages.
    pub(crate) fn position_of_offset(&self, offset: f32) -> f32 {
        anchor_position(
            self.page_sizes.len() + 1,
            |page| self.page_start(page),
            offset,
        )
    }

    /// Pinch position for an offset; same extrapolation, so the
    /// anchor keeps the content under the fingers on the last page.
    pub(super) fn anchor_position_of_offset(&self, offset: f32) -> f32 {
        self.position_of_offset(offset)
    }

    /// Inverse of `anchor_position_of_offset`.
    pub(super) fn anchor_offset_of_position(&self, position: f32) -> f32 {
        self.offset_of_position(position)
    }

    /// The current page is the one whose centre along the scroll axis is
    /// closest to the viewport centre. While the page field is focused,
    /// the typed text is kept instead of overwritten.
    pub(super) fn sync_current_page(&mut self, viewport: egui::Rect) {
        if self.page_sizes.is_empty() {
            return;
        }
        if let Some(page) = self.dominant_page(viewport) {
            self.current_page = page;
        }
        if !self.page_input_focused {
            // After a deliberate jump the field keeps naming the page that
            // was jumped to, even when the viewport centre already names a
            // neighbour at low zoom; manual scrolling clears the anchor
            // and the field follows the centre again.
            self.page_input = (self.step_base() + 1).to_string();
        }
    }

    /// Decay time for egui's own kinetic glide this frame. While a pinch
    /// glide block runs (see `ScrollState::glide_block_until`) it is
    /// effectively zero, so egui does not coast on the pinch's leftover
    /// velocity in the frames before the app could take the glide over.
    pub(super) fn kinetic_decay_time(&self, ctx: &egui::Context, base: f32) -> f32 {
        if crate::scrolling::state::glide_blocked(
            self.scroll.glide_block_until,
            ctx.input(|input| input.time),
        ) {
            0.001
        } else {
            flick_decay_time(base, self.scroll.touch_drag)
        }
    }

    /// The page whose centre along the scroll axis is closest to the
    /// centre of `viewport`.
    pub(super) fn dominant_page(&self, viewport: egui::Rect) -> Option<usize> {
        match self.scroll_mode {
            ScrollMode::Vertical => closest_centre_slot(
                self.layout.page_count(),
                |slot| self.layout.vertical_offset_of_page(slot).unwrap_or(0.0),
                |slot| self.layout.display_size(slot).map_or(0.0, |(_, h)| h),
                viewport.min.y,
                viewport.height(),
            ),
            ScrollMode::Horizontal => {
                let slot = closest_centre_slot(
                    self.layout.page_count(),
                    |slot| self.layout.horizontal_offset_of_slot(slot).unwrap_or(0.0),
                    |slot| {
                        self.layout
                            .display_size(self.layout.slot_to_page(slot))
                            .map_or(0.0, |(w, _)| w)
                    },
                    viewport.min.x,
                    viewport.width(),
                )?;
                Some(self.layout.slot_to_page(slot))
            }
        }
    }

    /// Records the position egui reports after layout. Skipped on the blank frame after a jump.
    pub(crate) fn record_viewport(&mut self, offset: f32) {
        if self.scroll.jump_delay {
            return;
        }
        let egui_moved = !self.scroll.applied && offset != self.scroll.offset;
        self.scroll.offset = offset;
        if std::mem::take(&mut self.scroll.user_scrolled) || egui_moved {
            self.scroll.position = self.position_of_offset(offset);
            // The reader moved the view by hand; the step anchor no longer
            // describes where they are.
            self.step_anchor = None;
            self.history.note_manual_scroll(self.scroll.position);
        }
    }

    /// Base page for previous/next stepping: where the last deliberate
    /// jump landed, or, after manual scrolling, the page whose head
    /// anchor is nearest the current logical position. The
    /// centre-labelled page is not used: with several pages on
    /// screen it can sit two pages from the head anchor, which
    /// made steps skip or stall.
    pub(crate) fn step_base(&self) -> usize {
        if let Some(anchor) = self.step_anchor {
            return anchor.min(self.page_sizes.len().saturating_sub(1));
        }
        let content_span = match self.scroll_mode {
            ScrollMode::Vertical => self.layout.content_size().1,
            ScrollMode::Horizontal => self.layout.content_size().0,
        };
        let anchors = crate::scrolling::logical::page_anchors(
            self.page_sizes.len(),
            |page| self.page_start(page),
            content_span,
        );
        let logical =
            crate::scrolling::logical::logical_of_offset(self.scroll.offset, content_span);
        crate::scrolling::logical::nearest_anchor_page(&anchors, logical)
            .unwrap_or(self.current_page)
            .min(self.page_sizes.len().saturating_sub(1))
    }

    pub(super) fn select_page(&mut self, index: usize) -> Option<usize> {
        if self.page_sizes.is_empty() {
            return None;
        }
        let index = index.min(self.page_sizes.len() - 1);
        self.current_page = index;
        self.step_anchor = Some(index);
        self.page_input = (index + 1).to_string();
        Some(index)
    }
}
