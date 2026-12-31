#[test]
fn true_size_at_96_ppi_matches_one_inch_per_72_points() {
    // A 72 pt wide page is 1 inch, i.e. 96 points, so it fills a 96 point view exactly.
    assert_eq!(zoom_for_true_size(72.0, 96.0, 96.0), 1.0);
    // A letter page (612 pt) in a 960 point view: 96/72 * 612 / 960.
    assert!((zoom_for_true_size(612.0, 960.0, 96.0) - 0.85).abs() < 1e-5);
}

#[test]
fn true_size_at_144_ppi_scales_with_density() {
    assert_eq!(zoom_for_true_size(72.0, 144.0, 144.0), 1.0);
    assert_eq!(zoom_for_true_size(72.0, 96.0, 144.0), 1.5);
}

#[test]
fn true_size_is_clamped_to_outer_bounds() {
    assert_eq!(zoom_for_true_size(10_000.0, 100.0, 96.0), ZOOM_MAX);

    // The zoom box expresses magnification relative to true size.
    assert_eq!(percent_of_true_size(0.85, 0.85), 100.0);
    assert!((percent_of_true_size(1.0, 0.85) - 117.647).abs() < 0.01);
    assert_eq!(percent_of_true_size(1.0, 0.0), 100.0);
    assert_eq!(zoom_for_percent_of_true_size(100.0, 0.85), 0.85);
    assert_eq!(zoom_for_percent_of_true_size(200.0, 0.85), 1.7);
    assert!((zoom_for_percent_of_true_size(10_000.0, 0.85) - 4.25).abs() < 1e-5);
    assert!((zoom_for_percent_of_true_size(1.0, 0.85) - 0.17).abs() < 1e-5);
    assert_eq!(zoom_for_true_size(1.0, 10_000.0, 96.0), ZOOM_MIN);
    // Without a known true size the percent is a plain factor, still within the outer bounds.
    assert_eq!(zoom_for_percent_of_true_size(150.0, 0.0), 1.5);
}

#[test]
fn percent_range_bounds_zoom_for_the_page_true_size() {
    // True size 0.85: 20% = 0.17, 500% = 4.25.
    assert!((clamp_zoom_to_percent_range(0.01, 0.85) - 0.17).abs() < 1e-5);
    assert!((clamp_zoom_to_percent_range(10.0, 0.85) - 4.25).abs() < 1e-5);
    assert_eq!(clamp_zoom_to_percent_range(1.0, 0.85), 1.0);
    // A large page (true size 4.0) moves the same percent window, not the fixed 0.25..5 window.
    assert!((clamp_zoom_to_percent_range(0.1, 4.0) - 0.8).abs() < 1e-5);
    assert!((clamp_zoom_to_percent_range(20.0, 4.0) - 20.0).abs() < 1e-5);
    // Unknown true size: only the outer safety bounds apply.
    assert_eq!(clamp_zoom_to_percent_range(100.0, 0.0), ZOOM_MAX);
    assert_eq!(clamp_zoom_to_percent_range(0.001, f32::NAN), ZOOM_MIN);
}

#[test]
fn percent_range_clamp_is_idempotent() {
    for t in [0.05_f32, 0.85, 1.0, 3.0] {
        for z in [0.001_f32, 0.2, 1.0, 9.0] {
            let once = clamp_zoom_to_percent_range(z, t);
            assert_eq!(clamp_zoom_to_percent_range(once, t), once, "z {z} t {t}");
        }
    }
}
use super::*;
use crate::scrolling::state::is_gliding;
use crate::text::selection::{TextPoint, TextSelection};

fn wheel_delta_after_routing(
    delta: egui::Vec2,
    shift: bool,
    horizontal_fit: bool,
    rtl: bool,
) -> egui::Vec2 {
    let ctx = egui::Context::default();
    let modifiers = egui::Modifiers {
        shift,
        ..Default::default()
    };
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        events: vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        }],
        ..Default::default()
    };
    let mut routed = egui::Vec2::ZERO;
    let mut output = ctx.run_ui(raw, |ui| {
        ui.ctx().input_mut(|input| input.modifiers.shift = shift);
        route_wheel(ui.ctx(), horizontal_fit, rtl);
        routed = ui.ctx().input(|input| input.smooth_scroll_delta);
    });
    output.textures_delta.clear();
    routed
}

#[test]
fn wheel_down_keeps_vertical_scroll_in_horizontal_mode() {
    let routed = wheel_delta_after_routing(egui::vec2(0.0, -10.0), false, false, true);
    assert!(routed.y < 0.0);
    assert_eq!(routed.x, 0.0);
}

#[test]
fn wheel_down_scrolls_down_in_vertical_mode() {
    let routed = wheel_delta_after_routing(egui::vec2(0.0, -10.0), false, false, false);
    assert!(routed.y < 0.0);
    assert_eq!(routed.x, 0.0);
}

#[test]
fn wheel_down_moves_toward_next_page_when_fitting() {
    let routed = wheel_delta_after_routing(egui::vec2(0.0, -10.0), false, true, true);
    assert!(routed.x > 0.0);
    assert_eq!(routed.y, 0.0);
}

#[test]
fn wheel_down_moves_toward_next_page_when_fitting_ltr() {
    // Left to right, the next page is at a larger offset, so the same wheel input scrolls the other way.
    let routed = wheel_delta_after_routing(egui::vec2(0.0, -10.0), false, true, false);
    assert!(routed.x < 0.0);
    assert_eq!(routed.y, 0.0);
}

/// Runs one frame of the page view. `top_gap` stands in for the toolbar above the page area.
fn run_pages_frame(
    app: &mut PdfReaderApp,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    top_gap: f32,
) {
    run_pages_frame_at(app, ctx, events, top_gap, None);
}

/// One frame at input time `time` (seconds). Touch long-press timing needs explicit times.
fn run_pages_frame_at(
    app: &mut PdfReaderApp,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    top_gap: f32,
    time: Option<f64>,
) {
    run_pages_frame_sized(app, ctx, events, top_gap, time, 563.0);
}

/// `run_pages_frame_at` with the page width the view draws at. A zoom changes it.
fn run_pages_frame_sized(
    app: &mut PdfReaderApp,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    top_gap: f32,
    time: Option<f64>,
    page_width: f32,
) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        events,
        time,
        ..Default::default()
    };
    let view_width = 700.0;
    let mut output = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(top_gap);
            app.last_view_size = (view_width, 600.0 - top_gap);
            let ctx = ui.ctx().clone();
            match app.scroll_mode {
                ScrollMode::Vertical => app.show_vertical_pages(&ctx, ui, view_width, page_width),
                ScrollMode::Horizontal => {
                    app.show_horizontal_pages(&ctx, ui, view_width, page_width)
                }
            }
            app.update_long_press(&ctx);
            app.update_selection_drag(&ctx);
        });
    });
    output.textures_delta.clear();
}

/// One frame with a pinch factor at `centre`, in the same order as the app's update (see `app.rs`).
fn pinch_frame(app: &mut PdfReaderApp, ctx: &egui::Context, factor: f32, centre: egui::Pos2) {
    let view_width = 700.0;
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        events: vec![egui::Event::PointerMoved(centre), egui::Event::Zoom(factor)],
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            app.last_view_size = (view_width, 600.0);
            let ctx = ui.ctx().clone();
            let pinch = app.pinch_zoom_step(&ctx);
            let page_width = (view_width * app.zoom).max(1.0);
            let width_change = (page_width - app.last_page_width).abs();
            if width_change > 2.0 || (pinch.is_some() && width_change > 0.0) {
                app.last_page_width = page_width;
                app.rebuild_layout(page_width);
                if pinch.is_none() {
                    app.scroll.reapply();
                }
            }
            app.last_view_size = (view_width, 600.0);
            if let Some(pinch) = pinch {
                app.apply_pinch(pinch, view_width, page_width);
            }
            match app.scroll_mode {
                ScrollMode::Vertical => app.show_vertical_pages(&ctx, ui, view_width, page_width),
                ScrollMode::Horizontal => {
                    app.show_horizontal_pages(&ctx, ui, view_width, page_width)
                }
            }
        });
    });
    output.textures_delta.clear();
}

