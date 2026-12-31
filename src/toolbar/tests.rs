use super::*;
use crate::config::settings::ToolbarIconSize;

/// One frame at input time `time`, as `ui` runs it: the auto-hide step (when `step`), then the overlay.
fn overlay_frame(app: &mut PdfReaderApp, ctx: &egui::Context, time: f64, step: bool) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        time: Some(time),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        let ctx = ui.ctx().clone();
        if step {
            app.update_toolbar_autohide(&ctx);
        }
        app.toolbar_overlay(&ctx);
    });
    output.textures_delta.clear();
}

/// Frames until the slide has finished, starting at `time`. Returns the time after the last frame.
fn settle(app: &mut PdfReaderApp, ctx: &egui::Context, mut time: f64, step: bool) -> f64 {
    for _ in 0..30 {
        time += 1.0 / 60.0;
        overlay_frame(app, ctx, time, step);
    }
    time
}

#[test]
fn history_buttons_move_back_and_forward_through_jumps() {
    let mut app = PdfReaderApp {
        page_sizes: vec![(612.0, 792.0); 20],
        ..Default::default()
    };
    app.go_to_page(6);
    assert!(!app.history.can_go_back(), "a jump alone does not record");

    app.record_jump_history();
    app.go_to_page(10);
    assert_eq!(app.scroll.position, 10.0);

    app.navigate_history(true);
    assert_eq!(app.scroll.position, 6.0);
    assert!(app.history.can_go_forward());
    app.navigate_history(false);
    assert_eq!(app.scroll.position, 10.0);
}

#[test]
fn visible_overlay_is_drawn_at_the_top_and_hidden_one_is_not() {
    let mut app = PdfReaderApp {
        toolbar_autohide: true,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let time = settle(&mut app, &ctx, 0.0, false);
    let rect = app.toolbar_rect.expect("visible toolbar is drawn");
    assert!(rect.min.y.abs() < 1e-3, "top {}", rect.min.y);
    assert!(rect.height() > 0.0);
    assert_eq!(app.toolbar_height, rect.height());

    app.autohide.visible = false;
    settle(&mut app, &ctx, time, false);
    assert!(
        app.toolbar_rect.is_none(),
        "hidden toolbar must not be drawn"
    );
}

#[test]
fn scrolling_forward_hides_the_overlay_and_scrolling_back_shows_it() {
    let mut app = PdfReaderApp {
        toolbar_autohide: true,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let mut time = settle(&mut app, &ctx, 0.0, true);
    app.scroll.position = 2.0;
    time = settle(&mut app, &ctx, time, true);
    assert!(!app.autohide.visible);
    assert!(app.toolbar_rect.is_none());

    app.scroll.position = 1.0;
    settle(&mut app, &ctx, time, true);
    assert!(app.autohide.visible);
    assert!(app.toolbar_rect.is_some());
}

/// Phone-portrait screen in points, narrow enough that the toolbar cannot fit on one row.
const PHONE_SIZE: egui::Vec2 = egui::vec2(360.0, 640.0);

/// A context with the app's fonts, so text and icon widths match the real app.
fn phone_context() -> egui::Context {
    let ctx = egui::Context::default();
    crate::platform::fonts::configure_japanese_fonts(&ctx);
    ctx
}

fn phone_raw(time: f64) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), PHONE_SIZE)),
        time: Some(time),
        ..Default::default()
    }
}

#[test]
fn overlay_toolbar_stays_within_a_phone_width() {
    let mut app = PdfReaderApp {
        toolbar_autohide: true,
        page_sizes: vec![(612.0, 792.0); 20],
        search_open: true,
        ..Default::default()
    };
    let ctx = phone_context();
    let mut time = 0.0;
    for _ in 0..30 {
        time += 1.0 / 60.0;
        let mut output = ctx.run_ui(phone_raw(time), |ui| {
            let ctx = ui.ctx().clone();
            app.update_toolbar_autohide(&ctx);
            app.toolbar_overlay(&ctx);
        });
        output.textures_delta.clear();
    }
    let rect = app.toolbar_rect.expect("visible toolbar is drawn");
    assert!(
        rect.max.x <= PHONE_SIZE.x - 8.0 + 0.5,
        "overlay right edge {} (page area ends at {})",
        rect.max.x,
        PHONE_SIZE.x - 8.0
    );
}

