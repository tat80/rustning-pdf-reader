use super::*;

impl PdfReaderApp {
    /// Turns the view a quarter turn clockwise. The layout is rebuilt for the turned pages, and the view keeps the
    /// content at its centre on the main axis, so the reader stays on the same page. The zoom is unchanged.
    pub(crate) fn rotate_view_clockwise(&mut self) {
        let main_view = match self.scroll_mode {
            ScrollMode::Vertical => self.last_view_size.1,
            ScrollMode::Horizontal => self.last_view_size.0,
        };
        let half = main_view * 0.5;
        // Measured on the layout still on screen, before the turn changes it.
        let centre = (self.any_document_loaded && !self.page_sizes.is_empty())
            .then(|| self.anchor_position_of_offset(self.scroll.offset + half));
        self.view_rotation = self.view_rotation.clockwise();
        self.rebuild_layout(self.last_page_width);
        let Some(position) = centre else {
            return;
        };
        self.scroll.pinch = Some(PinchAnchor {
            position,
            main_px: half,
        });
        // Like a one-shot zoom, the anchor waits for the turned layout to be drawn: turning landscape
        // pages to portrait makes the content taller, and deep in a document the anchored offset lies
        // past the bounds egui measured for the unturned layout, so applying it at once would be clamped
        // and land the view too far back — more, the deeper the page.
        self.scroll.pinch_oneshot = true;
        // The cross axis may be shorter on the turned layout (horizontal mode), so it is clamped to the
        // new range and released with the anchor for the same reason.
        self.scroll.deferred_cross_jump =
            Some(self.scroll.cross_offset.clamp(0.0, self.max_cross_offset()));
    }

    /// Pinch zoom step, before the layout is rebuilt. Multiplies the zoom by egui's pinch factor, anchored at the pinch centre
    /// when that centre is on the page area. Returns what `apply_pinch` needs, measured on the layout still on screen.
    /// Trackpad pinch on desktop arrives through the same `zoom_delta`, so it zooms the same way.
    pub(crate) fn pinch_zoom_step(&mut self, ctx: &egui::Context) -> Option<PinchFrame> {
        // Held intended offsets come from the previous pinch frame only, so they are taken and cleared here.
        let held_main = self.scroll.pinch_offset.take();
        let held_cross = self.scroll.pinch_cross.take();
        if !self.any_document_loaded || self.page_sizes.is_empty() {
            return None;
        }
        // Ctrl+wheel also arrives as zoom_delta; it is handled
        // in fixed steps by handle_zoom_wheel, so do not apply
        // it again here as a continuous pinch.
        if ctx.input(|input| input.modifiers.ctrl) {
            return None;
        }
        let (delta, touch_centre, pointer) = ctx.input(|input| {
            (
                input.zoom_delta(),
                input.multi_touch().map(|touch| touch.center_pos),
                input.pointer.latest_pos(),
            )
        });
        let area = self.scroll.area_rect?;
        // Two-finger slide: the pinch centre's movement since the last frame
        // pans the view, so the anchor content is measured under the
        // previous centre and applied under the current one. Trackpad
        // pinch has no touch centre and only zooms.
        let (centre, previous) = match touch_centre {
            Some(pos) => {
                let local = pos - area.min;
                let px = split_main_cross(self.scroll_mode, local.x, local.y);
                let previous = self.scroll.pinch_centre.replace(px).unwrap_or(px);
                (pos, previous)
            }
            None => {
                self.scroll.pinch_centre = None;
                let pos = pointer?;
                let local = pos - area.min;
                (pos, split_main_cross(self.scroll_mode, local.x, local.y))
            }
        };
        if !area.contains(centre) {
            return None;
        }
        let local = centre - area.min;
        let (main_px, cross_px) = split_main_cross(self.scroll_mode, local.x, local.y);
        let old_zoom = self.zoom;
        let new_zoom = pinched_zoom(old_zoom, delta, self.known_true_size_zoom().unwrap_or(0.0));
        if new_zoom == old_zoom && previous == (main_px, cross_px) {
            return None;
        }
        // `scroll.offset` and `cross_offset` are what is on screen now, so the anchor is taken from the displayed content.
        // While a pinch holds the view at an edge, the displayed offsets are clamped. Measure from the intended offsets instead,
        // so the clamp does not move the anchor.
        let position =
            self.anchor_position_of_offset(held_main.unwrap_or(self.scroll.offset) + previous.0);
        let cross_point = held_cross.unwrap_or(self.scroll.cross_offset) + previous.1;
        self.zoom = new_zoom;
        Some(PinchFrame {
            position,
            main_px,
            cross_point,
            cross_px,
            old_page_width: self.last_page_width,
            one_shot: false,
        })
    }

