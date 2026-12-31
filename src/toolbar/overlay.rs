use super::*;

impl PdfReaderApp {
    pub(crate) fn on_toolbar_overlay(&self, pos: egui::Pos2) -> bool {
        self.toolbar_rect.is_some_and(|rect| rect.contains(pos))
    }

    /// Advances the auto-hide state from this frame's settled scroll position and input. Runs after the pages, so the
    /// position is the one the view settled on. The toolbar rect is last frame's, which is what the pointer was over.
    pub(crate) fn update_toolbar_autohide(&mut self, ctx: &egui::Context) {
        // Read outside `ctx.input`, which holds the context lock.
        let text_focused = ctx.text_edit_focused();
        let (pressed, clicked_at, hover, press_origin, down, pinching, overscroll) =
            ctx.input(|input| {
                let pressed = input
                    .pointer
                    .primary_pressed()
                    .then(|| input.pointer.press_origin().or(input.pointer.latest_pos()))
                    .flatten()
                    .map(|pos| (pos, input.pointer.press_start_time().unwrap_or(input.time)));
                // Trying to scroll back past the start: a raw wheel-up event
                // (not smoothed momentum), or a touch drag toward earlier
                // pages. The drag direction depends on the mode and, in
                // horizontal mode, on the page order.
                let wheel_back = input.events.iter().any(
                    |event| matches!(event, egui::Event::MouseWheel { delta, .. } if delta.y > 0.0),
                );
                let drag = input.pointer.delta();
                let drag_back = input.pointer.primary_down()
                    && match self.scroll_mode {
                        ScrollMode::Vertical => drag.y > 1.0,
                        ScrollMode::Horizontal if self.horizontal_rtl() => drag.x < -1.0,
                        ScrollMode::Horizontal => drag.x > 1.0,
                    };
                (
                    pressed,
                    input.pointer.primary_clicked().then_some(input.time),
                    input.pointer.hover_pos(),
                    input.pointer.press_origin(),
                    input.pointer.primary_down(),
                    input.multi_touch().is_some(),
                    wheel_back || drag_back,
                )
            });
        let now = ctx.input(|input| input.time);
        // Toolbar use holds the overlay through the scroll animation
        // it starts (slider drag, search previous/next, page step):
        // after release there is no hover on touch, and the still
        // moving position would otherwise count as reading forward
        // and hide the bar mid-operation.
        if press_origin.is_some_and(|pos| self.on_toolbar_overlay(pos))
            && (down || clicked_at.is_some())
        {
            self.toolbar_hold_until = now + 1.0;
        }
        let tap = self.tap_tracker.update(pressed, clicked_at);
        let tapped = tap.is_some_and(|origin| {
            !self.on_toolbar_overlay(origin)
                && self
                    .scroll
                    .area_rect
                    .is_some_and(|area| area.contains(origin))
        });
        // Engaged: the pointer is on the toolbar, a press that began on it is still held, or a toolbar field has focus.
        let engaged = self.toolbar_rect.is_some()
            && (now < self.toolbar_hold_until
                || text_focused
                || hover.is_some_and(|pos| self.on_toolbar_overlay(pos))
                || (down && press_origin.is_some_and(|pos| self.on_toolbar_overlay(pos))));
        self.autohide = autohide_step(
            self.autohide,
            AutoHideInput {
                position: self.scroll.position,
                cross_offset: self.scroll.cross_offset,
                pinching,
                toolbar_engaged: engaged,
                tapped,
                overscroll_before_start: overscroll,
            },
        );
    }

    /// One previous/next page button; its action and hover text travel with the step, while the caller picks the icon and order.
    pub(super) fn page_step_button(&mut self, ui: &mut egui::Ui, step: PageStep, icon: &str) {
        let (hover, target) = match step {
            PageStep::Prev => (
                self.language.tr("前のページ", "Previous page"),
                self.step_base().saturating_sub(1),
            ),
            PageStep::Next => {
                let last = self.page_sizes.len().saturating_sub(1);
                (
                    self.language.tr("次のページ", "Next page"),
                    (self.step_base() + 1).min(last),
                )
            }
        };
        if material_icon_button(ui, icon)
            .on_hover_text(hover)
            .clicked()
        {
            // With the auto-hide overlay in vertical mode, land the page below
            // the toolbar instead of under it.
            let clearance =
                if self.toolbar_autohide && matches!(self.scroll_mode, ScrollMode::Vertical) {
                    let area_top = self.scroll.area_rect.map_or(0.0, |rect| rect.min.y);
                    // toolbar_height already includes the status bar inset.
                    (self.toolbar_height - area_top).max(0.0)
                } else {
                    0.0
                };
            self.jump_to_page_below_toolbar(target, clearance);
            // The jump itself is toolbar use, not reading forward: re-anchor
            // the auto-hide decision at the landing position so the toolbar
            // stays up (on touch there is no hover to keep it engaged).
            self.autohide.visible = true;
            self.autohide.anchor = self.scroll.position;
        }
    }