/// Horizontal view parked on the first page (see `reverse_horizontal`), zoomed to 0.8 so the page is narrower than the view.
fn first_page_pinch_app(reverse: bool) -> (PdfReaderApp, egui::Context) {
    let mut app = pages_app(ScrollMode::Horizontal);
    app.reverse_horizontal = reverse;
    app.rebuild_horizontal_order();
    app.zoom = 0.8;
    app.rebuild_layout(560.0);
    app.last_page_width = 560.0;
    let ctx = egui::Context::default();
    run_pages_frame(&mut app, &ctx, vec![], 0.0);
    app.scroll.position = 0.0;
    app.scroll.pending_jump = true;
    for _ in 0..3 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    (app, ctx)
}

/// Runs the pinch factors around `centre` and returns the (position, offset) after each frame.
fn run_pinch_factors(
    app: &mut PdfReaderApp,
    ctx: &egui::Context,
    factors: &[f32],
    centre: egui::Pos2,
) -> Vec<(f32, f32)> {
    factors
        .iter()
        .map(|&factor| {
            pinch_frame(app, ctx, factor, centre);
            (app.scroll.position, app.scroll.offset)
        })
        .collect()
}

/// Pinch in and back out, then out and back in, from the first page. Each pinch frame is measured from the
/// content under the centre, which must stay put: the position stays on the first frame's anchor, and the offset
/// returns to its start value after the round trip.
fn assert_first_page_pinch_anchored(reverse: bool, centre_x: f32) {
    let cycles = [(1.05_f32, 15_usize), (0.95, 15)];
    for (factor, steps) in cycles {
        let (mut app, ctx) = first_page_pinch_app(reverse);
        let start_offset = app.scroll.offset;
        let centre = egui::pos2(centre_x, 300.0);
        let forward = vec![factor; steps];
        let back = vec![1.0 / factor; steps];
        let mut trace = run_pinch_factors(&mut app, &ctx, &forward, centre);
        trace.extend(run_pinch_factors(&mut app, &ctx, &back, centre));
        let anchored = trace[0].0;
        for (frame, &(position, _)) in trace.iter().enumerate() {
            assert!(
                (position - anchored).abs() < 1e-3,
                "reverse {reverse} centre {centre_x} factor {factor} frame {frame}: position {position} drifted from {anchored}"
            );
        }
        let (_, end_offset) = *trace.last().unwrap();
        assert!(
            (end_offset - start_offset).abs() < 0.5,
            "reverse {reverse} centre {centre_x} factor {factor}: offset {end_offset} did not return to {start_offset}"
        );
    }
}

#[test]
fn pinch_on_first_page_keeps_position_rtl() {
    for centre_x in [100.0, 350.0, 600.0] {
        assert_first_page_pinch_anchored(false, centre_x);
    }
}

#[test]
fn pinch_on_first_page_keeps_position_when_reversed() {
    for centre_x in [100.0, 350.0, 600.0] {
        assert_first_page_pinch_anchored(true, centre_x);
    }
}

#[test]
fn pinch_on_last_page_keeps_the_anchored_content() {
    // The position inside the last page used to snap to its index,
    // so zooming there anchored on the page head and pushed the
    // view back to it.
    let mut app = pages_app(ScrollMode::Vertical);
    app.zoom = 0.8;
    app.rebuild_layout(563.0);
    app.last_page_width = 563.0;
    let ctx = egui::Context::default();
    run_pages_frame(&mut app, &ctx, vec![], 0.0);
    app.scroll.position = 19.5;
    app.scroll.pending_jump = true;
    for _ in 0..3 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    let centre = egui::pos2(350.0, 300.0);
    let mut trace = run_pinch_factors(&mut app, &ctx, &[1.05; 15], centre);
    trace.extend(run_pinch_factors(&mut app, &ctx, &[1.0 / 1.05; 15], centre));
    let anchored = trace[0].0;
    assert!(
        anchored > 19.0,
        "anchor {anchored} snapped to the page head"
    );
    for (frame, &(position, _)) in trace.iter().enumerate() {
        assert!(
            (position - anchored).abs() < 1e-3,
            "frame {frame}: position {position} drifted from {anchored}"
        );
    }
}

#[test]
fn pinch_out_to_the_left_edge_does_not_drift_forward() {
    // Zooming out from the first page in reverse (left-to-right) pushes the anchored offset below 0. The clamp
    // used to discard that excess, and the next frame re-derived the position forward.
    let (mut app, ctx) = first_page_pinch_app(true);
    let centre = egui::pos2(350.0, 300.0);
    let trace = run_pinch_factors(&mut app, &ctx, &[0.95; 15], centre);
    let anchored = trace[0].0;
    assert!(
        trace.iter().any(|&(_, offset)| offset == 0.0),
        "the view never reached the edge"
    );
    for (frame, &(position, _)) in trace.iter().enumerate() {
        assert!(
            (position - anchored).abs() < 1e-3,
            "frame {frame}: position {position} drifted from {anchored}"
        );
    }
}

#[test]
fn pinch_on_first_page_keeps_cross_offset_after_round_trip() {
    let (mut app, ctx) = first_page_pinch_app(false);
    let start_cross = app.scroll.cross_offset;
    let centre = egui::pos2(350.0, 300.0);
    run_pinch_factors(&mut app, &ctx, &[0.95; 20], centre);
    run_pinch_factors(&mut app, &ctx, &[1.0 / 0.95; 20], centre);
    assert!(
        (app.scroll.cross_offset - start_cross).abs() < 0.5,
        "cross {}",
        app.scroll.cross_offset
    );
}

/// One frame in the app's update order for a queued double tap: the zoom step and layout
/// rebuild first (as in `fit_layout_to_view`), then the pages draw at the new page width.
fn double_tap_frame(app: &mut PdfReaderApp, ctx: &egui::Context) {
    let view_width = 700.0;
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            app.last_view_size = (view_width, 600.0);
            let ctx = ui.ctx().clone();
            let frame = app.double_tap_zoom_step();
            let page_width = (view_width * app.zoom).max(1.0);
            let width_change = (page_width - app.last_page_width).abs();
            if width_change > 2.0 || (frame.is_some() && width_change > 0.0) {
                app.last_page_width = page_width;
                app.rebuild_layout(page_width);
            }
            app.last_view_size = (view_width, 600.0);
            if let Some(frame) = frame {
                app.apply_pinch(frame, view_width, page_width);
            }
            app.show_vertical_pages(&ctx, ui, view_width, page_width);
        });
    });
    output.textures_delta.clear();
}

#[test]
fn double_tap_zoom_on_last_page_keeps_the_tapped_point() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    app.scroll.position = 19.0;
    app.scroll.pending_jump = true;
    for _ in 0..3 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    let tap = egui::pos2(350.0, 450.0);
    let area_top = app.scroll.area_rect.expect("area drawn").min.y;
    let anchored = app.position_of_offset(app.scroll.offset + (tap.y - area_top));
    eprintln!(
        "parked offset {} position {} anchored {}",
        app.scroll.offset, app.scroll.position, anchored
    );
    app.pending_double_tap = Some(tap);
    double_tap_frame(&mut app, &ctx);
    let page_width = (700.0 * app.zoom).max(1.0);
    for _ in 0..4 {
        run_pages_frame_sized(&mut app, &ctx, vec![], 0.0, None, page_width);
    }
    let landed = app.position_of_offset(app.scroll.offset + (tap.y - area_top));
    eprintln!(
        "landed offset {} position {} landed {}",
        app.scroll.offset, app.scroll.position, landed
    );
    assert!(
        (landed - anchored).abs() < 0.05,
        "anchored {anchored} landed {landed}"
    );
}

#[test]
fn double_tap_zoom_at_document_bottom_keeps_the_tapped_point() {
    for mode in [ScrollMode::Vertical, ScrollMode::Horizontal] {
        let mut app = pages_app(mode);
        let ctx = egui::Context::default();
        for _ in 0..3 {
            run_pages_frame(&mut app, &ctx, vec![], 0.0);
        }
        // Park at the very end of the document.
        app.scroll.position = 19.9;
        app.scroll.pending_jump = true;
        for _ in 0..3 {
            run_pages_frame(&mut app, &ctx, vec![], 0.0);
        }
        let tap = egui::pos2(350.0, 450.0);
        let area = app.scroll.area_rect.expect("area drawn");
        let along = match mode {
            ScrollMode::Vertical => tap.y - area.min.y,
            ScrollMode::Horizontal => tap.x - area.min.x,
        };
        let anchored = app.position_of_offset(app.scroll.offset + along);
        app.pending_double_tap = Some(tap);
        double_tap_frame(&mut app, &ctx);
        let page_width = (700.0 * app.zoom).max(1.0);
        for _ in 0..4 {
            run_pages_frame_sized(&mut app, &ctx, vec![], 0.0, None, page_width);
        }
        let landed = app.position_of_offset(app.scroll.offset + along);
        eprintln!(
            "mode anchored {anchored} landed {landed} offset {} zoom {}",
            app.scroll.offset, app.zoom
        );
        assert!(
            (landed - anchored).abs() < 0.05,
            "mode anchored {anchored} landed {landed}"
        );
    }
}

