use super::*;

impl PdfReaderApp {
    /// Top bar, in four groups: history; file, panels and scroll direction; page navigation; zoom. The search row sits below it.
    pub(crate) fn toolbar(&mut self, ui: &mut egui::Ui) {
        // The icon-size setting scales the whole toolbar, not just the icon
        // buttons: swap in a scaled copy of the style for the toolbar's
        // duration and restore the original afterwards, so text buttons,
        // text fields and the slider grow too, and nothing outside the
        // toolbar is affected.
        let scale = self.toolbar_icon_size.scale();
        if scale == 1.0 {
            self.toolbar_contents(ui);
            return;
        }
        let dark_mode = ui.visuals().dark_mode;
        let cached = match &self.toolbar_style_cache {
            Some((cached_scale, cached_dark, style))
                if *cached_scale == scale.to_bits() && *cached_dark == dark_mode =>
            {
                style.clone()
            }
            _ => {
                let style = Arc::new(scaled_toolbar_style(ui.style(), scale));
                self.toolbar_style_cache = Some((scale.to_bits(), dark_mode, style.clone()));
                style
            }
        };
        let original_style = ui.style().clone();
        ui.set_style(cached);
        self.toolbar_contents(ui);
        ui.set_style(original_style);
    }

    pub(super) fn toolbar_contents(&mut self, ui: &mut egui::Ui) {
        // The full row width, captured before anything is placed: groups
        // that fit a whole row but not the rest of the current one break
        // to the next row as a unit (see `break_row_for_group`).
        let row_width = ui.available_width();
        // Wrapped rows keep a visible gap; without it a label that
        // wraps on its own sits flush against the row above.
        ui.spacing_mut().item_spacing.y = ui.spacing().item_spacing.y.max(4.0);
        ui.horizontal_wrapped(|ui| {
            self.open_and_panel_buttons(ui, row_width);
        });
        ui.horizontal_wrapped(|ui| {
            self.history_buttons(ui);
            ui.separator();
            self.page_navigation(ui, row_width);

            ui.separator();
            self.zoom_controls(ui, row_width);
        });
        // 検索欄は既存ボタンと幅を取り合わないよう、ツールバーの下の専用行に置く。
        // Wrapped like the main row: at the larger icon sizes the scaled
        // search row no longer fits a narrow screen on one line.
        if self.search_open {
            ui.horizontal_wrapped(|ui| self.search_bar(ui));
        }
    }

    /// Open, append, settings, search, contents, text display, and (desktop) the text selection toggle.
    pub(super) fn open_and_panel_buttons(&mut self, ui: &mut egui::Ui, row_width: f32) {
        // Open, Append and Settings belong together; keep the three on one row.
        let group = group_width(
            &[
                text_button_width(ui, self.language.tr("開く", "Open")),
                text_button_width(ui, self.language.tr("追加読込", "Append")),
                text_button_width(ui, self.language.tr("設定", "Settings")),
            ],
            ui.spacing().item_spacing.x,
        );
        break_row_for_group(ui, group, row_width);
        #[cfg(not(target_os = "android"))]
        if ui.button(self.language.tr("開く", "Open")).clicked()
            && let Some(paths) = rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .pick_files()
        {
            self.open_set(paths, false);
        }
        #[cfg(target_os = "android")]
        if ui.button(self.language.tr("開く", "Open")).clicked() {
            crate::platform::android_picker::launch_picker(false);
        }

        #[cfg(not(target_os = "android"))]
        if ui.button(self.language.tr("追加読込", "Append")).clicked()
            && let Some(paths) = rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .pick_files()
        {
            self.open_set(paths, true);
        }
        #[cfg(target_os = "android")]
        if ui.button(self.language.tr("追加読込", "Append")).clicked() {
            crate::platform::android_picker::launch_picker(true);
        }

        if ui.button(self.language.tr("設定", "Settings")).clicked() {
            self.settings_open = !self.settings_open;
        }

        self.scroll_direction_buttons(ui, row_width);

        ui.separator();
        let can_print = self
            .documents
            .iter()
            .any(|entry| matches!(entry.state, crate::app::DocState::Loaded { .. }));
        if material_icon_button_enabled(ui, icons::PRINT, can_print, 0.0)
            .on_hover_text(self.language.tr("印刷", "Print"))
            .clicked()
        {
            // Printing hands the file itself to the OS, so a
            // password-protected PDF may not print; warn first.
            let has_password = self.documents.iter().any(|entry| {
                matches!(entry.state, crate::app::DocState::Loaded { .. })
                    && entry.password.is_some()
            });
            if has_password {
                self.print_password_warning = true;
            } else {
                self.print_loaded_documents();
            }
        }

        #[cfg(target_os = "android")]
        if material_icon_button_enabled(ui, icons::SHARE, can_print, 0.0)
            .on_hover_text(self.language.tr("共有", "Share"))
            .clicked()
            && let Some(entry) = self
                .documents
                .iter()
                .find(|entry| matches!(entry.state, crate::app::DocState::Loaded { .. }))
            && let Some(path) = entry.path.to_str()
        {
            crate::platform::android_picker::share_pdf_on_android(path);
        }

        ui.separator();
        if ui
            .selectable_label(self.search_open, self.language.tr("検索", "Search"))
            .clicked()
        {
            self.set_search_open(!self.search_open);
            self.search_focus = self.search_open;
        }

        ui.separator();
        if ui
            .selectable_label(self.toc_open, self.language.tr("目次", "Contents"))
            .clicked()
        {
            self.toc_open = !self.toc_open;
        }

        if ui
            .selectable_label(self.text_window_open, self.language.tr("テキスト", "Text"))
            .clicked()
        {
            self.text_window_open = !self.text_window_open;
        }

        #[cfg(not(target_os = "android"))]
        {
            self.fullscreen_button(ui);
            self.text_selection_toggle(ui);
        }
    }