    /// Back and forward through the jump history. These are history buttons, not page steps, so they keep their
    /// meaning in right-to-left horizontal mode.
    pub(super) fn history_buttons(&mut self, ui: &mut egui::Ui) {
        let can_back = self.history.can_go_back();
        if material_icon_button_enabled(ui, icons::CHEVRON_LEFT, can_back, 0.0)
            .on_hover_text(self.language.tr("戻る", "Back"))
            .clicked()
        {
            self.navigate_history(true);
        }
        let can_forward = self.history.can_go_forward();
        if material_icon_button_enabled(ui, icons::CHEVRON_RIGHT, can_forward, 0.0)
            .on_hover_text(self.language.tr("進む", "Forward"))
            .clicked()
        {
            self.navigate_history(false);
        }
    }

    /// Draws the toolbar over the top of the window, sliding it in and out. Below the Android status bar while shown,
    /// and off screen with no inset while hidden. A hidden toolbar is not drawn, so it takes no input.
    pub(crate) fn toolbar_overlay(&mut self, ctx: &egui::Context) {
        let shown = ctx.animate_bool_with_time(
            egui::Id::unique("toolbar-autohide-slide"),
            self.autohide.visible,
            TOOLBAR_SLIDE_SECS,
        );
        if shown <= 0.0 {
            self.toolbar_rect = None;
            return;
        }
        // The frame reaches the top edge of the screen, with the status
        // bar inset as extra top padding inside it, so no gap shows the
        // page through above the toolbar and the whole bar slides away
        // together when it retracts.
        let inset = crate::platform::top_inset::top_inset_points(ctx);
        let top = -(1.0 - shown) * self.toolbar_height;
        let mut frame = egui::Frame::central_panel(&ctx.global_style());
        frame.inner_margin.top += inset as i8;
        // The overlay spans exactly the PDF drawing area: the page
        // area rect measured this frame, minus the always-visible
        // scroll bar's strip when there is one (vertical mode). The
        // overlay is Foreground, above the scroll area, and egui's
        // scroll bar cannot be raised above it, so the bar stops
        // where the scroll bar starts. Without the always-visible
        // bar, the floating bar allocates nothing and the drawing
        // area (and this overlay) extends to the panel margin.
        let content = ctx.content_rect();
        let (left, width) = match self.scroll.area_rect {
            Some(area) => {
                let scrollbar =
                    if self.always_show_scrollbar && self.scroll_mode == ScrollMode::Vertical {
                        crate::scrolling::state::SOLID_SCROLLBAR_WIDTH
                    } else {
                        0.0
                    };
                (area.min.x, (area.width() - scrollbar).max(0.0))
            }
            // Before the first page draw: the panel margin is 8 pt.
            None => (content.min.x + 8.0, (content.width() - 16.0).max(0.0)),
        };
        let response = egui::Area::new(egui::Id::unique("toolbar-overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(left, top))
            .constrain(false)
            .movable(false)
            .show(ctx, |ui| {
                // Cap the area itself at the computed width so content
                // wider than the row cannot stretch the frame past it.
                ui.set_max_width(width);
                frame.show(ui, |ui| {
                    // The area is content-sized, so without a maximum the toolbar row never wraps and runs off screen.
                    let inner_width = (width - frame.inner_margin.sum().x).max(0.0);
                    ui.set_min_width(inner_width);
                    ui.set_max_width(inner_width);
                    self.toolbar(ui);
                });
            });
        self.toolbar_height = response.response.rect.height();
        self.toolbar_rect = Some(response.response.rect);
    }

    /// The status line as a banner hanging below the toolbar, left-aligned.
    /// A transient status holds for two seconds, then fades and slides
    /// up over half a second and clears itself.
    pub(crate) fn status_banner(&mut self, ctx: &egui::Context, overlay: bool) {
        const STATUS_BANNER_SECS: f32 = 2.5;
        const STATUS_FADE_SECS: f32 = 0.5;
        if self.status.is_empty() {
            return;
        }
        let mut alpha = 1.0;
        let mut rise = 0.0;
        if self.status_transient {
            let elapsed = self
                .status_shown_at
                .map(|shown_at| shown_at.elapsed().as_secs_f32())
                .unwrap_or(0.0);
            if elapsed >= STATUS_BANNER_SECS {
                self.clear_status();
                return;
            }
            let remaining = STATUS_BANNER_SECS - elapsed;
            if remaining < STATUS_FADE_SECS {
                alpha = remaining / STATUS_FADE_SECS;
                rise = (1.0 - alpha) * 12.0;
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f32(
                    remaining - STATUS_FADE_SECS,
                ));
            }
        }
        let top = if overlay {
            self.toolbar_rect.map_or_else(
                || crate::platform::top_inset::top_inset_points(ctx),
                |rect| rect.bottom(),
            )
        } else {
            self.in_flow_toolbar_bottom
        };
        egui::Area::new(egui::Id::unique("status-banner"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::LEFT_TOP, egui::vec2(8.0, top + 6.0 - rise))
            .movable(false)
            .interactable(false)
            .show(ctx, |ui| {
                let fill = ui.visuals().window_fill().gamma_multiply(alpha);
                let text_color = ui.visuals().text_color().gamma_multiply(alpha);
                egui::Frame::new()
                    .fill(fill)
                    .stroke(egui::Stroke::new(
                        1.0,
                        ui.visuals().window_stroke().color.gamma_multiply(alpha),
                    ))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.set_max_width((ctx.content_rect().width() - 40.0).max(200.0));
                        ui.add(
                            egui::Label::new(egui::RichText::new(&self.status).color(text_color))
                                .wrap(),
                        );
                    });
            });
    }