#[test]
fn double_tap_zoom_in_deep_in_the_document_keeps_the_tapped_point() {
    // Regression: a one-shot zoom to 150% deep in a document intends an offset past the
    // bounds egui measured for the old layout, so the applied offset was clamped short
    // and the view landed pages too far back — more, the deeper the tap.
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    app.scroll.position = 15.0;
    app.scroll.pending_jump = true;
    for _ in 0..3 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    assert!(
        (app.scroll.position - 15.0).abs() < 0.01,
        "parked at {}",
        app.scroll.position
    );
    // The content under the tap point, measured on the layout still on screen.
    let tap = egui::pos2(350.0, 300.0);
    let area_top = app.scroll.area_rect.expect("area drawn").min.y;
    let anchored = app.position_of_offset(app.scroll.offset + (tap.y - area_top));
    app.pending_double_tap = Some(tap);
    double_tap_frame(&mut app, &ctx);
    let page_width = (700.0 * app.zoom).max(1.0);
    for _ in 0..4 {
        run_pages_frame_sized(&mut app, &ctx, vec![], 0.0, None, page_width);
    }
    // `scroll.position` is measured at the top of the view; the tapped point sits
    // `main_px` below it, so the anchor check goes through the offset.
    let landed = app.position_of_offset(app.scroll.offset + (tap.y - area_top));
    assert!(
        (landed - anchored).abs() < 0.02,
        "the tapped point should stay under the tap: landed {landed}, anchored {anchored}"
    );
}

fn pages_app(mode: ScrollMode) -> PdfReaderApp {
    let mut app = PdfReaderApp {
        page_sizes: vec![(595.0, 842.0); 20],
        any_document_loaded: true,
        scroll_mode: mode,
        // Default reads the user's settings file, so the direction is pinned here.
        reverse_horizontal: false,
        // Pin the density too: zoom clamps are true-size relative.
        display_dpi: Some(96.0),
        // Glide tests measure free flicks, not page-unit turns.
        page_snap_scroll: false,
        ..Default::default()
    };
    app.rebuild_layout(563.0);
    app
}

fn press(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Settles the layout, then drags from `from` to `to` in steps and releases.
fn drag_pages(
    app: &mut PdfReaderApp,
    ctx: &egui::Context,
    top_gap: f32,
    from: egui::Pos2,
    to: egui::Pos2,
) {
    for _ in 0..3 {
        run_pages_frame(app, ctx, vec![], top_gap);
    }
    run_pages_frame(app, ctx, vec![egui::Event::PointerMoved(from)], top_gap);
    run_pages_frame(app, ctx, vec![press(from, true)], top_gap);
    for step in 1..=10 {
        let pos = from + (to - from) * (step as f32 / 10.0);
        run_pages_frame(app, ctx, vec![egui::Event::PointerMoved(pos)], top_gap);
    }
    run_pages_frame(app, ctx, vec![press(to, false)], top_gap);
}

fn touch(pos: egui::Pos2, phase: egui::TouchPhase) -> egui::Event {
    egui::Event::Touch {
        device_id: egui::TouchDeviceId(0),
        id: egui::TouchId(1),
        phase,
        pos,
        force: None,
    }
}

#[test]
fn dragging_up_scrolls_down_and_updates_position() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    // The gutter left of the pages is background; a drag there scrolls.
    drag_pages(
        &mut app,
        &ctx,
        0.0,
        egui::pos2(30.0, 400.0),
        egui::pos2(30.0, 200.0),
    );
    for _ in 0..60 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    assert!(app.scroll.offset > 150.0, "offset {}", app.scroll.offset);
    let expected = app.position_of_offset(app.scroll.offset);
    assert!((app.scroll.position - expected).abs() < 1e-3);
}

#[test]
fn dragging_left_scrolls_right_in_horizontal_mode() {
    let mut app = pages_app(ScrollMode::Horizontal);
    let ctx = egui::Context::default();
    // The label row above the pages is background. The drag moves up too, for the cross-axis offset.
    drag_pages(
        &mut app,
        &ctx,
        0.0,
        egui::pos2(500.0, 20.0),
        egui::pos2(300.0, 2.0),
    );
    for _ in 0..60 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    assert!(app.scroll.offset > 150.0, "offset {}", app.scroll.offset);
    assert!(
        app.scroll.cross_offset > 0.0,
        "cross {}",
        app.scroll.cross_offset
    );
}

#[test]
fn drag_from_outside_page_area_keeps_animation() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let top_gap = 100.0;
    for _ in 0..3 {
        run_pages_frame(&mut app, &ctx, vec![], top_gap);
    }
    app.scroll.animate_to(5.0);
    // The press is in the toolbar strip above the page area.
    drag_pages(
        &mut app,
        &ctx,
        top_gap,
        egui::pos2(300.0, 50.0),
        egui::pos2(300.0, 20.0),
    );
    assert!(app.scroll.animating);
    assert_eq!(app.scroll.position, 5.0);
}

#[test]
fn drag_on_background_cancels_animation() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    app.scroll.animate_to(5.0);
    drag_pages(
        &mut app,
        &ctx,
        0.0,
        egui::pos2(30.0, 400.0),
        egui::pos2(30.0, 350.0),
    );
    assert!(!app.scroll.animating);
}

#[test]
fn drag_on_page_scrolls_when_selection_mode_is_off() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    drag_pages(
        &mut app,
        &ctx,
        0.0,
        egui::pos2(300.0, 400.0),
        egui::pos2(300.0, 200.0),
    );
    for _ in 0..60 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    assert!(app.scroll.offset > 150.0, "offset {}", app.scroll.offset);
    assert!(app.selection.is_none());
    let expected = app.position_of_offset(app.scroll.offset);
    assert!((app.scroll.position - expected).abs() < 1e-3);
}

#[test]
fn drag_on_page_selects_and_keeps_animation() {
    let mut app = pages_app(ScrollMode::Vertical);
    app.set_text_selection_mode(true);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    let from = egui::pos2(300.0, 400.0);
    run_pages_frame(&mut app, &ctx, vec![egui::Event::PointerMoved(from)], 0.0);
    run_pages_frame(&mut app, &ctx, vec![press(from, true)], 0.0);
    for step in 1..=10 {
        // An animation started mid-drag keeps running: a page drag does not cancel it.
        if step == 1 {
            app.scroll.animate_to(5.0);
        }
        let pos = from + egui::vec2(0.0, -5.0 * step as f32);
        run_pages_frame(&mut app, &ctx, vec![egui::Event::PointerMoved(pos)], 0.0);
    }
    run_pages_frame(
        &mut app,
        &ctx,
        vec![press(from + egui::vec2(0.0, -50.0), false)],
        0.0,
    );
    assert!(app.scroll.animating);
    assert_eq!(app.scroll.position, 5.0);
    let selection = app.selection.as_ref().expect("selection");
    assert!(selection.anchor.page <= 1);
    assert!(!selection.dragging);
}

#[test]
fn toggling_selection_mode_off_keeps_the_selection_and_drags_scroll_again() {
    let mut app = pages_app(ScrollMode::Vertical);
    app.set_text_selection_mode(true);
    let ctx = egui::Context::default();
    drag_pages(
        &mut app,
        &ctx,
        0.0,
        egui::pos2(300.0, 400.0),
        egui::pos2(300.0, 350.0),
    );
    let (anchor, focus) = {
        let selection = app.selection.as_ref().expect("selection");
        (selection.anchor, selection.focus)
    };
    app.set_text_selection_mode(false);
    assert!(app.selection.is_some());
    // A drag now scrolls and leaves the selection as it was.
    drag_pages(
        &mut app,
        &ctx,
        0.0,
        egui::pos2(300.0, 400.0),
        egui::pos2(300.0, 200.0),
    );
    for _ in 0..60 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    assert!(app.scroll.offset > 150.0, "offset {}", app.scroll.offset);
    let selection = app.selection.as_ref().expect("selection");
    assert_eq!(selection.anchor, anchor);
    assert_eq!(selection.focus, focus);
    assert!(!selection.dragging);
}

