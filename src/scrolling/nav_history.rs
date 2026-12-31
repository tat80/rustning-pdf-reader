//! Back and forward history for deliberate jumps (TOC, links, page number, search, Home/End).
//!
//! The history is a list of jump points with a current index, like a browser's
//! session history. A jump registers its origin and destination as points and
//! makes the destination current; back and forward move the index by one and
//! jump to that point. Points are fixed when registered: scrolling by hand
//! after landing does not move them, so forward returns to the destination
//! that was jumped to, not to wherever the reader later scrolled. A jump made
//! after going back truncates the points ahead, starting a new branch.
//!
//! Points are scroll positions in pages, as `scroll::ScrollState::position`
//! holds them. Plain scrolling and the page-step buttons never record.

/// Most jump points kept. Once full, the oldest point is dropped.
pub(crate) const HISTORY_LIMIT: usize = 100;

/// Positions closer than this count as the same point, so a jump made from
/// where the previous one landed does not register the origin twice.
const SAME_POINT_EPSILON: f32 = 0.001;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct NavHistory {
    /// Registered jump points, oldest first.
    points: Vec<f32>,
    /// Index of the point the reader is currently at, once any jump has
    /// been registered.
    current: Option<usize>,
    /// The reader has scrolled by hand away from the current point. The
    /// first back press then returns to the current point instead of
    /// moving the index, re-entering the history where it was left.
    /// Forward is unaffected: it moves to the next point as usual.
    deviated: bool,
}

/// Manual scrolling further than this from the current point counts as
/// leaving it; smaller nudges do not.
const DEVIATION_EPSILON: f32 = 0.02;

impl NavHistory {
    /// Registers a jump from `from` to `to` and makes `to` current. The
    /// origin becomes a new point unless it is where the current point
    /// already sits (the previous jump landed there and the reader has not
    /// scrolled since). Points ahead of the current index are truncated.
    pub(crate) fn record_jump(&mut self, from: f32, to: f32) {
        if (to - from).abs() < SAME_POINT_EPSILON {
            return;
        }
        if let Some(current) = self.current {
            self.points.truncate(current + 1);
        }
        let origin_is_current = self
            .points
            .last()
            .is_some_and(|point| (point - from).abs() < SAME_POINT_EPSILON);
        if !origin_is_current {
            self.points.push(from);
        }
        self.points.push(to);
        while self.points.len() > HISTORY_LIMIT {
            self.points.remove(0);
        }
        self.current = Some(self.points.len() - 1);
        self.deviated = false;
    }

    /// Notes that the reader scrolled by hand to `position`. Leaving the
    /// current point by more than a nudge marks the history deviated.
    pub(crate) fn note_manual_scroll(&mut self, position: f32) {
        if let Some(point) = self.current_point()
            && (position - point).abs() > DEVIATION_EPSILON
        {
            self.deviated = true;
        }
    }

    /// The current point, when the reader has deviated from it by manual
    /// scrolling. Taking it clears the deviation: the press that asked is
    /// spent returning to the point, and the index does not move.
    pub(crate) fn take_deviation(&mut self) -> Option<f32> {
        if !self.deviated {
            return None;
        }
        self.deviated = false;
        self.current_point()
    }

    fn current_point(&self) -> Option<f32> {
        self.current
            .and_then(|current| self.points.get(current).copied())
    }

    /// Moves to the previous jump point. `None` at the first point.
    pub(crate) fn go_back(&mut self) -> Option<f32> {
        let current = self.current?;
        if current == 0 {
            return None;
        }
        self.current = Some(current - 1);
        self.deviated = false;
        Some(self.points[current - 1])
    }

    /// Moves to the next jump point. `None` at the last point.
    pub(crate) fn go_forward(&mut self) -> Option<f32> {
        let current = self.current?;
        if current + 1 >= self.points.len() {
            return None;
        }
        self.current = Some(current + 1);
        self.deviated = false;
        Some(self.points[current + 1])
    }

    pub(crate) fn can_go_back(&self) -> bool {
        // A deviated reader can always return to the current point, even
        // from the first point.
        self.deviated || self.current.is_some_and(|current| current > 0)
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        self.current
            .is_some_and(|current| current + 1 < self.points.len())
    }

    /// Forgets every point, as opening a new document does.
    pub(crate) fn clear(&mut self) {
        self.points.clear();
        self.current = None;
        self.deviated = false;
    }
}

#[cfg(test)]
mod tests;
