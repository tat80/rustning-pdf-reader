//! The per-frame scroll state machine. Each frame one source owns the offset: a pending jump, a pinch, the app's
//! flick glide, an animation, or egui itself. This module decides which, and syncs `position` afterwards.
//! The fields it reads and writes are documented on `scroll::ScrollState`.

use eframe::egui;

use super::split_main_cross;
use crate::app::PdfReaderApp;
use crate::scrolling::pinch::offset_keeping_anchor;
use crate::scrolling::state::{
    FlickGlide, animate_toward, is_gliding, moved_from_applied, next_touch_drag,
};
use crate::text::selection::selection_owns_drag;

impl PdfReaderApp {
    /// Called after the scroll area with the offset egui settled on this frame. egui moves the offset (drag, wheel,
    /// kinetic inertia) after the viewport was read, so those changes only show up here. They sync `position` in the
    /// same frame. Motion on top of an animation step ends the animation, so the flick takes over.
    pub(super) fn settle_scroll_frame(&mut self, settled: f32) {
        if self.scroll.jump_delay {
            return;
        }
        match self.scroll.animated_offset {
            Some(set) => {
                if !moved_from_applied(set, settled) {
                    return;
                }
                self.scroll.animating = false;
            }
            None => {
                if self.scroll.applied || settled == self.scroll.offset {
                    return;
                }
            }
        }
        self.scroll.offset = settled;
        self.scroll.position = self.position_of_offset(settled);
    }

    /// Stops a coasting glide before a jump or animated navigation, either egui's or the app's flick glide (`glide`).
    /// egui keeps the glide velocity in its area state, with
    /// no public setter, but a default area state has zero velocity. Storing one clears both axes' offsets, so the cross
    /// offset is kept by setting `cross_jump` for this frame. The navigation then runs as an animation from where the
    /// glide was, and `position` follows the view until it lands, so the slider stays with the view. A jump that was
    /// pending as an instant jump (`jump_to`) is turned into this animation too. Does nothing when no glide is running.
    fn cancel_glide_for_navigation(&mut self, ctx: &egui::Context, area_id: egui::Id) {
        // The app's glide has no egui velocity, so it is checked on its own.
        let app_gliding = self.scroll.glide.take().is_some();
        let egui_gliding = egui::scroll_area::State::load(ctx, area_id)
            .is_some_and(|state| is_gliding(state.velocity()));
        if !app_gliding && !egui_gliding {
            return;
        }
        egui::scroll_area::State::default().store(ctx, area_id);
        self.scroll
            .cross_jump
            .get_or_insert(self.scroll.cross_offset);
        self.scroll.pending_jump = false;
        self.scroll.jump_delay = false;
        self.scroll.animating = true;
        self.scroll.follow_view = true;
    }

