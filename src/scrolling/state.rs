//! Scroll position on the active axis.
//!
//! `position` is the user's intent in pages: 5.4 is 40% of the way through the sixth page.
//! `offset` is the position egui reported last. Only user input changes `position`.
//! Motion egui makes on its own (drag release fling, edge bounce) is read back like user input.

use eframe::egui;

use crate::scrolling::pinch::PinchAnchor;

/// Share of the remaining distance closed per second. Ease-out only:
/// far targets start fast (the view reacts to the operation at once)
/// and the rate eases down as the goal approaches, with no slow
/// ease-in at the start.
const SCROLL_FAR_RATE: f32 = 32.0;
const SCROLL_NEAR_RATE: f32 = 12.0;
/// Distance over which the rate blends from near to far.
const SCROLL_NEAR_PX: f32 = 300.0;
const SCROLL_MIN_SPEED: f32 = 600.0;
const SCROLL_SNAP_PX: f32 = 0.5;
/// Kinetic glide speed (points per second) below which egui counts the glide as stopped.
const GLIDE_MIN_SPEED: f32 = 1.0;

/// Space a solid (always-visible) scroll bar allocates: an 18 pt bar
/// (egui's 6 pt default is about 1 mm on a phone, too thin to grab)
/// with 1 pt margins on both sides.
pub(crate) const SOLID_SCROLLBAR_WIDTH: f32 = 20.0;

/// The always-visible scroll bar's style, allocating
/// `SOLID_SCROLLBAR_WIDTH`.
pub(crate) fn solid_scrollbar_style() -> egui::style::ScrollStyle {
    let mut style = egui::style::ScrollStyle::solid();
    style.bar_width = 18.0;
    style.bar_inner_margin = 1.0;
    style.bar_outer_margin = 1.0;
    // The solid style's handle uses the widget background colour, which is
    // barely distinguishable from the track; the foreground colour makes
    // the current position readable at a glance.
    style.foreground_color = true;
    // No scroll-edge fade (see the global style in `app::frame`).
    style.fade.strength = 0.0;
    style
}

/// Decay-time multiplier for the glide after a touch drag (flick). egui's glide covers
/// `release velocity * decay_time`, so this scales how long the glide takes to settle.
/// Finger-tracking drags are unaffected. Tune on a device.
pub(crate) const TOUCH_FLICK_TRAVEL_MULTIPLIER: f32 = 1.4;

/// Release velocity multiplier for the app's touch flick glide (`FlickGlide`). With
/// `TOUCH_FLICK_TRAVEL_MULTIPLIER` on the decay time, the same flick travels
/// `2.5 * 1.4 = 3.5` times egui's default glide, settling faster than a longer decay
/// at a lower starting speed would.
pub(crate) const TOUCH_FLICK_VELOCITY_MULTIPLIER: f32 = 1.0;