    /// Feeds the double-tap detector (see `double_tap`) and queues a completed double tap
    /// for the next frame's layout pass (`double_tap_zoom_step`). Runs after the pages,
    /// when this frame's page rects are known. A press that begins on a dialog, the
    /// toolbar overlay or the selection chrome resets the detector, so taps there can
    /// never pair with a page tap; a pinch (multi-touch) resets it too.
    pub(crate) fn update_double_tap(&mut self, ctx: &egui::Context) {
        if !self.any_document_loaded || self.page_sizes.is_empty() {
            self.double_tap.reset();
            return;
        }
        let dialog_open = self.settings_open || self.toc_open || self.password_prompt.is_some();
        let (held, pos, now, pressed, origin, multi_touch) = ctx.input(|input| {
            (
                input.pointer.primary_down(),
                input.pointer.latest_pos(),
                input.time,
                input.pointer.button_pressed(egui::PointerButton::Primary),
                input.pointer.press_origin(),
                input.multi_touch().is_some(),
            )
        });
        if multi_touch {
            self.double_tap.reset();
            return;
        }
        if pressed {
            // Anywhere in the page area counts, including margins and
            // label rows outside the pages themselves.
            let counts = !dialog_open
                && origin.is_some_and(|origin| {
                    self.scroll
                        .area_rect
                        .is_some_and(|area| area.contains(origin))
                        && !self.on_toolbar_overlay(origin)
                        && !self.on_selection_chrome(origin)
                });
            if !counts {
                self.double_tap.reset();
                return;
            }
        }
        if let Some(tapped) = self.double_tap.update(held, pos, now)
            && !dialog_open
            && self
                .scroll
                .area_rect
                .is_some_and(|area| area.contains(tapped))
            && !self.on_toolbar_overlay(tapped)
            && !self.on_selection_chrome(tapped)
        {
            self.pending_double_tap = Some(tapped);
        }
    }