/// A touch long-press on a page selects text, and the finger's movement after it does not scroll.
#[test]
fn touch_long_press_selects_and_does_not_scroll() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    for _ in 0..3 {
        t += 0.1;
        run_pages_frame_at(&mut app, &ctx, vec![], 0.0, Some(t));
    }
    let before = app.scroll.offset;
    let from = egui::pos2(300.0, 400.0);
    t += 0.1;
    run_pages_frame_at(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(from)],
        0.0,
        Some(t),
    );
    let down = t;
    run_pages_frame_at(
        &mut app,
        &ctx,
        vec![touch(from, egui::TouchPhase::Start), press(from, true)],
        0.0,
        Some(down),
    );
    // Hold still past the hold time.
    for _ in 0..6 {
        t += 0.1;
        run_pages_frame_at(&mut app, &ctx, vec![], 0.0, Some(t));
    }
    assert!(app.long_press.is_fired());
    assert!(app.selection.as_ref().is_some_and(|s| s.dragging));
    // Move the finger up while held.
    let to = from + egui::vec2(0.0, -100.0);
    for step in 1..=10 {
        t += 0.05;
        let pos = from + (to - from) * (step as f32 / 10.0);
        run_pages_frame_at(
            &mut app,
            &ctx,
            vec![
                touch(pos, egui::TouchPhase::Move),
                egui::Event::PointerMoved(pos),
            ],
            0.0,
            Some(t),
        );
    }
    t += 0.1;
    run_pages_frame_at(
        &mut app,
        &ctx,
        vec![touch(to, egui::TouchPhase::End), press(to, false)],
        0.0,
        Some(t),
    );
    for _ in 0..30 {
        t += 0.1;
        run_pages_frame_at(&mut app, &ctx, vec![], 0.0, Some(t));
    }
    assert_eq!(app.scroll.offset, before);
    assert!(!app.long_press.is_fired());
    let selection = app.selection.as_ref().expect("selection");
    assert_eq!(selection.anchor.page, 0);
    assert_eq!(selection.focus.page, 0);
    assert!(!selection.dragging);
}

/// A quick touch drag on a page is an ordinary scroll: the long-press never fires.
#[test]
fn quick_touch_drag_on_page_scrolls() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    for _ in 0..3 {
        t += 0.1;
        run_pages_frame_at(&mut app, &ctx, vec![], 0.0, Some(t));
    }
    let before = app.scroll.offset;
    let from = egui::pos2(300.0, 400.0);
    t += 0.1;
    run_pages_frame_at(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(from)],
        0.0,
        Some(t),
    );
    run_pages_frame_at(
        &mut app,
        &ctx,
        vec![touch(from, egui::TouchPhase::Start), press(from, true)],
        0.0,
        Some(t),
    );
    let to = from + egui::vec2(0.0, -120.0);
    for step in 1..=12 {
        t += 0.02;
        let pos = from + (to - from) * (step as f32 / 12.0);
        run_pages_frame_at(
            &mut app,
            &ctx,
            vec![
                touch(pos, egui::TouchPhase::Move),
                egui::Event::PointerMoved(pos),
            ],
            0.0,
            Some(t),
        );
    }
    t += 0.02;
    run_pages_frame_at(
        &mut app,
        &ctx,
        vec![touch(to, egui::TouchPhase::End), press(to, false)],
        0.0,
        Some(t),
    );
    for _ in 0..60 {
        t += 0.1;
        run_pages_frame_at(&mut app, &ctx, vec![], 0.0, Some(t));
    }
    assert!(!app.long_press.is_fired());
    assert!(app.selection.is_none());
    assert!(
        app.scroll.offset > before + 50.0,
        "offset {}",
        app.scroll.offset
    );
}

#[test]
fn drag_across_pages_moves_focus_to_the_page_under_pointer() {
    let mut app = pages_app(ScrollMode::Horizontal);
    app.set_text_selection_mode(true);
    let ctx = egui::Context::default();
    // Horizontal pages run right to left, so page 1 sits left of page 0. Jump to page 0 and use the rects it drew.
    app.jump_to_page(0);
    for _ in 0..4 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    let (Some(first), Some(second)) = (
        app.page_rects.get(&0).copied(),
        app.page_rects.get(&1).copied(),
    ) else {
        panic!("pages 0 and 1 should be drawn");
    };
    let start = first.center();
    let end = egui::pos2(second.center().x, second.center().y);
    let before = app.scroll.offset;
    drag_pages(&mut app, &ctx, 0.0, start, end);
    assert!(app.selection.is_some());
    let selection = app.selection.as_ref().expect("selection");
    assert_eq!(selection.anchor.page, 0);
    assert_eq!(selection.focus.page, 1);
    assert!(selection.requested.contains(&0) && selection.requested.contains(&1));
    assert!(!selection.dragging);
    // The page drag did not scroll the view.
    assert_eq!(app.scroll.offset, before);
}

#[test]
fn fling_after_drag_release_keeps_position_in_sync() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    drag_pages(
        &mut app,
        &ctx,
        0.0,
        egui::pos2(30.0, 400.0),
        egui::pos2(30.0, 300.0),
    );
    let after_release = app.scroll.offset;
    for _ in 0..60 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    assert!(app.scroll.offset > after_release + 1.0);
    let expected = app.position_of_offset(app.scroll.offset);
    assert!((app.scroll.position - expected).abs() < 1e-3);
}

/// Runs one frame at 60 fps, with `t` as the input time in seconds.
fn frame_at(app: &mut PdfReaderApp, ctx: &egui::Context, t: &mut f64, events: Vec<egui::Event>) {
    *t += 1.0 / 60.0;
    run_pages_frame_at(app, ctx, events, 0.0, Some(*t));
}

/// Settles the layout, then flicks with touch events: a fast drag in four moves, released with velocity.
/// The input-free frames after this are egui's inertia.
fn flick_pages(app: &mut PdfReaderApp, ctx: &egui::Context, t: &mut f64, mode: ScrollMode) {
    flick_pages_with(app, ctx, t, mode, true);
}

/// Same gesture as `flick_pages`, by touch or by mouse (the mouse flick has no touch events).
fn flick_pages_with(
    app: &mut PdfReaderApp,
    ctx: &egui::Context,
    t: &mut f64,
    mode: ScrollMode,
    by_touch: bool,
) {
    for _ in 0..3 {
        frame_at(app, ctx, t, vec![]);
    }
    let (from, to) = match mode {
        ScrollMode::Vertical => (egui::pos2(30.0, 500.0), egui::pos2(30.0, 300.0)),
        ScrollMode::Horizontal => (egui::pos2(400.0, 300.0), egui::pos2(200.0, 300.0)),
    };
    let touch_event = |pos, phase| {
        if by_touch {
            vec![touch(pos, phase)]
        } else {
            vec![]
        }
    };
    frame_at(app, ctx, t, vec![egui::Event::PointerMoved(from)]);
    let mut events = touch_event(from, egui::TouchPhase::Start);
    events.push(press(from, true));
    frame_at(app, ctx, t, events);
    for step in 1..=4 {
        let pos = from + (to - from) * (step as f32 / 4.0);
        let mut events = touch_event(pos, egui::TouchPhase::Move);
        events.push(egui::Event::PointerMoved(pos));
        frame_at(app, ctx, t, events);
    }
    let mut events = touch_event(to, egui::TouchPhase::End);
    events.push(press(to, false));
    frame_at(app, ctx, t, events);
}

/// The slider position must be the page position of the offset egui reports, on every frame.
fn assert_slider_follows_offset(app: &PdfReaderApp, frame: usize) {
    let expected = app.position_of_offset(app.scroll.offset);
    assert!(
        (app.scroll.position - expected).abs() < 1e-3,
        "frame {frame}: position {} but offset {} is at {}",
        app.scroll.position,
        app.scroll.offset,
        expected
    );
}