/// Everything the scroll needs to remember between frames.
///
/// Several sources can move the view, and each frame only one of them owns the offset. In priority order (see
/// `resolve_frame_offset` in `view/scroll_frame.rs`): a pending jump or a pinch (set on the app's side, applied on
/// the next draw), the app's flick glide, an animation toward `goal`, and otherwise egui's own scrolling (drag,
/// wheel, egui's inertia). `applied` and `animated_offset` record what the app set, so the frame after can tell its
/// own moves apart from egui's. `position` is the single value the slider and page label show, and it is written
/// only by user input, by the app's own moves, or by reading back `offset` after egui moved it.
#[derive(Default)]
pub(crate) struct ScrollState {
    pub(crate) position: f32,
    pub(crate) offset: f32,
    /// Applies `position` to the layout on the next draw.
    pub(crate) pending_jump: bool,
    /// Blank frame after a jump request. egui clamps offsets against the previous layout's bounds, so the new layout is measured first.
    pub(crate) jump_delay: bool,
    /// `PdfReaderApp::layout_generation` as it was when the page area last drew. egui's clamp bounds come from that draw, so
    /// a jump may land in its own frame only while this equals the current generation (see `can_land_without_delay`).
    pub(crate) synced_layout: Option<u64>,
    /// Offset egui reported last on the axis that does not hold pages (horizontal in vertical mode, vertical in horizontal mode).
    pub(crate) cross_offset: f32,
    /// Arrow key request to set the cross-axis offset on the next draw.
    pub(crate) cross_jump: Option<f32>,
    /// Wheel or content drag moved the view, so `position` is read back from `offset`.
    pub(crate) user_scrolled: bool,
    /// The app set an offset on the last draw. Any other change to the offset came from egui (drag fling).
    pub(crate) applied: bool,
    /// Screen rect of the page area last drawn. Drags only count as content drags when they start inside it, off the pages.
    pub(crate) area_rect: Option<egui::Rect>,
    /// Moving toward `goal`.
    pub(crate) animating: bool,
    /// Page position the animation heads for. Equals `position` except while `follow_view` is set.
    pub(crate) goal: f32,
    /// Explicit main-axis offset for the animation, when it differs
    /// from the goal position's start offset (page-snap centring).
    pub(crate) goal_offset: Option<f32>,
    /// Explicit offset for a pending jump, when the jump must keep
    /// a point other than the position's start on screen (a layout
    /// resize keeping the viewport centre anchored).
    pub(crate) jump_offset: Option<f32>,
    /// Measured visible size of the scroll viewport last drawn, and
    /// whether that draw was horizontal. Scroll bars allocate space
    /// inside the panel, so this, not the panel size, is what fit
    /// and snap alignment must use.
    pub(crate) viewport_size: (f32, f32),
    pub(crate) viewport_horizontal: bool,
    /// A glide was cancelled for this navigation. The view moves on the animation's own, so `position` follows the
    /// offset until the view arrives on `goal`. Ordinary animations hold `position` at the target.
    pub(crate) follow_view: bool,
    /// Pinch zoom keeps the content under the pinch centre. Applied on the next draw, ahead of any other offset.
    pub(crate) pinch: Option<PinchAnchor>,
    /// Unclamped main-axis offset the last pinch frame asked for, in horizontal mode. Egui clamps the view to its range,
    /// and measuring the next pinch from the clamped offset would drift the anchor each frame. Taken by the next pinch step.
    pub(crate) pinch_offset: Option<f32>,
    /// Unclamped cross-axis offset of the last pinch frame, in horizontal mode. Same role as `pinch_offset`.
    pub(crate) pinch_cross: Option<f32>,
    /// Pinch centre on the previous frame, as (main, cross) pixels inside
    /// the page area. The centre's movement pans the view while pinching
    /// (two-finger slide); `None` between pinches.
    pub(crate) pinch_centre: Option<(f32, f32)>,
    /// The pending pinch came from a one-shot change (double-tap zoom, view rotation), not a live pinch
    /// gesture. A live pinch
    /// re-measures its anchor every frame, so egui's clamp against the previous layout's bounds only costs
    /// it a frame; a one-shot anchor is spent in a single application, so it is applied only once the
    /// rebuilt layout has been drawn and its bounds measured (see `apply_pinch_offset`).
    pub(crate) pinch_oneshot: bool,
    /// Cross-axis jump belonging to a one-shot pinch, released on the draw the pinch lands.
    pub(crate) deferred_cross_jump: Option<f32>,
    /// Offset the animation set on the last draw. egui may move the offset on top of it (kinetic inertia after a flick).
    /// Any such move is external: it ends the animation and `position` follows the offset.
    pub(crate) animated_offset: Option<f32>,
    /// Slider drags keep the animation running instead of cancelling it.
    pub(crate) slider_dragging: bool,
    /// The latest drag came from touch, so its release glide travels farther (see `flick_decay_time`).
    /// Set while one finger is down, cleared by a mouse press or wheel input.
    pub(crate) touch_drag: bool,
    /// A jump or animated navigation was requested since the last draw. That draw cancels any glide egui is still coasting.
    pub(crate) navigation_requested: bool,
    /// egui id of the page scroll area drawn last. The glide check reads its state; tests read the velocity through it.
    pub(crate) area_id: Option<egui::Id>,
    /// The app's own flick glide, which replaces egui's glide after a touch flick (see `FlickGlide`). Presses, wheel input,
    /// pinch and navigation end it.
    pub(crate) glide: Option<FlickGlide>,
    /// Input time until which no inertial glide may start. Set while a
    /// pinch is in progress and for `PINCH_GLIDE_BLOCK_SECS` after it, so
    /// the motion of lifting the fingers does not fling the view.
    pub(crate) glide_block_until: f64,
    /// Input time until which wheel scroll input is swallowed. Set for
    /// `DOUBLE_TAP_SCROLL_BLOCK_SECS` when a double tap/click changes
    /// the zoom, so a wheel notch already in flight does not scroll
    /// the freshly zoomed view.
    pub(crate) scroll_input_block_until: f64,
    /// A single finger was down on the last frame.
    pub(crate) touch_down: bool,
    /// The finger lifted on the last frame. egui starts its glide in that frame's draw, so the app takes it over on this one.
    pub(crate) touch_released: bool,
    /// Pointer samples (time, position) of the current drag,
    /// for the release-velocity estimate.
    pub(crate) drag_samples: Vec<(f64, egui::Pos2)>,
}