    /// Double-tap zoom step, the discrete sibling of `pinch_zoom_step`: jumps the zoom to the
    /// target `double_tap::double_tap_target_zoom` decides, anchored at the tapped point, and
    /// returns what `apply_pinch` needs, measured on the layout still on screen.
    pub(crate) fn double_tap_zoom_step(&mut self) -> Option<PinchFrame> {
        let pos = self.pending_double_tap.take()?;
        if !self.any_document_loaded || self.page_sizes.is_empty() {
            return None;
        }
        let area = self.scroll.area_rect?;
        if !area.contains(pos) {
            return None;
        }
        // Judge the toggle by the tapped page, not the centre-labelled
        // current page: in a document mixing page sizes (a landscape
        // first page, portrait rest), the same zoom is a different
        // true-size percent per page, and basing the decision on whichever
        // page happens to sit at the centre could keep zooming in instead
        // of toggling back out.
        let tapped_page = crate::text::selection::page_containing(&self.page_rects, pos)
            .unwrap_or(self.current_page);
        let target = crate::scrolling::double_tap::double_tap_target_zoom(
            self.zoom,
            self.fit_zoom_for(tapped_page),
            self.known_true_size_zoom_for(tapped_page)
                .unwrap_or(self.zoom),
            self.double_tap_zoom_percent as f32,
        )?;
        let local = pos - area.min;
        let (main_px, cross_px) = split_main_cross(self.scroll_mode, local.x, local.y);
        let position = self.anchor_position_of_offset(self.scroll.offset + main_px);
        let cross_point = self.scroll.cross_offset + cross_px;
        let old_page_width = self.last_page_width;
        // Snapshot the visible pages for the waiting frame: scaled
        // around the tapped point, they stand in for the zoomed view
        // until it lands, instead of a blank flash.
        if self.view_rotation == crate::scrolling::rotation::ViewRotation::NONE && self.zoom > 0.0 {
            // Include cached neighbours beyond the viewport: when
            // shrinking, the scaled snapshot must cover the whole
            // area, or the background shows around it for a frame.
            let scale = target / self.zoom;
            let mut rects = Vec::new();
            if let Some((&ref_index, &ref_rect)) = self.page_rects.iter().next() {
                let ref_main = match self.scroll_mode {
                    ScrollMode::Vertical => self.layout.vertical_offset_of_page(ref_index),
                    ScrollMode::Horizontal => self
                        .layout
                        .horizontal_offset_of_slot(self.layout.page_to_slot(ref_index)),
                };
                if let Some(ref_main) = ref_main {
                    for (index, texture) in &self.textures {
                        let main = match self.scroll_mode {
                            ScrollMode::Vertical => self.layout.vertical_offset_of_page(*index),
                            ScrollMode::Horizontal => self
                                .layout
                                .horizontal_offset_of_slot(self.layout.page_to_slot(*index)),
                        };
                        let Some(main) = main else { continue };
                        let delta = main - ref_main;
                        let height = self
                            .layout
                            .display_size(*index)
                            .map_or(ref_rect.height(), |(_, height)| height);
                        let rect = match self.scroll_mode {
                            ScrollMode::Vertical => egui::Rect::from_min_size(
                                egui::pos2(ref_rect.min.x, ref_rect.min.y + delta),
                                egui::vec2(ref_rect.width(), height),
                            ),
                            ScrollMode::Horizontal => egui::Rect::from_min_size(
                                egui::pos2(ref_rect.min.x + delta, ref_rect.min.y),
                                egui::vec2(ref_rect.width(), height),
                            ),
                        };
                        let scaled = egui::Rect::from_min_max(
                            pos + (rect.min - pos) * scale,
                            pos + (rect.max - pos) * scale,
                        );
                        if scaled.intersects(area) {
                            rects.push((rect, texture.id()));
                        }
                    }
                }
            }
            if !rects.is_empty() {
                // Hold the previous frame as-is while the zoom lands
                // internally; showing a scaled transition only makes
                // the one-frame wait visible.
                self.zoom_preview = Some((pos, 1.0, rects));
            }
        }
        self.zoom = target;
        // Stop any inertial glide and swallow wheel input briefly, so
        // motion already in flight does not scroll the zoomed view.
        self.scroll.glide = None;
        let now = self
            .repaint_ctx
            .as_ref()
            .map_or(0.0, |ctx| ctx.input(|input| input.time));
        let block_until = now + crate::scrolling::state::DOUBLE_TAP_SCROLL_BLOCK_SECS;
        self.scroll.glide_block_until = self.scroll.glide_block_until.max(block_until);
        self.scroll.scroll_input_block_until = block_until;
        Some(PinchFrame {
            position,
            main_px,
            cross_point,
            cross_px,
            old_page_width,
            one_shot: true,
        })
    }

    /// Pinch anchor for the rebuilt layout: the main axis follows the page position on the next draw, the cross axis is set now.
    pub(crate) fn apply_pinch(&mut self, pinch: PinchFrame, view_width: f32, page_width: f32) {
        self.scroll.pinch = Some(PinchAnchor {
            position: pinch.position,
            main_px: pinch.main_px,
        });
        self.scroll.pinch_oneshot = pinch.one_shot;
        let ratio = page_width / pinch.old_page_width.max(1.0);
        let point_after = match self.scroll_mode {
            ScrollMode::Vertical => centered_point_after_resize(
                pinch.cross_point,
                view_width,
                pinch.old_page_width,
                page_width,
            ),
            ScrollMode::Horizontal => {
                scaled_point(pinch.cross_point, PAGE_SPACING.label_row, ratio)
            }
        };
        let target = offset_keeping_anchor(point_after, pinch.cross_px);
        let horizontal = self.scroll_mode == ScrollMode::Horizontal;
        self.scroll.pinch_cross = horizontal.then_some(target);
        let clamped = target.clamp(0.0, self.max_cross_offset());
        if pinch.one_shot {
            // Released together with the anchor on the draw it lands (see `apply_pinch_offset`):
            // egui would clamp it against the previous layout's bounds this frame.
            self.scroll.deferred_cross_jump = Some(clamped);
        } else {
            self.scroll.deferred_cross_jump = None;
            self.scroll.cross_jump = Some(clamped);
        }
    }

