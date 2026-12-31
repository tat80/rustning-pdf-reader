use crate::app::PdfReaderApp;
use crate::platform::design::PAGE_SPACING;
use crate::scrolling::rotation::effective_page_sizes;

/// Gaps around each page, in points. Defined in `design` and consumed here.
#[derive(Clone, Copy)]
pub(crate) struct PageSpacing {
    pub(crate) vertical_top: f32,
    /// Reserved height for the page label. The view draws the label text itself.
    pub(crate) label_row: f32,
    pub(crate) vertical_bottom: f32,
    pub(crate) horizontal_margin: f32,
}

/// Pure geometry for the page list. It holds no egui types, so rendering code
/// reads positions from here and the document data does not depend on the view.
///
/// Every page is drawn `page_width` wide, so a page's display height is
/// `page_width * aspect` and its vertical offset is
/// `page_width * aspect_prefix[page] + vertical_gap * page`. The aspects and
/// their prefix sums depend only on the document set and the view rotation,
/// so a zoom (pinch included) changes one scalar and every offset follows
/// from the formula: no per-frame rebuild, no allocation, and the geometry
/// is exact at every width instead of only where it was last rebuilt.
#[derive(Default, PartialEq)]
pub(crate) struct PageLayout {
    page_width: f32,
    /// Display height / display width per page, in page order.
    aspects: Vec<f32>,
    /// `aspect_prefix[i]` is the sum of the aspects before page `i`;
    /// one longer than `aspects`.
    aspect_prefix: Vec<f32>,
    max_aspect: f32,
    vertical_gap: f32,
    horizontal_gap: f32,
    /// Horizontal slots run left to right with page 0 on the left. Off (the default) keeps the right-to-left order.
    ltr: bool,
    /// What the aspects were built from: (sizes version, rotation quarters, page count).
    /// A mismatch means the aspects are stale; see `rebuild_layout`.
    source: Option<(u64, u8, usize)>,
}

impl PageLayout {
    /// `page_sizes` are the sizes the pages are shown at, in PDF points, so a turned page passes its swapped size
    /// (see `rotation::effective_page_sizes`). Every page is drawn `page_width` wide.
    /// `ltr` sets the horizontal page order: page 0 on the left when true, on the right when false.
    #[cfg(test)]
    pub(crate) fn new(
        page_sizes: &[(f32, f32)],
        page_width: f32,
        spacing: PageSpacing,
        ltr: bool,
    ) -> Self {
        let mut layout = Self {
            page_width,
            vertical_gap: spacing.vertical_top + spacing.label_row + spacing.vertical_bottom,
            horizontal_gap: spacing.horizontal_margin * 2.0,
            ltr,
            ..Self::default()
        };
        layout.set_page_sizes(page_sizes);
        layout
    }

    /// Rebuilds the aspects from shown page sizes. The page width and the
    /// horizontal order are untouched.
    fn set_page_sizes(&mut self, page_sizes: &[(f32, f32)]) {
        self.aspects.clear();
        self.aspect_prefix.clear();
        self.aspect_prefix.push(0.0);
        self.max_aspect = 0.0;
        for &(pdf_width, pdf_height) in page_sizes {
            let aspect = if pdf_width > 0.0 {
                pdf_height / pdf_width
            } else {
                1.0
            };
            self.aspects.push(aspect);
            self.max_aspect = self.max_aspect.max(aspect);
            let sum = self.aspect_prefix.last().copied().unwrap_or(0.0) + aspect;
            self.aspect_prefix.push(sum);
        }
    }

    pub(crate) fn page_count(&self) -> usize {
        self.aspects.len()
    }

    pub(crate) fn display_size(&self, page: usize) -> Option<(f32, f32)> {
        self.aspects
            .get(page)
            .map(|&aspect| (self.page_width, self.page_width * aspect))
    }

    pub(crate) fn max_display_height(&self) -> f32 {
        self.page_width * self.max_aspect
    }

    pub(crate) fn vertical_offset_of_page(&self, page: usize) -> Option<f32> {
        if page >= self.page_count() {
            return None;
        }
        self.aspect_prefix
            .get(page)
            .map(|&prefix| self.page_width * prefix + self.vertical_gap * page as f32)
    }

    pub(crate) fn horizontal_offset_of_slot(&self, slot: usize) -> Option<f32> {
        (slot < self.page_count()).then_some(slot as f32 * (self.page_width + self.horizontal_gap))
    }

    pub(crate) fn horizontal_offset_of_page(&self, page: usize) -> Option<f32> {
        if page >= self.page_count() {
            return None;
        }
        self.horizontal_offset_of_slot(self.page_to_slot(page))
    }

    /// Returns `(width, height)` of the scrollable content.
    pub(crate) fn content_size(&self) -> (f32, f32) {
        let count = self.page_count() as f32;
        (
            count * (self.page_width + self.horizontal_gap),
            self.page_width * self.aspect_prefix.last().copied().unwrap_or(0.0)
                + self.vertical_gap * count,
        )
    }

    /// Slot `slot` shows this page. Right to left (default), page 1 is in the rightmost slot.
    pub(crate) fn slot_to_page(&self, slot: usize) -> usize {
        self.page_to_slot(slot)
    }

    /// The mapping is its own inverse, so this converts page to slot and back.
    pub(crate) fn page_to_slot(&self, index: usize) -> usize {
        if self.ltr {
            index
        } else {
            self.page_count().saturating_sub(1).saturating_sub(index)
        }
    }
}

impl PdfReaderApp {
    /// Points the layout at `available_width`. The aspects are rebuilt only
    /// when the document set or the rotation changed; a zoom just moves the
    /// page-width scalar.
    pub(crate) fn rebuild_layout(&mut self, available_width: f32) {
        let source = (
            self.page_sizes_version,
            self.view_rotation.quarter_turns(),
            self.page_sizes.len(),
        );
        let ltr = !self.horizontal_rtl();
        let changed = self.layout.source != Some(source)
            || self.layout.page_width != available_width
            || self.layout.ltr != ltr;
        if self.layout.source != Some(source) {
            let shown_sizes = effective_page_sizes(&self.page_sizes, self.view_rotation);
            self.layout.set_page_sizes(&shown_sizes);
            self.layout.source = Some(source);
            self.layout.vertical_gap =
                PAGE_SPACING.vertical_top + PAGE_SPACING.label_row + PAGE_SPACING.vertical_bottom;
            self.layout.horizontal_gap = PAGE_SPACING.horizontal_margin * 2.0;
        }
        self.layout.page_width = available_width;
        self.layout.ltr = ltr;
        // egui clamps scroll offsets against the bounds it measured on the last drawn frame. A rebuild with new geometry
        // makes those bounds stale until the page area draws again (see `ScrollState::synced_layout`).
        if changed {
            self.layout_generation += 1;
        }
    }
}

#[cfg(test)]
mod tests;
