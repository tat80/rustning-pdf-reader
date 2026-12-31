use super::*;

impl eframe::App for PdfReaderApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.repaint_ctx.is_none() {
            self.repaint_ctx = Some(ctx.clone());
        }
        #[cfg(target_os = "android")]
        self.inject_native_input(ctx);
        self.init_display_dpi();
        self.init_prefetch_basis();
        normalize_text_input(ctx);
        self.poll_render_results(ctx);
        self.poll_decoded_pages(ctx);
        self.poll_search(ctx);
        self.request_selection_pages();
        #[cfg(not(target_os = "android"))]
        self.snap_selection_to_glyphs();
        self.request_page_links();
        #[cfg(target_os = "android")]
        self.update_handle_grab(ctx);
        let input_is_active = ctx.input(|input| {
            is_active_input(
                &input.events,
                input.smooth_scroll_delta,
                !input.raw.dropped_files.is_empty(),
                input.pointer.any_down(),
            )
        });

        if !input_is_active {
            self.prefetch_next_page(ctx);
        }

        let delay = repaint_delay(input_is_active);
        if !delay.is_zero() {
            ctx.request_repaint_after(delay);
        }

        let dropped_paths: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect()
        });

        // Dropped files open as one set, in the order the system reports them.
        #[cfg(windows)]
        let dropped_paths: Vec<PathBuf> = dropped_paths
            .iter()
            .map(|path| crate::platform::shortcut::resolve_shortcut(path))
            .collect();
        let dropped_pdfs: Vec<PathBuf> = dropped_paths
            .into_iter()
            .filter(|path| is_pdf_path(path) && path.is_file())
            .collect();
        if !dropped_pdfs.is_empty() {
            self.open_set(dropped_pdfs, false);
        }

        self.apply_pending_session();
        self.track_session();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.global_style_mut(|style| {
            style.interaction.selectable_labels = false;
            // No scroll-edge fade: it reads as a shadow falling on the
            // page from all four sides.
            style.spacing.scroll.fade.strength = 0.0;
        });
        // Plus/minus keys zoom the PDF, not the whole GUI (see
        // `handle_keyboard`); egui's own keyboard GUI zoom stays off.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let overlay = self.toolbar_autohide;
        egui::CentralPanel::default().show(ui, |ui| {
            if ctx.options(|options| options.theme_preference) != self.theme {
                ctx.set_theme(self.theme);
            }
            if self.search_open
                && ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.set_search_open(false);
            }
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
                // The search bar lives in the toolbar, so a hidden overlay has to come back for it.
                self.autohide.visible = true;
                self.set_search_open(true);
                self.search_focus = true;
            }
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::T)) {
                self.toc_open = !self.toc_open;
            }
            self.handle_selection_copy(&ctx);
            // Without auto-hide the toolbar takes a row of the layout. Keep it clear of the Android status bar.
            // The page view starts below it. With auto-hide the toolbar is an overlay (see `toolbar_overlay`).
            if !overlay {
                #[cfg(target_os = "android")]
                ui.add_space(crate::platform::top_inset::top_inset_points(&ctx));
                self.toolbar(ui);
                self.in_flow_toolbar_bottom = ui.min_rect().bottom();
            }
            self.settings_dialog(&ctx);
            self.text_window(&ctx);
            self.toc_window(&ctx);
            self.password_dialog(&ctx);
            self.print_password_dialog(&ctx);
            #[cfg(target_os = "android")]
            self.back_exit_hint(&ctx);

            if let Some(error) = &self.error {
                ui.colored_label(egui::Color32::RED, error);
                return;
            }

            self.handle_zoom_wheel(&ctx);
            // The full panel width: the floating scroll bar overlays the
            // page edge and allocates no space, so reserving width here
            // would leave the page strip left-aligned with a gap on the
            // right at fit width and below.
            let mut view_width = ui.available_width().max(1.0);
            let mut view_height = ui.available_height();
            // An always-visible scroll bar is solid: it takes space on the
            // main axis edge, so the page area shrinks by that much and
            // fit-to-width/height land inside it.
            if self.always_show_scrollbar {
                match self.scroll_mode {
                    ScrollMode::Vertical => {
                        view_width =
                            (view_width - crate::scrolling::state::SOLID_SCROLLBAR_WIDTH).max(1.0)
                    }
                    ScrollMode::Horizontal => {
                        view_height =
                            (view_height - crate::scrolling::state::SOLID_SCROLLBAR_WIDTH).max(1.0)
                    }
                }
            }
            // The measured viewport from the last draw is the truth:
            // scroll bars allocate on both axes when the cross axis
            // scrolls too, which the guess above cannot know. It lags
            // a resize by one frame, then the layout rebuilds.
            let measured = self.scroll.viewport_size;
            let measured_matches = measured.0 > 0.0
                && measured.1 > 0.0
                && self.scroll.viewport_horizontal == (self.scroll_mode == ScrollMode::Horizontal);
            if measured_matches {
                view_width = measured.0.max(1.0);
                view_height = measured.1.max(1.0);
            }
            let page_width = self.fit_layout_to_view(&ctx, view_width, view_height);

            if !self.any_document_loaded {
                ui.centered_and_justified(|ui| {
                    ui.label(self.language.tr(
                        "PDFを開いてください\n\n[開く] ボタンから選択",
                        "Open a PDF\n\nUse the [Open] button to choose one",
                    ));
                });
                return;
            }

            self.apply_arrow_keys(&ctx);
            match self.scroll_mode {
                ScrollMode::Vertical => self.show_vertical_pages(&ctx, ui, view_width, page_width),
                ScrollMode::Horizontal => {
                    self.show_horizontal_pages(&ctx, ui, view_width, page_width)
                }
            }
            self.update_long_press(&ctx);
            self.update_double_tap(&ctx);
            self.update_selection_drag(&ctx);
            #[cfg(target_os = "android")]
            {
                self.update_handle_drag(&ctx);
                self.paint_selection_handles(ui);
            }

            self.handle_keyboard(&ctx);
        });
        // Drawn outside the central panel, so the toolbar also shows when there is no document or an error.
        if overlay {
            self.update_toolbar_autohide(&ctx);
            self.toolbar_overlay(&ctx);
        } else {
            self.toolbar_rect = None;
        }
        self.load_progress_bar(&ctx, overlay);
        self.status_banner(&ctx, overlay);
        #[cfg(target_os = "android")]
        self.show_selection_menu(&ctx);
        self.show_debug_stats(&ctx);
        #[cfg(target_os = "android")]
        self.sync_soft_input(&ctx);
    }
}