    /// Zooms to `new_zoom` keeping the content at the view centre
    /// in place (buttons and keys).
    pub(crate) fn zoom_to_centred(&mut self, new_zoom: f32) {
        let (main_px, cross_px) = split_main_cross(
            self.scroll_mode,
            self.last_view_size.0 / 2.0,
            self.last_view_size.1 / 2.0,
        );
        self.zoom_to(new_zoom, main_px, cross_px);
    }

    /// Zooms to `new_zoom` keeping the content under the pointer
    /// in place (Ctrl+wheel); centred when the pointer is not on
    /// the page area.
    pub(crate) fn zoom_to_at_pointer(&mut self, ctx: &egui::Context, new_zoom: f32) {
        let pointer = ctx.input(|input| input.pointer.latest_pos());
        if let (Some(pos), Some(area)) = (pointer, self.scroll.area_rect)
            && area.contains(pos)
        {
            let local = pos - area.min;
            let (main_px, cross_px) = split_main_cross(self.scroll_mode, local.x, local.y);
            self.zoom_to(new_zoom, main_px, cross_px);
        } else {
            self.zoom_to_centred(new_zoom);
        }
    }

    fn zoom_to(&mut self, new_zoom: f32, main_px: f32, cross_px: f32) {
        if !self.any_document_loaded || self.page_sizes.is_empty() || new_zoom == self.zoom {
            self.zoom = new_zoom;
            return;
        }
        let position = self.anchor_position_of_offset(self.scroll.offset + main_px);
        let cross_point = self.scroll.cross_offset + cross_px;
        let old_page_width = self.last_page_width;
        // Hold the previous frame while the anchor waits for the
        // rebuilt layout to be measured (the one-shot wait in
        // `apply_pinch_offset`); without the snapshot that frame
        // flashes the new layout at the wrong offset.
        if let Some(area) = self.scroll.area_rect {
            let rects: Vec<_> = self
                .page_rects
                .iter()
                .filter_map(|(index, rect)| self.textures.get(index).map(|t| (*rect, t.id())))
                .collect();
            if !rects.is_empty() {
                self.zoom_preview = Some((area.center(), 1.0, rects));
            }
        }
        self.zoom = new_zoom;
        let page_width = (self.last_view_size.0 * new_zoom).max(1.0);
        self.apply_pinch(
            PinchFrame {
                position,
                main_px,
                cross_point,
                cross_px,
                old_page_width,
                one_shot: true,
            },
            self.last_view_size.0,
            page_width,
        );
    }

    /// Ctrl+wheel zooms one step per frame: wheel up zooms in, wheel down zooms out.
    pub(crate) fn handle_zoom_wheel(&mut self, ctx: &egui::Context) {
        // Disables egui's own Ctrl+wheel UI scaling, which would resize the layout on top of this zoom.
        ctx.options_mut(|options| options.input_options.zoom_modifier = egui::Modifiers::NONE);
        let direction = ctx.input_mut(|input| {
            let mut direction = 0.0_f32;
            for event in &input.events {
                if let egui::Event::MouseWheel {
                    delta, modifiers, ..
                } = event
                    && modifiers.ctrl
                {
                    direction += delta.y;
                }
            }
            // Smoothed wheel momentum keeps arriving for a few frames, so it is dropped while Ctrl is held.
            if direction != 0.0 || input.modifiers.ctrl {
                input.smooth_scroll_delta = egui::Vec2::ZERO;
            }
            direction
        });
        if direction > 0.0 {
            let target = self.clamp_zoom(self.zoom + ZOOM_STEP);
            self.zoom_to_at_pointer(ctx, target);
        } else if direction < 0.0 {
            let target = self.clamp_zoom(self.zoom - ZOOM_STEP);
            self.zoom_to_at_pointer(ctx, target);
        }
    }