    /// The vertical and horizontal scroll direction toggles.
    pub(super) fn scroll_direction_buttons(&mut self, ui: &mut egui::Ui, row_width: f32) {
        ui.separator();
        let _ = row_width;
        // Sized like a button so a wrapped label row keeps the
        // same height and gap as the button rows.
        let label = self.language.tr("スクロール方向:", "Scroll direction:");
        let width = label_width(ui, label);
        ui.add_sized(
            egui::vec2(width, ui.spacing().interact_size.y),
            egui::Label::new(label),
        );
        let vertical_icon = material_icon_text(ui, icons::SWAP_VERT);
        if ui
            .selectable_label(self.scroll_mode == ScrollMode::Vertical, vertical_icon)
            .on_hover_text(self.language.tr("縦スクロール", "Vertical scroll"))
            .clicked()
        {
            self.set_scroll_mode(ScrollMode::Vertical);
        }
        let horizontal_icon = material_icon_text(ui, icons::SWAP_HORIZ);
        if ui
            .selectable_label(self.scroll_mode == ScrollMode::Horizontal, horizontal_icon)
            .on_hover_text(self.language.tr("横スクロール", "Horizontal scroll"))
            .clicked()
        {
            self.set_scroll_mode(ScrollMode::Horizontal);
        }
    }

    /// Previous/next buttons, the page number field, and the position slider.
    pub(super) fn page_navigation(&mut self, ui: &mut egui::Ui, row_width: f32) {
        let page_count = self.page_sizes.len();
        // The step buttons, the page field and the "/ N" label are one
        // navigation unit; keep them on one row. (The slider has its own
        // break below - it cannot wrap by itself.)
        let field = page_field_width(ui, page_count);
        let core = group_width(
            &[
                icon_button_width(ui),
                icon_button_width(ui),
                field,
                label_width(ui, &format!("/ {}", page_count)),
            ],
            ui.spacing().item_spacing.x,
        );
        break_row_for_group(ui, core, row_width);
        // Pages run top to bottom when scrolling vertically, and right to left (or left to right when the
        // reverse setting is on) when horizontal, so the arrows point along the scroll direction.
        let (prev_icon, next_icon) = match self.scroll_mode {
            ScrollMode::Vertical => (icons::ARROW_UPWARD, icons::ARROW_DOWNWARD),
            ScrollMode::Horizontal if self.horizontal_rtl() => {
                (icons::ARROW_FORWARD, icons::ARROW_BACK)
            }
            ScrollMode::Horizontal => (icons::ARROW_BACK, icons::ARROW_FORWARD),
        };
        // Right-to-left horizontal scrolling reads "next" toward the left, so its button goes first there.
        let next_first = self.scroll_mode == ScrollMode::Horizontal && self.horizontal_rtl();
        let step_buttons = if next_first {
            [(PageStep::Next, next_icon), (PageStep::Prev, prev_icon)]
        } else {
            [(PageStep::Prev, prev_icon), (PageStep::Next, next_icon)]
        };
        for (step, icon) in step_buttons {
            self.page_step_button(ui, step, icon);
        }

        let response =
            ui.add(egui::TextEdit::singleline(&mut self.page_input).desired_width(field));
        self.page_input_focused = response.has_focus();
        // Singleline fields lose focus on Enter as well as on click-away, so both commit the input.
        if response.lost_focus() && page_count > 0 {
            match self.page_input.trim().parse::<usize>() {
                Ok(page) => {
                    self.record_jump_history();
                    // An entered page number is a teleport, not a flight: an animated move could be
                    // cut short by the very gesture that dismisses the keyboard after typing.
                    self.jump_to_page(page.saturating_sub(1).min(page_count - 1));
                }
                Err(_) => self.page_input = (self.current_page + 1).to_string(),
            }
        }
        ui.label(format!("/ {}", page_count));

        if page_count > 1 {
            // The slider opens a nested row of its own (egui's `Slider::ui`
            // wraps its contents in `ui.horizontal`), so the toolbar's
            // wrapping layout cannot move it to the next row when it no
            // longer fits - it would stay and overflow the toolbar's width.
            // Break the row first when the rest of the row is too narrow,
            // the same guard `zoom_controls` uses for its trio.
            if ui.available_rect_before_wrap().width() < ui.spacing().slider_width {
                ui.end_row();
            }
            // The slider value is mirrored when horizontal pages run right to left, so the first page is at the right end.
            // Only this mapping changes; the scroll position stays a page index.
            let last_page = (page_count - 1) as f32;
            let rtl = self.horizontal_rtl();
            let mut value = slider_value_for_position(self.scroll.position, last_page, rtl);
            let response = ui.add(egui::Slider::new(&mut value, 0.0..=last_page).show_value(false));
            self.scroll.slider_dragging = response.dragged() || response.drag_stopped();
            if response.changed() {
                let position = position_for_slider_value(value, last_page, rtl);
                // Anchor stepping to the page nearest where the slider
                // lands, so next/previous move one page from there even
                // when the centre-based label names a neighbour. The
                // slider's own jump position is untouched.
                self.step_anchor = Some(position.round().clamp(0.0, last_page) as usize);
                self.history.note_manual_scroll(position);
                self.scroll.animate_to(position);
            }
        }
    }