/// Release velocity from the last 100 ms of pointer samples:
/// a quadratic least-squares fit per axis (Android's
/// LeastSquaresVelocityTrackerStrategy), derivative at the
/// newest sample. `None` with fewer than three samples.
pub(crate) fn least_squares_velocity(samples: &[(f64, egui::Pos2)]) -> Option<egui::Vec2> {
    let newest = samples.last()?.0;
    let recent: Vec<&(f64, egui::Pos2)> = samples
        .iter()
        .filter(|(time, _)| newest - time <= 0.1)
        .collect();
    if recent.len() < 3 {
        return None;
    }
    // Normal equations for pos = a + b*t + c*t^2, t relative
    // to the newest sample; velocity at release is b.
    let mut sums = [0.0f64; 5];
    let mut rhs = [[0.0f64; 3]; 2];
    for (time, pos) in &recent {
        let t = time - newest;
        let powers = [1.0, t, t * t, t * t * t, t * t * t * t];
        for (sum, power) in sums.iter_mut().zip(powers) {
            *sum += power;
        }
        for (axis, value) in [pos.x as f64, pos.y as f64].into_iter().enumerate() {
            rhs[axis][0] += value;
            rhs[axis][1] += value * t;
            rhs[axis][2] += value * t * t;
        }
    }
    let matrix = [
        [sums[0], sums[1], sums[2]],
        [sums[1], sums[2], sums[3]],
        [sums[2], sums[3], sums[4]],
    ];
    let solve = |mut b: [f64; 3]| -> Option<f64> {
        let mut m = matrix;
        for col in 0..3 {
            let pivot = (col..3).max_by(|&a, &c| m[a][col].abs().total_cmp(&m[c][col].abs()))?;
            if m[pivot][col].abs() < 1e-12 {
                return None;
            }
            m.swap(col, pivot);
            b.swap(col, pivot);
            for row in col + 1..3 {
                let factor = m[row][col] / m[col][col];
                for k in col..3 {
                    m[row][k] -= factor * m[col][k];
                }
                b[row] -= factor * b[col];
            }
        }
        let mut x = [0.0; 3];
        for row in (0..3).rev() {
            x[row] = (b[row] - (row + 1..3).map(|k| m[row][k] * x[k]).sum::<f64>()) / m[row][row];
        }
        Some(x[1])
    };
    Some(egui::vec2(solve(rhs[0])? as f32, solve(rhs[1])? as f32))
}

impl ScrollState {
    /// Moves to `position` on the next draw.
    pub(crate) fn jump_to(&mut self, position: f32) {
        self.position = position;
        self.goal = position;
        self.navigation_requested = true;
        self.reapply();
    }

    /// Moves toward `position` over several frames.
    pub(crate) fn animate_to(&mut self, position: f32) {
        self.position = position;
        self.goal = position;
        self.goal_offset = None;
        self.follow_view = false;
        self.animating = true;
    }

    /// Like `animate_to`, landing on an explicit offset (the page
    /// centred in the viewport, for page-snap scrolling).
    pub(crate) fn animate_to_offset(&mut self, position: f32, offset: f32) {
        self.animate_to(position);
        self.goal_offset = Some(offset);
    }

    /// Animated navigation (TOC, search, buttons, keys). Unlike `animate_to`, it cancels a coasting glide first.
    pub(crate) fn navigate_to(&mut self, position: f32) {
        self.navigation_requested = true;
        self.animate_to(position);
    }

    /// Applies the current `position` on the next draw, for example after the layout changed.
    pub(crate) fn reapply(&mut self) {
        self.pending_jump = true;
        self.animating = false;
    }
}