#[test]
fn in_flow_toolbar_stays_within_a_phone_width() {
    let mut app = PdfReaderApp {
        page_sizes: vec![(612.0, 792.0); 20],
        search_open: true,
        ..Default::default()
    };
    let ctx = phone_context();
    let mut measured = None;
    for time in [1.0 / 60.0, 2.0 / 60.0] {
        let mut output = ctx.run_ui(phone_raw(time), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                measured = Some(ui.scope(|ui| app.toolbar(ui)).response.rect);
            });
        });
        output.textures_delta.clear();
    }
    let rect = measured.expect("toolbar is laid out");
    assert!(
        rect.max.x <= PHONE_SIZE.x + 0.5,
        "in-flow right edge {}",
        rect.max.x
    );
}

#[test]
fn toolbar_grows_with_each_icon_size_step() {
    let ctx = egui::Context::default();
    let mut heights = Vec::new();
    for size in ToolbarIconSize::ALL {
        let mut app = PdfReaderApp {
            toolbar_autohide: true,
            toolbar_icon_size: size,
            page_sizes: vec![(612.0, 792.0); 20],
            ..Default::default()
        };
        settle(&mut app, &ctx, 0.0, false);
        let rect = app.toolbar_rect.expect("visible toolbar is drawn");
        assert_eq!(app.toolbar_height, rect.height(), "{size:?}");
        heights.push(rect.height());
    }
    assert!(
        heights.windows(2).all(|pair| pair[0] < pair[1]),
        "heights {heights:?}"
    );
}

#[test]
fn overlay_toolbar_stays_within_a_phone_width_at_every_icon_size() {
    let ctx = phone_context();
    for size in ToolbarIconSize::ALL {
        let mut app = PdfReaderApp {
            toolbar_autohide: true,
            toolbar_icon_size: size,
            page_sizes: vec![(612.0, 792.0); 20],
            search_open: true,
            ..Default::default()
        };
        let mut time = 0.0;
        for _ in 0..30 {
            time += 1.0 / 60.0;
            let mut output = ctx.run_ui(phone_raw(time), |ui| {
                let ctx = ui.ctx().clone();
                app.update_toolbar_autohide(&ctx);
                app.toolbar_overlay(&ctx);
            });
            output.textures_delta.clear();
        }
        let rect = app.toolbar_rect.expect("visible toolbar is drawn");
        assert!(
            rect.max.x <= PHONE_SIZE.x + 0.5,
            "{size:?} right edge {}",
            rect.max.x
        );
        assert_eq!(app.toolbar_height, rect.height(), "{size:?}");
    }
}

#[test]
fn scaled_toolbar_style_multiplies_the_toolbar_metrics() {
    let style = egui::Style::default();
    let scaled = scaled_toolbar_style(&style, 2.0);
    assert_eq!(
        scaled.spacing.interact_size.y,
        style.spacing.interact_size.y * 2.0
    );
    // Only the height is a size here; the width stays a minimum touch target.
    assert_eq!(
        scaled.spacing.interact_size.x,
        style.spacing.interact_size.x
    );
    assert_eq!(
        scaled.spacing.button_padding,
        style.spacing.button_padding * 2.0
    );
    assert_eq!(
        scaled.spacing.item_spacing,
        style.spacing.item_spacing * 2.0
    );
    assert_eq!(
        scaled.spacing.slider_rail_height,
        style.spacing.slider_rail_height * 2.0
    );
    for text_style in [egui::TextStyle::Body, egui::TextStyle::Button] {
        assert_eq!(
            scaled.text_styles[&text_style].size,
            style.text_styles[&text_style].size * 2.0,
            "{text_style:?}"
        );
    }
    // The slider's length is a width budget, not a thickness: unchanged.
    assert_eq!(scaled.spacing.slider_width, style.spacing.slider_width);
}

#[test]
fn text_field_width_fits_its_value_at_every_toolbar_scale() {
    // Regression: the page and zoom fields had fixed widths (72/48 pt)
    // while the toolbar style scales the font with the icon size, so at
    // Large and Extra large the values overflowed and were clipped away.
    let mut widths = Vec::new();
    for scale in [1.0, 1.3, 1.6, 2.0] {
        // A fresh context per scale: one context's font atlas cannot
        // take a second set of scaled font sizes.
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            ui.set_style(std::sync::Arc::new(scaled_toolbar_style(
                &egui::Style::default(),
                scale,
            )));
            let page = page_field_width(ui, 1234);
            let zoom = text_field_width(ui, "888%");
            assert!(page >= label_width(ui, "8888"), "page field, scale {scale}");
            assert!(zoom >= label_width(ui, "888%"), "zoom field, scale {scale}");
            widths.push((page, zoom));
        });
        output.textures_delta.clear();
    }
    assert!(
        widths[3].0 > widths[0].0 && widths[3].1 > widths[0].1,
        "fields must grow with the scale: {widths:?}"
    );
}