/// Runs `frames` input-free frames. Each frame where the view moved more than a pixel must also move the slider.
/// Returns how many frames moved the view that much.
fn run_inertia(app: &mut PdfReaderApp, ctx: &egui::Context, t: &mut f64, frames: usize) -> usize {
    let mut moving = 0;
    for frame in 0..frames {
        let (offset_before, position_before) = (app.scroll.offset, app.scroll.position);
        frame_at(app, ctx, t, vec![]);
        assert_slider_follows_offset(app, frame);
        if (app.scroll.offset - offset_before).abs() > 1.0 {
            moving += 1;
            assert!(
                app.scroll.position != position_before,
                "frame {frame}: view moved {} px but the slider stayed at {}",
                app.scroll.offset - offset_before,
                position_before
            );
        }
    }
    moving
}

#[test]
fn page_snap_leaves_cross_axis_scrolling_free() {
    // Landscape pages in vertical mode, zoomed so the height fits
    // but the width overflows: a horizontal flick must still scroll
    // sideways, while the vertical axis page-snaps.
    let mut app = pages_app(ScrollMode::Vertical);
    app.page_sizes = vec![(1200.0, 595.0); 20];
    app.page_snap_scroll = true;
    app.rebuild_layout(1000.0);
    app.last_page_width = 1000.0;
    let ctx = egui::Context::default();
    let mut t = 0.0;
    for _ in 0..3 {
        run_pages_frame_sized(&mut app, &ctx, vec![], 0.0, Some(t), 1000.0);
        t += 1.0 / 60.0;
    }
    let from = egui::pos2(400.0, 300.0);
    let to = egui::pos2(200.0, 300.0);
    let mut frame = |app: &mut PdfReaderApp, events: Vec<egui::Event>| {
        run_pages_frame_sized(app, &ctx, events, 0.0, Some(t), 1000.0);
        t += 1.0 / 60.0;
    };
    frame(&mut app, vec![egui::Event::PointerMoved(from)]);
    frame(
        &mut app,
        vec![touch(from, egui::TouchPhase::Start), press(from, true)],
    );
    for step in 1..=4 {
        let pos = from + (to - from) * (step as f32 / 4.0);
        frame(
            &mut app,
            vec![
                touch(pos, egui::TouchPhase::Move),
                egui::Event::PointerMoved(pos),
            ],
        );
    }
    frame(
        &mut app,
        vec![touch(to, egui::TouchPhase::End), press(to, false)],
    );
    for _ in 0..90 {
        frame(&mut app, vec![]);
    }
    assert!(
        app.scroll.cross_offset > 50.0,
        "cross offset {} did not scroll sideways",
        app.scroll.cross_offset
    );
}

#[test]
fn page_snap_lands_on_the_page_in_horizontal_mode() {
    for reverse in [false, true] {
        let mut app = pages_app(ScrollMode::Horizontal);
        app.reverse_horizontal = reverse;
        app.rebuild_horizontal_order();
        app.page_snap_scroll = true;
        app.zoom = 0.8;
        app.rebuild_layout(560.0);
        app.last_page_width = 560.0;
        let ctx = egui::Context::default();
        let mut t = 0.0;
        for _ in 0..3 {
            frame_at(&mut app, &ctx, &mut t, vec![]);
        }
        app.scroll.position = 5.0;
        app.scroll.pending_jump = true;
        for _ in 0..3 {
            frame_at(&mut app, &ctx, &mut t, vec![]);
        }
        flick_pages(&mut app, &ctx, &mut t, ScrollMode::Horizontal);
        for _ in 0..120 {
            frame_at(&mut app, &ctx, &mut t, vec![]);
        }
        // The page lands head-aligned.
        let page = app.scroll.position.round() as usize;
        let target = app.page_start(page);
        assert!(
            (app.scroll.offset - target).abs() < 1.0,
            "reverse {reverse}: offset {} not head-aligned at {target} (position {})",
            app.scroll.offset,
            app.scroll.position
        );
    }
}

#[test]
fn flick_inertia_keeps_slider_moving_in_vertical_mode() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages(&mut app, &ctx, &mut t, ScrollMode::Vertical);
    let moving = run_inertia(&mut app, &ctx, &mut t, 90);
    assert!(
        moving >= 20,
        "only {moving} frames of inertia moved the view"
    );
}

#[test]
fn flick_inertia_keeps_slider_moving_in_horizontal_mode() {
    let mut app = pages_app(ScrollMode::Horizontal);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages(&mut app, &ctx, &mut t, ScrollMode::Horizontal);
    let moving = run_inertia(&mut app, &ctx, &mut t, 90);
    assert!(
        moving >= 20,
        "only {moving} frames of inertia moved the view"
    );
}

/// Distance the view coasts after a flick, by touch or by mouse, until the glide stops.
fn glide_distance_after_flick(by_touch: bool) -> f32 {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages_with(&mut app, &ctx, &mut t, ScrollMode::Vertical, by_touch);
    let released = app.scroll.offset;
    run_inertia(&mut app, &ctx, &mut t, 300);
    app.scroll.offset - released
}

#[test]
fn mouse_flick_glides_the_same_as_a_touch_flick() {
    let touch = glide_distance_after_flick(true);
    let mouse = glide_distance_after_flick(false);
    assert!(mouse > 50.0, "mouse glide only {mouse} px");
    let ratio = touch / mouse;
    let expected = 1.0;
    assert!(
        (ratio / expected - 1.0).abs() < 0.1,
        "touch {touch} px vs mouse {mouse} px, ratio {ratio}, expected {expected}"
    );
}

#[test]
fn touch_and_mouse_flicks_are_taken_over_by_the_app_glide() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages(&mut app, &ctx, &mut t, ScrollMode::Vertical);
    run_inertia(&mut app, &ctx, &mut t, 2);
    assert!(
        app.scroll.glide.is_some(),
        "the app should carry the touch flick"
    );
    assert!(
        !is_gliding(glide_velocity(&app, &ctx)),
        "egui's glide should be cleared"
    );

    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages_with(&mut app, &ctx, &mut t, ScrollMode::Vertical, false);
    run_inertia(&mut app, &ctx, &mut t, 2);
    assert!(
        app.scroll.glide.is_some(),
        "the app should carry the mouse flick too"
    );
    assert!(!is_gliding(glide_velocity(&app, &ctx)));
}

#[test]
fn press_in_the_frame_of_a_pointer_move_does_not_drag_by_that_move() {
    let mode_name = |mode: ScrollMode| {
        if matches!(mode, ScrollMode::Vertical) {
            "vertical"
        } else {
            "horizontal"
        }
    };
    for mode in [ScrollMode::Vertical, ScrollMode::Horizontal] {
        let mut app = pages_app(mode);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        flick_pages_with(&mut app, &ctx, &mut t, mode, false);
        run_inertia(&mut app, &ctx, &mut t, 20);
        assert!(coasting(&app, &ctx), "the flick should still be coasting");
        // The first drag started here and ended 200 px away, where the pointer was left.
        let start = match mode {
            ScrollMode::Vertical => egui::pos2(30.0, 500.0),
            ScrollMode::Horizontal => egui::pos2(400.0, 300.0),
        };
        let before = app.scroll.offset;
        // Move back to the start and press in one frame, as a quick click does.
        frame_at(
            &mut app,
            &ctx,
            &mut t,
            vec![egui::Event::PointerMoved(start), press(start, true)],
        );
        let press_off = app.scroll.offset;
        assert!(
            (press_off - before).abs() < 1.0,
            "{}: the press moved the view from {before} to {press_off}",
            mode_name(mode)
        );
        // A drag of 20 px from the press point then moves the view by 20 px.
        let end = match mode {
            ScrollMode::Vertical => start + egui::vec2(0.0, -20.0),
            ScrollMode::Horizontal => start + egui::vec2(-20.0, 0.0),
        };
        for step in 1..=4 {
            let pos = start + (end - start) * (step as f32 / 4.0);
            frame_at(&mut app, &ctx, &mut t, vec![egui::Event::PointerMoved(pos)]);
        }
        let moved = app.scroll.offset - press_off;
        assert!(
            (moved - 20.0).abs() < 1.0,
            "{}: drag moved {moved} px, expected 20",
            mode_name(mode)
        );
        assert_slider_follows_offset(&app, 0);
        frame_at(&mut app, &ctx, &mut t, vec![press(end, false)]);
    }
}