/// Offset of page position `position`. `start(page)` gives each page's start offset on the active axis.
pub(crate) fn offset_at_position(
    page_count: usize,
    start: impl Fn(usize) -> f32,
    position: f32,
) -> f32 {
    if page_count == 0 {
        return 0.0;
    }
    let page = (position.max(0.0) as usize).min(page_count - 1);
    let from = start(page);
    if page + 1 == page_count {
        return from;
    }
    let share = (position - page as f32).clamp(0.0, 1.0);
    from + share * (start(page + 1) - from)
}

/// Page position at `offset`, the inverse of `offset_at_position`. Offsets outside the pages snap to the nearest end.
pub(crate) fn position_at_offset(
    page_count: usize,
    start: impl Fn(usize) -> f32,
    offset: f32,
) -> f32 {
    if page_count < 2 {
        return 0.0;
    }
    for page in 0..page_count - 1 {
        let (from, to) = (start(page), start(page + 1));
        if from != to && offset >= from.min(to) && offset <= from.max(to) {
            return page as f32 + (offset - from) / (to - from);
        }
    }
    let last = page_count - 1;
    if (offset - start(0)).abs() <= (offset - start(last)).abs() {
        0.0
    } else {
        last as f32
    }
}

/// Slider value that shows page position `position`. Right-to-left horizontal mode puts the first page at the
/// slider's right end, so the value is mirrored. `last_page` is the last page index, as a float.
pub(crate) fn slider_value_for_position(position: f32, last_page: f32, rtl: bool) -> f32 {
    if rtl { last_page - position } else { position }
}

/// Page position for a slider value, the inverse of `slider_value_for_position`. The mirror is its own inverse.
pub(crate) fn position_for_slider_value(value: f32, last_page: f32, rtl: bool) -> f32 {
    if rtl { last_page - value } else { value }
}

/// Whether egui's kinetic glide is still moving the offset at `velocity` (points per second).
pub(crate) fn is_gliding(velocity: egui::Vec2) -> bool {
    velocity.length() > GLIDE_MIN_SPEED
}

/// Whether `actual` differs from the offset the app set (`applied`) by more than rounding.
pub(crate) fn moved_from_applied(applied: f32, actual: f32) -> bool {
    (actual - applied).abs() > SCROLL_SNAP_PX
}

/// Offset one frame closer to `target`, and whether it has arrived.
pub(crate) fn animate_toward(current: f32, target: f32, dt: f32) -> (f32, bool) {
    let distance = target - current;
    if distance.abs() <= SCROLL_SNAP_PX {
        return (target, true);
    }
    (current + scroll_step(distance, dt), false)
}

/// How long after a pinch ends inertial gliding stays blocked, in seconds.
pub(crate) const PINCH_GLIDE_BLOCK_SECS: f64 = 0.1;

/// How long wheel scroll input stays swallowed after a double
/// tap/click zoom change, in seconds.
pub(crate) const DOUBLE_TAP_SCROLL_BLOCK_SECS: f64 = 0.1;

/// Whether inertial gliding is blocked at input time `now` (see
/// `ScrollState::glide_block_until`).
pub(crate) fn glide_blocked(block_until: f64, now: f64) -> bool {
    now < block_until
}

/// Glide decay time for a scroll area whose egui default is `base`. Touch drags use the longer glide.
/// Call with the egui default each frame; the multiplier is applied to `base`, never to a previous result.
pub(crate) fn flick_decay_time(base: f32, touch_drag: bool) -> f32 {
    if touch_drag {
        base * TOUCH_FLICK_TRAVEL_MULTIPLIER
    } else {
        base
    }
}

// Model of egui's glide, used only by tests to check the multiplier's effect on distance and duration.
#[cfg(test)]
/// Distance egui coasts after a release at `velocity` px/s, with the exponential decay of `decay_time` seconds.
pub(crate) fn glide_distance(velocity: f32, decay_time: f32) -> f32 {
    velocity.abs() * decay_time
}

#[cfg(test)]
/// Seconds until the glide stops: the remaining distance falls from `velocity * decay_time` to `stop_distance`.
/// Zero when the glide is shorter than `stop_distance` from the start.
pub(crate) fn glide_duration(velocity: f32, decay_time: f32, stop_distance: f32) -> f32 {
    let distance = glide_distance(velocity, decay_time);
    if distance < stop_distance || !distance.is_finite() {
        return 0.0;
    }
    decay_time * (distance / stop_distance).ln()
}

/// Offset and velocity (offset space, points per second) of one axis of `FlickGlide`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlideAxis {
    pub(crate) offset: f32,
    pub(crate) velocity: f32,
}