impl PdfReaderApp {
    /// Sizes the layout for this frame's view and applies any pinch. Returns the page width for this frame.
    /// A pinch rebuilds the layout on every width change and skips the reapply, which would blank a frame each time.
    fn fit_layout_to_view(
        &mut self,
        ctx: &egui::Context,
        view_width: f32,
        view_height: f32,
    ) -> f32 {
        let pinch = self
            .pinch_zoom_step(ctx)
            .or_else(|| self.double_tap_zoom_step());
        // A window resize keeps the zoom percent (the absolute
        // page width), not the fit-relative zoom: without this,
        // widening the window magnifies the page. The centre
        // anchor below keeps the viewed content in place, and
        // the measured viewport lags a frame, so the rebuild
        // settles over the next frame or two without drifting.
        let screen = ctx.input(|input| input.viewport_rect()).size();
        if pinch.is_none()
            && self.any_document_loaded
            && self.last_screen_size.0 > 0.0
            && (screen.x - self.last_screen_size.0).abs() > 0.5
        {
            self.zoom = self.clamp_zoom(self.zoom * self.last_screen_size.0 / screen.x.max(1.0));
        }
        self.last_screen_size = (screen.x, screen.y);
        if self.initial_fit_pending && !self.page_sizes.is_empty() && view_width > 0.0 {
            // Start fitted to the window: the page size and the
            // view are both known only once the first document
            // has loaded and a frame has measured the view.
            self.last_view_size = (view_width, view_height);
            self.zoom = self.fit_zoom();
            self.initial_fit_pending = false;
        }
        let page_width = (view_width * self.zoom).max(1.0);
        let width_change = (page_width - self.last_page_width).abs();
        if width_change > 2.0 || (pinch.is_some() && width_change > 0.0) {
            // A resize (including fullscreen) keeps the slider
            // position fixed: the logical position does not move,
            // only its pixel offset in the rebuilt layout does.
            // Anchoring at the viewport centre instead walked the
            // position forward on every resize frame.
            let fixed_position = if pinch.is_none() && !self.page_sizes.is_empty() {
                Some(self.scroll.position)
            } else {
                None
            };
            self.last_page_width = page_width;
            self.rebuild_layout(page_width);
            if pinch.is_none() {
                self.scroll.reapply();
                if let Some(position) = fixed_position {
                    // Land through the one-shot pinch path, which
                    // waits until the rebuilt layout has been drawn
                    // and measured, so egui's stale bounds do not
                    // clamp the offset during a heavy resize.
                    self.scroll.goal = position;
                    self.scroll.pinch = Some(crate::scrolling::pinch::PinchAnchor {
                        position,
                        // Keep the current offset's relation to the
                        // position, so opening at offset 0 (above
                        // the first page's head) stays at the top.
                        main_px: self.offset_of_position(position) - self.scroll.offset,
                    });
                    self.scroll.pinch_oneshot = true;
                }
            }
        }
        self.last_view_size = (view_width, view_height);
        if let Some(pinch) = pinch {
            self.apply_pinch(pinch, view_width, page_width);
        }
        page_width
    }

