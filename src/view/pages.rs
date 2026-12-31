use super::*;

impl PdfReaderApp {
    pub(crate) fn set_scroll_mode(&mut self, mode: ScrollMode) {
        if self.scroll_mode == mode {
            return;
        }
        self.scroll_mode = mode;
        // Each mode is a different egui area with its own measured bounds, so the next jump waits for a draw.
        self.layout_generation += 1;
        // The horizontal page order depends on the mode, so the layout is rebuilt for the new mode.
        self.rebuild_horizontal_order();
        self.scroll.reapply();
    }

    /// Single source of truth for the horizontal page direction. True when horizontal pages run right to left
    /// (the default). Vertical mode is never horizontal, so it is unaffected by the reverse setting.
    /// The layout, slider, prev/next icons, wheel routing, and arrow keys all read this.
    pub(crate) fn horizontal_rtl(&self) -> bool {
        self.scroll_mode == ScrollMode::Horizontal && !self.reverse_horizontal
    }

    /// Rebuilds the layout after the horizontal direction may have changed. Callers that move the scroll reapply it.
    pub(crate) fn rebuild_horizontal_order(&mut self) {
        self.rebuild_layout(self.last_page_width);
    }

    /// Zoom at which the current page fits the view both ways.
    pub(crate) fn fit_zoom(&self) -> f32 {
        self.fit_zoom_for(self.current_page)
    }

    /// Zoom at which `page` fits the view both ways.
    /// Width is 1.0 at zoom 1.0, so the result is capped there and the height limit applies otherwise.
    pub(crate) fn fit_zoom_for(&self, page: usize) -> f32 {
        let Some(pdf_size) = self.page_sizes.get(page) else {
            return self.zoom;
        };
        // The fit is for the page as it is shown, so a turned page uses its swapped size.
        let (pdf_width, pdf_height) = self.view_rotation.display_size(*pdf_size);
        let (view_width, view_height) = self.last_view_size;
        if pdf_width <= 0.0 || pdf_height <= 0.0 || view_width <= 0.0 {
            return self.zoom;
        }
        let vertical_gap =
            PAGE_SPACING.vertical_top + PAGE_SPACING.label_row + PAGE_SPACING.vertical_bottom;
        let available_height = (view_height - vertical_gap).max(1.0);
        // Display height is page_width * pdf_height / pdf_width, and page_width is view_width * zoom.
        let height_limited_zoom = available_height * pdf_width / (view_width * pdf_height);
        height_limited_zoom
            .min(1.0)
            .clamp(FIT_ZOOM_MIN, FIT_ZOOM_MAX)
    }

    /// Zoom at which the current page's height fills the view height, for
    /// horizontal scrolling, where fitting the width would leave the page
    /// shorter than the view. The page label row sits above the page, so
    /// it is part of the height being fitted.
    pub(crate) fn fit_height_zoom(&self) -> f32 {
        let Some(pdf_size) = self.page_sizes.get(self.current_page) else {
            return self.zoom;
        };
        let (pdf_width, pdf_height) = self.view_rotation.display_size(*pdf_size);
        let (view_width, view_height) = self.last_view_size;
        if pdf_width <= 0.0 || pdf_height <= 0.0 || view_width <= 0.0 {
            return self.zoom;
        }
        let available_height = (view_height - PAGE_SPACING.label_row).max(1.0);
        // Display height is page_width * pdf_height / pdf_width, and page_width is view_width * zoom.
        let zoom = available_height * pdf_width / (view_width * pdf_height);
        zoom.clamp(FIT_ZOOM_MIN, FIT_ZOOM_MAX)
    }

    /// Zoom at which the current page is drawn at its physical size, or `None` while the page size is unknown.
    pub(crate) fn known_true_size_zoom(&self) -> Option<f32> {
        self.known_true_size_zoom_for(self.current_page)
    }