    /// Search input with previous and next buttons and a hit counter.
    pub(super) fn search_bar(&mut self, ui: &mut egui::Ui) {
        let response = ui.add(
            egui::TextEdit::singleline(&mut self.search_query)
                .id(search_field_id())
                .desired_width(160.0),
        );
        if response.changed() {
            self.search_query_dirty = true;
        }
        if self.search_focus {
            response.request_focus();
            self.search_focus = false;
        }
        let (enter_pressed, shift) =
            ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.shift));
        let enter_pressed = enter_pressed && (response.has_focus() || response.lost_focus());
        if enter_pressed {
            // A singleline TextEdit drops focus on Enter; take it back so the next Enter reaches it.
            response.request_focus();
            // Enter is Next, Shift+Enter is Previous.
            self.search_or_step(!shift);
        }
        let has_hits = !self.search_hits.is_empty();
        let case_toggle = ui
            .selectable_label(self.search_match_case, "Aa")
            .on_hover_text(self.language.tr("大文字と小文字を区別", "Match case"));
        if case_toggle.clicked() {
            self.search_match_case = !self.search_match_case;
            if !self.search_query.trim().is_empty() {
                self.start_search();
            }
        }
        let progress_visible = search_progress_visible(
            self.search_pending,
            self.search_hits.len(),
            self.search_finished,
        );
        let progress_label = if progress_visible {
            search_progress_label(self.language, self.search_progress)
        } else {
            None
        };
        let counter = if let Some(label) = progress_label {
            label
        } else if self.search_pending {
            self.language.tr("検索中...", "Searching...").to_string()
        } else if has_hits {
            format!("{}/{}", self.search_current + 1, self.search_hits.len())
        } else if self.search_finished {
            // A finished search with no hits reads 0/0, not blank.
            "0/0".to_string()
        } else {
            String::new()
        };
        // Previous, Next and the counter wrap independently; they do
        // not need to stay on one row.
        if ui.button(self.language.tr("前へ", "Previous")).clicked() {
            self.search_or_step(false);
        }
        if ui.button(self.language.tr("次へ", "Next")).clicked() {
            self.search_or_step(true);
        }
        if progress_visible {
            ui.add(egui::Spinner::new());
            // Repaint while visible, as the load bar does: the app otherwise sleeps between events.
            ui.ctx().request_repaint_after(REPAINT_INTERVAL);
        }
        ui.label(counter);
    }

    /// Desktop only: toggles fullscreen, like F11. The icon follows the
    /// current state.
    #[cfg(not(target_os = "android"))]
    pub(super) fn fullscreen_button(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        let fullscreen = ui.ctx().input(|input| input.viewport().fullscreen) == Some(true);
        let icon = if fullscreen {
            icons::FULLSCREEN_EXIT
        } else {
            icons::FULLSCREEN
        };
        let icon = material_icon_text(ui, icon);
        if ui
            .selectable_label(fullscreen, icon)
            .on_hover_text(self.language.tr("フルスクリーン (F11)", "Fullscreen (F11)"))
            .clicked()
        {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
        }
    }

    /// Desktop only: toggles text selection mode. On Android a touch long-press starts a selection instead.
    #[cfg(not(target_os = "android"))]
    pub(super) fn text_selection_toggle(&mut self, ui: &mut egui::Ui) {
        let icon = material_icon_text(ui, icons::TEXT_SELECT);
        if ui
            .selectable_label(self.text_selection_mode, icon)
            .on_hover_text("テキスト選択")
            .clicked()
        {
            self.set_text_selection_mode(!self.text_selection_mode);
        }
    }
}