/// The app's glide after a touch flick. The velocity decays exponentially with `decay_time` plus a constant
/// friction (see `GLIDE_FRICTION`), and the glide stops once the remaining distance falls below `stop_distance`. The release velocity is
/// multiplied by `TOUCH_FLICK_VELOCITY_MULTIPLIER` and the decay time is `flick_decay_time(base, true)`. Each axis stops
/// alone when its offset reaches the content bound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FlickGlide {
    pub(crate) main: GlideAxis,
    pub(crate) cross: GlideAxis,
    pub(crate) decay_time: f32,
    pub(crate) stop_distance: f32,
}

impl FlickGlide {
    /// Glide from the release velocities egui captured, given in offset space. `base` is egui's default decay time.
    /// Returns `None` when neither axis would travel `stop_distance`, so there is nothing to take over.
    pub(crate) fn start(
        main_velocity: f32,
        cross_velocity: f32,
        main_offset: f32,
        cross_offset: f32,
        base: f32,
        stop_distance: f32,
    ) -> Option<Self> {
        let (main_velocity, cross_velocity) = snap_glide_direction(main_velocity, cross_velocity);
        let decay_time = flick_decay_time(base, true);
        let axis = |offset: f32, velocity: f32| {
            let velocity = if (velocity * decay_time).abs() < stop_distance {
                0.0
            } else {
                velocity * TOUCH_FLICK_VELOCITY_MULTIPLIER
            };
            GlideAxis { offset, velocity }
        };
        let glide = FlickGlide {
            main: axis(main_offset, main_velocity),
            cross: axis(cross_offset, cross_velocity),
            decay_time,
            stop_distance,
        };
        glide.is_running().then_some(glide)
    }

    /// Whether either axis is still moving.
    pub(crate) fn is_running(&self) -> bool {
        self.main.velocity != 0.0 || self.cross.velocity != 0.0
    }

    /// Advances both axes by `dt` seconds. `main_bounds` and `cross_bounds` are the (min, max) offsets of each axis.
    pub(crate) fn step(&mut self, dt: f32, main_bounds: (f32, f32), cross_bounds: (f32, f32)) {
        let (decay_time, stop) = (self.decay_time, self.stop_distance);
        self.main = step_glide_axis(self.main, dt, decay_time, stop, main_bounds);
        self.cross = step_glide_axis(self.cross, dt, decay_time, stop, cross_bounds);
        // Only for the push-back of an overhang: while the
        // cross offset sticks out beyond its bounds and the
        // glide along the reading direction is fast, pull it
        // back to the nearer bound, unconstrained by the
        // 8-direction snap. Inside the bounds the snap
        // constrains the glide as before, at any zoom.
        if self.main.velocity.abs() >= GLIDE_SNAP_MIN_SPEED
            && (self.cross.offset < cross_bounds.0 || self.cross.offset > cross_bounds.1)
        {
            let target = if (self.cross.offset - cross_bounds.0).abs()
                <= (self.cross.offset - cross_bounds.1).abs()
            {
                cross_bounds.0
            } else {
                cross_bounds.1
            };
            let pull = 1.0 - (-dt * 6.0).exp();
            self.cross.offset += (target - self.cross.offset) * pull;
            self.cross.velocity *= 1.0 - pull;
            if (self.cross.offset - target).abs() < 0.5 {
                self.cross.offset = target;
                self.cross.velocity = 0.0;
            }
        }
    }
}

/// Release speed (points per second) at or above which the glide direction is
/// constrained to 45-degree steps. Below it the flick keeps its free direction.
pub(crate) const GLIDE_SNAP_MIN_SPEED: f32 = 800.0;

/// Constrains a fast glide's direction to the nearest 45 degrees, keeping its
/// speed: a flick at 20 degrees glides straight along the nearer axis instead
/// of drifting diagonally across pages. Slower glides are returned unchanged.
pub(crate) fn snap_glide_direction(main_velocity: f32, cross_velocity: f32) -> (f32, f32) {
    let speed = main_velocity.hypot(cross_velocity);
    if !speed.is_finite() || speed < GLIDE_SNAP_MIN_SPEED {
        return (main_velocity, cross_velocity);
    }
    let step = std::f32::consts::FRAC_PI_4;
    let angle = (cross_velocity.atan2(main_velocity) / step).round() * step;
    (speed * angle.cos(), speed * angle.sin())
}