    /// Zoom at which `page` is drawn at its physical size, or `None` while the page size is unknown.
    pub(crate) fn known_true_size_zoom_for(&self, page: usize) -> Option<f32> {
        let pdf_size = self.page_sizes.get(page)?;
        let (pdf_width, _) = self.view_rotation.display_size(*pdf_size);
        let (view_width, _) = self.last_view_size;
        if pdf_width <= 0.0 || view_width <= 0.0 {
            return None;
        }
        Some(zoom_for_true_size(
            pdf_width,
            view_width,
            self.points_per_inch(),
        ))
    }

    /// Zoom at which the current page is drawn at its physical size; falls back to the current zoom when unknown.
    pub(crate) fn true_size_zoom(&self) -> f32 {
        self.known_true_size_zoom().unwrap_or(self.zoom)
    }

    /// Clamps a candidate zoom to the percent range for the current page. Every percent zoom change goes through this.
    pub(crate) fn clamp_zoom(&self, zoom: f32) -> f32 {
        clamp_zoom_to_percent_range(zoom, self.known_true_size_zoom().unwrap_or(0.0))
    }

    /// Percent shown in the zoom box: the current zoom as a magnification of true size.
    pub(crate) fn zoom_percent(&self) -> f32 {
        percent_of_true_size(self.zoom, self.true_size_zoom())
    }

    /// Whether the current page fits the view without scrolling. Only horizontal mode asks, for the wheel routing.
    pub(super) fn horizontal_page_fits(
        &self,
        view_width: f32,
        view_height: f32,
        page_width: f32,
    ) -> bool {
        let display_height = self
            .layout
            .display_size(self.current_page)
            .map_or(0.0, |(_, height)| height);
        let content_height = display_height + PAGE_SPACING.label_row;
        page_width <= view_width && content_height <= view_height
    }

    /// Whether the current page fits the view in the scroll
    /// direction, so page-unit scrolling can apply. Zoomed in past
    /// fitting, it does not.
    pub(super) fn page_fits_scroll_direction(&self) -> bool {
        let (view_width, view_height) = self.last_view_size;
        match self.scroll_mode {
            ScrollMode::Vertical => {
                let display_height = self
                    .layout
                    .display_size(self.current_page)
                    .map_or(0.0, |(_, height)| height);
                display_height + PAGE_SPACING.label_row <= view_height + 0.5
            }
            ScrollMode::Horizontal => self.last_page_width <= view_width + 0.5,
        }
    }

    /// Per-frame scroll targets for a page area, shared by both layouts. Registers the area's id, then returns the
    /// main-axis offset from `scroll_offset_for_frame` and the cross-axis jump. The cross jump is taken after
    /// `scroll_offset_for_frame`, because that call can set it for this same frame (glide cancel, pinch).
    /// Zeroes this frame's wheel delta while the post-double-tap
    /// scroll block runs (see `ScrollState::scroll_input_block_until`).
    pub(super) fn swallow_blocked_scroll_input(&self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        if crate::scrolling::state::glide_blocked(self.scroll.scroll_input_block_until, now) {
            ctx.input_mut(|input| {
                input.smooth_scroll_delta = egui::Vec2::ZERO;
            });
        }
    }

    pub(super) fn frame_scroll_targets(
        &mut self,
        ctx: &egui::Context,
        ui: &egui::Ui,
        area_salt: &'static str,
        max_offset: f32,
    ) -> (Option<f32>, Option<f32>) {
        let area_id = ui.make_persistent_id(egui::IdSalt::new(area_salt));
        self.scroll.area_id = Some(area_id);
        let main =
            self.scroll_offset_for_frame(ctx, area_id, max_offset, ui.spacing().scroll.kinetic);
        if self.scroll.deferred_cross_jump.is_some()
            && self.scroll.synced_layout == Some(self.layout_generation)
        {
            self.scroll.cross_jump = self.scroll.deferred_cross_jump.take();
        } else if self.scroll.deferred_cross_jump.is_some() {
            ctx.request_repaint();
        }
        (main, self.scroll.cross_jump.take())
    }