#[test]
fn touch_press_during_app_glide_stops_the_view_where_it_is() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages(&mut app, &ctx, &mut t, ScrollMode::Vertical);
    run_inertia(&mut app, &ctx, &mut t, 10);
    assert!(
        app.scroll.glide.is_some(),
        "the flick should still be coasting"
    );
    let at = egui::pos2(30.0, 400.0);
    frame_at(
        &mut app,
        &ctx,
        &mut t,
        vec![touch(at, egui::TouchPhase::Start), press(at, true)],
    );
    assert!(
        app.scroll.glide.is_none(),
        "a new press ends the glide at once"
    );
    let stopped = app.scroll.offset;
    for _ in 0..30 {
        frame_at(&mut app, &ctx, &mut t, vec![]);
    }
    assert!(
        (app.scroll.offset - stopped).abs() < 1.0,
        "view moved {} px after the press",
        app.scroll.offset - stopped
    );
    assert_slider_follows_offset(&app, 0);
}

#[test]
fn wheel_during_app_glide_stops_it() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages(&mut app, &ctx, &mut t, ScrollMode::Vertical);
    run_inertia(&mut app, &ctx, &mut t, 10);
    frame_at(
        &mut app,
        &ctx,
        &mut t,
        vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(app.scroll.glide.is_none(), "wheel input ends the glide");
}

#[test]
fn page_jump_during_inertia_hands_the_slider_to_the_view() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages(&mut app, &ctx, &mut t, ScrollMode::Vertical);
    run_inertia(&mut app, &ctx, &mut t, 5);
    // The view is still coasting. The animation must not pin the slider to its target while the view moves.
    app.go_to_page(15);
    let moving = run_inertia(&mut app, &ctx, &mut t, 60);
    assert!(
        moving >= 10,
        "only {moving} frames of inertia moved the view"
    );
    assert!(!app.scroll.animating);
}

#[test]
fn page_jump_animation_holds_slider_at_target_until_arrival() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    for _ in 0..3 {
        frame_at(&mut app, &ctx, &mut t, vec![]);
    }
    app.go_to_page(10);
    let target = app.offset_of_position(10.0);
    for _ in 0..240 {
        frame_at(&mut app, &ctx, &mut t, vec![]);
        assert_eq!(app.scroll.position, 10.0);
        if !app.scroll.animating {
            break;
        }
    }
    assert!(!app.scroll.animating, "animation did not arrive");
    assert!(
        (app.scroll.offset - target).abs() < 1.0,
        "offset {}",
        app.scroll.offset
    );
}

/// Velocity egui keeps for the page area's kinetic glide.
fn glide_velocity(app: &PdfReaderApp, ctx: &egui::Context) -> egui::Vec2 {
    let id = app.scroll.area_id.expect("the page area was drawn");
    egui::scroll_area::State::load(ctx, id)
        .map(|state| state.velocity())
        .unwrap_or_default()
}

/// Whether a flick is still coasting, by the app's glide or by egui's.
fn coasting(app: &PdfReaderApp, ctx: &egui::Context) -> bool {
    app.scroll.glide.is_some() || is_gliding(glide_velocity(app, ctx))
}

/// Runs input-free frames after a jump until the glide has stopped, then checks the view sits on the jump target
/// and stays there. A glide that survives the jump would carry the offset away from `offset` here.
fn assert_jump_lands(
    app: &mut PdfReaderApp,
    ctx: &egui::Context,
    t: &mut f64,
    position: f32,
    offset: f32,
) {
    for _ in 0..120 {
        frame_at(app, ctx, t, vec![]);
    }
    assert!(!coasting(app, ctx), "glide still running after the jump");
    assert!(
        (app.scroll.position - position).abs() < 1e-3,
        "position {}",
        app.scroll.position
    );
    assert!(
        (app.scroll.offset - offset).abs() < 1.0,
        "landed at {} instead of {offset}",
        app.scroll.offset
    );
    for _ in 0..60 {
        frame_at(app, ctx, t, vec![]);
    }
    assert!(
        (app.scroll.offset - offset).abs() < 1.0,
        "view drifted to {} after the jump landed",
        app.scroll.offset
    );
}

#[test]
fn toc_jump_during_flick_glide_lands_on_target_page() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages(&mut app, &ctx, &mut t, ScrollMode::Vertical);
    run_inertia(&mut app, &ctx, &mut t, 5);
    assert!(coasting(&app, &ctx), "the flick should still be coasting");
    // The TOC click calls go_to_page.
    app.go_to_page(15);
    let target = app.offset_of_position(15.0);
    assert_jump_lands(&mut app, &ctx, &mut t, 15.0, target);
}

#[test]
fn toolbar_page_button_during_flick_glide_lands_on_target_page() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages(&mut app, &ctx, &mut t, ScrollMode::Vertical);
    run_inertia(&mut app, &ctx, &mut t, 5);
    assert!(coasting(&app, &ctx), "the flick should still be coasting");
    // The previous and next buttons call jump_to_page.
    app.jump_to_page(12);
    let target = app.offset_of_position(12.0);
    assert_jump_lands(&mut app, &ctx, &mut t, 12.0, target);
}

#[test]
fn mid_page_jump_during_flick_glide_lands_on_in_page_position() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages(&mut app, &ctx, &mut t, ScrollMode::Vertical);
    run_inertia(&mut app, &ctx, &mut t, 5);
    assert!(coasting(&app, &ctx), "the flick should still be coasting");
    app.go_to_page_at(10, 0.5, 0.25);
    let (_, y) = app
        .centered_offsets(10, 0.5, 0.25)
        .expect("page 10 is laid out");
    let position = app.position_of_offset(y);
    assert!(
        position.fract() > 0.05,
        "target should sit inside the page, got {position}"
    );
    assert_jump_lands(&mut app, &ctx, &mut t, position, y);
}

#[test]
fn mid_page_jump_during_horizontal_glide_lands_on_cross_axis_too() {
    let mut app = pages_app(ScrollMode::Horizontal);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    flick_pages(&mut app, &ctx, &mut t, ScrollMode::Horizontal);
    run_inertia(&mut app, &ctx, &mut t, 5);
    assert!(coasting(&app, &ctx), "the flick should still be coasting");
    app.go_to_page_at(10, 0.5, 0.5);
    let (x, y) = app
        .centered_offsets(10, 0.5, 0.5)
        .expect("page 10 is laid out");
    let max_cross = app.layout.content_size().1 - app.last_view_size.1;
    assert!(
        y > 1.0 && y < max_cross,
        "cross target {y} must be inside 0..{max_cross}"
    );
    let position = app.position_of_offset(x);
    for _ in 0..120 {
        frame_at(&mut app, &ctx, &mut t, vec![]);
    }
    assert!(
        !is_gliding(glide_velocity(&app, &ctx)),
        "glide still running after the jump"
    );
    assert!((app.scroll.position - position).abs() < 1e-3);
    assert!(
        (app.scroll.offset - x).abs() < 1.0,
        "main axis at {}",
        app.scroll.offset
    );
    assert!(
        (app.scroll.cross_offset - y).abs() < 1.0,
        "cross axis at {} instead of {y}",
        app.scroll.cross_offset
    );
}

#[test]
fn animated_jump_without_glide_is_unchanged() {
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    for _ in 0..3 {
        frame_at(&mut app, &ctx, &mut t, vec![]);
    }
    app.go_to_page(10);
    frame_at(&mut app, &ctx, &mut t, vec![]);
    assert!(
        app.scroll.animating,
        "no glide, so the jump should still animate"
    );
    assert!(!app.scroll.pending_jump && !app.scroll.jump_delay);
}

/// A page step (the prev/next buttons) on an unchanged layout lands in the frame it is applied. The blank frame is
/// skipped, so `jump_delay` never gets set: the frame clears `pending_jump` and paints the target page's range.
#[test]
fn page_step_jump_on_unchanged_layout_lands_without_blank_frame() {
    for mode in [ScrollMode::Vertical, ScrollMode::Horizontal] {
        let mut app = pages_app(mode);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        for _ in 0..3 {
            frame_at(&mut app, &ctx, &mut t, vec![]);
        }
        // Step from a settled middle page: the current page is the one
        // filling most of the view, and a fresh horizontal layout starts
        // on an end page, so settle on page 5 first in both modes.
        app.jump_to_page(5);
        for _ in 0..10 {
            frame_at(&mut app, &ctx, &mut t, vec![]);
        }
        let page_before = app.current_page;
        assert_eq!(
            page_before,
            5,
            "{}: settled on page {page_before}",
            mode_name(mode)
        );
        app.jump_to_page(page_before + 1);
        frame_at(&mut app, &ctx, &mut t, vec![]);
        let name = mode_name(mode);
        assert!(
            !app.scroll.jump_delay,
            "{name}: the jump took the blank frame"
        );
        assert!(
            !app.scroll.pending_jump,
            "{name}: the jump did not land in its first frame"
        );
        let target_position = (page_before + 1) as f32;
        assert!(
            (app.scroll.position - target_position).abs() < 1e-3,
            "{name}: position {}",
            app.scroll.position
        );
        let target = app.offset_of_position(target_position);
        assert!(
            (app.scroll.offset - target).abs() < 1.0,
            "{name}: landed at {} instead of {target}",
            app.scroll.offset
        );
        let (first, last) = app.wanted_pages;
        assert!(
            first <= page_before + 1 && page_before < last,
            "{name}: the landing frame painted {first}..={last}, not the target page"
        );
        assert_jump_lands(&mut app, &ctx, &mut t, target_position, target);
    }
}