#[test]
fn scaled_toolbar_style_at_one_keeps_the_metrics() {
    let style = egui::Style::default();
    let scaled = scaled_toolbar_style(&style, 1.0);
    assert_eq!(scaled.spacing.interact_size, style.spacing.interact_size);
    assert_eq!(scaled.spacing.button_padding, style.spacing.button_padding);
    assert_eq!(scaled.spacing.item_spacing, style.spacing.item_spacing);
    assert_eq!(
        scaled.spacing.slider_rail_height,
        style.spacing.slider_rail_height
    );
    for text_style in [egui::TextStyle::Body, egui::TextStyle::Button] {
        assert_eq!(
            scaled.text_styles[&text_style].size, style.text_styles[&text_style].size,
            "{text_style:?}"
        );
    }
}

#[test]
fn group_width_sums_parts_spacing_and_slack() {
    assert_eq!(group_width(&[], 8.0), 0.0);
    assert_eq!(group_width(&[10.0], 8.0), 14.0);
    assert_eq!(group_width(&[10.0, 20.0, 30.0], 8.0), 80.0);
}

#[test]
fn row_breaks_only_when_the_group_fits_a_row_but_not_the_rest_of_this_one() {
    // Fits in what remains: no break.
    assert!(!should_break_row(200.0, 150.0, 360.0));
    // Exactly the remaining width still fits.
    assert!(!should_break_row(150.0, 150.0, 360.0));
    // Does not fit here but fits a fresh row: break.
    assert!(should_break_row(100.0, 150.0, 360.0));
    // On a fresh row the remaining width is the row width: no break.
    assert!(!should_break_row(360.0, 150.0, 360.0));
    // Wider than a whole row: left to wrap naturally, no forced break.
    assert!(!should_break_row(100.0, 400.0, 360.0));
}

#[test]
fn toolbar_rows_keep_a_gap_at_every_icon_size() {
    // Regression: at Medium and above, the scroll-direction label wrapped on its own and
    // its row started flush against the row above (gap 0), so the icons crowded together.
    let ctx = phone_context();
    for size in ToolbarIconSize::ALL {
        let mut app = PdfReaderApp {
            toolbar_autohide: true,
            toolbar_icon_size: size,
            page_sizes: vec![(612.0, 792.0); 20],
            search_open: true,
            ..Default::default()
        };
        let mut time = 0.0;
        let mut shapes = Vec::new();
        for _ in 0..30 {
            time += 1.0 / 60.0;
            let mut output = ctx.run_ui(phone_raw(time), |ui| {
                let ctx = ui.ctx().clone();
                app.update_toolbar_autohide(&ctx);
                app.toolbar_overlay(&ctx);
            });
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        let toolbar = app.toolbar_rect.expect("visible toolbar is drawn");
        let mut rects: Vec<egui::Rect> = shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Rect(rect) => Some(rect.rect),
                _ => None,
            })
            .filter(|rect| {
                rect.height() >= 20.0
                    && rect.width() >= 20.0
                    && rect.width() <= 220.0
                    && toolbar.contains_rect(*rect)
            })
            .collect();
        rects.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
        let mut bands: Vec<(f32, f32)> = Vec::new();
        for rect in &rects {
            match bands.last_mut() {
                Some(last) if rect.min.y - last.0 < 3.0 => {
                    last.1 = last.1.max(rect.max.y);
                }
                _ => bands.push((rect.min.y, rect.max.y)),
            }
        }
        assert!(
            bands.len() >= 3,
            "{size:?}: expected a wrapped toolbar, got {bands:?}"
        );
        for pair in bands.windows(2) {
            let gap = pair[1].0 - pair[0].1;
            assert!(
                gap >= 0.5,
                "{size:?}: rows touch or overlap (gap {gap:.1}) in {bands:?}"
            );
        }
    }
}