    /// The page scroll area. With the always-visible scroll bar setting,
    /// the main-axis bar is solid and always shown, and the cross-axis
    /// direction is only enabled while the content can actually scroll
    /// that way, so its bar appears only then. Otherwise both directions
    /// scroll with egui's floating bars.
    pub(super) fn page_scroll_area(
        &self,
        ctx: &egui::Context,
        salt: &'static str,
        main_horizontal: bool,
        cross_scrollable: bool,
    ) -> egui::ScrollArea {
        let area = if !self.always_show_scrollbar || cross_scrollable {
            egui::ScrollArea::both()
        } else if main_horizontal {
            egui::ScrollArea::horizontal()
        } else {
            egui::ScrollArea::vertical()
        };
        let area = area
            .id_salt(salt)
            .scroll_source(self.page_scroll_source(ctx));
        if self.always_show_scrollbar {
            area.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        } else {
            area
        }
    }

    /// Paints the pre-zoom page snapshot scaled around the tapped
    /// point, for the one waiting frame of a one-shot zoom.
    fn paint_zoom_preview(&self, ui: &egui::Ui) {
        let Some((anchor, scale, rects)) = &self.zoom_preview else {
            return;
        };
        let painter = ui.painter();
        for (rect, texture) in rects {
            let scaled = egui::Rect::from_min_max(
                *anchor + (rect.min - *anchor) * *scale,
                *anchor + (rect.max - *anchor) * *scale,
            );
            painter.image(
                *texture,
                scaled,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
    }

    pub(crate) fn show_vertical_pages(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        view_width: f32,
        page_width: f32,
    ) {
        self.swallow_blocked_scroll_input(ctx);
        route_wheel(ui.ctx(), false, false);
        let scroll_area =
            self.page_scroll_area(ctx, PAGES_AREA_SALT, false, page_width > view_width + 0.5);
        let view_height = if self.scroll.viewport_size.1 > 0.0 && !self.scroll.viewport_horizontal {
            self.scroll.viewport_size.1
        } else {
            self.last_view_size.1
        };
        let max_offset = (self.layout.content_size().1 - view_height).max(0.0);
        let (main_offset, cross_offset) =
            self.frame_scroll_targets(ctx, ui, PAGES_AREA_SALT, max_offset);
        let scroll_area = match main_offset {
            Some(offset) => scroll_area.vertical_scroll_offset(offset),
            None => scroll_area,
        };
        let scroll_area = match cross_offset {
            Some(offset) => scroll_area.horizontal_scroll_offset(offset),
            None => scroll_area,
        };

        self.scroll.area_rect = Some(ui.available_rect_before_wrap());
        let saved_scroll_style = ui.spacing().scroll;
        if self.always_show_scrollbar {
            ui.spacing_mut().scroll = crate::scrolling::state::solid_scrollbar_style();
        }
        ui.spacing_mut().scroll.kinetic.decay_time =
            self.kinetic_decay_time(ctx, saved_scroll_style.kinetic.decay_time);
        let output = scroll_area.show_viewport(ui, |ui, viewport| {
            self.page_rects.clear();
            let (_, content_height) = self.layout.content_size();
            self.scroll.viewport_size = (viewport.width(), viewport.height());
            self.scroll.viewport_horizontal = false;
            self.record_viewport(viewport.min.y);
            self.scroll.cross_offset = viewport.min.x;
            ui.set_width(view_width.max(page_width));
            ui.set_height(content_height);
            // Items must take exactly the heights used by PageLayout, so egui's default spacing is removed.
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            if self.scroll.jump_delay {
                self.paint_zoom_preview(ui);
                return;
            }

            let page_count = self.layout.page_count();
            let (want_first, want_last) = wanted_slots(
                page_count,
                |slot| self.layout.vertical_offset_of_page(slot).unwrap_or(0.0),
                viewport.min.y,
                viewport.max.y,
                120.0,
            );
            self.wanted_pages = (want_first, want_last);
            self.publish_wanted_range();
            self.sync_current_page(viewport);

            // 描画するのは表示範囲のページだけなので、その手前の高さを空けて位置を合わせる。
            let leading = self
                .layout
                .vertical_offset_of_page(want_first)
                .unwrap_or(0.0);
            ui.add_space(leading);
            for index in want_first..=want_last {
                let Some((_, display_height)) = self.layout.display_size(index) else {
                    continue;
                };
                ui.add_space(PAGE_SPACING.vertical_top);
                ui.vertical_centered(|ui| {
                    self.draw_page(ctx, ui, index, page_width, display_height, page_count);
                    ui.add_space(PAGE_SPACING.vertical_bottom);
                });
            }
            self.request_range_render(ctx, want_first, want_last, page_width);
        });
        ui.spacing_mut().scroll = saved_scroll_style;
        self.scroll.synced_layout = Some(self.layout_generation);
        self.settle_scroll_frame(output.state.unclamped_offset().y);
    }

    /// Pages take drags only in desktop selection mode. Otherwise a drag on a page falls through to the scroll area.
    /// Clicks always register, so a click still clears the selection.
    pub(super) fn page_sense(&self) -> egui::Sense {
        if self.text_selection_mode {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::click()
        }
    }

    /// The scroll area drags its content unless a touch long-press has fired or a finger holds a selection handle,
    /// which own the gesture for selection.
    /// A second finger (pinch zoom) also stops drag-scrolling, since the first finger still drives the pointer.
    pub(super) fn page_scroll_source(
        &self,
        ctx: &egui::Context,
    ) -> egui::scroll_area::ScrollSource {
        let mut source = egui::scroll_area::ScrollSource::ALL;
        if self.long_press.is_fired()
            || self.selection_handle_grabbed()
            || ctx.input(|input| input.multi_touch().is_some())
        {
            source.drag = egui::scroll_area::DragScroll::Never;
        }
        source
    }

    /// Page label, then the page image, or a blank of the same size while the image is not decoded yet.
    pub(super) fn draw_page(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        index: usize,
        page_width: f32,
        display_height: f32,
        page_count: usize,
    ) {
        ui.add_sized(
            egui::vec2(page_width, PAGE_SPACING.label_row),
            egui::Label::new(format!("── {} / {} ──", index + 1, page_count)).selectable(false),
        );
        let (image_rect, response) = if let Some(texture) =
            self.texture_for_page(ctx, index, page_width)
        {
            if self.view_rotation == ViewRotation::NONE {
                let response = ui.add(
                    egui::Image::new(&texture)
                        .fit_to_exact_size(egui::vec2(page_width, display_height))
                        .sense(self.page_sense()),
                );
                (response.rect, response)
            } else {
                // Turned pages are painted as a mesh with the texture's corners moved (see `ViewRotation::page_mesh`).
                let (rect, response) = ui
                    .allocate_exact_size(egui::vec2(page_width, display_height), self.page_sense());
                ui.painter().add(egui::Shape::mesh(
                    self.view_rotation.page_mesh(texture.id(), rect),
                ));
                (rect, response)
            }
        } else if self.unrenderable_pages.contains(&index) {
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(page_width, display_height), self.page_sense());
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                self.language
                    .tr("このページは描画できません", "This page cannot be rendered"),
                egui::FontId::proportional(16.0),
                ui.visuals().weak_text_color(),
            );
            (rect, response)
        } else {
            ui.allocate_exact_size(egui::vec2(page_width, display_height), self.page_sense())
        };
        // Above 100% the base image is the fallback and the visible region is
        // painted over it as a tile at full display scale (see `tile`).
        if let Some((tile_texture, spec)) =
            self.tile_for_page(ctx, index, page_width, image_rect, ui.clip_rect())
        {
            ui.painter()
                .add(egui::Shape::mesh(self.view_rotation.tile_mesh(
                    tile_texture.id(),
                    image_rect,
                    spec.shares(),
                )));
        }
        self.page_rects.insert(index, image_rect);
        self.handle_selection_gesture(ctx, index, image_rect, &response);
        #[cfg(not(target_os = "android"))]
        if self.text_selection_mode {
            response.context_menu(|ui| self.selection_context_menu(ui, index));
        }
        self.handle_link_gesture(ctx, index, image_rect, &response);
        self.paint_links(ui, index, image_rect);
        self.paint_search_highlights(ui, index, image_rect);
        self.paint_selection(ui, index, image_rect);
        self.paint_codec_label(ui, index, image_rect);
    }

