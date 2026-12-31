use super::*;

#[test]
fn scroll_step_moves_toward_goal_without_overshoot() {
    let dt = 1.0 / 60.0;
    for distance in [-5000.0_f32, -40.0, -1.0, 1.0, 40.0, 5000.0] {
        let step = scroll_step(distance, dt);
        assert_eq!(step.signum(), distance.signum());
        assert!(step.abs() <= distance.abs());
    }
}

#[test]
fn scroll_step_eases_out_faster_far_from_goal() {
    // Ease-out only: the share closed per frame is largest at the
    // start (far from the goal) and shrinks as it approaches.
    let dt = 1.0 / 60.0;
    let near_share = scroll_step(100.0, dt) / 100.0;
    let far_share = scroll_step(3000.0, dt) / 3000.0;
    assert!(far_share > near_share);
}

#[test]
fn position_round_trips_through_offset() {
    let starts = [0.0_f32, 100.0, 250.0, 450.0];
    let start = |page: usize| starts[page];
    for position in [0.0_f32, 0.4, 1.0, 2.5, 3.0] {
        let offset = offset_at_position(starts.len(), start, position);
        let back = position_at_offset(starts.len(), start, offset);
        assert!((back - position).abs() < 1e-5, "{position} -> {back}");
    }
}

#[test]
fn position_keeps_page_when_starts_run_in_reverse() {
    let starts = [300.0_f32, 200.0, 100.0, 0.0];
    let start = |page: usize| starts[page];
    let offset = offset_at_position(starts.len(), start, 1.4);
    assert!((offset - 160.0).abs() < 1e-5);
    assert!((position_at_offset(starts.len(), start, offset) - 1.4).abs() < 1e-5);
}

#[test]
fn slider_right_end_is_first_page_when_rtl() {
    let last = 9.0;
    assert_eq!(slider_value_for_position(0.0, last, true), 9.0);
    assert_eq!(slider_value_for_position(9.0, last, true), 0.0);
    assert_eq!(position_for_slider_value(9.0, last, true), 0.0);
    assert_eq!(position_for_slider_value(0.0, last, true), 9.0);
}

#[test]
fn slider_is_identity_when_ltr_or_vertical() {
    assert_eq!(slider_value_for_position(3.25, 9.0, false), 3.25);
    assert_eq!(position_for_slider_value(3.25, 9.0, false), 3.25);
}

#[test]
fn slider_mapping_round_trips_both_directions() {
    for rtl in [false, true] {
        for position in [0.0_f32, 0.4, 4.5, 8.9, 9.0] {
            let value = slider_value_for_position(position, 9.0, rtl);
            let back = position_for_slider_value(value, 9.0, rtl);
            assert!(
                (back - position).abs() < 1e-6,
                "rtl={rtl} {position} -> {back}"
            );
        }
    }
}

#[test]
fn moved_from_applied_ignores_rounding_only() {
    assert!(!moved_from_applied(100.0, 100.2));
    assert!(moved_from_applied(100.0, 101.0));
    assert!(moved_from_applied(100.0, 99.0));
}

#[test]
fn touch_flick_travels_the_multiplier_times_the_default_glide() {
    let base = 0.5;
    let flick = 3000.0;
    let default_glide = glide_distance(flick, flick_decay_time(base, false));
    let touch_glide = glide_distance(flick, flick_decay_time(base, true));
    assert!((touch_glide / default_glide - TOUCH_FLICK_TRAVEL_MULTIPLIER).abs() < 1e-4);
    assert!((1.0..=4.0).contains(&TOUCH_FLICK_TRAVEL_MULTIPLIER));
}

#[test]
fn multiplier_is_applied_once_to_the_base() {
    let base = 0.5;
    let once = flick_decay_time(base, true);
    // Re-deriving from the scaled value would compound; callers always pass the egui default.
    assert_eq!(flick_decay_time(base, true), once);
    assert_eq!(flick_decay_time(base, false), base);
    assert!((once - base * TOUCH_FLICK_TRAVEL_MULTIPLIER).abs() < 1e-6);
}