    /// Takes over egui's glide after a touch flick. egui has stored the release velocity in the area's state by now
    /// (`velocity()`), so the app reads it and clears egui's glide. From here the app sets both offsets each frame
    /// (`step_flick_glide`). Nothing changes when the release is too slow to travel.
    fn start_flick_glide(
        &mut self,
        ctx: &egui::Context,
        area_id: egui::Id,
        kinetic: egui::style::KineticScrollStyle,
        max_offset: f32,
    ) {
        if crate::scrolling::state::glide_blocked(
            self.scroll.glide_block_until,
            ctx.input(|input| input.time),
        ) {
            // egui's own kinetic glide is already starved by the near-zero
            // decay time during the block (see `kinetic_decay_time`), which
            // also decays its stored velocity away; clearing its state here
            // would reset the offset the app is not otherwise applying.
            return;
        }
        let Some(state) = egui::scroll_area::State::load(ctx, area_id) else {
            return;
        };
        // Android-style estimate from the drag samples; the
        // offset moves opposite the pointer. Falls back to
        // egui's velocity when there are too few samples.
        let velocity = crate::scrolling::state::least_squares_velocity(&self.scroll.drag_samples)
            .map(|pointer| -pointer)
            .unwrap_or_else(|| state.velocity());
        let (main_velocity, cross_velocity) =
            split_main_cross(self.scroll_mode, velocity.x, velocity.y);
        // A cross-axis flick is ordinary scrolling: page-unit
        // snapping applies only to main-axis flicks. A slow release
        // always snaps, though: near-zero velocities are noise, and
        // excluding them left dead positions between pages where
        // nothing snapped.
        if self.page_snap_scroll
            && self.page_fits_scroll_direction()
            && (cross_velocity.abs() <= main_velocity.abs() || cross_velocity.abs() < 150.0)
        {
            // Page-unit scrolling: a flick at or above the threshold
            // turns to the next/previous page whole; a slower release
            // settles on the nearest page, never halfway.
            const FLICK_PAGE_TURN_SPEED: f32 = 150.0;
            // Decide from the page whose head offset is nearest
            // the current offset: the snap anchor is the page
            // head, like ordinary navigation.
            let last_page = self.page_sizes.len().saturating_sub(1);
            // Every page is a candidate: a guess window around
            // the position excluded the end page when the
            // left-edge position read past it, which is exactly
            // the pushed-back case.
            let base = (0..=last_page)
                .min_by(|a, b| {
                    let da =
                        (self.page_start(*a).clamp(0.0, max_offset) - self.scroll.offset).abs();
                    let db =
                        (self.page_start(*b).clamp(0.0, max_offset) - self.scroll.offset).abs();
                    da.total_cmp(&db)
                })
                .unwrap_or(0) as f32;
            let ahead = self.position_of_offset(self.scroll.offset + main_velocity * 0.1);
            let forward = ahead > self.scroll.position;
            let target = if main_velocity.abs() >= FLICK_PAGE_TURN_SPEED {
                if forward { base + 1.0 } else { base - 1.0 }
            } else {
                base
            };
            let last = self.page_sizes.len().saturating_sub(1) as f32;
            // Past either end, the destination is the end page
            // itself: a flick beyond the last page lands back on
            // it, never further and never wraps.
            let target = target.clamp(0.0, last);
            self.step_anchor = None;
            egui::scroll_area::State::default().store(ctx, area_id);
            // Clearing egui's state zeroes both offsets; the page
            // turn must not move the cross axis, only stop it.
            self.scroll.cross_jump = Some(self.scroll.cross_offset);
            self.scroll.glide = None;
            // Ordinary scrolling clamps the offset to the
            // scroll range, pulling the view back at the
            // content end. When that clamp would engage on
            // the snap anchor (the raw centred offset lies
            // outside the range, however many pages fit on
            // screen), land at the scroll end instead of the
            // clamped anchor.
            let raw = self.page_start(target as usize);
            let centred = if raw < 0.0 {
                0.0
            } else if raw > max_offset {
                max_offset
            } else {
                raw
            };
            // While landed at the RTL first page's scroll end,
            // the label reads 1: the left-edge position there
            // names a later page, which reads as never having
            // entered the first page. Manual scrolling clears
            // the anchor and the label follows the centre again.
            // RTL first page only; no other mode or end.
            if target == 0.0 && self.horizontal_rtl() && centred == max_offset {
                self.step_anchor = Some(0);
                self.current_page = 0;
                if !self.page_input_focused {
                    self.page_input = "1".to_string();
                }
            }
            self.scroll.animate_to_offset(target, centred);
            return;
        }
        let glide = FlickGlide::start(
            main_velocity,
            cross_velocity,
            self.scroll.offset,
            self.scroll.cross_offset,
            kinetic.decay_time,
            kinetic.stop_distance,
        );
        let Some(glide) = glide else {
            return;
        };
        // A flick moves the view by hand; stepping afterwards resumes
        // from the label.
        self.step_anchor = None;
        egui::scroll_area::State::default().store(ctx, area_id);
        self.scroll.glide = Some(glide);
        self.scroll.animating = false;
    }