/// Constant friction deceleration (points per second squared) added to the
/// glide's exponential decay. At high speed the exponential term dominates,
/// so fast glides feel unchanged; at low speed the constant term takes over
/// and the glide settles promptly instead of creeping along an exponential
/// tail. It dominates below `GLIDE_FRICTION * decay_time` points per second.
pub(crate) const GLIDE_FRICTION: f32 = 250.0;

/// Total distance an axis at `speed` still travels under exponential decay
/// plus [`GLIDE_FRICTION`]: `tau*v - a*tau^2*ln(1 + v/(a*tau))`.
fn glide_remaining_distance(speed: f32, decay_time: f32) -> f32 {
    let a_tau = GLIDE_FRICTION * decay_time;
    decay_time * speed - a_tau * decay_time * (1.0 + speed / a_tau).ln()
}

/// One frame of one axis, integrating `dv/dt = -v/decay_time - GLIDE_FRICTION`
/// exactly. Hitting a bound clamps the offset and stops the axis.
fn step_glide_axis(
    axis: GlideAxis,
    dt: f32,
    decay_time: f32,
    stop_distance: f32,
    (min, max): (f32, f32),
) -> GlideAxis {
    let speed = axis.velocity.abs();
    let remaining = glide_remaining_distance(speed, decay_time);
    if axis.velocity == 0.0 || remaining < stop_distance || !remaining.is_finite() {
        return GlideAxis {
            velocity: 0.0,
            ..axis
        };
    }
    let sign = axis.velocity.signum();
    // Friction grows as the speed falls below 150 pt/s, up to four
    // times at rest, so the glide converges promptly instead of
    // creeping. Integrated in fixed substeps so the distance does
    // not depend on the frame rate.
    let mut offset = axis.offset;
    let mut speed = speed;
    let mut left = dt;
    while left > 0.0 && speed > 0.0 {
        let h = left.min(1.0 / 600.0);
        left -= h;
        // Wet-glass friction: the decay blends by current speed
        // (linearly), so at high speed the glide coasts, and as it
        // slows the effective decay shrinks and friction bites,
        // settling crisply. Friction itself also grows below
        // 150 pt/s, up to four times at rest.
        let blend = speed / (speed + 1500.0);
        let tau = decay_time * (0.1 + 0.9 * blend);
        let friction = GLIDE_FRICTION
            * if speed < 150.0 {
                1.0 + 3.0 * (1.0 - speed / 150.0)
            } else {
                1.0
            };
        let a_tau = friction * tau;
        let t_stop = tau * (1.0 + speed / a_tau).ln();
        if h >= t_stop {
            offset += sign * glide_remaining_distance(speed, tau);
            speed = 0.0;
        } else {
            let keep = (-h / tau).exp();
            offset += sign * ((speed + a_tau) * tau * (1.0 - keep) - a_tau * h);
            speed = ((speed + a_tau) * keep - a_tau).max(0.0);
        }
        if offset < min || offset > max {
            return GlideAxis {
                offset: offset.clamp(min, max),
                velocity: 0.0,
            };
        }
    }
    GlideAxis {
        offset,
        velocity: sign * speed,
    }
}

/// Whether the latest drag came from touch. A finger down means touch. Otherwise a mouse press or wheel input means
/// mouse, and with neither the previous answer holds, so a pause between gestures keeps the touch glide setting.
pub(crate) fn next_touch_drag(previous: bool, touching: bool, mouse: bool) -> bool {
    if touching {
        true
    } else if mouse {
        false
    } else {
        previous
    }
}

/// Signed scroll movement for one frame toward a goal `distance` px away.
/// Ease-out: the step is largest at the start and shrinks with the
/// remaining distance; every frame moves at least `SCROLL_MIN_SPEED * dt`.
/// The result never overshoots the goal.
fn scroll_step(distance: f32, dt: f32) -> f32 {
    let remaining = distance.abs();
    let rate = SCROLL_FAR_RATE
        + (SCROLL_NEAR_RATE - SCROLL_FAR_RATE) * (-remaining / SCROLL_NEAR_PX).exp();
    let share = 1.0 - (-rate * dt).exp();
    let step = (remaining * share)
        .max(SCROLL_MIN_SPEED * dt)
        .min(remaining);
    step.copysign(distance)
}

#[cfg(test)]
mod tests;
