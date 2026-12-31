//! Pinch zoom on touch screens: zoom factor and anchor math.
//!
//! A pinch keeps the content under the pinch centre where it was. The main scroll axis is anchored in page positions
//! (see `scroll.rs`), so it stays exact across layout changes. The cross axis is anchored in content coordinates,
//! which depend on how pages are placed on that axis (centered in vertical mode, below a label row in horizontal mode).

use crate::view::clamp_zoom_to_percent_range;

/// Pinch request that the scroll code applies on the next draw.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PinchAnchor {
    /// Page position of the content under the pinch centre, measured before the zoom.
    pub(crate) position: f32,
    /// Distance from the start of the view to the pinch centre on the main axis.
    pub(crate) main_px: f32,
}

/// Zoom after one pinch step, bounded to the percent range for `true_size_zoom` (see `clamp_zoom_to_percent_range`).
/// `delta` is egui's per-frame factor, where 1.0 means no change. Factors that are not finite and positive are ignored.
pub(crate) fn pinched_zoom(zoom: f32, delta: f32, true_size_zoom: f32) -> f32 {
    if !(delta.is_finite() && delta > 0.0) {
        return zoom;
    }
    clamp_zoom_to_percent_range(zoom * delta, true_size_zoom)
}

/// Cross-axis content coordinate after a page width change in vertical mode.
/// Pages are centered in `max(view, width)`, so the page share across the width is what stays fixed.
pub(crate) fn centered_point_after_resize(
    point: f32,
    view: f32,
    old_width: f32,
    new_width: f32,
) -> f32 {
    if old_width <= 0.0 || new_width <= 0.0 {
        return point;
    }
    let old_origin = (view.max(old_width) - old_width) * 0.5;
    let share = (point - old_origin) / old_width;
    let new_origin = (view.max(new_width) - new_width) * 0.5;
    new_origin + share * new_width
}

/// Content coordinate after scaling the content about `origin` by `ratio`.
/// Horizontal mode scales page heights about the label row, so the label row stays fixed.
pub(crate) fn scaled_point(point: f32, origin: f32, ratio: f32) -> f32 {
    origin + (point - origin) * ratio
}

/// Page position of content at `offset`, extended past both ends of the page list.
///
/// `scroll::position_at_offset` snaps offsets outside the pages to 0 or the last page. That loses the part of the
/// content beyond the end that the pinch centre is on, so the restored offset drifts each frame. Horizontal RTL puts
/// page 0 at the high-offset end, where the view's clamped maximum can reach past page 0's start, so this happens there.
/// Beyond an end, the nearest page step continues linearly, so `anchor_offset` inverts this exactly.
pub(crate) fn anchor_position(page_count: usize, start: impl Fn(usize) -> f32, offset: f32) -> f32 {
    if page_count < 2 {
        return 0.0;
    }
    let last = page_count - 1;
    let first_step = start(1) - start(0);
    if first_step != 0.0 {
        let t = (offset - start(0)) / first_step;
        if t < 0.0 {
            return t;
        }
    }
    let last_step = start(last) - start(last - 1);
    if last_step != 0.0 {
        let t = (offset - start(last - 1)) / last_step;
        if t > 1.0 {
            return (last - 1) as f32 + t;
        }
    }
    crate::scrolling::state::position_at_offset(page_count, start, offset)
}

/// Scroll offset for `position`, the inverse of `anchor_position`. Positions past either end continue the nearest page step.
pub(crate) fn anchor_offset(page_count: usize, start: impl Fn(usize) -> f32, position: f32) -> f32 {
    if page_count < 2 {
        return start(0);
    }
    let last = page_count - 1;
    if position < 0.0 {
        return start(0) + position * (start(1) - start(0));
    }
    if position > last as f32 {
        return start(last) + (position - last as f32) * (start(last) - start(last - 1));
    }
    crate::scrolling::state::offset_at_position(page_count, start, position)
}

/// Offset that puts `point_after` under the view distance `anchor_px`.
pub(crate) fn offset_keeping_anchor(point_after: f32, anchor_px: f32) -> f32 {
    point_after - anchor_px
}

#[cfg(test)]
mod tests;