#[test]
fn zero_release_velocity_gives_no_glide() {
    assert_eq!(glide_distance(0.0, 0.5), 0.0);
    assert_eq!(glide_duration(0.0, 0.5, 0.5), 0.0);
    assert_eq!(glide_duration(0.0, flick_decay_time(0.5, true), 0.5), 0.0);
}

#[test]
fn glide_duration_grows_with_the_touch_multiplier() {
    let (velocity, stop) = (3000.0, 0.5);
    let default = glide_duration(velocity, 0.5, stop);
    let touch = glide_duration(velocity, flick_decay_time(0.5, true), stop);
    assert!(touch > default);
    // Duration is decay * ln(velocity * decay / stop), with the touch decay scaled by the multiplier.
    let touch_decay = 0.5 * TOUCH_FLICK_TRAVEL_MULTIPLIER;
    let expected = touch_decay * (velocity * touch_decay / stop).ln();
    assert!(
        (touch - expected).abs() < 1e-4,
        "touch {touch} vs {expected}"
    );
}

#[test]
fn touch_drag_flag_follows_touch_then_mouse() {
    assert!(next_touch_drag(false, true, true));
    assert!(next_touch_drag(true, false, false));
    assert!(!next_touch_drag(true, false, true));
    assert!(!next_touch_drag(false, false, false));
}

#[test]
fn scroll_step_has_minimum_speed() {
    let dt = 1.0 / 60.0;
    let step = scroll_step(200.0, dt);
    assert!(step >= SCROLL_MIN_SPEED * dt - 1e-3);
}

const WIDE: (f32, f32) = (-1.0e9, 1.0e9);

/// Runs the glide in frames of `dt` until it stops, returning the frame count. Panics if it never stops.
fn run_glide(glide: &mut FlickGlide, dt: f32, main: (f32, f32), cross: (f32, f32)) -> usize {
    for frame in 1..=100_000 {
        glide.step(dt, main, cross);
        if !glide.is_running() {
            return frame;
        }
    }
    panic!("glide never stopped");
}

#[test]
fn flick_glide_travels_velocity_times_decay_with_both_multipliers() {
    let (velocity, base, stop) = (1000.0, 0.5, 0.5);
    let mut glide = FlickGlide::start(velocity, 0.0, 0.0, 0.0, base, stop).expect("glide");
    assert_eq!(
        glide.main.velocity,
        velocity * TOUCH_FLICK_VELOCITY_MULTIPLIER
    );
    // Decay grows with release speed (see `FlickGlide::start`).
    let expected_decay = base * TOUCH_FLICK_TRAVEL_MULTIPLIER;
    assert!((glide.decay_time - expected_decay).abs() < 1e-6);
    // Wet-glass blending trims the pure exponential distance.
    let pure =
        glide_remaining_distance(velocity * TOUCH_FLICK_VELOCITY_MULTIPLIER, glide.decay_time);
    run_glide(&mut glide, 1.0 / 600.0, WIDE, WIDE);
    let travelled = glide.main.offset;
    assert!(
        travelled < pure && travelled > pure * 0.4,
        "travelled {travelled}, pure {pure}"
    );
    assert_eq!(glide.cross.offset, 0.0);
}

#[test]
fn flick_glide_distance_does_not_depend_on_frame_rate() {
    let distance = |dt: f32| {
        let mut glide = FlickGlide::start(2000.0, 0.0, 0.0, 0.0, 0.5, 0.5).expect("glide");
        run_glide(&mut glide, dt, WIDE, WIDE);
        glide.main.offset
    };
    assert!((distance(1.0 / 30.0) - distance(1.0 / 240.0)).abs() < 0.5);
}

#[test]
fn zero_release_velocity_starts_no_flick_glide() {
    assert!(FlickGlide::start(0.0, 0.0, 0.0, 0.0, 0.5, 0.5).is_none());
    // Below the stop distance the glide would not move, so there is nothing to take over either.
    assert!(FlickGlide::start(0.1, 0.0, 0.0, 0.0, 0.5, 0.5).is_none());
}