    /// The one egui-side entry for input that arrives from the native side: the PDF picked in the system
    /// picker (or sent by a VIEW intent). Runs at the start of each frame, before egui reads the input.
    /// Soft keyboard input reaches the focused field as ordinary egui events.
    #[cfg(target_os = "android")]
    fn inject_native_input(&mut self, ctx: &egui::Context) {
        if let Some((paths, append)) = crate::platform::android_picker::take_picked_batch() {
            self.open_set(paths, append);
        }
        if let Some(path) = crate::platform::android_picker::take_picked_pdf() {
            self.open_pdf(path);
        }
        for event in crate::platform::android_picker::take_ime_events() {
            ctx.input_mut(|input| input.events.push(event));
        }
    }

    /// Shows the soft keyboard while any text field is being edited and hides it otherwise.
    /// Every field shares the activity's one text input view, so the user's configured
    /// keyboard (for example Japanese) appears for search and settings alike, and focus
    /// moving between fields never switches the IME's served view. Runs after the frame's
    /// UI, so this frame's IME output is already visible. Only transitions call the OS.
    #[cfg(target_os = "android")]
    pub(crate) fn sync_soft_input(&mut self, ctx: &egui::Context) {
        let wanted = ctx.output(|output| output.ime.is_some());
        if wanted != self.soft_input_shown {
            self.soft_input_shown = wanted;
            crate::platform::android_picker::set_soft_input(wanted);
        }
    }

    /// Egui points per physical inch in force (see `display_dpi`): the
    /// stored setting, or the device estimate before first launch has
    /// stored one.
    pub(crate) fn points_per_inch(&self) -> f32 {
        self.display_dpi
            .unwrap_or_else(crate::platform::display_dpi::estimated_points_per_inch)
    }

    /// First launch: store the estimated display density as the setting.
    /// On Android this waits for the activity's report; elsewhere the
    /// estimate is the 96 convention and is stored at once.
    fn init_display_dpi(&mut self) {
        if self.display_dpi.is_some() {
            return;
        }
        #[cfg(target_os = "android")]
        if crate::platform::display_dpi::device_points_per_inch().is_none() {
            return;
        }
        self.display_dpi = Some(crate::platform::display_dpi::estimated_points_per_inch());
        self.save_settings();
    }

    /// Prefetch basis percent in force: the stored setting, or the
    /// device recommendation before first launch has stored one.
    pub(crate) fn prefetch_basis_percent(&self) -> usize {
        self.prefetch_basis_percent
            .unwrap_or_else(settings::recommended_prefetch_basis_percent)
    }