/// A jump issued with a zoom (a layout change in the same frame) still takes the blank frame. The blank frame paints
/// nothing, and the next frame lands on the target in the new layout.
#[test]
fn jump_issued_with_zoom_change_takes_delayed_path_and_lands() {
    for mode in [ScrollMode::Vertical, ScrollMode::Horizontal] {
        let mut app = pages_app(mode);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        for _ in 0..3 {
            frame_at(&mut app, &ctx, &mut t, vec![]);
        }
        let (painted_before, _) = app.wanted_pages;
        let name = mode_name(mode);
        app.jump_to_page(10);
        // The zoom step as `fit_layout_to_view` does it: the layout is rebuilt for the new width and the jump is reapplied.
        let width = 700.0;
        app.zoom = 1.0;
        app.last_page_width = width;
        app.rebuild_layout(width);
        app.scroll.reapply();
        t += 1.0 / 60.0;
        run_pages_frame_sized(&mut app, &ctx, vec![], 0.0, Some(t), width);
        assert!(
            app.scroll.jump_delay && app.scroll.pending_jump,
            "{name}: the blank frame was skipped"
        );
        assert!(
            app.wanted_pages.0 == painted_before
                && !(app.wanted_pages.0..=app.wanted_pages.1).contains(&10),
            "{name}: the blank frame painted pages {:?}",
            app.wanted_pages
        );
        t += 1.0 / 60.0;
        run_pages_frame_sized(&mut app, &ctx, vec![], 0.0, Some(t), width);
        assert!(
            !app.scroll.jump_delay && !app.scroll.pending_jump,
            "{name}: the jump did not land"
        );
        let target = app.offset_of_position(10.0);
        assert!(
            (app.scroll.offset - target).abs() < 1.0,
            "{name}: landed at {} instead of {target}",
            app.scroll.offset
        );
        assert_jump_lands(&mut app, &ctx, &mut t, 10.0, target);
    }
}

/// Name of a scroll mode, for assertion messages.
fn mode_name(mode: ScrollMode) -> &'static str {
    match mode {
        ScrollMode::Vertical => "vertical",
        ScrollMode::Horizontal => "horizontal",
    }
}

#[test]
fn horizontal_direction_is_rtl_only_in_horizontal_mode_without_reverse() {
    let mut app = pages_app(ScrollMode::Horizontal);
    app.reverse_horizontal = false;
    assert!(app.horizontal_rtl());
    app.reverse_horizontal = true;
    assert!(!app.horizontal_rtl());
    app.reverse_horizontal = false;
    app.scroll_mode = ScrollMode::Vertical;
    assert!(!app.horizontal_rtl());
    app.reverse_horizontal = true;
    assert!(!app.horizontal_rtl());
}

#[test]
fn reverse_setting_flips_horizontal_layout_order() {
    let mut app = pages_app(ScrollMode::Horizontal);
    app.reverse_horizontal = false;
    app.rebuild_horizontal_order();
    let rtl_first = app.layout.horizontal_offset_of_page(0);
    app.reverse_horizontal = true;
    app.rebuild_horizontal_order();
    assert_eq!(app.layout.horizontal_offset_of_page(0), Some(0.0));
    assert_ne!(rtl_first, Some(0.0));
}

/// Runs one frame with a single key press and applies the arrow keys, returning the new scroll position.
fn position_after_arrow(app: &mut PdfReaderApp, key: egui::Key) -> f32 {
    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        events: vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| app.apply_arrow_keys(ui.ctx()));
    output.textures_delta.clear();
    app.scroll.position
}

#[test]
fn right_arrow_goes_to_next_page_only_when_ltr() {
    let mut rtl = pages_app(ScrollMode::Horizontal);
    rtl.reverse_horizontal = false;
    rtl.rebuild_horizontal_order();
    rtl.scroll.position = 5.0;
    rtl.scroll.offset = rtl.offset_of_position(5.0);
    assert!(position_after_arrow(&mut rtl, egui::Key::ArrowRight) < 5.0);

    let mut ltr = pages_app(ScrollMode::Horizontal);
    ltr.reverse_horizontal = true;
    ltr.rebuild_horizontal_order();
    ltr.scroll.position = 5.0;
    ltr.scroll.offset = ltr.offset_of_position(5.0);
    assert!(position_after_arrow(&mut ltr, egui::Key::ArrowRight) > 5.0);
}

#[test]
fn shift_wheel_down_scrolls_right() {
    let routed = wheel_delta_after_routing(egui::vec2(0.0, -10.0), true, false, true);
    assert!(routed.x < 0.0);
    assert_eq!(routed.y, 0.0);
}

/// One frame in the order `ui` runs it: the copy handler first, then the search field the toolbar draws, then the pages.
/// Returns the text this frame asked the clipboard for.
fn run_frame_with_search_field(
    app: &mut PdfReaderApp,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    query: &mut String,
) -> Option<String> {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        events,
        ..Default::default()
    };
    let view_width = 700.0;
    let page_width = 563.0;
    let mut output = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let ctx = ui.ctx().clone();
            app.handle_selection_copy(&ctx);
            ui.add(
                egui::TextEdit::singleline(query)
                    .id(crate::toolbar::search_field_id())
                    .desired_width(160.0),
            );
            app.last_view_size = (view_width, 600.0);
            app.show_vertical_pages(&ctx, ui, view_width, page_width);
            app.update_long_press(&ctx);
            app.update_selection_drag(&ctx);
        });
    });
    output.textures_delta.clear();
    output
        .platform_output
        .commands
        .iter()
        .find_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
}

/// Page glyphs "hello" on one line, as the text thread would deliver them.
fn hello_page() -> std::sync::Arc<[crate::text::search::PageChar]> {
    "hello"
        .chars()
        .enumerate()
        .map(|(index, ch)| crate::text::search::PageChar {
            ch,
            rect: Some([index as f32 * 10.0, 0.0, index as f32 * 10.0 + 10.0, 12.0]),
        })
        .collect::<Vec<_>>()
        .into()
}

fn secondary_press(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Right-clicks on `pos`: press and release in separate frames, as a real click arrives.
fn right_click(app: &mut PdfReaderApp, ctx: &egui::Context, pos: egui::Pos2) {
    run_pages_frame(app, ctx, vec![egui::Event::PointerMoved(pos)], 0.0);
    run_pages_frame(app, ctx, vec![secondary_press(pos, true)], 0.0);
    run_pages_frame(app, ctx, vec![secondary_press(pos, false)], 0.0);
}

#[test]
fn right_click_on_a_page_opens_the_menu_only_in_selection_mode() {
    let pos = egui::pos2(300.0, 400.0);
    let mut app = pages_app(ScrollMode::Vertical);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        run_pages_frame(&mut app, &ctx, vec![], 0.0);
    }
    right_click(&mut app, &ctx, pos);
    assert!(
        !egui::Popup::is_any_open(&ctx),
        "no menu with selection mode off"
    );

    app.set_text_selection_mode(true);
    right_click(&mut app, &ctx, pos);
    assert!(
        egui::Popup::is_any_open(&ctx),
        "menu opens in selection mode"
    );
    // The menu's Copy is disabled without a selection, and the right-click made none.
    assert!(app.selection.is_none());
}

#[test]
fn right_click_keeps_an_existing_selection() {
    let mut app = pages_app(ScrollMode::Vertical);
    app.set_text_selection_mode(true);
    let ctx = egui::Context::default();
    drag_pages(
        &mut app,
        &ctx,
        0.0,
        egui::pos2(300.0, 400.0),
        egui::pos2(300.0, 350.0),
    );
    let before = app
        .selection
        .as_ref()
        .map(|s| (s.anchor, s.focus))
        .expect("selection");
    let offset = app.scroll.offset;
    right_click(&mut app, &ctx, egui::pos2(300.0, 600.0));
    let after = app
        .selection
        .as_ref()
        .map(|s| (s.anchor, s.focus))
        .expect("selection kept");
    assert_eq!(before, after);
    assert_eq!(app.scroll.offset, offset);
}