    pub(crate) fn show_horizontal_pages(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        view_width: f32,
        page_width: f32,
    ) {
        let view_height = ui.available_height();
        let fits = self.horizontal_page_fits(view_width, view_height, page_width);
        self.swallow_blocked_scroll_input(ctx);
        route_wheel(ui.ctx(), fits, self.horizontal_rtl());
        let cross_scrollable =
            self.layout.max_display_height() + PAGE_SPACING.label_row > view_height + 0.5;
        let scroll_area =
            self.page_scroll_area(ctx, PAGES_AREA_SALT_HORIZONTAL, true, cross_scrollable);
        let measured_width = if self.scroll.viewport_size.0 > 0.0 && self.scroll.viewport_horizontal
        {
            self.scroll.viewport_size.0
        } else {
            ui.available_width()
        };
        let max_offset = (self.layout.content_size().0 - measured_width).max(0.0);
        let (main_offset, cross_offset) =
            self.frame_scroll_targets(ctx, ui, PAGES_AREA_SALT_HORIZONTAL, max_offset);
        let scroll_area = match main_offset {
            Some(offset) => scroll_area.horizontal_scroll_offset(offset),
            None => scroll_area,
        };
        let scroll_area = match cross_offset {
            Some(offset) => scroll_area.vertical_scroll_offset(offset),
            None => scroll_area,
        };

        self.scroll.area_rect = Some(ui.available_rect_before_wrap());
        let saved_scroll_style = ui.spacing().scroll;
        if self.always_show_scrollbar {
            ui.spacing_mut().scroll = crate::scrolling::state::solid_scrollbar_style();
        }
        ui.spacing_mut().scroll.kinetic.decay_time =
            self.kinetic_decay_time(ctx, saved_scroll_style.kinetic.decay_time);
        let output = scroll_area.show_viewport(ui, |ui, viewport| {
            self.page_rects.clear();
            let page_count = self.layout.page_count();
            let (content_width, _) = self.layout.content_size();
            self.scroll.viewport_size = (viewport.width(), viewport.height());
            self.scroll.viewport_horizontal = true;
            self.record_viewport(viewport.min.x);
            self.scroll.cross_offset = viewport.min.y;
            ui.set_width(content_width);
            ui.set_height(
                view_height.max(self.layout.max_display_height() + PAGE_SPACING.label_row),
            );
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            if self.scroll.jump_delay {
                self.paint_zoom_preview(ui);
                return;
            }

            let block_width = PAGE_SPACING.horizontal_margin * 2.0 + page_width;
            let (want_first, want_last) = wanted_slots(
                page_count,
                |slot| self.layout.horizontal_offset_of_slot(slot).unwrap_or(0.0),
                viewport.min.x,
                viewport.max.x,
                block_width,
            );
            // Slots run right-to-left in RTL and left-to-right when the
            // direction is reversed, so order the page range either way:
            // an inverted range requests no renders at all.
            let page_a = self.layout.slot_to_page(want_first);
            let page_b = self.layout.slot_to_page(want_last);
            let page_first = page_a.min(page_b);
            let page_last = page_a.max(page_b);
            self.wanted_pages = (page_first, page_last);
            self.publish_wanted_range();
            self.sync_current_page(viewport);

            let leading = self
                .layout
                .horizontal_offset_of_slot(want_first)
                .unwrap_or(0.0);
            ui.horizontal(|ui| {
                ui.add_space(leading);
                for slot in want_first..=want_last {
                    let index = self.layout.slot_to_page(slot);
                    let Some((_, display_height)) = self.layout.display_size(index) else {
                        continue;
                    };
                    ui.add_space(PAGE_SPACING.horizontal_margin);
                    ui.vertical(|ui| {
                        self.draw_page(ctx, ui, index, page_width, display_height, page_count);
                    });
                    ui.add_space(PAGE_SPACING.horizontal_margin);
                }
            });
            self.request_range_render(ctx, page_first, page_last, page_width);
        });
        ui.spacing_mut().scroll = saved_scroll_style;
        self.scroll.synced_layout = Some(self.layout_generation);
        self.settle_scroll_frame(output.state.unclamped_offset().x);
    }
}