    /// Zoom in, zoom out, the zoom percent field, and the fit and true-size buttons.
    /// Before the +, - and percent trio, a row break is forced when the
    /// trio no longer fits on the current row of the wrapped toolbar, so
    /// the three stay together on the next row. (A nested horizontal row
    /// does not work for this: egui's wrapping layout cannot measure a
    /// closure, so the nested row just overflows the toolbar's width.)
    pub(super) fn zoom_controls(&mut self, ui: &mut egui::Ui, row_width: f32) {
        break_row_for_group(ui, zoom_trio_width(ui), row_width);
        if ui.button("+").clicked() {
            self.zoom_to_centred(self.clamp_zoom(self.zoom * ZOOM_BUTTON_FACTOR));
        }
        if ui.button("−").clicked() {
            self.zoom_to_centred(self.clamp_zoom(self.zoom / ZOOM_BUTTON_FACTOR));
        }
        let response = ui.add(
            egui::TextEdit::singleline(&mut self.zoom_input)
                .id_salt("zoom_input")
                .desired_width(text_field_width(ui, "888%")),
        );
        if response.lost_focus()
            && let Ok(percent) = self.zoom_input.trim().trim_end_matches('%').parse::<f32>()
        {
            self.zoom_to_centred(zoom_for_percent_of_true_size(
                percent,
                self.known_true_size_zoom().unwrap_or(0.0),
            ));
        }
        if !response.has_focus() {
            self.zoom_input = format!("{:.0}%", self.zoom_percent());
        }
        // The fit and rotate buttons are one view group; keep them together.
        let fit_group = group_width(&[icon_button_width(ui); 4], ui.spacing().item_spacing.x);
        break_row_for_group(ui, fit_group, row_width);
        if material_icon_button(ui, icons::FIT_SCREEN)
            .on_hover_text(self.language.tr("ウィンドウに合わせる", "Fit to window"))
            .clicked()
        {
            self.zoom_to_centred(self.fit_zoom());
        }
        // The fit-to-edge button matches the scroll direction: width in
        // vertical scrolling, height in horizontal.
        let horizontal = matches!(self.scroll_mode, ScrollMode::Horizontal);
        let fit_edge_text = if horizontal {
            self.language.tr("高さに合わせる", "Fit to height")
        } else {
            self.language.tr("幅に合わせる", "Fit to width")
        };
        let fit_edge_button = if horizontal {
            material_icon_button_turned(ui, icons::FIT_WIDTH)
        } else {
            material_icon_button(ui, icons::FIT_WIDTH)
        };
        if fit_edge_button.on_hover_text(fit_edge_text).clicked() {
            self.zoom_to_centred(if horizontal {
                self.fit_height_zoom()
            } else {
                1.0
            });
        }
        if material_icon_button(ui, icons::VIEW_REAL_SIZE)
            .on_hover_text(self.language.tr("実寸 (100%)", "Actual size (100%)"))
            .clicked()
        {
            self.zoom_to_centred(self.true_size_zoom());
        }
        if material_icon_button(ui, icons::ROTATE_CW)
            .on_hover_text(
                self.language
                    .tr("時計回りに90度回転", "Rotate 90° clockwise"),
            )
            .clicked()
        {
            self.rotate_view_clockwise();
        }
    }
}