#[test]
fn ctrl_c_copies_the_page_selection_when_no_field_has_focus() {
    let mut app = pages_app(ScrollMode::Vertical);
    app.set_text_selection_mode(true);
    let ctx = egui::Context::default();
    let mut query = String::from("query");
    for _ in 0..3 {
        run_frame_with_search_field(&mut app, &ctx, vec![], &mut query);
    }
    app.selection = Some(TextSelection::new(TextPoint {
        page: 0,
        point: [0.0, 5.0],
    }));
    let selection = app.selection.as_mut().expect("selection");
    selection.focus = TextPoint {
        page: 0,
        point: [25.0, 5.0],
    };
    selection.pages.insert(0, hello_page());
    let copied = run_frame_with_search_field(&mut app, &ctx, vec![egui::Event::Copy], &mut query);
    assert_eq!(copied.as_deref(), Some("hel"));
}

#[test]
fn ctrl_c_copies_the_page_selection_after_a_drag_made_while_the_search_field_had_focus() {
    let mut app = pages_app(ScrollMode::Vertical);
    app.set_text_selection_mode(true);
    let ctx = egui::Context::default();
    let mut query = String::from("query");
    ctx.memory_mut(|memory| memory.request_focus(crate::toolbar::search_field_id()));
    for _ in 0..3 {
        run_frame_with_search_field(&mut app, &ctx, vec![], &mut query);
    }
    let from = egui::pos2(300.0, 400.0);
    let to = egui::pos2(300.0, 350.0);
    run_frame_with_search_field(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(from)],
        &mut query,
    );
    run_frame_with_search_field(&mut app, &ctx, vec![press(from, true)], &mut query);
    run_frame_with_search_field(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(to)],
        &mut query,
    );
    run_frame_with_search_field(&mut app, &ctx, vec![press(to, false)], &mut query);
    let selection = app.selection.as_mut().expect("the drag selects");
    selection.pages.insert(0, hello_page());
    let expected = app.selection_copy_text();
    assert!(
        expected.is_some(),
        "the drag should leave some selected text"
    );
    let copied = run_frame_with_search_field(&mut app, &ctx, vec![egui::Event::Copy], &mut query);
    assert_eq!(copied, expected);
}

#[test]
fn ctrl_c_in_the_search_field_copies_the_field_text_not_the_page_selection() {
    let mut app = pages_app(ScrollMode::Vertical);
    app.set_text_selection_mode(true);
    let ctx = egui::Context::default();
    let mut query = String::from("query");
    let field = crate::toolbar::search_field_id();
    ctx.memory_mut(|memory| memory.request_focus(field));
    for _ in 0..3 {
        run_frame_with_search_field(&mut app, &ctx, vec![], &mut query);
    }
    // The field has "query" selected and a page selection exists too.
    let mut state = egui::TextEdit::load_state(&ctx, field).expect("field state");
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(5),
        )));
    egui::TextEdit::store_state(&ctx, field, state);
    app.selection = Some(TextSelection::new(TextPoint {
        page: 0,
        point: [0.0, 5.0],
    }));
    let selection = app.selection.as_mut().expect("selection");
    selection.focus = TextPoint {
        page: 0,
        point: [25.0, 5.0],
    };
    selection.pages.insert(0, hello_page());
    let copied = run_frame_with_search_field(&mut app, &ctx, vec![egui::Event::Copy], &mut query);
    assert_eq!(copied.as_deref(), Some("query"));
}

#[test]
fn closest_centre_slot_picks_the_page_centred_in_the_view() {
    // Two 100pt pages stacked back to back; the view is 100 tall. Page
    // centres are at 50 and 150.
    let starts = [0.0, 100.0];
    let mains = [100.0, 100.0];
    let pick =
        |view_start: f32| closest_centre_slot(2, |i| starts[i], |i| mains[i], view_start, 100.0);
    // View centre 50: page 0 is centred.
    assert_eq!(pick(0.0), Some(0));
    // View centre 120: closer to page 1's centre (150) than page 0's.
    assert_eq!(pick(70.0), Some(1));
    // View centre 100 is exactly between the centres: earlier page wins.
    assert_eq!(pick(50.0), Some(0));
    // Past the end, the last page is still the closest.
    assert_eq!(pick(500.0), Some(1));
    // No pages.
    assert_eq!(
        closest_centre_slot(0, |i| starts[i], |i| mains[i], 0.0, 100.0),
        None
    );
}

#[test]
fn closest_centre_slot_with_a_short_page_between_tall_ones() {
    // A 40pt page between 400pt pages; centres at 200, 420, 640. The
    // view is 300 tall.
    let starts = [0.0, 400.0, 440.0];
    let mains = [400.0, 40.0, 400.0];
    let pick =
        |view_start: f32| closest_centre_slot(3, |i| starts[i], |i| mains[i], view_start, 300.0);
    // View centre on the short page's centre.
    assert_eq!(pick(270.0), Some(1));
    // Landed on the short page's top, the view centre (550) is already
    // closer to the next page's centre: the short page is not current.
    assert_eq!(pick(400.0), Some(2));
    // Scrolled well into the last page, it is current.
    assert_eq!(pick(540.0), Some(2));
}

#[test]
fn step_anchor_survives_the_label_but_not_manual_scrolling() {
    let mut app = PdfReaderApp {
        page_sizes: vec![(595.0, 842.0); 20],
        any_document_loaded: true,
        ..Default::default()
    };
    app.rebuild_layout(563.0);

    // A deliberate jump (page-number entry, step button) anchors stepping
    // to its destination, even if the centre-based label names a
    // neighbour, and the page field keeps showing the destination.
    app.jump_to_page(5);
    app.current_page = 6;
    assert_eq!(app.step_base(), 5);
    let viewport = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(563.0, 600.0));
    app.sync_current_page(viewport);
    assert_eq!(app.page_input, "6");

    // Manual scrolling clears the anchor; stepping resumes from the label.
    app.scroll.applied = false;
    app.scroll.offset = 0.0;
    app.record_viewport(120.0);
    assert_eq!(app.step_anchor, None);
    assert_eq!(app.step_base(), app.current_page);
}

#[test]
fn repro_jump_to_page_150_of_250() {
    for (mode, reverse, vary) in [
        (ScrollMode::Vertical, false, false),
        (ScrollMode::Vertical, false, true),
        (ScrollMode::Horizontal, false, false),
        (ScrollMode::Horizontal, true, false),
        (ScrollMode::Horizontal, false, true),
    ] {
        let mut app = PdfReaderApp {
            page_sizes: (0..250)
                .map(|i| {
                    if vary && i % 3 == 1 {
                        (842.0, 595.0)
                    } else if vary && i % 3 == 2 {
                        (420.0, 595.0)
                    } else {
                        (595.0, 842.0)
                    }
                })
                .collect(),
            any_document_loaded: true,
            scroll_mode: mode,
            reverse_horizontal: reverse,
            ..Default::default()
        };
        app.rebuild_layout(563.0);
        let ctx = egui::Context::default();
        for frame in 0..5 {
            run_pages_frame_at(&mut app, &ctx, Vec::new(), 0.0, Some(frame as f64 / 60.0));
        }
        app.go_to_page(149);
        let mut time = 5.0 / 60.0;
        for _ in 0..1200 {
            time += 1.0 / 60.0;
            run_pages_frame_at(&mut app, &ctx, Vec::new(), 0.0, Some(time));
            if !app.scroll.animating && !app.scroll.pending_jump {
                break;
            }
        }
        eprintln!(
            "mode={} reverse={reverse} vary={vary}: position={} offset={} current_page={}",
            if mode == ScrollMode::Vertical {
                "V"
            } else {
                "H"
            },
            app.scroll.position,
            app.scroll.offset,
            app.current_page
        );
        assert!(
            (app.scroll.position - 149.0).abs() < 0.6,
            "mode={} reverse={reverse} vary={vary}: position {} should be at page 150",
            if mode == ScrollMode::Vertical {
                "V"
            } else {
                "H"
            },
            app.scroll.position
        );
    }
}