    /// Moves the app's flick glide one frame. Returns the main offset to apply. The cross offset goes through
    /// `cross_jump`, and the slider follows the main offset. The last frame still applies the offsets, then the glide ends.
    fn step_flick_glide(&mut self, ctx: &egui::Context, max_offset: f32) -> Option<f32> {
        if self.scroll.animating {
            // Cross-axis glide running beside a page-unit turn: the
            // animation owns the main axis, the glide the cross axis.
            let max_cross = self.max_cross_offset();
            let dt = frame_dt(ctx);
            let glide = self.scroll.glide.as_mut()?;
            glide.step(dt, (0.0, max_offset), (0.0, max_cross));
            let cross = glide.cross.offset;
            if glide.is_running() {
                ctx.request_repaint();
            } else {
                self.scroll.glide = None;
            }
            self.scroll.cross_jump = Some(cross);
            let offset = self.step_animation(ctx, max_offset);
            // Keep the glide's main offset with the animation: if the
            // cross glide outlasts the page turn, its next step would
            // otherwise reapply the release offset and pull the view
            // off the snapped page.
            if let (Some(glide), Some(offset)) = (self.scroll.glide.as_mut(), offset) {
                glide.main.offset = offset;
            }
            return offset;
        }
        let max_cross = self.max_cross_offset();
        let dt = frame_dt(ctx);
        let glide = self.scroll.glide.as_mut()?;
        glide.step(dt, (0.0, max_offset), (0.0, max_cross));
        let (offset, cross) = (glide.main.offset, glide.cross.offset);
        if glide.is_running() {
            ctx.request_repaint();
        } else {
            self.scroll.glide = None;
        }
        self.scroll.cross_jump = Some(cross);
        self.scroll.position = self.position_of_offset(offset);
        self.history.note_manual_scroll(self.scroll.position);
        self.scroll.applied = true;
        self.scroll.animated_offset = Some(offset);
        Some(offset)
    }

    /// Pointer motion made before this frame's press, as egui sees it. egui drags by `pointer.delta()`, which runs from
    /// the previous frame's pointer position, so a press that arrives in the same frame as a move includes that move in
    /// its drag. Only a press that starts a content drag counts. Zero otherwise.
    fn pre_press_motion(&self, ctx: &egui::Context) -> egui::Vec2 {
        let toolbar_rect = self.toolbar_rect;
        let area_rect = self.scroll.area_rect;
        let page_rects = &self.page_rects;
        let selection_mode = self.text_selection_mode;
        let long_press_fired = self.long_press.is_fired();
        let handle_grabbed = self.selection_handle_grabbed();
        ctx.input(|input| {
            if !input.pointer.primary_pressed() || input.multi_touch().is_some() {
                return egui::Vec2::ZERO;
            }
            let (Some(origin), Some(latest)) =
                (input.pointer.press_origin(), input.pointer.latest_pos())
            else {
                return egui::Vec2::ZERO;
            };
            let origin_on_page = !toolbar_rect.is_some_and(|rect| rect.contains(origin))
                && page_rects.values().any(|rect| rect.contains(origin));
            let on_content = area_rect.is_some_and(|rect| rect.contains(origin))
                && !toolbar_rect.is_some_and(|rect| rect.contains(origin));
            if !on_content
                || selection_owns_drag(
                    selection_mode,
                    long_press_fired,
                    handle_grabbed,
                    origin_on_page,
                )
            {
                return egui::Vec2::ZERO;
            }
            // delta = latest - previous; the part after the press is latest - origin.
            input.pointer.delta() - (latest - origin)
        })
    }

    /// Returns the scroll offset to apply this frame. Wraps `resolve_frame_offset` and cancels the pre-press
    /// motion (see `pre_press_motion`): the offset is set ahead of egui's drag by that motion, so the drag leaves the
    /// view where it was and follows the pointer from the press.
    pub(super) fn scroll_offset_for_frame(
        &mut self,
        ctx: &egui::Context,
        area_id: egui::Id,
        max_offset: f32,
        kinetic: egui::style::KineticScrollStyle,
    ) -> Option<f32> {
        let pre = self.pre_press_motion(ctx);
        let offset = self.resolve_frame_offset(ctx, area_id, max_offset, kinetic);
        // The blank frame after a jump must stay blank.
        if pre == egui::Vec2::ZERO || self.scroll.jump_delay {
            return offset;
        }
        let (main_pre, cross_pre) = split_main_cross(self.scroll_mode, pre.x, pre.y);
        let cross = self.scroll.cross_jump.unwrap_or(self.scroll.cross_offset) + cross_pre;
        self.scroll.cross_jump = Some(cross);
        // The offset egui drags from is not one the app animated or the glide stepped, so it is not `applied`.
        self.scroll.applied = false;
        self.scroll.animated_offset = None;
        Some(offset.unwrap_or(self.scroll.offset) + main_pre)
    }