    /// Arrow keys move the scroll goal by one wheel notch on the active axis, and on the other axis by one notch directly.
    pub(crate) fn apply_arrow_keys(&mut self, ctx: &egui::Context) {
        if ctx.text_edit_focused() {
            return;
        }
        let step = ctx.options(|options| options.input_options.line_scroll_speed);
        let (down, up, right, left) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowDown),
                input.key_pressed(egui::Key::ArrowUp),
                // Alt+Left/Right are history back/forward, not scrolling.
                !input.modifiers.alt && input.key_pressed(egui::Key::ArrowRight),
                !input.modifiers.alt && input.key_pressed(egui::Key::ArrowLeft),
            )
        });
        let vertical = (down as i8 - up as i8) as f32;
        let horizontal = (right as i8 - left as i8) as f32;
        let (direction, cross) = split_main_cross(self.scroll_mode, horizontal, vertical);
        if direction != 0.0 {
            let base = if self.scroll.animating {
                self.offset_of_position(self.scroll.goal)
            } else {
                self.scroll.offset
            };
            let goal = base + direction * step;
            self.scroll.navigate_to(self.position_of_offset(goal));
        }
        if cross != 0.0 {
            // Clamp instead of dropping the jump, so the edge stays reachable
            // when the remaining distance is smaller than one step.
            let target =
                (self.scroll.cross_offset + cross * step).clamp(0.0, self.max_cross_offset());
            if target != self.scroll.cross_offset {
                self.scroll.cross_jump = Some(target);
            }
        }
    }

    /// Largest scroll offset on the cross axis for the current scroll mode.
    pub(super) fn max_cross_offset(&self) -> f32 {
        match self.scroll_mode {
            ScrollMode::Vertical => (self.last_page_width - self.last_view_size.0).max(0.0),
            ScrollMode::Horizontal => (self.layout.max_display_height() + PAGE_SPACING.label_row
                - self.last_view_size.1)
                .max(0.0),
        }
    }

    pub(crate) fn handle_keyboard(&mut self, ctx: &egui::Context) {
        // Plus/minus zoom the PDF one step (egui's GUI zoom is disabled
        // in `ui`); Ctrl/Cmd+0 returns to 100% true size. Plain keys
        // count too, but not while typing in a text field.
        if !ctx.text_edit_focused() {
            let (zoom_in, zoom_out, zoom_reset) = ctx.input(|input| {
                (
                    input.key_pressed(egui::Key::Plus) || input.key_pressed(egui::Key::Equals),
                    input.key_pressed(egui::Key::Minus),
                    input.modifiers.command && input.key_pressed(egui::Key::Num0),
                )
            });
            if zoom_reset {
                let target = zoom_for_percent_of_true_size(100.0, self.true_size_zoom());
                self.zoom_to_centred(target);
            } else if zoom_in {
                let target = self.clamp_zoom(self.zoom + ZOOM_STEP);
                self.zoom_to_centred(target);
            } else if zoom_out {
                let target = self.clamp_zoom(self.zoom - ZOOM_STEP);
                self.zoom_to_centred(target);
            }
        }
        if !ctx.text_edit_focused() {
            let (back, forward) = ctx.input(|input| {
                (
                    input.modifiers.alt && input.key_pressed(egui::Key::ArrowLeft),
                    input.modifiers.alt && input.key_pressed(egui::Key::ArrowRight),
                )
            });
            if back {
                self.navigate_history(true);
            } else if forward {
                self.navigate_history(false);
            }
        }
        let mut direction = 0isize;
        let mut go_home = false;
        let mut go_end = false;

        ctx.input(|input| {
            if input.key_pressed(egui::Key::PageDown) || input.key_pressed(egui::Key::Space) {
                direction = 1;
            } else if input.key_pressed(egui::Key::PageUp) {
                direction = -1;
            } else if input.key_pressed(egui::Key::Home) {
                go_home = true;
            } else if input.key_pressed(egui::Key::End) {
                go_end = true;
            }
        });

        if go_home {
            self.record_jump_history();
            self.go_to_page(0);
        } else if go_end {
            self.record_jump_history();
            self.go_to_page(self.page_sizes.len().saturating_sub(1));
        } else if direction != 0 {
            let next = (self.step_base() as isize + direction).max(0) as usize;
            self.go_to_page(next);
        }
    }
}