    /// First launch: store the recommended prefetch basis. On Android
    /// this waits for the density report, like `init_display_dpi`.
    fn init_prefetch_basis(&mut self) {
        if self.prefetch_basis_percent.is_some() {
            return;
        }
        #[cfg(target_os = "android")]
        if crate::platform::display_dpi::device_points_per_inch().is_none() {
            return;
        }
        self.prefetch_basis_percent = Some(settings::recommended_prefetch_basis_percent());
        self.save_settings();
    }

    pub(crate) fn save_settings(&mut self) {
        let settings = AppSettings {
            gpu_work_memory_mb: self.gpu_work_memory_mb,
            compressed_cache_mb: self.compressed_cache_mb,
            theme: self.theme,
            force_lz4: self.force_lz4,
            language: self.language,
            toolbar_autohide: self.toolbar_autohide,
            reverse_horizontal: self.reverse_horizontal,
            page_snap_scroll: self.page_snap_scroll,
            memory_overlay: self.memory_overlay,
            toolbar_icon_size: self.toolbar_icon_size,
            render_threads: self.render_threads,
            display_dpi: self.display_dpi,
            double_tap_zoom_percent: self.double_tap_zoom_percent,
            always_show_scrollbar: self.always_show_scrollbar,
            prefetch_basis_percent: self.prefetch_basis_percent,
        };
        if settings::save(settings).is_err() {
            self.set_status(
                self.language
                    .tr("設定を保存できませんでした", "Could not save settings")
                    .to_string(),
                false,
            );
        }
    }

    /// Android: a small label near the bottom centre after a first back press (see `back_exit`).
    #[cfg(target_os = "android")]
    fn back_exit_hint(&self, ctx: &egui::Context) {
        let started = crate::platform::android_picker::back_pressed_at();
        if !crate::platform::back_exit::hint_visible(started, std::time::Instant::now()) {
            return;
        }
        egui::Area::new(egui::Id::unique("back-exit-hint"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -48.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(
                        self.language
                            .tr("もう一度押すと終了します", "Press back again to exit"),
                    );
                });
            });
    }

    /// Bounds dialog windows must stay inside: below the status-bar inset and, while the
    /// auto-hide toolbar overlay is shown (its last rect is in `toolbar_rect`), below the
    /// toolbar too, so a dialog never slides under the overlay buttons.
    pub(crate) fn dialog_bounds(&self, ctx: &egui::Context) -> egui::Rect {
        crate::platform::top_inset::dialog_bounds(ctx, self.toolbar_rect.map(|rect| rect.max.y))
    }

    /// Sets the status line, shown as a banner hanging below the toolbar.
    /// A transient status (the loaded-pages message) fades out after a few
    /// seconds; others stay until replaced or cleared.
    pub(crate) fn set_status(&mut self, text: String, transient: bool) {
        self.status = text;
        self.status_shown_at = Some(Instant::now());
        self.status_transient = transient;
    }

    pub(crate) fn clear_status(&mut self) {
        self.status.clear();
        self.status_shown_at = None;
        self.status_transient = false;
    }
}

/// Rewrites full-width ASCII in this frame's text input to half-width, so digits typed
/// with a Japanese keyboard (or pasted) work in the numeric fields and in search.
/// Runs before the UI reads the events.
fn normalize_text_input(ctx: &egui::Context) {
    fn half_width(text: &str) -> Option<String> {
        text.chars()
            .any(|c| ('\u{ff01}'..='\u{ff5e}').contains(&c) || c == '\u{3000}')
            .then(|| {
                text.chars()
                    .map(|c| match c {
                        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
                        '\u{3000}' => ' ',
                        _ => c,
                    })
                    .collect()
            })
    }
    ctx.input_mut(|input| {
        for event in &mut input.events {
            match event {
                egui::Event::Text(text) => {
                    if let Some(converted) = half_width(text) {
                        *text = converted;
                    }
                }
                egui::Event::Ime(
                    egui::ImeEvent::Commit(text) | egui::ImeEvent::Preedit { text, .. },
                ) => {
                    if let Some(converted) = half_width(text) {
                        *text = converted;
                    }
                }
                _ => {}
            }
        }
    });
}