#[test]
fn flick_glide_stop_condition_ends_the_glide_when_expected() {
    let (velocity, base, stop) = (3000.0, 0.5, 0.5);
    let mut glide = FlickGlide::start(velocity, 0.0, 0.0, 0.0, base, stop).expect("glide");
    let dt = 1.0 / 600.0;
    let frames = run_glide(&mut glide, dt, WIDE, WIDE) as f32 * dt;
    let scaled = velocity * TOUCH_FLICK_VELOCITY_MULTIPLIER;
    // Friction stops the axis in finite time, well before the pure
    // exponential tail would fall below the stop distance.
    let a_tau = GLIDE_FRICTION * glide.decay_time;
    let expected = glide.decay_time * (1.0 + scaled / a_tau).ln();
    assert!(expected < glide_duration(scaled, glide.decay_time, stop));
    // Low-speed friction plus the stop truncate the tail.
    assert!(
        frames < expected && frames > 0.5,
        "{frames}s vs {expected}s"
    );
    assert!(!glide.is_running());
    let settled = glide.main.offset;
    glide.step(dt, WIDE, WIDE);
    assert_eq!(glide.main.offset, settled, "a stopped glide must not move");
}

#[test]
fn flick_glide_stops_at_content_bound() {
    let mut glide = FlickGlide::start(3000.0, 0.0, 100.0, 0.0, 0.5, 0.5).expect("glide");
    run_glide(&mut glide, 1.0 / 60.0, (0.0, 400.0), (0.0, 0.0));
    assert_eq!(glide.main.offset, 400.0);
    assert_eq!(glide.main.velocity, 0.0);
}

#[test]
fn flick_glide_axes_stop_independently() {
    // Cross axis is pinned at its bound, the main axis keeps going.
    let mut glide = FlickGlide::start(1000.0, 1000.0, 0.0, 0.0, 0.5, 0.5).expect("glide");
    glide.step(1.0 / 60.0, WIDE, (0.0, 0.0));
    assert_eq!(glide.cross.velocity, 0.0);
    assert!(glide.main.velocity > 0.0);
    assert!(glide.is_running());
}

#[test]
fn fast_glide_direction_snaps_to_45_degrees() {
    // 20 degrees at high speed becomes straight along the main axis,
    // keeping the speed.
    let speed = 2000.0;
    let angle = 20.0_f32.to_radians();
    let (main, cross) = snap_glide_direction(speed * angle.cos(), speed * angle.sin());
    assert!((main - speed).abs() < 0.01, "{main}");
    assert!(cross.abs() < 0.01, "{cross}");
    // 30 degrees becomes the 45-degree diagonal.
    let angle = 30.0_f32.to_radians();
    let (main, cross) = snap_glide_direction(speed * angle.cos(), speed * angle.sin());
    assert!((main - cross).abs() < 0.01, "{main} vs {cross}");
    assert!((main.hypot(cross) - speed).abs() < 0.01);
    // Signs survive in every quadrant.
    let (main, cross) = snap_glide_direction(-1900.0, 700.0);
    assert!(main < 0.0 && cross.abs() < 0.01, "{main}, {cross}");
}

#[test]
fn slow_glide_direction_is_free() {
    let (main, cross) = snap_glide_direction(300.0, 110.0);
    assert_eq!((main, cross), (300.0, 110.0));
}

#[test]
fn glide_block_covers_the_pinch_and_100ms_after() {
    // Pinch last seen at t=10.0 blocks until 10.1.
    let until = 10.0 + PINCH_GLIDE_BLOCK_SECS;
    assert!(glide_blocked(until, 10.0));
    assert!(glide_blocked(until, 10.09));
    assert!(!glide_blocked(until, 10.1));
    assert!(!glide_blocked(0.0, 10.0), "no pinch, no block");
}