    /// The app's scroll for this frame: the offset to apply, or `None` to leave egui's own position alone.
    /// The phases run in priority order. A pending jump beats a pinch, a pinch beats the glide and animation, and user
    /// input ends any of them. Each phase returns early once it has decided the frame.
    fn resolve_frame_offset(
        &mut self,
        ctx: &egui::Context,
        area_id: egui::Id,
        max_offset: f32,
        kinetic: egui::style::KineticScrollStyle,
    ) -> Option<f32> {
        // Chooses the release glide length for this frame (see `flick_decay_time`). Set before the scroll area reads it.
        // Only a single finger counts as a drag; a pinch's second finger and any wheel input end the touch glide.
        // While pinching, and briefly after, no inertial glide may start:
        // the fingers' lifting motion would otherwise fling the view.
        if ctx.input(|input| input.multi_touch().is_some()) {
            let now = ctx.input(|input| input.time);
            self.scroll.glide_block_until = now + crate::scrolling::state::PINCH_GLIDE_BLOCK_SECS;
            self.scroll.glide = None;
        }
        // Mouse drags behave exactly like touch flicks: same
        // release velocity, decay and page snapping.
        let touching = drag_down(ctx);
        let mouse = ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::MouseWheel { .. }))
        });
        self.scroll.touch_drag = next_touch_drag(self.scroll.touch_drag, touching, mouse);
        if touching && !self.text_selection_mode {
            let (now, pos) = ctx.input(|input| (input.time, input.pointer.interact_pos()));
            if let Some(pos) = pos {
                if self
                    .scroll
                    .drag_samples
                    .last()
                    .is_none_or(|(time, _)| now - time > 0.1)
                {
                    self.scroll.drag_samples.clear();
                }
                self.scroll.drag_samples.push((now, pos));
                self.scroll
                    .drag_samples
                    .retain(|(time, _)| now - time <= 0.1);
            }
        }
        self.scroll.applied = false;
        self.scroll.animated_offset = None;
        // The finger lifted on the previous frame, so egui started its glide in that frame's draw. Take it over now.
        let released = std::mem::take(&mut self.scroll.touch_released);
        self.scroll.touch_released = self.scroll.touch_down && !touching;
        self.scroll.touch_down = touching;
        if std::mem::take(&mut self.scroll.navigation_requested) {
            self.cancel_glide_for_navigation(ctx, area_id);
        }
        if let FrameStep::Done(offset) = self.apply_pending_jump(ctx, max_offset) {
            return offset;
        }
        if let FrameStep::Done(offset) = self.apply_pinch_offset(ctx, max_offset) {
            return offset;
        }
        // Middle-button drag grabs and scrolls even in text
        // selection mode, where the primary button selects.
        let middle_delta = ctx.input(|input| {
            if input.pointer.button_down(egui::PointerButton::Middle) {
                input.pointer.delta()
            } else {
                egui::Vec2::ZERO
            }
        });
        if middle_delta != egui::Vec2::ZERO {
            self.scroll.glide = None;
            self.scroll.animating = false;
            self.scroll.user_scrolled = true;
            let (main_delta, cross_delta) =
                split_main_cross(self.scroll_mode, middle_delta.x, middle_delta.y);
            let offset = (self.scroll.offset - main_delta).clamp(0.0, max_offset);
            let cross =
                (self.scroll.cross_offset - cross_delta).clamp(0.0, self.max_cross_offset());
            self.scroll.cross_jump = Some(cross);
            self.scroll.position = self.position_of_offset(offset);
            self.history.note_manual_scroll(self.scroll.position);
            self.scroll.applied = true;
            self.scroll.animated_offset = Some(offset);
            return Some(offset);
        }
        let input = self.read_scroll_input(ctx);
        if let FrameStep::Done(offset) = self.yield_to_user_scroll(input) {
            return offset;
        }
        // Only a release that is not followed by a new press starts the glide.
        if released && !input.pressed && self.scroll.touch_drag {
            self.start_flick_glide(ctx, area_id, kinetic, max_offset);
        }
        if self.scroll.glide.is_some() {
            return self.step_flick_glide(ctx, max_offset);
        }
        self.step_animation(ctx, max_offset)
    }

    /// Completes a jump requested with `pending_jump`. A jump whose target can be measured now lands in this frame. Otherwise
    /// it waits one blank frame (`jump_delay`) while the new layout is measured, then lands on `position`.
    fn apply_pending_jump(&mut self, ctx: &egui::Context, max_offset: f32) -> FrameStep {
        if !self.scroll.pending_jump {
            return FrameStep::Pass;
        }
        self.scroll.glide = None;
        let target = self
            .scroll
            .jump_offset
            .take()
            .unwrap_or_else(|| self.offset_of_position(self.scroll.position));
        if !self.scroll.jump_delay && !self.can_land_without_delay(target, max_offset) {
            self.scroll.jump_delay = true;
            ctx.request_repaint();
            return FrameStep::Done(None);
        }
        self.scroll.jump_delay = false;
        self.scroll.pending_jump = false;
        self.scroll.animating = false;
        let offset = target.clamp(0.0, max_offset);
        self.scroll.offset = offset;
        self.scroll.applied = true;
        FrameStep::Done(Some(offset))
    }

    /// Whether a jump can land in the frame it is applied, skipping the blank frame. egui clamps against the bounds the
    /// page area measured on its last draw, so that draw must have been of the current layout (`synced_layout`). Both
    /// axes must also be inside the current bounds: the main target offset and any pending cross jump.
    fn can_land_without_delay(&self, target: f32, max_offset: f32) -> bool {
        if self.scroll.synced_layout != Some(self.layout_generation) {
            return false;
        }
        let main_in_range = (0.0..=max_offset).contains(&target);
        let cross_in_range = self
            .scroll
            .cross_jump
            .is_none_or(|cross| (0.0..=self.max_cross_offset()).contains(&cross));
        main_in_range && cross_in_range
    }

    /// Sets the offset that keeps the content under the pinch centre (see `pinch_zoom_step`).
    fn apply_pinch_offset(&mut self, ctx: &egui::Context, max_offset: f32) -> FrameStep {
        let Some(pinch) = self.scroll.pinch.take() else {
            return FrameStep::Pass;
        };
        if self.scroll.pinch_oneshot && self.scroll.synced_layout != Some(self.layout_generation) {
            // A one-shot zoom (double tap) rebuilt the layout in a single step, and egui still
            // clamps offsets against the bounds of the layout it last drew. Deep in a document
            // the intended offset lies past those bounds and would be cut short, landing the
            // view too far back — more, the deeper the page. A live pinch survives this by
            // re-measuring its anchor every frame; a one-shot anchor cannot, so it waits one
            // draw. That waiting frame is blank (`jump_delay`): showing the new layout at
            // egui's own offset would flash a different page for one frame.
            self.scroll.pinch = Some(pinch);
            self.scroll.jump_delay = true;
            ctx.request_repaint();
            return FrameStep::Done(None);
        }
        self.scroll.pinch_oneshot = false;
        self.scroll.jump_delay = false;
        self.zoom_preview = None;
        if let Some(cross) = self.scroll.deferred_cross_jump.take() {
            self.scroll.cross_jump = Some(cross);
        }
        self.scroll.glide = None;
        let intended = offset_keeping_anchor(
            self.anchor_offset_of_position(pinch.position),
            pinch.main_px,
        );
        let offset = intended.clamp(0.0, max_offset);
        // The anchor is the intended position in both modes. Deriving
        // it from the clamped offset would turn the clamp into drift.
        // The next pinch measures from the intended offset while the
        // view is held at an edge (see `pinch_zoom_step`).
        self.scroll.pinch_offset = Some(intended);
        self.scroll.position = pinch.position;
        self.scroll.animating = false;
        self.scroll.offset = offset;
        self.scroll.applied = true;
        FrameStep::Done(Some(offset))
    }

    /// Reads this frame's pointer and wheel input against last frame's layout. A drag only counts as a scroll of the
    /// content, not of the toolbar, and not when a selection gesture owns it (see `selection_owns_drag`).
    fn read_scroll_input(&self, ctx: &egui::Context) -> ScrollInput {
        // The page rects are those of the previous frame, which is what the press was on.
        let area_rect = self.scroll.area_rect;
        let page_rects = &self.page_rects;
        let toolbar_rect = self.toolbar_rect;
        let selection_mode = self.text_selection_mode;
        let long_press_fired = self.long_press.is_fired();
        let handle_grabbed = self.selection_handle_grabbed();
        ctx.input(|input| {
            let origin = input.pointer.press_origin();
            // A press on the overlay toolbar is never a page gesture, even where the toolbar covers a page.
            let origin_on_page = origin.is_some_and(|origin| {
                !toolbar_rect.is_some_and(|rect| rect.contains(origin))
                    && page_rects.values().any(|rect| rect.contains(origin))
            });
            let owned = selection_owns_drag(
                selection_mode,
                long_press_fired,
                handle_grabbed,
                origin_on_page,
            );
            // With two fingers down, the pointer's drag is the pinch, not a scroll.
            let pinching = input.multi_touch().is_some();
            let scroll_drag = input.pointer.is_decidedly_dragging()
                && !owned
                && !pinching
                && origin.is_some_and(|origin| {
                    area_rect.is_some_and(|rect| rect.contains(origin))
                        && !toolbar_rect.is_some_and(|rect| rect.contains(origin))
                });
            ScrollInput {
                wheel: input.smooth_scroll_delta != egui::Vec2::ZERO,
                dragging: scroll_drag,
                pressed: input.any_touches() || input.pointer.any_pressed(),
            }
        })
    }

    /// User scrolling by wheel or by dragging the content takes over from the animation and the glide. Slider drags
    /// do not: they keep the animation running toward the slider position.
    fn yield_to_user_scroll(&mut self, input: ScrollInput) -> FrameStep {
        // A new press or wheel input ends the flick glide at once. Presses alone leave an ordinary animation running.
        if input.wheel || input.pressed {
            self.scroll.glide = None;
        }
        if input.wheel || (input.dragging && !self.scroll.slider_dragging) {
            self.scroll.glide = None;
            self.scroll.animating = false;
            self.scroll.user_scrolled = true;
            return FrameStep::Done(None);
        }
        FrameStep::Pass
    }

    /// Moves an animated navigation one frame toward `scroll.goal`. Returns `None` when no animation is running.
    fn step_animation(&mut self, ctx: &egui::Context, max_offset: f32) -> Option<f32> {
        if !self.scroll.animating {
            return None;
        }
        let target = self
            .scroll
            .goal_offset
            .unwrap_or_else(|| self.offset_of_position(self.scroll.goal))
            .clamp(0.0, max_offset);
        let (offset, arrived) = animate_toward(self.scroll.offset, target, frame_dt(ctx));
        self.scroll.animating = !arrived;
        if arrived {
            self.scroll.goal_offset = None;
        }
        if self.scroll.follow_view {
            // The view moves on its own after a cancelled glide, so the slider follows it until the jump lands.
            if arrived {
                self.scroll.follow_view = false;
                self.scroll.position = self.scroll.goal;
            } else {
                self.scroll.position = self.position_of_offset(offset);
            }
        }
        if !arrived {
            ctx.request_repaint();
        }
        self.scroll.applied = true;
        self.scroll.animated_offset = Some(offset);
        Some(offset)
    }
}

/// Seconds since the previous frame. Capped at 0.1 so one long frame does not make a glide or animation jump.
fn frame_dt(ctx: &egui::Context) -> f32 {
    ctx.input(|input| input.stable_dt).min(0.1)
}

/// Whether a drag is down: one finger or the primary mouse button.
/// A second finger means a pinch, which is not a drag.
fn drag_down(ctx: &egui::Context) -> bool {
    ctx.input(|input| {
        input.multi_touch().is_none() && (input.any_touches() || input.pointer.primary_down())
    })
}

/// Outcome of one phase of `resolve_frame_offset`. `Done` ends the frame with that offset (`None` leaves egui's
/// own position). `Pass` lets the next phase decide.
#[derive(Clone, Copy)]
enum FrameStep {
    Pass,
    Done(Option<f32>),
}

/// What this frame's pointer and wheel input asks of the scroll.
#[derive(Clone, Copy)]
struct ScrollInput {
    /// Smooth wheel or trackpad scrolling this frame.
    wheel: bool,
    /// A drag that scrolls the content (not a selection gesture, toolbar drag, or pinch).
    dragging: bool,
    /// A finger or pointer button is down.
    pressed: bool,
}
